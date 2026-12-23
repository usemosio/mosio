//! Review links on a Hub (v0): a client or a teammate opens `/review/{share}` of a finished render, with no account, watches
//! the video and leaves comments pinned to a frame; the project owner pulls them into the project as review notes
//! (`mosio notes pull-review`, `notes::import_review`).
//!
//! ```text
//! GET  /review/{share}            anyone  200 the review page (one self-contained HTML document, strict CSP)
//! GET  /review/{share}/comments   anyone  200 {fps, frames, comments}
//! POST /review/{share}/comments   anyone  201 {comment}   body {name, text, frame}
//! GET  /r/{share}                 anyone  301 -> /review/{share}   (the old path; only a 32-hex share id)
//! GET|POST /r/{share}/comments    anyone  the same as /review/{share}/comments (alias: a POST cannot be redirected)
//! GET  /api/v1/renders/{id}/comments   read   200 {job, comments}        (served by hub_render, reads the same file)
//! ```
//!
//! The unguessable share id (128 bits, the same one as `/v/{share}.mp4`) is the capability: whoever has the link may
//! watch and comment, nothing else. Comments are appended to `ROOT/renders/{id}/comments.jsonl` and fsynced before the
//! answer. Abuse limits: a per-IP and a per-share rate (`429 E_HUB_RATE` with `Retry-After`, the Hub's own style), a cap
//! on comments per render (`402 E_HUB_QUOTA`), lengths and the frame checked, and text that looks like a credential is
//! refused (`422 E_SECRET_IN_TEXT`, the detector review notes use). Nothing a visitor writes is ever put into HTML by
//! the server; the page builds the list with `textContent`, and a CSP forbids everything but its own script and style.
//!
//! The per-IP limit uses the address of the TCP peer. Behind a reverse proxy that is the proxy, so every visitor shares
//! one budget there; the per-share limit still holds.

use crate::hub_render::{Job, Renders, is_hex};
use crate::remote_serve::{Body, Req, Resp, json_resp};
use anyhow::{Context, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::HashMap;
use std::io::Write;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const MAX_NAME: usize = 60;
pub const MAX_TEXT: usize = 2000;
/// Comments one render keeps; a project holds at most 500 notes, so one render can always be imported whole.
pub const MAX_COMMENTS: usize = 300;
pub const FILE: &str = "comments.jsonl";

const PAGE: &str = include_str!("hub_review.html");

/// One comment on a render, as stored (one JSON line) and as the API shows it.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Comment {
    pub id: String,
    pub name: String,
    pub text: String,
    /// the frame of the rendered video, 0-based
    pub frame: u64,
    pub time_s: f64,
    /// unix seconds
    pub at: u64,
}

/// The rates one Hub applies to visitors of review links.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// comments a visitor (IP) may post per minute; refused ones count too
    pub ip_per_minute: u32,
    /// comments one share may take per hour
    pub share_per_hour: u32,
    /// page and comment reads per IP per minute
    pub reads_per_minute: u32,
}

impl Limits {
    pub fn from_env() -> Limits {
        let n = |k: &str, d: u32| std::env::var(k).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(d);
        Limits {
            ip_per_minute: n("MOSIO_HUB_REVIEW_IP_PER_MINUTE", 10),
            share_per_hour: n("MOSIO_HUB_REVIEW_SHARE_PER_HOUR", 60),
            reads_per_minute: n("MOSIO_HUB_REVIEW_READS_PER_MINUTE", 300),
        }
    }
}

type Window = HashMap<String, (Instant, u32)>;

/// Visitor state: the rate windows and the lock that orders appends to a comments file.
pub struct Review {
    limits: Limits,
    ip: Mutex<Window>,
    reads: Mutex<Window>,
    share: Mutex<Window>,
    write: Mutex<()>,
}

/// Count one hit of `key` in a fixed window; `Some(seconds to wait)` when the key is over `max`.
fn hit(map: &Mutex<Window>, key: &str, window: Duration, max: u32) -> Option<u64> {
    let mut g = map.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    if g.len() > 10_000 {
        g.retain(|_, (start, _)| now.duration_since(*start) < window);
    }
    let e = g.entry(key.to_string()).or_insert((now, 0));
    if now.duration_since(e.0) >= window {
        *e = (now, 0);
    }
    if e.1 >= max {
        return Some(window.as_secs().saturating_sub(now.duration_since(e.0).as_secs()).max(1));
    }
    e.1 += 1;
    None
}

/// An IPv4 address, or the /64 of an IPv6 one (a visitor holds a whole /64).
fn ip_key(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(a) => a.to_string(),
        IpAddr::V6(a) => {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
    }
}

impl Review {
    pub fn new(limits: Limits) -> Review {
        Review {
            limits,
            ip: Mutex::new(HashMap::new()),
            reads: Mutex::new(HashMap::new()),
            share: Mutex::new(HashMap::new()),
            write: Mutex::new(()),
        }
    }
}

// ----------------------------------------------------------------------------------------------------- validation

/// Why a comment is refused: the HTTP status, the code and the message.
#[derive(Debug, PartialEq)]
pub struct Refusal {
    pub status: u16,
    pub code: &'static str,
    pub msg: String,
}

fn invalid(msg: impl Into<String>) -> Refusal {
    Refusal { status: 400, code: "E_HUB_INVALID", msg: msg.into() }
}

fn no_secret(what: &str, text: &str) -> Result<(), Refusal> {
    crate::revision::refuse_secret(what, text).map_err(|e| Refusal {
        status: 422,
        code: "E_SECRET_IN_TEXT",
        msg: format!("{e:#}").trim_start_matches("E_SECRET_IN_TEXT: ").to_string(),
    })
}

/// The body of a comment checked: `(name, text, frame)`. `frames` is the length of the video.
pub fn check(v: &Value, frames: u64) -> Result<(String, String, u64), Refusal> {
    let name = v["name"].as_str().ok_or_else(|| invalid("nama wajib diisi"))?.trim().to_string();
    let text = v["text"].as_str().ok_or_else(|| invalid("komentar wajib diisi"))?.replace("\r\n", "\n").trim().to_string();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(invalid(format!("nama harus 1 sampai {MAX_NAME} karakter")));
    }
    if name.chars().any(char::is_control) {
        return Err(invalid("nama berisi karakter kontrol"));
    }
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(invalid(format!("komentar harus 1 sampai {MAX_TEXT} karakter")));
    }
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return Err(invalid("komentar berisi karakter kontrol"));
    }
    let frame = v["frame"].as_u64().ok_or_else(|| invalid("frame wajib diisi (bilangan bulat, 0 atau lebih)"))?;
    if frame >= frames {
        return Err(invalid(format!("frame {frame} di luar video ({frames} frame)")));
    }
    no_secret("your name", &name)?;
    no_secret("the comment", &text)?;
    Ok((name, text, frame))
}

// ------------------------------------------------------------------------------------------------------ storage

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn new_id() -> Result<String> {
    let mut raw = [0u8; 6];
    crate::platform::fill_random(&mut raw).context("E_INTERNAL: no randomness")?;
    Ok(format!("c{}", raw.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// The comments in a render's directory, oldest first. A line that does not parse (a torn last write) is skipped.
pub fn list(dir: &Path) -> Vec<Comment> {
    let Ok(text) = std::fs::read_to_string(dir.join(FILE)) else { return Vec::new() };
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// Append one comment (one line) and fsync it, and the directory when the file is new.
fn append(dir: &Path, c: &Comment) -> std::io::Result<()> {
    let path = dir.join(FILE);
    let fresh = !path.exists();
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&path)?;
    let mut line = serde_json::to_vec(c)?;
    line.push(b'\n');
    f.write_all(&line)?;
    f.sync_all()?;
    if fresh && let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------- page

fn between<'a>(s: &'a str, open: &str, close: &str) -> &'a str {
    let a = s.find(open).map_or(0, |i| i + open.len());
    let b = s[a..].find(close).map_or(s.len(), |i| a + i);
    &s[a..b]
}

fn sha256_source(text: &str) -> String {
    format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes())))
}

/// The Content-Security-Policy of the page: its own inline script and style by hash, its own origin for the video and
/// the comments, and nothing else (no images, fonts, frames, forms, plugins or other origins).
pub fn csp() -> &'static str {
    static CSP: OnceLock<String> = OnceLock::new();
    CSP.get_or_init(|| csp_with(None))
}

/// [`csp`], letting the video come from `storage` too (the origin the Hub's video links redirect to, when it has one).
pub(crate) fn csp_with(storage: Option<&str>) -> String {
    let media = storage.map_or_else(|| "'self'".to_string(), |o| format!("'self' {o}"));
    format!(
        "default-src 'none'; script-src {}; style-src {}; media-src {media}; connect-src 'self'; base-uri 'none'; \
         form-action 'none'; frame-ancestors 'none'; object-src 'none'",
        sha256_source(between(PAGE, "<script>", "</script>")),
        sha256_source(between(PAGE, "<style>", "</style>"))
    )
}

fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

/// The review page of a render: the template with the share, the fps and the frame count filled in (escaped).
pub fn page(share: &str, fps: f64, frames: u64) -> String {
    PAGE.replace("@@SHARE@@", &html_escape(share))
        .replace("@@FPS@@", &html_escape(&fps.to_string()))
        .replace("@@FRAMES@@", &frames.to_string())
}

// ---------------------------------------------------------------------------------------------------------- API

fn refuse(status: u16, code: &str, msg: &str) -> Resp<'static> {
    json_resp(status, &json!({ "ok": false, "code": code, "error": format!("{code}: {msg}") }))
}

fn limited(wait: u64, what: &str) -> (Resp<'static>, String) {
    (refuse(429, "E_HUB_RATE", &format!("terlalu banyak {what}; coba lagi dalam {wait} detik")), format!("Retry-After: {wait}\r\n"))
}

const COMMON: &str = "X-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCache-Control: no-store\r\n";

/// Serve `/review/...` and the old `/r/...`. Returns the answer and the extra header lines to send with it.
pub(crate) fn handle(review: &Review, renders: &Renders, req: &Req, peer: IpAddr) -> (Resp<'static>, String) {
    let path = req.path.split('?').next().unwrap_or("");
    let (rest, legacy) = match path.strip_prefix("/review/") {
        Some(r) => (r, false),
        None => (path.strip_prefix("/r/").unwrap_or(""), true),
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let (share, tail) = match parts.as_slice() {
        [s] => (*s, None),
        [s, t] => (*s, Some(*t)),
        _ => return (refuse(404, "E_HUB_NOT_FOUND", "tinjauan tidak ditemukan"), COMMON.into()),
    };
    if legacy && tail.is_none() && req.method == "GET" && is_hex(share, 32) {
        let resp = Resp { status: 301, ctype: "text/plain; charset=utf-8", body: Body::Bytes(Vec::new()), content_range: None };
        return (resp, format!("Location: /review/{share}\r\n{COMMON}"));
    }
    let key = ip_key(peer);
    let is_post = req.method == "POST";
    let rated = if is_post {
        hit(&review.ip, &key, Duration::from_secs(60), review.limits.ip_per_minute)
    } else {
        hit(&review.reads, &key, Duration::from_secs(60), review.limits.reads_per_minute)
    };
    if let Some(w) = rated {
        let (r, e) = limited(w, "permintaan dari alamat Anda");
        return (r, format!("{e}{COMMON}"));
    }
    let job = renders.by_share(share).filter(|j| is_hex(share, 32) && j.state == "done");
    let Some(job) = job else { return (refuse(404, "E_HUB_NOT_FOUND", "tinjauan tidak ditemukan"), COMMON.into()) };
    let dir = renders.job_dir(&job.id);
    match (req.method.as_str(), tail) {
        ("GET", None) => {
            let body = page(share, job.fps.unwrap_or(30.0), job.frames.unwrap_or(0));
            let resp = Resp { status: 200, ctype: "text/html; charset=utf-8", body: Body::Bytes(body.into_bytes()), content_range: None };
            let policy = match renders.storage_origin() {
                Some(o) => csp_with(Some(o)),
                None => csp().to_string(),
            };
            (resp, format!("Content-Security-Policy: {policy}\r\n{COMMON}"))
        }
        ("GET", Some("comments")) => {
            let v = json!({ "ok": true, "fps": job.fps, "frames": job.frames, "comments": list(&dir) });
            (json_resp(200, &v), COMMON.into())
        }
        ("POST", Some("comments")) => {
            let (r, e) = post(review, &job, &dir, share, &req.body);
            (r, format!("{e}{COMMON}"))
        }
        _ => (refuse(405, "E_SYNC_PROTOCOL", "GET the page or the comments, POST a comment"), COMMON.into()),
    }
}

fn post(review: &Review, job: &Job, dir: &Path, share: &str, body: &[u8]) -> (Resp<'static>, String) {
    if let Some(w) = hit(&review.share, share, Duration::from_secs(3600), review.limits.share_per_hour) {
        return limited(w, "komentar pada video ini");
    }
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let (name, text, frame) = match check(&v, job.frames.unwrap_or(0)) {
        Ok(x) => x,
        Err(r) => return (refuse(r.status, r.code, &r.msg), String::new()),
    };
    let fps = job.fps.unwrap_or(30.0).max(0.001);
    let _g = review.write.lock().unwrap_or_else(|e| e.into_inner());
    if list(dir).len() >= MAX_COMMENTS {
        let v = json!({ "ok": false, "code": "E_HUB_QUOTA", "error": format!("E_HUB_QUOTA: this video already has {MAX_COMMENTS} comments"),
            "details": { "metric": "comments", "limit": MAX_COMMENTS } });
        return (json_resp(402, &v), String::new());
    }
    let id = match new_id() {
        Ok(i) => i,
        Err(e) => return (crate::remote_serve::error_resp(&e), String::new()),
    };
    let c = Comment { id, name, text, frame, time_s: ((frame as f64 / fps) * 1e6).round() / 1e6, at: now() };
    if let Err(e) = append(dir, &c) {
        return (refuse(500, "E_REMOTE_STORE", &format!("the comment could not be stored: {e}")), String::new());
    }
    (json_resp(201, &json!({ "ok": true, "comment": c })), String::new())
}

/// What the owner's `GET /api/v1/renders/{id}/comments` answers.
pub(crate) fn owner_view(job: &Job, dir: &Path) -> Value {
    json!({ "ok": true,
        "job": { "id": job.id, "state": job.state, "revision": job.revision, "fps": job.fps, "frames": job.frames, "share": job.share },
        "comments": list(dir) })
}

// ---------------------------------------------------------------------------------------------------- the CLI side

/// The comments of a render from a Hub, with the owner's token (`MOSIO_REMOTE_TOKEN` or the credentials file).
pub fn fetch(hub: &str, render: &str) -> Result<Value> {
    let base = hub.trim_end_matches('/');
    anyhow::ensure!(
        base.starts_with("http://") || base.starts_with("https://"),
        "E_REMOTE_URL: --hub is the Hub's base URL (http:// or https://), got {hub:?}"
    );
    anyhow::ensure!(
        !render.is_empty() && render.bytes().all(|b| b.is_ascii_hexdigit()),
        "E_RENDER_ID: a render id is the hex id from the render job"
    );
    let token = crate::remote::token_for(base)?;
    let agent: ureq::Agent = mosio_telemetry::net::agent_config()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .build()
        .into();
    let mut r = agent.get(&format!("{base}/api/v1/renders/{render}/comments"));
    if let Some(t) = &token {
        r = r.header("Authorization", format!("Bearer {t}"));
    }
    let mut resp = r.call().map_err(|e| anyhow::anyhow!("E_REMOTE_UNREACHABLE: {base}: {e}"))?;
    let status = resp.status().as_u16();
    let bytes = resp.body_mut().with_config().limit(32 << 20).read_to_vec().unwrap_or_default();
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status == 200 && v["ok"] == true {
        return Ok(v);
    }
    let code = v["code"].as_str().unwrap_or(match status {
        401 => "E_REMOTE_AUTH",
        404 => "E_HUB_NOT_FOUND",
        _ => "E_REMOTE_UNREACHABLE",
    });
    let msg = v["error"].as_str().map(|m| m.trim_start_matches(&format!("{code}: ")).to_string());
    anyhow::bail!("{code}: {}", msg.unwrap_or_else(|| format!("{base} answered HTTP {status}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_good_comment_passes_and_is_trimmed() {
        let v = json!({ "name": "  Ana ", "text": " Make the title bigger\r\nplease ", "frame": 59 });
        assert_eq!(check(&v, 60).unwrap(), ("Ana".to_string(), "Make the title bigger\nplease".to_string(), 59));
    }

    #[test]
    fn lengths_the_frame_and_types_are_checked() {
        let ok = |name: &str, text: &str, frame: Value| json!({ "name": name, "text": text, "frame": frame });
        let e = |v: Value| check(&v, 60).unwrap_err();
        assert!(check(&ok(&"n".repeat(60), &"t".repeat(2000), json!(0)), 60).is_ok());
        assert_eq!(e(ok(&"n".repeat(61), "x", json!(0))).code, "E_HUB_INVALID");
        assert_eq!(e(ok("a", &"t".repeat(2001), json!(0))).code, "E_HUB_INVALID");
        assert_eq!(e(ok("  ", "x", json!(0))).status, 400);
        assert_eq!(e(ok("a", "   ", json!(0))).status, 400);
        // multi-byte characters count as characters, not bytes
        assert!(check(&ok(&"\u{e9}".repeat(60), &"\u{4e2d}".repeat(2000), json!(1)), 60).is_ok());
        // the frame: inside the video, a whole non-negative number
        assert!(check(&ok("a", "x", json!(59)), 60).is_ok());
        assert!(e(ok("a", "x", json!(60))).msg.contains("di luar video"));
        for bad in [json!(-1), json!(1.5), json!("3"), Value::Null] {
            assert_eq!(e(ok("a", "x", bad)).code, "E_HUB_INVALID");
        }
        assert_eq!(e(json!({ "name": "a", "text": "x" })).code, "E_HUB_INVALID");
        assert_eq!(e(json!([1])).code, "E_HUB_INVALID");
        // control characters: a newline and a tab are fine in the text, nothing else
        assert!(check(&ok("a", "one\n\ttwo", json!(0)), 60).is_ok());
        assert_eq!(e(ok("a", "bell\u{7}", json!(0))).code, "E_HUB_INVALID");
        assert_eq!(e(ok("a\nb", "x", json!(0))).code, "E_HUB_INVALID");
        // a render with no frames takes no comment
        assert!(check(&ok("a", "x", json!(0)), 0).is_err());
    }

    #[test]
    fn a_credential_is_refused_without_echoing_it() {
        let key = format!("{}{}", "sk-ant-api03-", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6");
        let r = check(&json!({ "name": "Ana", "text": format!("use {key} to log in"), "frame": 0 }), 10).unwrap_err();
        assert_eq!((r.status, r.code), (422, "E_SECRET_IN_TEXT"));
        assert!(!r.msg.contains(&key), "{}", r.msg);
        let r = check(&json!({ "name": key, "text": "fine", "frame": 0 }), 10).unwrap_err();
        assert_eq!(r.code, "E_SECRET_IN_TEXT");
    }

    #[test]
    fn the_page_escapes_what_it_is_given_and_loads_nothing_from_outside() {
        let p = page("ab\"><script>alert(1)</script>", 29.97, 90);
        assert!(!p.contains("<script>alert"), "an injected tag must not survive");
        assert!(p.contains("data-share=\"ab&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;\""));
        assert!(p.contains("data-fps=\"29.97\"") && p.contains("data-frames=\"90\""));
        assert!(p.contains("src=\"/v/ab&quot;"));
        // no external origin, no CDN, no remote font or image, no inline handler, no innerHTML
        for needle in ["http://", "https://", "//cdn", "@import", "url(", "onclick=", "onerror=", "innerHTML", "eval(", "document.write"] {
            // the one outward link: the footer credit, a plain navigation (the CSP does not load anything from it)
            assert!(!page("a", 30.0, 1).replace("href=\"https://mosio.me\"", "").contains(needle), "the page contains {needle}");
        }
        assert!(page("a", 30.0, 1).contains("<a href=\"https://mosio.me\" rel=\"noopener noreferrer\">Dibuat dengan Mosio</a>"));
        // every comment is written with textContent
        assert!(PAGE.contains("body.textContent = c.text") && PAGE.contains("who.textContent = c.name"));
    }

    #[test]
    fn the_csp_lets_the_video_come_from_storage_only_when_there_is_one() {
        assert!(csp().contains("media-src 'self';"), "{}", csp());
        let c = csp_with(Some("https://storage.example"));
        assert!(c.contains("media-src 'self' https://storage.example;") && c.contains("connect-src 'self';"), "{c}");
    }

    #[test]
    fn the_csp_is_strict_and_matches_the_inline_code() {
        let c = csp();
        assert!(c.starts_with("default-src 'none'"), "{c}");
        for must in [
            "media-src 'self'",
            "connect-src 'self'",
            "base-uri 'none'",
            "form-action 'none'",
            "frame-ancestors 'none'",
            "object-src 'none'",
        ] {
            assert!(c.contains(must), "{c}");
        }
        assert!(!c.contains("unsafe-inline") && !c.contains("unsafe-eval") && !c.contains('*') && !c.contains("http"), "{c}");
        // the hashes are those of the page's own script and style, exactly
        assert!(c.contains(&sha256_source(between(PAGE, "<script>", "</script>"))));
        assert!(c.contains(&sha256_source(between(PAGE, "<style>", "</style>"))));
        // and the filled-in page keeps that script and style byte for byte
        let filled = page("0".repeat(32).as_str(), 30.0, 90);
        assert_eq!(between(&filled, "<script>", "</script>"), between(PAGE, "<script>", "</script>"));
        assert_eq!(between(&filled, "<style>", "</style>"), between(PAGE, "<style>", "</style>"));
        // exactly one script and one style element
        assert_eq!(PAGE.matches("<script").count(), 1);
        assert_eq!(PAGE.matches("<style").count(), 1);
    }

    #[test]
    fn rate_windows_count_per_key_and_tell_how_long_to_wait() {
        let m = Mutex::new(HashMap::new());
        let w = Duration::from_secs(60);
        assert!(hit(&m, "a", w, 2).is_none() && hit(&m, "a", w, 2).is_none());
        let wait = hit(&m, "a", w, 2).unwrap();
        assert!((1..=60).contains(&wait), "{wait}");
        assert!(hit(&m, "b", w, 2).is_none(), "another key has its own budget");
        // a window that has passed starts again
        assert!(hit(&m, "c", Duration::from_millis(1), 1).is_none());
        std::thread::sleep(Duration::from_millis(5));
        assert!(hit(&m, "c", Duration::from_millis(1), 1).is_none());
    }

    #[test]
    fn an_ipv6_visitor_is_keyed_by_its_64() {
        let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:bbbb::9".parse().unwrap();
        let c: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(ip_key(a), ip_key(b));
        assert_ne!(ip_key(a), ip_key(c));
        assert_eq!(ip_key("10.0.0.7".parse().unwrap()), "10.0.0.7");
    }

    fn job(frames: u64) -> Job {
        serde_json::from_value(json!({ "id": "0123456789abcdef", "owner": "acme", "project": "promo", "revision": "fedcba9876543210",
            "priority": "preview", "state": "done", "requested_by": "ana", "created_at": 1, "share": "0".repeat(32),
            "frames": frames, "fps": 30.0 }))
        .unwrap()
    }

    #[test]
    fn comments_are_appended_listed_in_order_and_survive_a_torn_line() {
        let d = tempfile::tempdir().unwrap();
        assert!(list(d.path()).is_empty());
        let rv = Review::new(Limits { ip_per_minute: 100, share_per_hour: 100, reads_per_minute: 100 });
        let j = job(90);
        for (i, t) in ["first", "second"].iter().enumerate() {
            let body = serde_json::to_vec(&json!({ "name": "Ana", "text": t, "frame": 30 * (i as u64 + 1) })).unwrap();
            let (r, _) = post(&rv, &j, d.path(), &j.share, &body);
            assert_eq!(r.status, 201);
        }
        let got = list(d.path());
        assert_eq!(got.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["first", "second"]);
        assert_eq!((got[0].frame, got[0].time_s, got[1].time_s), (30, 1.0, 2.0));
        assert_ne!(got[0].id, got[1].id);
        // a half-written last line (a crash mid-append) does not hide the others
        std::fs::OpenOptions::new().append(true).open(d.path().join(FILE)).unwrap().write_all(b"{\"id\":\"c1\",\"na").unwrap();
        assert_eq!(list(d.path()).len(), 2);
    }

    #[test]
    fn a_bad_comment_stores_nothing_and_a_share_over_its_rate_is_429() {
        let d = tempfile::tempdir().unwrap();
        let rv = Review::new(Limits { ip_per_minute: 100, share_per_hour: 2, reads_per_minute: 100 });
        let j = job(90);
        let good = serde_json::to_vec(&json!({ "name": "Ana", "text": "ok", "frame": 1 })).unwrap();
        let bad = serde_json::to_vec(&json!({ "name": "Ana", "text": "ok", "frame": 90 })).unwrap();
        assert_eq!(post(&rv, &j, d.path(), &j.share, &bad).0.status, 400);
        assert_eq!(list(d.path()).len(), 0);
        assert_eq!(post(&rv, &j, d.path(), &j.share, &good).0.status, 201);
        // the bad one above and this good one used the share's budget of 2
        let (r, extra) = post(&rv, &j, d.path(), &j.share, &good);
        assert_eq!(r.status, 429);
        assert!(extra.starts_with("Retry-After: "), "{extra}");
        assert_eq!(list(d.path()).len(), 1);
    }

    #[test]
    fn a_render_takes_at_most_max_comments() {
        let d = tempfile::tempdir().unwrap();
        let rv = Review::new(Limits { ip_per_minute: u32::MAX, share_per_hour: u32::MAX, reads_per_minute: u32::MAX });
        let j = job(90);
        let body = serde_json::to_vec(&json!({ "name": "Ana", "text": "x", "frame": 1 })).unwrap();
        for _ in 0..MAX_COMMENTS {
            assert_eq!(post(&rv, &j, d.path(), &j.share, &body).0.status, 201);
        }
        assert_eq!(post(&rv, &j, d.path(), &j.share, &body).0.status, 402);
        assert_eq!(list(d.path()).len(), MAX_COMMENTS);
    }
}
