use super::*;

// ------------------------------------------------------------------------------------------------ http remote

/// Ids per `check` request when it re-hashes them (`deep`).
pub(crate) const DEEP_BATCH: usize = 32;

/// `mosio/<version>`: lets a server tell which clients still use an old path.
pub(crate) fn user_agent() -> String {
    format!("mosio/{}", env!("CARGO_PKG_VERSION"))
}

/// A remote that speaks the HTTP protocol of `remote_serve` (paths below `<base>/v1`).
pub struct HttpRemote {
    pub(super) base: String,
    pub(super) agent: ureq::Agent,
    pub(super) token: Option<String>,
    /// `MOSIO_REMOTE_TOKEN` was set but not sent: the project named a host the user did not choose.
    pub(super) held_back: bool,
    /// what the server's `GET /v1/limits` lists in `features` (`presign`), once asked
    pub(super) features: std::sync::OnceLock<Vec<String>>,
}

impl HttpRemote {
    pub fn new(base: &str) -> Result<HttpRemote> {
        Self::with_token(base, token_for(base)?)
    }

    pub fn with_token(base: &str, token: Option<String>) -> Result<HttpRemote> {
        use ureq::config::RedirectAuthHeaders;
        // Hub OAuth credentials are pinned to an origin, including its port. Signed redirects need no bearer.
        let redirect_auth =
            if crate::hub_client::split_hub_url(base).is_ok() { RedirectAuthHeaders::Never } else { RedirectAuthHeaders::SameHost };
        let cfg = mosio_telemetry::net::agent_config()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(600)))
            .redirect_auth_headers(redirect_auth)
            .user_agent(user_agent())
            .build();
        Ok(HttpRemote {
            base: base.to_string(),
            agent: ureq::Agent::new_with_config(cfg),
            token,
            held_back: false,
            features: std::sync::OnceLock::new(),
        })
    }

    /// Mark that `MOSIO_REMOTE_TOKEN` was held back from this remote, so a refusal says why and what to do.
    pub fn token_held_back(mut self, held_back: bool) -> Self {
        self.held_back = held_back;
        self
    }

    /// PUT `len` bytes of `src` to a presigned storage URL (no bearer: the URL is the permission); its ETag.
    fn put_signed(&self, url: &str, len: u64, src: &mut dyn Read) -> Result<String> {
        let plain: ureq::Agent = mosio_telemetry::net::agent_config()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(600)))
            .max_redirects(0)
            .user_agent(user_agent())
            .build()
            .into();
        let resp = plain
            .put(url)
            .header("Content-Length", len.to_string())
            .send(ureq::SendBody::from_reader(src))
            .map_err(|e| self.unreachable(format!("uploading to storage: {e}")))?;
        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(sync_err("E_REMOTE_UNREACHABLE", format!("storage refused the upload ({status})")));
        }
        Ok(resp.headers().get("etag").and_then(|v| v.to_str().ok()).unwrap_or("").to_string())
    }

    /// Wait for the server's check of an upload (`GET /v1/jobs/{id}`): `Ok` once it is stored, its error when it failed.
    fn wait_job(&self, job: &str) -> Result<()> {
        let deadline = std::time::Instant::now() + Duration::from_secs(30 * 60);
        let mut wait = Duration::from_millis(250);
        loop {
            let v: Value = serde_json::from_slice(&self.call("GET", &format!("jobs/{job}"), None, MAX_JSON)?)
                .map_err(|_| sync_err("E_SYNC_PROTOCOL", "the job answer is not JSON"))?;
            match v["job"]["state"].as_str() {
                Some("done") => return Ok(()),
                Some("failed") => {
                    let code = v["job"]["code"].as_str().unwrap_or("E_REMOTE_STORE").to_string();
                    let msg = v["job"]["error"].as_str().unwrap_or("the server could not store the upload");
                    return Err(sync_err(&code, msg.strip_prefix(&format!("{code}: ")).unwrap_or(msg)));
                }
                _ if std::time::Instant::now() > deadline => {
                    return Err(sync_err("E_REMOTE_UNREACHABLE", format!("the server is still checking upload {job}; push again later")));
                }
                _ => {
                    std::thread::sleep(wait);
                    wait = (wait * 2).min(Duration::from_secs(5));
                }
            }
        }
    }

    pub(super) fn unreachable(&self, e: impl std::fmt::Display) -> anyhow::Error {
        sync_err("E_REMOTE_UNREACHABLE", format!("{}: {e}", self.base))
    }

    /// One request; returns the status and the body. Statuses other than 200 are turned into typed errors. A busy
    /// server (`429`, `503`) is asked again after its `Retry-After` (at most [`RETRIES`] times, each wait capped).
    pub(super) fn call(&self, method: &str, path: &str, body: Option<(&str, &[u8])>, limit: u64) -> Result<Vec<u8>> {
        let mut attempt = 0;
        loop {
            let resp = self.send_once(method, path, body)?;
            match retry_wait(&resp, attempt) {
                Some(wait) => {
                    attempt += 1;
                    std::thread::sleep(wait);
                }
                None => return self.answer(resp, limit),
            }
        }
    }

    pub(super) fn send_once(&self, method: &str, path: &str, body: Option<(&str, &[u8])>) -> Result<ureq::http::Response<ureq::Body>> {
        let url = format!("{}/v1/{path}", self.base);
        let auth = self.token.as_ref().map(|t| format!("Bearer {t}"));
        let resp = match (method, body) {
            ("GET", _) => {
                let mut r = self.agent.get(&url);
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r.call()
            }
            (m, Some((ctype, bytes))) => {
                let mut r = if m == "PUT" { self.agent.put(&url) } else { self.agent.post(&url) };
                if let Some(a) = &auth {
                    r = r.header("Authorization", a);
                }
                r.header("Content-Type", ctype).send(bytes)
            }
            _ => bail!("E_INTERNAL: bad remote request"),
        };
        resp.map_err(|e| self.unreachable(e))
    }

    /// The body of a 200 answer; any other status becomes a typed error.
    pub(super) fn answer(&self, mut resp: ureq::http::Response<ureq::Body>, limit: u64) -> Result<Vec<u8>> {
        let status = resp.status().as_u16();
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(limit.max(1 << 20))
            .read_to_vec()
            .map_err(|e| self.unreachable(format!("reading the answer: {e}")))?;
        if status == 200 || status == 202 {
            return Ok(bytes);
        }
        Err(self.failure(status, &bytes))
    }

    pub(super) fn failure(&self, status: u16, body: &[u8]) -> anyhow::Error {
        let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        let code = v["code"].as_str().filter(|c| c.starts_with("E_") && c.len() < 40).map(String::from);
        let msg = v["error"].as_str().map(|m| m.chars().take(500).collect::<String>());
        // a 403 with a code of its own (a Hub role or quota rule) keeps it; anything else on 401/403 is the credentials
        if status == 401 || (status == 403 && code.is_none()) {
            if self.held_back {
                let host = host_of(&self.base);
                return sync_err(
                    "E_REMOTE_AUTH",
                    format!(
                        "{} refused the request (HTTP {status}); MOSIO_REMOTE_TOKEN was not sent because this project names {host}, a host you have not chosen for it: run mosio remote add (or clone) with this URL yourself, answer yes when mosio asks in a terminal, or set {TOKEN_HOSTS_ENV}={host}",
                        self.base
                    ),
                );
            }
            return sync_err(
                "E_REMOTE_AUTH",
                format!(
                    "{} refused the credentials (HTTP {status}); set MOSIO_REMOTE_TOKEN or add the host to the credentials file",
                    self.base
                ),
            );
        }
        match code {
            Some(c) => {
                let message = msg.map(|m| m.strip_prefix(&format!("{c}: ")).map(String::from).unwrap_or(m)).unwrap_or_default();
                SyncError { code: c, message, details: v.get("details").filter(|d| !d.is_null()).cloned() }.into()
            }
            None => sync_err("E_SYNC_PROTOCOL", format!("{} answered HTTP {status} and not in the Mosio protocol", self.base)),
        }
    }

    pub(super) fn post_json(&self, path: &str, body: &Value) -> Result<Value> {
        let bytes = serde_json::to_vec(body)?;
        let out = self.call("POST", path, Some(("application/json", &bytes)), MAX_JSON)?;
        serde_json::from_slice(&out).map_err(|_| sync_err("E_SYNC_PROTOCOL", format!("{} sent an answer that is not JSON", self.base)))
    }

    pub(super) fn strings(v: &Value, key: &str) -> Result<Vec<String>> {
        v[key]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .ok_or_else(|| sync_err("E_SYNC_PROTOCOL", format!("the answer has no {key:?} list")))
    }
}

/// How often a busy server (`429`, `503`) is asked again, and the longest single wait.
pub const RETRIES: u32 = 5;
pub(super) const RETRY_MAX_WAIT: Duration = Duration::from_secs(60);

/// The wait before asking again, for a `429` or `503` answer: its `Retry-After` in seconds (capped), else an exponential
/// backoff from one second; `None` for any other status or when the retries are used up.
pub(super) fn retry_wait(resp: &ureq::http::Response<ureq::Body>, attempt: u32) -> Option<Duration> {
    let status = resp.status().as_u16();
    if !matches!(status, 429 | 503) || attempt >= RETRIES {
        return None;
    }
    let header = resp.headers().get("retry-after").and_then(|v| v.to_str().ok());
    Some(retry_after(header, attempt))
}

/// `Retry-After: <seconds>` capped at a minute; an absent or HTTP-date value backs off 1, 2, 4 ... seconds.
pub(super) fn retry_after(header: Option<&str>, attempt: u32) -> Duration {
    header
        .and_then(|h| h.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(1u64 << attempt.min(5)))
        .min(RETRY_MAX_WAIT)
}

impl Remote for HttpRemote {
    fn url(&self) -> String {
        self.base.clone()
    }

    fn server_limits(&self) -> Result<Option<Limits>> {
        let resp = self.send_once("GET", "limits", None)?;
        if resp.status().as_u16() == 404 {
            return Ok(None); // a server from before /v1/limits: the defaults
        }
        let v: Value = serde_json::from_slice(&self.answer(resp, MAX_JSON)?)
            .map_err(|_| sync_err("E_SYNC_PROTOCOL", "the limits answer is not JSON"))?;
        let d = Limits::default();
        let features = v["features"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect();
        let _ = self.features.set(features);
        Ok(Some(Limits {
            max_blob: v["max_blob"].as_u64().filter(|n| *n > 0).unwrap_or(d.max_blob),
            stream_min: v["stream_min"].as_u64().filter(|n| *n > 0).unwrap_or(d.stream_min),
        }))
    }

    fn refs(&self) -> Result<BTreeMap<String, String>> {
        let out = self.call("GET", "refs", None, MAX_JSON)?;
        let v: Value = serde_json::from_slice(&out).map_err(|_| sync_err("E_SYNC_PROTOCOL", "the refs answer is not JSON"))?;
        Ok(v["refs"]
            .as_object()
            .ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "the refs answer has no refs"))?
            .iter()
            .filter_map(|(n, t)| Some((n.clone(), t.as_str()?.to_string())))
            .collect())
    }

    fn tags(&self) -> Result<BTreeMap<String, String>> {
        let out = self.call("GET", "refs", None, MAX_JSON)?;
        let v: Value = serde_json::from_slice(&out).map_err(|_| sync_err("E_SYNC_PROTOCOL", "the refs answer is not JSON"))?;
        // a server from before tags has no list: it has no tags
        Ok(v["tags"].as_object().into_iter().flatten().filter_map(|(n, t)| Some((n.clone(), t.as_str()?.to_string()))).collect())
    }

    fn negotiate(&self, wants: &[String], haves: &[String]) -> Result<Vec<String>> {
        Self::strings(&self.post_json("negotiate", &json!({ "wants": wants, "haves": haves }))?, "revisions")
    }

    fn missing(&self, kind: Kind, ids: &[String]) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for part in ids.chunks(BATCH) {
            out.extend(Self::strings(&self.post_json("missing", &json!({ "kind": kind.name(), "ids": part }))?, "missing")?);
        }
        Ok(out)
    }

    fn stat(&self, ids: &[String]) -> Result<BTreeMap<String, Form>> {
        let mut out = BTreeMap::new();
        for part in ids.chunks(BATCH) {
            let v = self.post_json("stat", &json!({ "ids": part }))?;
            for (id, f) in v["found"].as_object().into_iter().flatten() {
                out.insert(id.clone(), Form { chunked: f["kind"] == "manifest", size: f["size"].as_u64().unwrap_or(0) });
            }
        }
        Ok(out)
    }

    fn put(&self, kind: Kind, id: &str, bytes: &[u8]) -> Result<bool> {
        let out = self.call("PUT", &format!("objects/{}/{id}", kind.name()), Some(("application/octet-stream", bytes)), MAX_JSON)?;
        let v: Value = serde_json::from_slice(&out).unwrap_or(Value::Null);
        Ok(v["stored"].as_bool().unwrap_or(true))
    }

    fn get(&self, kind: Kind, id: &str) -> Result<Vec<u8>> {
        self.call("GET", &format!("objects/{}/{id}", kind.name()), None, MAX_OBJECT)
    }

    fn cas_ref(&self, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()> {
        self.post_json("refs", &json!({ "ref": name, "old": old, "new": new, "force": force, "who": who })).map(drop)
    }

    fn cas_tag(&self, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()> {
        self.post_json("refs", &json!({ "kind": "tag", "ref": name, "old": old, "new": new, "force": force, "who": who })).map(drop)
    }

    fn upload_offset(&self, id: &str) -> Result<u64> {
        let out = self.call("GET", &format!("uploads/{id}"), None, MAX_JSON)?;
        let v: Value = serde_json::from_slice(&out).map_err(|_| sync_err("E_SYNC_PROTOCOL", "the upload answer is not JSON"))?;
        Ok(v["offset"].as_u64().unwrap_or(0))
    }

    fn put_blob_stream(&self, id: &str, total: u64, offset: u64, src: &mut dyn Read) -> Result<u64> {
        let url = format!("{}/v1/uploads/{id}", self.base);
        let mut r = self
            .agent
            .put(&url)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Range", format!("bytes {offset}-{}/{total}", total.saturating_sub(1)))
            .header("Content-Length", (total - offset).to_string());
        if let Some(t) = &self.token {
            r = r.header("Authorization", format!("Bearer {t}"));
        }
        let resp = r.send(ureq::SendBody::from_reader(src)).map_err(|e| self.unreachable(e))?;
        let out = self.answer(resp, MAX_JSON)?;
        let v: Value = serde_json::from_slice(&out).map_err(|_| sync_err("E_SYNC_PROTOCOL", "the upload answer is not JSON"))?;
        Ok(v["offset"].as_u64().unwrap_or(0))
    }

    fn presigns(&self) -> bool {
        self.features.get().is_some_and(|f| f.iter().any(|x| x == "presign"))
    }

    fn put_blob_presigned(&self, id: &str, total: u64, src: &mut dyn Read) -> Result<u64> {
        let v = self.post_json(&format!("uploads/{id}/presign"), &json!({ "size": total }))?;
        if v["have"] == true {
            return Ok(total);
        }
        // the upload's own name in storage, sent back with each part and with complete
        let nonce = v["upload"].as_str().ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "the presign answer has no upload"))?;
        let done = match v["mode"].as_str() {
            Some("single") => {
                let url = v["url"].as_str().ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "the presign answer has no url"))?;
                self.put_signed(url, total, src)?;
                json!({ "size": total, "upload": nonce })
            }
            Some("multipart") => {
                let upload = v["upload_id"].as_str().ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "the presign answer has no upload id"))?;
                let part_size = v["part_size"].as_u64().filter(|n| *n > 0).ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "no part size"))?;
                let count = total.div_ceil(part_size);
                let mut parts = Vec::new();
                for n in 1..=count {
                    // each part's URL is asked for right before it goes, so a slow upload never meets an expired one
                    let p = self.post_json(
                        &format!("uploads/{id}/presign"),
                        &json!({ "size": total, "upload": nonce, "upload_id": upload, "part": n }),
                    )?;
                    let url = p["url"].as_str().ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "the part answer has no url"))?;
                    let len = part_size.min(total - (n - 1) * part_size);
                    let etag = self.put_signed(url, len, &mut src.take(len))?;
                    parts.push(json!({ "n": n, "etag": etag }));
                }
                json!({ "size": total, "upload": nonce, "upload_id": upload, "parts": parts })
            }
            _ => return Err(sync_err("E_SYNC_PROTOCOL", "the presign answer has no mode")),
        };
        let job = self.post_json(&format!("uploads/{id}/complete"), &done)?;
        let job = job["job"]["id"].as_str().ok_or_else(|| sync_err("E_SYNC_PROTOCOL", "the complete answer has no job"))?.to_string();
        self.wait_job(&job)?;
        Ok(total)
    }

    fn get_blob_stream(&self, id: &str, offset: u64) -> Result<BlobStream<'_>> {
        let url = format!("{}/v1/objects/blob/{id}", self.base);
        let mut r = self.agent.get(&url);
        if let Some(t) = &self.token {
            r = r.header("Authorization", format!("Bearer {t}"));
        }
        if offset > 0 {
            r = r.header("Range", format!("bytes={offset}-"));
        }
        let resp = r.call().map_err(|e| self.unreachable(e))?;
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            return Err(self
                .answer(resp, MAX_JSON)
                .err()
                .unwrap_or_else(|| sync_err("E_SYNC_PROTOCOL", format!("unexpected HTTP {status}"))));
        }
        let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(String::from);
        let (start, total) = if status == 206 {
            // Content-Range: bytes START-END/TOTAL
            let cr = header("content-range").unwrap_or_default();
            let spec = cr.strip_prefix("bytes ").unwrap_or("");
            let (range, total) = spec.split_once('/').unwrap_or(("", ""));
            let start = range.split_once('-').and_then(|(a, _)| a.parse::<u64>().ok());
            match (start, total.parse::<u64>().ok()) {
                (Some(s), Some(t)) => (s, t),
                _ => {
                    return Err(sync_err(
                        "E_SYNC_PROTOCOL",
                        format!("{} sent a Content-Range that is not bytes START-END/TOTAL", self.base),
                    ));
                }
            }
        } else {
            let t = header("content-length").and_then(|l| l.parse::<u64>().ok());
            (0, t.ok_or_else(|| sync_err("E_SYNC_PROTOCOL", format!("{} sent no Content-Length", self.base)))?)
        };
        let reader = resp.into_body().into_with_config().limit(u64::MAX).reader();
        Ok(BlobStream { reader: Box::new(reader), start, total })
    }

    fn check(&self, kind: Kind, ids: &[String], deep: bool) -> Result<Vec<Defect>> {
        let mut out = Vec::new();
        // a deep check re-hashes every id on the server: small batches keep each request short behind a proxy's timeout
        for part in ids.chunks(if deep { DEEP_BATCH } else { BATCH }) {
            let v = self.post_json("check", &json!({ "kind": kind.name(), "ids": part, "deep": deep }))?;
            for d in v["bad"].as_array().into_iter().flatten() {
                if let (Some(id), Some(state)) = (d["id"].as_str(), d["state"].as_str()) {
                    out.push(Defect { id: id.to_string(), state: state.to_string() });
                }
            }
        }
        Ok(out)
    }
}
