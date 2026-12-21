//! Storage: local paths, `gs://bucket/object` (the GCS JSON API with the metadata server's token) and https URLs.

use super::ctx::{CrError, CrResult, Ctx};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

const META_TOKEN: &str = "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token";

pub fn is_remote(url: &str) -> bool {
    url.starts_with("gs://") || url.starts_with("https://") || url.starts_with("http://")
}

/// Percent-encode everything but the unreserved characters (the object name sits in a path or a query).
pub fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or("");
    let host =
        if let Some(v6) = auth.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { auth.split(':').next().unwrap_or("") };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// `MOSIO_URL_ALLOWLIST`: a `gs://bucket` entry is a prefix, any other entry is a host name. Empty = any URL.
pub fn allowed(allowlist: &[String], url: &str) -> bool {
    if allowlist.is_empty() {
        return true;
    }
    let host = host_of(url);
    allowlist.iter().any(|a| {
        if a.starts_with("gs://") { url.starts_with(a.as_str()) } else { host.as_deref() == Some(a.to_ascii_lowercase().as_str()) }
    })
}

pub fn split_gs(url: &str) -> CrResult<(String, String)> {
    let (b, o) = url.strip_prefix("gs://").unwrap_or("").split_once('/').unwrap_or(("", ""));
    if b.is_empty() || o.is_empty() {
        return Err(CrError::fail(format!("bad gs:// URL: {url}")));
    }
    Ok((b.to_string(), o.to_string()))
}

fn agent() -> ureq::Agent {
    mosio_telemetry::net::agent_config()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(300)))
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

fn gcs_token(ctx: &Ctx) -> CrResult<String> {
    if let Some(t) = &ctx.gcs_token {
        return Ok(t.clone());
    }
    let no_creds = |e: &dyn std::fmt::Display| CrError::fail(format!("no Google credentials (metadata server unreachable): {e}"));
    let a: ureq::Agent = mosio_telemetry::net::agent_config().timeout_global(Some(Duration::from_secs(5))).build().into();
    let mut resp = a.get(META_TOKEN).header("Metadata-Flavor", "Google").call().map_err(|e| no_creds(&e))?;
    let bytes = resp.body_mut().read_to_vec().map_err(|e| no_creds(&e))?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| no_creds(&e))?;
    v["access_token"].as_str().map(String::from).ok_or_else(|| no_creds(&"no access_token"))
}

/// The URL to call and the bearer token to send for `url`, after the scheme and allow-list checks.
pub fn resolve(ctx: &Ctx, url: &str, upload: bool, query: &str) -> CrResult<(String, Option<String>)> {
    if !is_remote(url) {
        return Err(CrError::fail(format!("unsupported URL scheme: {url}")));
    }
    if !allowed(&ctx.allowlist, url) {
        return Err(CrError::fail(format!("URL not in MOSIO_URL_ALLOWLIST: {url}")));
    }
    if !url.starts_with("gs://") {
        return Ok((url.to_string(), None));
    }
    let (b, o) = split_gs(url)?;
    let token = gcs_token(ctx)?;
    let api = if upload {
        format!("{}/upload/storage/v1/b/{}/o?uploadType=media{query}&name={}", ctx.gcs_endpoint, pct(&b), pct(&o))
    } else {
        format!("{}/storage/v1/b/{}/o/{}?alt=media", ctx.gcs_endpoint, pct(&b), pct(&o))
    };
    Ok((api, Some(token)))
}

fn status_error(code: u16) -> CrError {
    let reason = ureq::http::StatusCode::from_u16(code).ok().and_then(|s| s.canonical_reason()).unwrap_or("");
    CrError::Status(code, reason.to_string())
}

pub fn download(ctx: &Ctx, url: &str, dest: &Path) -> CrResult<()> {
    let (target, token) = resolve(ctx, url, false, "")?;
    let mut req = agent().get(&target);
    if let Some(t) = token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }
    let mut resp = req.call().map_err(|e| CrError::Transfer(e.to_string()))?;
    let code = resp.status().as_u16();
    if code >= 400 {
        return Err(status_error(code));
    }
    let mut out = File::create(dest)?;
    let mut reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; 1 << 20];
    let mut total: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > ctx.max_archive {
            return Err(CrError::fail("project archive is larger than MOSIO_MAX_ARCHIVE_MB"));
        }
        out.write_all(&buf[..n])?;
    }
    Ok(())
}

/// Send `body` to a remote destination (`gs://` is a media upload to the JSON API, other URLs get a PUT). `query` is
/// extra JSON API parameters (`&ifGenerationMatch=0`); `extra` are extra headers. Returns the HTTP status.
fn send(ctx: &Ctx, dest: &str, body: impl ureq::AsSendBody, ctype: &str, query: &str, extra: &[(&str, &str)]) -> CrResult<u16> {
    let (target, token) = resolve(ctx, dest, true, query)?;
    let a = agent();
    let mut req = if token.is_some() { a.post(&target) } else { a.put(&target) };
    req = req.header("Content-Type", ctype);
    if let Some(t) = token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let resp = req.send(body).map_err(|e| CrError::Transfer(e.to_string()))?;
    Ok(resp.status().as_u16())
}

fn ok_status(code: u16) -> CrResult<()> {
    if code >= 400 { Err(status_error(code)) } else { Ok(()) }
}

pub fn upload_bytes(ctx: &Ctx, body: &[u8], dest: &str, ctype: &str) -> CrResult<()> {
    ok_status(send(ctx, dest, body, ctype, "", &[])?)
}

/// Upload a file to a remote URL, or copy it to a local path.
pub fn upload(ctx: &Ctx, path: &Path, dest: &str, ctype: &str) -> CrResult<()> {
    if is_remote(dest) {
        let f = File::open(path)?;
        return ok_status(send(ctx, dest, &f, ctype, "", &[])?);
    }
    let dest = Path::new(dest);
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let same = matches!((std::fs::canonicalize(path), std::fs::canonicalize(dest)), (Ok(a), Ok(b)) if a == b);
    if !same {
        std::fs::copy(path, dest)?;
    }
    Ok(())
}

/// Store an object unless it exists (content-addressed). GCS: `ifGenerationMatch=0` makes the create atomic (412 = there);
/// other https: `If-None-Match: *` (409/412 = there).
pub fn put_new_remote(ctx: &Ctx, dest: &str, src: &Path) -> CrResult<()> {
    let f = File::open(src)?;
    let gcs = dest.starts_with("gs://");
    let hdr: &[(&str, &str)] = if gcs { &[] } else { &[("If-None-Match", "*")] };
    let code = send(ctx, dest, &f, "application/octet-stream", if gcs { "&ifGenerationMatch=0" } else { "" }, hdr)?;
    if code == 412 || (!gcs && code == 409) {
        return Ok(());
    }
    ok_status(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(s: &str) -> Vec<String> {
        s.split(',').map(String::from).collect()
    }

    #[test]
    fn empty_allowlist_allows_everything() {
        assert!(allowed(&[], "https://evil.example/x"));
    }

    #[test]
    fn allowlist_matches_hosts_exactly_and_gs_by_prefix() {
        let a = list("storage.googleapis.com,gs://mosio-renders/");
        assert!(allowed(&a, "https://storage.googleapis.com/b/o"));
        assert!(allowed(&a, "https://STORAGE.googleapis.com:443/b/o?x=1"));
        assert!(!allowed(&a, "https://storage.googleapis.com.evil.example/b"));
        assert!(!allowed(&a, "https://evil.example/storage.googleapis.com"));
        assert!(!allowed(&a, "https://user@evil.example@storage.googleapis.com.x/"));
        assert!(allowed(&a, "gs://mosio-renders/p/o.tgz"));
        assert!(!allowed(&a, "gs://other/p"));
    }

    #[test]
    fn gs_urls_split_and_reject_bad_ones() {
        assert_eq!(split_gs("gs://b/a/b.mp4").unwrap(), ("b".into(), "a/b.mp4".into()));
        assert!(split_gs("gs://b").is_err());
        assert!(split_gs("gs:///o").is_err());
    }

    #[test]
    fn pct_keeps_unreserved_only() {
        assert_eq!(pct("a/b c.mp4"), "a%2Fb%20c.mp4");
    }
}
