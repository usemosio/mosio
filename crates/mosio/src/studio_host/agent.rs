//! The Agent panel proxy (agent-proxy.ts): forwards the Studio page's `/__studio/agent/*` requests (HTTP and WebSocket)
//! to a running `mosio-agent serve` on loopback. The same rules as the rest of the host:
//!   - the upstream must be a loopback http URL, and only `/api/*` is reachable (never `/mcp`);
//!   - the caller needs the per-process Studio token (Authorization: Bearer, `x-mosio-studio-token`, or `?token=` for
//!     GET and WebSocket), a Host the host answers to and, when a browser sends one, an allowed Origin;
//!   - the agent host's own token is read from a file at request time and added here: it never reaches the page.
//!
//! `status` tells the UI whether a host is running for the opened project (it never starts one).

use super::api::is_json_type;
use super::hostproto as proto;
use super::ojson::J;
use super::web;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use hyper::upgrade::OnUpgrade;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioIo};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

pub const DEFAULT_AGENT_URL: &str = "http://127.0.0.1:7421";
pub const AGENT_TOKEN_FILE_NAME: &str = "agent-token";
const PREFIX: &str = "/__studio/agent";
const MAX_BODY: usize = 1024 * 1024;
const HTTP_TIMEOUT: Duration = Duration::from_secs(60);
const WS_HANDSHAKE: Duration = Duration::from_secs(10);
const WS_IDLE: Duration = Duration::from_secs(15 * 60);
const MAX_WS: usize = 8;
const STATUS_TIMEOUT: Duration = Duration::from_millis(2500);

/// The Host and Origin values the listener answers to.
pub struct Guard {
    pub hosts: Vec<String>,
    pub origins: Vec<String>,
}

/// where the agent host listens: a loopback origin, validated
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    /// `host:port` as written in the Host header
    pub authority: String,
    /// `http://host:port`
    pub origin: String,
    /// where to connect
    pub connect: (String, u16),
}

impl Upstream {
    /// Why `url` cannot be the agent host (same rules as the saved setting), or its parts.
    pub fn parse(url: &str) -> Result<Upstream, String> {
        if let Some(p) = proto::agent_url_problem(url) {
            return Err(format!("{p}, got {url}"));
        }
        let rest = url.strip_prefix("http://").unwrap_or(url).trim_end_matches('/');
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !p.contains(']') => {
                (h.to_string(), p.parse::<u16>().map_err(|_| format!("agent host URL has a bad port, got {url}"))?)
            }
            _ => (rest.to_string(), 80),
        };
        let bare = host.trim_start_matches('[').trim_end_matches(']').to_string();
        let authority = if rest.rsplit_once(':').is_some_and(|(_, p)| !p.contains(']')) { rest.to_string() } else { host };
        Ok(Upstream { origin: format!("http://{authority}"), authority, connect: (bare, port) })
    }
}

type SavedUrl = Arc<dyn Fn() -> String + Send + Sync>;

pub struct AgentProxy {
    /// `--agent-url` / `STUDIO_AGENT_URL` when given: it wins over the saved Settings value
    explicit: Option<Upstream>,
    saved: SavedUrl,
    token_file: PathBuf,
    studio_token: String,
    sockets: Arc<AtomicUsize>,
    client: Client<HttpConnector, Body>,
}

fn digest(s: &str) -> [u8; 32] {
    Sha256::digest(s.as_bytes()).into()
}

fn ct_eq(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// a shell word for the start command
fn shell_word(s: &str) -> String {
    if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_./:@=+-".contains(c)) {
        s.to_string()
    } else {
        let mut o = String::from("\"");
        for c in s.chars() {
            if matches!(c, '"' | '\\' | '$' | '`') {
                o.push('\\');
            }
            o.push(c);
        }
        o.push('"');
        o
    }
}

fn json_response(status: u16, body: &J) -> Response {
    let headers = [
        ("Content-Type", "application/json".to_string()),
        ("Cache-Control", "no-store".into()),
        ("X-Content-Type-Options", "nosniff".into()),
        ("Referrer-Policy", "no-referrer".into()),
    ];
    web::bytes(status, &headers, body.compact().into_bytes())
}

fn refusal(status: u16, code: &str, message: &str) -> Response {
    json_response(status, &crate::jobj![("ok", false), ("code", code), ("message", message)])
}

fn query_value(q: &str, key: &str) -> Option<String> {
    web::query_pairs(q).into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn hv(h: &HeaderMap, name: &str) -> Option<String> {
    let all: Vec<&str> = h.get_all(name).iter().filter_map(|v| v.to_str().ok()).collect();
    (!all.is_empty()).then(|| all.join(", "))
}

impl AgentProxy {
    pub fn new(explicit: Option<&str>, saved: SavedUrl, token_file: PathBuf, studio_token: String) -> Result<AgentProxy, String> {
        let explicit = explicit.map(Upstream::parse).transpose()?;
        let mut http = HttpConnector::new();
        http.set_connect_timeout(Some(Duration::from_secs(5)));
        Ok(AgentProxy {
            explicit,
            saved,
            token_file,
            studio_token,
            sockets: Arc::new(AtomicUsize::new(0)),
            client: Client::builder(TokioExecutor::new()).build(http),
        })
    }

    /// the upstream in force: the explicit URL, else the saved setting when valid, else the default
    pub fn upstream(&self) -> Upstream {
        if let Some(u) = &self.explicit {
            return u.clone();
        }
        let saved = (self.saved)();
        Upstream::parse(&saved).or_else(|_| Upstream::parse(DEFAULT_AGENT_URL)).unwrap_or_else(|_| Upstream {
            authority: "127.0.0.1:7421".into(),
            origin: DEFAULT_AGENT_URL.into(),
            connect: ("127.0.0.1".into(), 7421),
        })
    }

    async fn agent_token(&self) -> Option<String> {
        let t = tokio::fs::read_to_string(&self.token_file).await.ok()?;
        let t = t.trim();
        let ok = (16..=256).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        ok.then(|| t.to_string())
    }

    /// the token travels in a header; `?token=` only where a browser cannot set one (GET, WebSocket)
    fn studio_authorized(&self, h: &HeaderMap, query: &str, allow_query: bool) -> bool {
        let bearer = hv(h, "authorization").and_then(|a| a.strip_prefix("Bearer ").map(str::to_string));
        let given = bearer.or_else(|| hv(h, "x-mosio-studio-token")).or_else(|| allow_query.then(|| query_value(query, "token")).flatten());
        ct_eq(&digest(&given.unwrap_or_default()), &digest(&self.studio_token))
    }

    /// Host, Sec-Fetch-Site, token, Origin and (state-changing calls) JSON-only
    fn gate(&self, method: &Method, h: &HeaderMap, query: &str, g: &Guard, ws: bool) -> Option<Response> {
        let host = hv(h, "host").unwrap_or_default().to_ascii_lowercase();
        if !g.hosts.contains(&host) {
            return Some(refusal(421, "E_HOST", "host header is not allowed"));
        }
        if hv(h, "sec-fetch-site").is_some_and(|s| s != "same-origin" && s != "none") {
            return Some(refusal(403, "E_ORIGIN", "cross-site requests are not allowed"));
        }
        let get = method == Method::GET || method == Method::HEAD;
        if !self.studio_authorized(h, query, ws || get) {
            return Some(refusal(401, "E_UNAUTHORIZED", "missing or wrong studio token"));
        }
        let origin = hv(h, "origin");
        let origin_bad = if ws {
            origin.as_ref().is_none_or(|o| !g.origins.contains(o))
        } else {
            origin.as_ref().is_some_and(|o| !o.is_empty() && !g.origins.contains(o))
        };
        if origin_bad {
            return Some(refusal(403, "E_ORIGIN", &format!("origin {} not allowed", origin.unwrap_or_else(|| "(none)".into()))));
        }
        if !ws && !get {
            let ct = hv(h, "content-type");
            let has_body =
                h.contains_key(header::TRANSFER_ENCODING) || hv(h, "content-length").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) > 0;
            if (has_body || ct.is_some()) && !ct.as_deref().is_some_and(is_json_type) {
                return Some(refusal(415, "E_BAD_REQUEST", "request body must be application/json"));
            }
        }
        None
    }

    /// the agent host's path for `/__studio/agent/api/...`, the `token` parameter removed
    fn target(path: &str, query: &str) -> Option<String> {
        let rest = path.strip_prefix(PREFIX)?;
        if !rest.starts_with("/api/") {
            return None;
        }
        let kept: Vec<&str> = query.split('&').filter(|p| !p.is_empty() && p.split('=').next() != Some("token")).collect();
        Some(if kept.is_empty() { rest.to_string() } else { format!("{rest}?{}", kept.join("&")) })
    }

    /// is a host running, and does it serve `project`?
    pub async fn status(&self, project: Option<&str>) -> J {
        let up = self.upstream();
        let proj = project.unwrap_or("<project>");
        let down = |code: &str, message: String| {
            let port = up.connect.1;
            crate::jobj![
                ("running", false),
                ("code", code),
                ("message", message),
                (
                    "command",
                    format!(
                        "mosio-agent serve {} --port {port} --token-file {}",
                        shell_word(proj),
                        shell_word(&self.token_file.to_string_lossy())
                    )
                )
            ]
        };
        let Some(token) = self.agent_token().await else {
            return down("E_AGENT_NOT_RUNNING", format!("Agent host not running: no host token at {}", self.token_file.display()));
        };
        let url = format!("{}/api/health", up.origin);
        let Ok(req) = Request::builder().uri(&url).header(header::AUTHORIZATION, format!("Bearer {token}")).body(Body::empty()) else {
            return down("E_AGENT_STATUS", format!("The agent host URL {} is not usable", up.origin));
        };
        let res = tokio::time::timeout(STATUS_TIMEOUT, async {
            let r = self.client.request(req).await.map_err(|_| ())?;
            let status = r.status();
            let bytes = axum::body::to_bytes(Body::new(r.into_body()), 64 * 1024).await.map_err(|_| ())?;
            Ok::<_, ()>((status, bytes))
        })
        .await;
        let Ok(Ok((status, bytes))) = res else {
            return down("E_AGENT_NOT_RUNNING", format!("Agent host not running: nothing answers at {}", up.origin));
        };
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            return down(
                "E_AGENT_AUTH",
                format!("The agent host at {} refused the token in {} (stale file?)", up.origin, self.token_file.display()),
            );
        }
        let j: Option<serde_json::Value> = serde_json::from_slice(&bytes).ok();
        let served = j
            .as_ref()
            .filter(|j| status.is_success() && j.get("ok") == Some(&serde_json::Value::Bool(true)))
            .and_then(|j| j.get("project")?.as_str());
        let Some(served) = served else {
            return down("E_AGENT_STATUS", format!("The agent host at {} answered {} to /api/health", up.origin, status.as_u16()));
        };
        if let Some(p) = project {
            let real = |s: &str| {
                crate::platform::canonicalize(std::path::Path::new(s)).map_or_else(|_| s.to_string(), |c| c.to_string_lossy().into_owned())
            };
            let (a, b) = (real(served), real(p));
            if a != b {
                return down("E_AGENT_WRONG_PROJECT", format!("The running agent host serves {a}, not the project opened in the Studio"));
            }
        }
        let version =
            j.as_ref().and_then(|j| j.get("version")).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string)).unwrap_or_default();
        crate::jobj![("running", true), ("project", served), ("version", version)]
    }

    /// HTTP `GET /__studio/agent/status?project=DIR` or any `/__studio/agent/api/*` call; WebSocket upgrades too
    pub async fn handle(&self, mut req: Request, path: &str, g: &Guard) -> Response {
        let query = req.uri().query().unwrap_or("").to_string();
        let is_ws = req.headers().get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
        if let Some(bad) = self.gate(req.method(), req.headers(), &query, g, is_ws) {
            return bad;
        }
        if is_ws {
            return self.upgrade(&mut req, path, &query).await;
        }
        if req.headers().contains_key(header::UPGRADE) {
            return web::status(400);
        }
        if ![Method::GET, Method::HEAD, Method::POST, Method::PUT].contains(req.method()) {
            return refusal(405, "E_METHOD", "method not allowed");
        }
        if path == format!("{PREFIX}/status") && req.method() == Method::GET {
            return json_response(200, &self.status(query_value(&query, "project").as_deref()).await);
        }
        let Some(target) = Self::target(path, &query) else {
            return refusal(404, "E_NOT_FOUND", "only /api/* of the agent host is reachable");
        };
        if hv(req.headers(), "content-length").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) > MAX_BODY {
            return refusal(413, "E_TOO_LARGE", "request body too large");
        }
        let Some(token) = self.agent_token().await else { return refusal(503, "E_AGENT_NOT_RUNNING", "agent host not running") };
        let up = self.upstream();
        let (parts, body) = req.into_parts();
        let bytes = match axum::body::to_bytes(body, MAX_BODY).await {
            Ok(b) => b,
            Err(_) => return refusal(413, "E_TOO_LARGE", "request body too large"),
        };
        let mut b = Request::builder()
            .method(parts.method.clone())
            .uri(format!("{}{target}", up.origin))
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        for k in ["content-type", "accept"] {
            if let Some(v) = parts.headers.get(k) {
                b = b.header(k, v);
            }
        }
        let Ok(out) = b.body(Body::from(bytes)) else { return refusal(400, "E_BAD_REQUEST", "bad request") };
        let sent = tokio::time::timeout(HTTP_TIMEOUT, self.client.request(out)).await;
        let Ok(Ok(resp)) = sent else { return refusal(503, "E_AGENT_NOT_RUNNING", "agent host not running") };
        let (rp, rb) = resp.into_parts();
        let mut r = Response::new(Body::new(rb));
        *r.status_mut() = rp.status;
        for (k, v) in [("cache-control", "no-store"), ("x-content-type-options", "nosniff"), ("referrer-policy", "no-referrer")] {
            r.headers_mut().insert(HeaderName::from_static(k), HeaderValue::from_static(v));
        }
        for k in ["content-type", "content-length", "content-disposition"] {
            if let Some(v) = rp.headers.get(k) {
                r.headers_mut().insert(HeaderName::from_bytes(k.as_bytes()).unwrap_or(header::CONTENT_TYPE), v.clone());
            }
        }
        r
    }

    /// WebSocket: `/__studio/agent/api/sessions/<id>/stream`, tunnelled byte for byte once both ends agreed
    async fn upgrade(&self, req: &mut Request, path: &str, query: &str) -> Response {
        let refuse = |s: u16, code: &str, m: &str| refusal(s, code, m);
        if req.method() != Method::GET {
            return refuse(405, "E_METHOD", "method not allowed");
        }
        let Some(target) = Self::target(path, query) else {
            return refuse(404, "E_NOT_FOUND", "only /api/* of the agent host is reachable");
        };
        let Some(key) = hv(req.headers(), "sec-websocket-key") else { return web::status(400) };
        let version = hv(req.headers(), "sec-websocket-version").unwrap_or_else(|| "13".into());
        if self.sockets.fetch_add(1, Ordering::AcqRel) >= MAX_WS {
            self.sockets.fetch_sub(1, Ordering::AcqRel);
            return refuse(429, "E_BUSY", "too many streams");
        }
        let release = SocketSlot(self.sockets.clone());
        let Some(token) = self.agent_token().await else { return refuse(503, "E_AGENT_NOT_RUNNING", "agent host not running") };
        let up = self.upstream();
        let Some(on_upgrade) = req.extensions_mut().remove::<OnUpgrade>() else { return web::status(400) };
        let handshake = tokio::time::timeout(WS_HANDSHAKE, ws_handshake(&up, &target, &token, &key, &version)).await;
        let Ok(Ok((upstream, accept, leftover))) = handshake else { return refuse(503, "E_AGENT_NOT_RUNNING", "agent host not running") };
        tokio::spawn(async move {
            let _slot = release;
            let Ok(client) = on_upgrade.await else { return };
            tunnel(TokioIo::new(client), upstream, leftover).await;
        });
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        r.headers_mut().insert(header::UPGRADE, HeaderValue::from_static("websocket"));
        r.headers_mut().insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
        if let Ok(v) = HeaderValue::from_str(&accept) {
            r.headers_mut().insert("sec-websocket-accept", v);
        }
        r
    }
}

/// holds one of the `MAX_WS` stream slots until the tunnel ends
struct SocketSlot(Arc<AtomicUsize>);

impl Drop for SocketSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// the upstream's side of the WebSocket handshake: its connected socket, `Sec-WebSocket-Accept` and the bytes it sent after its head
async fn ws_handshake(up: &Upstream, target: &str, token: &str, key: &str, version: &str) -> std::io::Result<(TcpStream, String, Vec<u8>)> {
    let bad = |m: &str| std::io::Error::other(m.to_string());
    if key.contains(['\r', '\n']) || version.contains(['\r', '\n']) {
        return Err(bad("bad header value"));
    }
    let mut s = TcpStream::connect((up.connect.0.as_str(), up.connect.1)).await?;
    let head = format!(
        "GET {target} HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {token}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: {version}\r\n\r\n",
        up.authority
    );
    s.write_all(head.as_bytes()).await?;
    let mut buf = Vec::new();
    let end = loop {
        let mut chunk = [0u8; 2048];
        let n = s.read(&mut chunk).await?;
        if n == 0 || buf.len() > 16 * 1024 {
            return Err(bad("upstream closed during the handshake"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let text = String::from_utf8_lossy(&buf[..end]).into_owned();
    let mut lines = text.split("\r\n");
    if lines.next().and_then(|l| l.split_whitespace().nth(1)) != Some("101") {
        return Err(bad("upstream refused the upgrade"));
    }
    let accept = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("sec-websocket-accept"))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default();
    Ok((s, accept, buf[end..].to_vec()))
}

/// Copy bytes both ways until either side ends or stays silent for `WS_IDLE`.
async fn tunnel<C: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(client: C, upstream: TcpStream, leftover: Vec<u8>) {
    let (mut cr, mut cw) = tokio::io::split(client);
    let (mut ur, mut uw) = upstream.into_split();
    if !leftover.is_empty() && cw.write_all(&leftover).await.is_err() {
        return;
    }
    let (mut a, mut b) = ([0u8; 16 * 1024], [0u8; 16 * 1024]);
    loop {
        tokio::select! {
            r = tokio::time::timeout(WS_IDLE, cr.read(&mut a)) => match r {
                Ok(Ok(n)) if n > 0 => if uw.write_all(&a[..n]).await.is_err() { break },
                _ => break,
            },
            r = tokio::time::timeout(WS_IDLE, ur.read(&mut b)) => match r {
                Ok(Ok(n)) if n > 0 => if cw.write_all(&b[..n]).await.is_err() { break },
                _ => break,
            },
        }
    }
    let _ = cw.shutdown().await;
    let _ = uw.shutdown().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_urls() {
        let u = Upstream::parse("http://127.0.0.1:7421").unwrap();
        assert_eq!((u.authority.as_str(), u.connect.clone()), ("127.0.0.1:7421", ("127.0.0.1".to_string(), 7421)));
        assert_eq!(Upstream::parse("http://localhost").unwrap().connect.1, 80);
        assert_eq!(Upstream::parse("http://[::1]:9/").unwrap().connect, ("::1".to_string(), 9));
        assert!(Upstream::parse("http://example.com").is_err() && Upstream::parse("https://127.0.0.1").is_err());
    }

    #[test]
    fn only_the_api_is_reachable_and_the_token_is_dropped() {
        assert_eq!(AgentProxy::target("/__studio/agent/api/sessions", "token=x&a=1").as_deref(), Some("/api/sessions?a=1"));
        assert_eq!(AgentProxy::target("/__studio/agent/api/x", "token=x").as_deref(), Some("/api/x"));
        assert_eq!(AgentProxy::target("/__studio/agent/mcp", ""), None);
        assert_eq!(AgentProxy::target("/__studio/agent/status", ""), None);
    }

    #[test]
    fn start_command_quotes() {
        assert_eq!(shell_word("/a/b-c"), "/a/b-c");
        assert_eq!(shell_word("/a b/$x"), "\"/a b/\\$x\"");
    }
}
