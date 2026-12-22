//! Presigned uploads for the Hub: a large file goes from the client straight to S3-compatible storage (R2, S3, MinIO)
//! instead of through one long request to the Hub, so no request has to outlive a proxy's 60 s.
//!
//! Turned on by `MOSIO_HUB_S3_ENDPOINT`, `MOSIO_HUB_S3_BUCKET`, `MOSIO_HUB_S3_ACCESS_KEY_ID` and
//! `MOSIO_HUB_S3_SECRET_ACCESS_KEY` (optional: `MOSIO_HUB_S3_REGION`, default `auto`; `MOSIO_HUB_S3_PREFIX`, default
//! `hub/`). The Hub then lists `"presign"` in `GET /v1/limits` `features`; without them nothing changes. Clients that do
//! not know the feature keep using `PUT /v1/uploads/{id}`.
//!
//! ```text
//! POST /v1/uploads/{id}/presign  {size}                    {"have": true} | {"mode": "single", "url"}
//!                                                          | {"mode": "multipart", "upload_id", "part_size", "parts"}
//! POST /v1/uploads/{id}/presign  {size, upload_id, part}   {"url"}   a part's URL, asked for right before it is sent
//! POST /v1/uploads/{id}/complete {size, upload_id?, parts?: [{n, etag}]}   202 {"job": {id, state}}
//! GET  /v1/jobs/{job}                                      {"job": {id, state: running|done|failed, code?, error?}}
//! ```
//!
//! A URL is signed (SigV4, query string) for one object under `{prefix}incoming/{owner}/{project}/{id}`, one hour, and
//! a single PUT or part also for its exact `Content-Length`. `complete` starts a verify job on its own thread: it reads
//! the object back from storage, writes it through the store's streamed put (which hashes it as it arrives and refuses
//! bytes that are not the id's), then deletes the incoming object. Until then the blob is not on the Hub: `missing` and
//! `stat` keep reporting it missing, and a revision that needs it is refused. Jobs are files under `ROOT/jobs/`; one that
//! was running when the Hub stopped reads as failed (`E_SYNC_PENDING`), and the client uploads again. Unfinished
//! uploads are left to a lifecycle rule on `{prefix}incoming/` (deploy/hub/README.md).

use crate::remote::{FileRemote, Remote, sync_err};
use anyhow::{Context, Result};
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long a presigned URL is valid.
const EXPIRES: u64 = 3600;
/// Files up to this size go up in one PUT; bigger ones in parts of this size (S3 allows at most 10 000 parts, so this
/// covers the Hub's 8 GiB limit with room to spare).
const PART_SIZE: u64 = 64 << 20;

/// Where the storage is and the key that signs for it.
#[derive(Clone)]
pub(crate) struct S3 {
    /// `https://host[:port]`, no path (path-style URLs: `{endpoint}/{bucket}/{key}`)
    endpoint: String,
    host: String,
    bucket: String,
    region: String,
    key_id: String,
    secret: String,
    prefix: String,
    part_size: u64,
}

impl std::fmt::Debug for S3 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3").field("endpoint", &self.endpoint).field("bucket", &self.bucket).finish_non_exhaustive()
    }
}

fn hmac(key: &[u8], data: &str) -> Vec<u8> {
    // HMAC takes a key of any length: the error case does not happen
    let Ok(mut m) = <Hmac<Sha256> as Mac>::new_from_slice(key) else { return Vec::new() };
    m.update(data.as_bytes());
    m.finalize().into_bytes().to_vec()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// RFC 3986 percent-encoding as SigV4 wants it; `/` kept in a path.
fn uri_encode(s: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') || (keep_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `YYYYMMDDTHHMMSSZ` for a Unix time.
fn amz_date(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // civil from days (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

/// The SigV4 signature of a query-string-signed request (`query` without `X-Amz-Signature`, any order), signing `host`
/// and `headers` (lowercase names and their values).
fn signature(
    secret: &str,
    region: &str,
    method: &str,
    host: &str,
    path: &str,
    query: &[(String, String)],
    headers: &[(String, String)],
) -> String {
    let date_time = query.iter().find(|(k, _)| k == "X-Amz-Date").map_or("", |(_, v)| v.as_str());
    let date = date_time.get(..8).unwrap_or("");
    let mut q: Vec<(String, String)> = query.iter().map(|(k, v)| (uri_encode(k, false), uri_encode(v, false))).collect();
    q.sort();
    let canonical_query = q.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&");
    let mut all: Vec<(String, String)> = headers.to_vec();
    all.push(("host".into(), host.to_string()));
    all.sort();
    let canonical_headers: String = all.iter().map(|(k, v)| format!("{k}:{}\n", v.trim())).collect();
    let signed = signed_names(&all);
    let canonical = format!("{method}\n{}\n{canonical_query}\n{canonical_headers}\n{signed}\nUNSIGNED-PAYLOAD", uri_encode(path, true));
    let scope = format!("{date}/{region}/s3/aws4_request");
    let to_sign = format!("AWS4-HMAC-SHA256\n{date_time}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
    let k = hmac(&hmac(&hmac(&hmac(format!("AWS4{secret}").as_bytes(), date), region), "s3"), "aws4_request");
    hex(&hmac(&k, &to_sign))
}

fn signed_names(headers: &[(String, String)]) -> String {
    headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";")
}

impl S3 {
    /// From `MOSIO_HUB_S3_*`; `None` when the endpoint, bucket or keys are not all set.
    pub(crate) fn from_env() -> Result<Option<S3>> {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let (Some(endpoint), Some(bucket), Some(key_id), Some(secret)) = (
            var("MOSIO_HUB_S3_ENDPOINT"),
            var("MOSIO_HUB_S3_BUCKET"),
            var("MOSIO_HUB_S3_ACCESS_KEY_ID"),
            var("MOSIO_HUB_S3_SECRET_ACCESS_KEY"),
        ) else {
            return Ok(None);
        };
        S3::new(
            &endpoint,
            &bucket,
            &var("MOSIO_HUB_S3_REGION").unwrap_or_else(|| "auto".into()),
            &key_id,
            &secret,
            &var("MOSIO_HUB_S3_PREFIX").unwrap_or_else(|| "hub/".into()),
        )
        .map(Some)
    }

    pub(crate) fn new(endpoint: &str, bucket: &str, region: &str, key_id: &str, secret: &str, prefix: &str) -> Result<S3> {
        let endpoint = endpoint.trim_end_matches('/').to_string();
        let host = endpoint
            .strip_prefix("https://")
            .or_else(|| endpoint.strip_prefix("http://"))
            .filter(|h| !h.is_empty() && !h.contains('/'))
            .context("E_HUB_CONFIG: MOSIO_HUB_S3_ENDPOINT must be https://host[:port] with no path")?
            .to_string();
        let plain_ok = host.starts_with("127.0.0.1") || host.starts_with("localhost");
        if endpoint.starts_with("http://") && !plain_ok {
            anyhow::bail!("E_HUB_CONFIG: MOSIO_HUB_S3_ENDPOINT must use https");
        }
        if bucket.is_empty() || bucket.contains('/') {
            anyhow::bail!("E_HUB_CONFIG: MOSIO_HUB_S3_BUCKET is not a bucket name");
        }
        Ok(S3 {
            endpoint,
            host,
            bucket: bucket.into(),
            region: region.into(),
            key_id: key_id.into(),
            secret: secret.into(),
            prefix: prefix.trim_start_matches('/').into(),
            part_size: PART_SIZE,
        })
    }

    /// Parts of `n` bytes instead of 64 MiB (tests).
    #[cfg(test)]
    pub(crate) fn with_part_size(mut self, n: u64) -> S3 {
        self.part_size = n;
        self
    }

    /// A URL that lets its holder `method` object `key` for [`EXPIRES`] from `now`, with extra query parameters, and
    /// for exactly `content_length` bytes when given.
    pub(crate) fn presign_at(&self, method: &str, key: &str, extra: &[(&str, &str)], content_length: Option<u64>, now: u64) -> String {
        let headers: Vec<(String, String)> = content_length.map(|n| ("content-length".to_string(), n.to_string())).into_iter().collect();
        self.presign_headers(method, key, extra, &headers, now)
    }

    /// [`S3::presign_at`] signing `headers` too (lowercase names; the request must carry them with these values).
    fn presign_headers(&self, method: &str, key: &str, extra: &[(&str, &str)], headers: &[(String, String)], now: u64) -> String {
        let mut all = headers.to_vec();
        all.push(("host".into(), self.host.clone()));
        all.sort();
        let names = signed_names(&all);
        let path = format!("/{}/{key}", self.bucket);
        let date_time = amz_date(now);
        let mut q: Vec<(String, String)> = vec![
            ("X-Amz-Algorithm".into(), "AWS4-HMAC-SHA256".into()),
            ("X-Amz-Credential".into(), format!("{}/{}/{}/s3/aws4_request", self.key_id, date_time.get(..8).unwrap_or(""), self.region)),
            ("X-Amz-Date".into(), date_time),
            ("X-Amz-Expires".into(), EXPIRES.to_string()),
            ("X-Amz-SignedHeaders".into(), names),
        ];
        q.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        let sig = signature(&self.secret, &self.region, method, &self.host, &path, &q, headers);
        let query = q.iter().map(|(k, v)| format!("{}={}", uri_encode(k, false), uri_encode(v, false))).collect::<Vec<_>>().join("&");
        format!("{}{}?{query}&X-Amz-Signature={sig}", self.endpoint, uri_encode(&path, true))
    }

    pub(crate) fn presign(&self, method: &str, key: &str, extra: &[(&str, &str)], content_length: Option<u64>) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.presign_at(method, key, extra, content_length, now)
    }

    /// Whether a request to `path?query` (as a server receives it) carries a valid signature by this key (tests' fake
    /// storage; times are not checked).
    #[cfg(test)]
    pub(crate) fn verify(&self, method: &str, path: &str, query: &str, headers: &std::collections::BTreeMap<String, String>) -> bool {
        let decode = |s: &str| -> String {
            let b = s.as_bytes();
            let mut out = Vec::new();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' && i + 2 < b.len() {
                    out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap_or(b'?'));
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            String::from_utf8_lossy(&out).into_owned()
        };
        let mut q: Vec<(String, String)> = Vec::new();
        let mut sig = String::new();
        for kv in query.split('&').filter(|s| !s.is_empty()) {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            if k == "X-Amz-Signature" {
                sig = v.to_string();
            } else {
                q.push((decode(k), decode(v)));
            }
        }
        let names = q.iter().find(|(k, _)| k == "X-Amz-SignedHeaders").map(|(_, v)| v.clone()).unwrap_or_default();
        let signed: Vec<(String, String)> = names
            .split(';')
            .filter(|n| *n != "host" && !n.is_empty())
            .map(|n| (n.to_string(), headers.get(n).cloned().unwrap_or_default()))
            .collect();
        !sig.is_empty() && signature(&self.secret, &self.region, method, &self.host, &decode(path), &q, &signed) == sig
    }

    fn agent() -> ureq::Agent {
        mosio_telemetry::net::agent_config()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(120)))
            .max_redirects(0)
            .build()
            .into()
    }

    fn fail(what: &str, resp: ureq::http::Response<ureq::Body>) -> anyhow::Error {
        let status = resp.status().as_u16();
        let mut body = resp.into_body();
        let text = body.with_config().limit(4096).read_to_string().unwrap_or_default();
        let code = text.split("<Code>").nth(1).and_then(|t| t.split("</Code>").next()).unwrap_or("").to_string();
        sync_err("E_REMOTE_STORE", format!("storage answered {status} {code} to {what}"))
    }

    /// Start a multipart upload of `key`; its upload id.
    fn create_multipart(&self, key: &str) -> Result<String> {
        let resp = Self::agent().post(&self.presign("POST", key, &[("uploads", "")], None)).send_empty()?;
        if resp.status().as_u16() != 200 {
            return Err(Self::fail("starting a multipart upload", resp));
        }
        let text = resp.into_body().with_config().limit(1 << 20).read_to_string()?;
        text.split("<UploadId>")
            .nth(1)
            .and_then(|t| t.split("</UploadId>").next())
            .filter(|u| !u.is_empty())
            .map(String::from)
            .ok_or_else(|| sync_err("E_REMOTE_STORE", "storage sent no upload id"))
    }

    /// Join the parts (`(number, etag)`) of multipart upload `upload` of `key`.
    fn complete_multipart(&self, key: &str, upload: &str, parts: &[(u64, String)]) -> Result<()> {
        let mut xml = String::from("<CompleteMultipartUpload>");
        for (n, etag) in parts {
            let etag = etag.replace(['<', '>', '&'], "");
            xml.push_str(&format!("<Part><PartNumber>{n}</PartNumber><ETag>{etag}</ETag></Part>"));
        }
        xml.push_str("</CompleteMultipartUpload>");
        let url = self.presign("POST", key, &[("uploadId", upload)], None);
        let resp = Self::agent().post(&url).header("Content-Type", "application/xml").send(xml.as_bytes())?;
        if resp.status().as_u16() != 200 {
            return Err(Self::fail("joining the parts", resp));
        }
        // S3 can answer 200 with an error in the body
        let text = resp.into_body().with_config().limit(1 << 20).read_to_string()?;
        if text.contains("<Error>") {
            return Err(sync_err("E_REMOTE_STORE", "storage could not join the parts"));
        }
        Ok(())
    }

    pub(crate) fn delete(&self, key: &str) {
        let _ = Self::agent().delete(&self.presign("DELETE", key, &[], None)).call();
    }

    /// Copy object `from` to `to` inside the bucket (no bytes go through the Hub).
    fn copy(&self, from: &str, to: &str) -> Result<()> {
        let source = format!("/{}/{}", self.bucket, uri_encode(from, true));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let url = self.presign_headers("PUT", to, &[], &[("x-amz-copy-source".into(), source.clone())], now);
        let resp = Self::agent().put(&url).header("x-amz-copy-source", &source).send_empty()?;
        if resp.status().as_u16() != 200 {
            return Err(Self::fail("copying the upload", resp));
        }
        let text = resp.into_body().with_config().limit(1 << 20).read_to_string()?;
        if text.contains("<Error>") {
            return Err(sync_err("E_REMOTE_STORE", "storage could not copy the upload"));
        }
        Ok(())
    }

    /// Upload the file at `path` as object `key` in one PUT.
    pub(crate) fn put_file(&self, key: &str, path: &Path) -> Result<()> {
        let f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let len = f.metadata()?.len();
        let mut reader = std::io::BufReader::new(f);
        let resp = Self::agent()
            .put(&self.presign("PUT", key, &[], Some(len)))
            .header("Content-Length", len.to_string())
            .send(ureq::SendBody::from_reader(&mut reader))?;
        if !(200..300).contains(&resp.status().as_u16()) {
            return Err(Self::fail("uploading a file", resp));
        }
        Ok(())
    }

    /// A one-hour GET of `key` (a download the Hub redirects to).
    pub(crate) fn get_url(&self, key: &str) -> String {
        self.presign("GET", key, &[], None)
    }

    /// The bucket key of a render's video.
    pub(crate) fn video_key(&self, render: &str) -> String {
        format!("{}renders/{render}/video.mp4", self.prefix)
    }

    /// The storage's origin, for a page's Content-Security-Policy.
    pub(crate) fn origin(&self) -> &str {
        &self.endpoint
    }
}

/// The presigned uploads of one Hub: its storage and its verify jobs.
pub(crate) struct Presign {
    pub(crate) s3: S3,
    jobs: PathBuf,
    /// `ROOT/stored/{owner}/{project}/{id}`: an empty file for each checked blob whose copy is in storage
    stored: PathBuf,
    /// jobs running in this process (one marked running that is not here was cut off by a restart)
    live: Mutex<HashSet<String>>,
}

/// What a presign route answers.
pub(crate) enum Answer {
    Json(u16, Value),
    /// a 302 to this URL
    Redirect(String),
}

/// An upload's nonce as the client sent it back (24 hex digits).
fn nonce_of(n: &str) -> Result<String> {
    if n.len() == 24 && n.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        Ok(n.to_string())
    } else {
        Err(proto("not an upload"))
    }
}

/// What a request to a presign route needs from the Hub.
pub(crate) struct Ctx<'a> {
    pub(crate) owner: &'a str,
    pub(crate) project: &'a str,
    pub(crate) remote: Arc<FileRemote>,
    /// bytes the owner may still add (`None`: no quota)
    pub(crate) room: Option<u64>,
    /// called with the bytes a verified upload added
    pub(crate) added: Box<dyn Fn(u64) + Send + 'static>,
}

fn proto(msg: &str) -> anyhow::Error {
    sync_err("E_SYNC_PROTOCOL", msg)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Presign {
    pub(crate) fn new(s3: S3, root: &Path) -> Result<Presign> {
        let jobs = root.join("jobs");
        std::fs::create_dir_all(&jobs).with_context(|| format!("E_REMOTE_STORE: creating {}", jobs.display()))?;
        Ok(Presign { s3, jobs, stored: root.join("stored"), live: Mutex::new(HashSet::new()) })
    }

    /// Where one upload lands: unique per upload (`nonce`), so no other upload can change it while it is checked.
    fn key(&self, owner: &str, project: &str, id: &str, nonce: &str) -> String {
        format!("{}incoming/{owner}/{project}/{id}.{nonce}", self.s3.prefix)
    }

    /// Where a checked blob's copy is kept for downloads.
    fn object_key(&self, owner: &str, project: &str, id: &str) -> String {
        format!("{}objects/{owner}/{project}/{id}", self.s3.prefix)
    }

    fn marker(&self, owner: &str, project: &str, id: &str) -> PathBuf {
        self.stored.join(owner).join(project).join(id)
    }

    fn live(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.live.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The presign routes, and the download of a big file whose copy is in storage; `None` for any other request (the
    /// sync protocol serves it).
    pub(crate) fn route(self: &Arc<Self>, method: &str, rest: &str, body: &[u8], ctx: Ctx<'_>) -> Option<Result<Answer>> {
        let parts: Vec<&str> = rest.split('?').next().unwrap_or("").split('/').collect();
        let json = |r: Result<(u16, Value)>| r.map(|(status, v)| Answer::Json(status, v));
        match (method, parts.as_slice()) {
            ("POST", ["uploads", id, "presign"]) => Some(json(self.sign(id, body, &ctx))),
            ("POST", ["uploads", id, "complete"]) => Some(json(self.complete(id, body, ctx))),
            ("GET", ["jobs", job]) => Some(json(self.job(job, ctx.owner, ctx.project))),
            ("GET", ["objects", "blob", id]) => self.download(id, &ctx).map(Ok),
            _ => None,
        }
    }

    /// A 302 to the storage copy of a file of at least `stream_min` bytes that the Hub holds unchunked and has copied;
    /// `None` (the Hub streams it) otherwise.
    fn download(&self, id: &str, ctx: &Ctx<'_>) -> Option<Answer> {
        if !crate::store::is_digest(id) || !self.marker(ctx.owner, ctx.project, id).is_file() {
            return None;
        }
        let found = ctx.remote.stat(&[id.to_string()]).ok()?;
        let f = found.get(id)?;
        (!f.chunked && f.size >= ctx.remote.limits().stream_min)
            .then(|| Answer::Redirect(self.s3.get_url(&self.object_key(ctx.owner, ctx.project, id))))
    }

    fn sizes(&self, id: &str, body: &[u8], ctx: &Ctx<'_>) -> Result<(Value, u64)> {
        if !crate::store::is_digest(id) {
            return Err(proto("not a file id"));
        }
        let v: Value = serde_json::from_slice(body).map_err(|_| proto("the request body is not JSON"))?;
        let size = v["size"].as_u64().filter(|n| *n > 0).ok_or_else(|| proto("the request has no size"))?;
        let max = ctx.remote.limits().max_blob;
        if size > max {
            return Err(ctx.remote.limits().too_big(&format!("file {id}"), size));
        }
        Ok((v, size))
    }

    fn sign(&self, id: &str, body: &[u8], ctx: &Ctx<'_>) -> Result<(u16, Value)> {
        let (v, size) = self.sizes(id, body, ctx)?;
        let nonce = match v["upload"].as_str() {
            Some(n) => nonce_of(n)?,
            None => {
                let mut raw = [0u8; 12];
                crate::platform::fill_random(&mut raw).context("E_INTERNAL: no randomness")?;
                hex(&raw)
            }
        };
        let key = self.key(ctx.owner, ctx.project, id, &nonce);
        // one part's URL of an upload already started
        if let (Some(upload), Some(n)) = (v["upload_id"].as_str(), v["part"].as_u64()) {
            let parts = size.div_ceil(self.s3.part_size);
            if n == 0 || n > parts {
                return Err(proto("no such part"));
            }
            let len = if n == parts { size - (parts - 1) * self.s3.part_size } else { self.s3.part_size };
            let n = n.to_string();
            let url = self.s3.presign("PUT", &key, &[("partNumber", &n), ("uploadId", upload)], Some(len));
            return Ok((200, json!({ "ok": true, "url": url })));
        }
        if ctx.remote.missing(crate::remote::Kind::Blob, &[id.to_string()])?.is_empty() {
            return Ok((200, json!({ "ok": true, "have": true })));
        }
        if let Some(room) = ctx.room
            && size > room
        {
            return Err(sync_err("E_HUB_QUOTA", format!("{} has room for {room} more bytes; this file has {size}", ctx.owner)));
        }
        if size <= self.s3.part_size {
            let url = self.s3.presign("PUT", &key, &[], Some(size));
            return Ok((200, json!({ "ok": true, "mode": "single", "upload": nonce, "url": url })));
        }
        let upload = self.s3.create_multipart(&key)?;
        Ok((
            200,
            json!({ "ok": true, "mode": "multipart", "upload": nonce, "upload_id": upload, "part_size": self.s3.part_size,
                "parts": size.div_ceil(self.s3.part_size) }),
        ))
    }

    fn complete(self: &Arc<Self>, id: &str, body: &[u8], ctx: Ctx<'_>) -> Result<(u16, Value)> {
        let (v, size) = self.sizes(id, body, &ctx)?;
        let nonce = nonce_of(v["upload"].as_str().ok_or_else(|| proto("the request has no upload"))?)?;
        let key = self.key(ctx.owner, ctx.project, id, &nonce);
        if let Some(upload) = v["upload_id"].as_str() {
            let mut parts: Vec<(u64, String)> = v["parts"]
                .as_array()
                .ok_or_else(|| proto("a multipart upload needs its parts"))?
                .iter()
                .map(|p| Some((p["n"].as_u64()?, p["etag"].as_str()?.to_string())))
                .collect::<Option<_>>()
                .ok_or_else(|| proto("a part needs n and etag"))?;
            parts.sort();
            if parts.len() as u64 != size.div_ceil(self.s3.part_size) || parts.iter().enumerate().any(|(i, p)| p.0 != i as u64 + 1) {
                return Err(proto("the parts do not cover the file"));
            }
            self.s3.complete_multipart(&key, upload, &parts)?;
        }
        let mut raw = [0u8; 12];
        crate::platform::fill_random(&mut raw).context("E_INTERNAL: no randomness")?;
        let job = format!("v{}", hex(&raw));
        let record = json!({ "id": job, "kind": "verify_upload", "owner": ctx.owner, "project": ctx.project, "blob": id,
            "size": size, "state": "running", "at": now_secs() });
        self.write_job(&job, &record)?;
        self.live().insert(job.clone());
        let (me, blob, jid) = (self.clone(), id.to_string(), job.clone());
        let (keep, marker) = (self.object_key(ctx.owner, ctx.project, id), self.marker(ctx.owner, ctx.project, id));
        let (remote, added) = (ctx.remote, ctx.added);
        std::thread::spawn(move || {
            let out = me.verify(&remote, &key, &blob, size, &keep, &marker);
            let mut rec = record;
            match &out {
                Ok(()) => {
                    rec["state"] = json!("done");
                    added(size);
                }
                Err(e) => {
                    let (code, msg) = match e.downcast_ref::<crate::remote::SyncError>() {
                        Some(s) => (s.code.clone(), s.message.clone()),
                        None => ("E_REMOTE_STORE".to_string(), format!("{e:#}")),
                    };
                    rec["state"] = json!("failed");
                    rec["code"] = json!(code);
                    rec["error"] = json!(format!("{code}: {msg}"));
                }
            }
            rec["ended"] = json!(now_secs());
            let _ = me.write_job(&jid, &rec);
            me.live().remove(&jid);
        });
        Ok((202, json!({ "ok": true, "job": { "id": job, "state": "running" } })))
    }

    /// Read the incoming object back and store it through the hashing streamed put; a file that checks out is copied to
    /// `keep` for downloads (and `marker` written) when it is big enough to be streamed. The incoming copy always goes.
    fn verify(&self, remote: &FileRemote, key: &str, id: &str, size: u64, keep: &str, marker: &Path) -> Result<()> {
        let resp = S3::agent().get(&self.s3.presign("GET", key, &[], None)).call()?;
        if resp.status().as_u16() != 200 {
            return Err(S3::fail("reading the upload back", resp));
        }
        let mut reader = resp.into_body().into_reader();
        let held = remote.put_blob_stream(id, size, 0, &mut reader as &mut dyn Read);
        let checked = matches!(held, Ok(h) if h == size);
        // a failed copy only means the Hub streams the file itself
        if checked && size >= remote.limits().stream_min && self.s3.copy(key, keep).is_ok() {
            if let Some(dir) = marker.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(marker, b"");
        }
        self.s3.delete(key);
        let held = held?;
        if held != size {
            return Err(sync_err("E_SYNC_PENDING", format!("storage sent {held} of the {size} bytes of {id}; upload it again")));
        }
        Ok(())
    }

    fn job_path(&self, job: &str) -> Option<PathBuf> {
        (job.len() == 25 && job.starts_with('v') && job[1..].bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| self.jobs.join(format!("{job}.json")))
    }

    fn write_job(&self, job: &str, v: &Value) -> Result<()> {
        let p = self.job_path(job).ok_or_else(|| proto("not a job id"))?;
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec(v)?).context("E_REMOTE_STORE: writing a job")?;
        std::fs::rename(&tmp, &p).context("E_REMOTE_STORE: writing a job")?;
        Ok(())
    }

    fn job(&self, job: &str, owner: &str, project: &str) -> Result<(u16, Value)> {
        let not_found = || sync_err("E_SYNC_MISSING", format!("there is no job {job}"));
        let p = self.job_path(job).ok_or_else(not_found)?;
        let v: Value = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or_else(not_found)?;
        // a job of another project is the same 404 as one that does not exist
        if v["owner"] != owner || v["project"] != project {
            return Err(not_found());
        }
        let mut out = json!({ "id": job, "state": v["state"] });
        if v["state"] == "running" && !self.live().contains(job) {
            out["state"] = json!("failed");
            out["code"] = json!("E_SYNC_PENDING");
            out["error"] = json!("E_SYNC_PENDING: the Hub restarted while it checked this upload; upload the file again");
        } else if v["state"] == "failed" {
            out["code"] = v["code"].clone();
            out["error"] = v["error"].clone();
        }
        Ok((200, json!({ "ok": true, "job": out })))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn a_presigned_url_matches_the_aws_example() {
        // "Authenticating Requests: Using Query Parameters (AWS Signature Version 4)", the GET example
        let q: Vec<(String, String)> = [
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256"),
            ("X-Amz-Credential", "AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request"),
            ("X-Amz-Date", "20130524T000000Z"),
            ("X-Amz-Expires", "86400"),
            ("X-Amz-SignedHeaders", "host"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let sig = signature(
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            &q,
            &[],
        );
        assert_eq!(sig, "aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404");
        assert_eq!(amz_date(1_369_353_600), "20130524T000000Z");
        assert_eq!(amz_date(1_767_225_599), "20251231T235959Z");
    }

    #[test]
    fn a_url_is_signed_for_its_length_and_checks_out() {
        let s3 = S3::new("http://127.0.0.1:9000", "b", "auto", "id", "secret", "hub/").unwrap();
        let url = s3.presign_at("PUT", "hub/incoming/o/p/x", &[("partNumber", "2"), ("uploadId", "u/1")], Some(42), 1_700_000_000);
        let rest = url.strip_prefix("http://127.0.0.1:9000").unwrap();
        let (path, query) = rest.split_once('?').unwrap();
        assert_eq!(path, "/b/hub/incoming/o/p/x");
        assert!(query.contains("X-Amz-SignedHeaders=content-length%3Bhost") && query.contains("uploadId=u%2F1"), "{query}");
        let len = |n: &str| std::collections::BTreeMap::from([("content-length".to_string(), n.to_string())]);
        assert!(s3.verify("PUT", path, query, &len("42")));
        assert!(!s3.verify("PUT", path, query, &len("43")), "signed for its exact length");
        assert!(!s3.verify("GET", path, query, &len("42")));
        assert!(S3::new("http://storage.example", "b", "auto", "i", "s", "").is_err(), "https only, except locally");
        assert!(S3::new("https://storage.example/path", "b", "auto", "i", "s", "").is_err());
    }
}
