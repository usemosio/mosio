//! The Studio host HTTP server (http.ts) on axum: the built Studio from `dist/` with the per-process token injected
//! into index.html, and `/__studio/api/*`. Loopback only; DNS-rebinding guard (Host must be the loopback address and
//! port); API calls need the per-process token header, and a browser Origin (when sent) must be one of the allowed
//! origins. The checks run in the same order as in the Node host and answer the same JSON bodies and status codes.
//!
//! Every API route goes through [`authorize`], which is the only way to make an [`Authed`]; a route handler is only
//! reached with one, so no route can skip the Sec-Fetch-Site / Content-Type / token / Origin checks.

use super::agent::{AgentProxy, Guard};
use super::host::StudioHost;
use super::hosterr::HostError;
use super::hostproto::FOCUS_MAX_BYTES;
use super::net::PublicNet;
use super::ojson::J;
use super::web::{self, Server, header_str, host_allowed, percent_decode, query_pairs};
use axum::Router;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::http::{Method, StatusCode, header};
use axum::response::IntoResponse;
use axum::response::Response;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

const TOKEN_HEADER: &str = "x-mosio-studio-token";
const API_PREFIX: &str = "/__studio/api/";
const AGENT_PREFIX: &str = "/__studio/agent/";
/// a request body that has not arrived by then is dropped
const BODY_TIMEOUT: Duration = Duration::from_secs(30);

pub struct ApiConfig {
    pub host: Arc<StudioHost>,
    /// built Studio (vite build output), already resolved
    pub dist_root: PathBuf,
    pub token: String,
    /// the port the server listens on (set once it is known)
    pub port: AtomicU16,
    /// extra origins allowed to call the API (e.g. the Vite dev server)
    pub extra_origins: Vec<String>,
    /// remote mode: the page is reached on its public name through a reverse proxy
    pub remote: Option<Arc<PublicNet>>,
    pub agent: Arc<AgentProxy>,
}

impl ApiConfig {
    /// the Host check of the page: loopback, or exactly the public host in remote mode
    fn host_ok(&self, h: &axum::http::HeaderMap) -> bool {
        match &self.remote {
            Some(n) => n.studio_host_ok(header_str(h, "host").unwrap_or("")),
            None => host_allowed(h, &self.hosts()),
        }
    }

    /// the Host values the loopback guard accepts
    fn hosts(&self) -> Vec<String> {
        match &self.remote {
            Some(n) => vec![n.public_host.clone()],
            None => {
                let p = self.port.load(Ordering::Relaxed);
                vec![format!("127.0.0.1:{p}"), format!("localhost:{p}")]
            }
        }
    }

    fn origins(&self) -> Vec<String> {
        let mut o = match &self.remote {
            Some(n) => vec![n.public_origin.clone()],
            None => {
                let p = self.port.load(Ordering::Relaxed);
                vec![format!("http://127.0.0.1:{p}"), format!("http://localhost:{p}")]
            }
        };
        o.extend(self.extra_origins.iter().cloned());
        o
    }
}

/// what `serve` needs besides the host
pub struct ServeOptions {
    /// built Studio (vite build output)
    pub dist_dir: PathBuf,
    pub token: String,
    /// 0 = any (loopback only; remote mode listens where `remote.bind` and its range say)
    pub port: u16,
    pub extra_origins: Vec<String>,
    pub remote: Option<Arc<PublicNet>>,
    pub agent: Arc<AgentProxy>,
}

pub struct HostServer {
    pub port: u16,
    public_url: Option<String>,
    server: Server,
}

impl HostServer {
    /// where the Studio is served
    pub fn url(&self) -> String {
        self.public_url.clone().unwrap_or_else(|| format!("http://127.0.0.1:{}", self.port))
    }

    pub fn stop(&mut self) {
        self.server.stop();
    }
}

/// listen on 127.0.0.1:`port` (0 = any), or on `remote.bind`; the socket is bound when this returns
pub fn serve(host: Arc<StudioHost>, o: ServeOptions) -> std::io::Result<HostServer> {
    let dist_root = crate::platform::canonicalize(&o.dist_dir).unwrap_or(o.dist_dir);
    let public_url = o.remote.as_ref().map(|n| n.public_origin.clone());
    let bind = o.remote.as_ref().map_or_else(|| "127.0.0.1".to_string(), |n| n.bind.clone());
    let cfg = Arc::new(ApiConfig {
        host,
        dist_root,
        token: o.token,
        port: AtomicU16::new(o.port),
        extra_origins: o.extra_origins,
        remote: o.remote,
        agent: o.agent,
    });
    let guard_cfg = cfg.clone();
    let app = web::with_host_guard(
        Router::new().fallback(entry).with_state(cfg.clone()),
        Arc::new(move |h: &axum::http::HeaderMap| guard_cfg.host_ok(h)),
        "",
    );
    let server = Server::start(&bind, o.port, app)?;
    cfg.port.store(server.port, Ordering::Relaxed);
    Ok(HostServer { port: server.port, public_url, server })
}

/// what a route handler gets: the parsed body (null for a GET) and the `project` query parameter
struct Input {
    body: J,
    project: Option<String>,
}

type RouteFn = fn(&StudioHost, &Input) -> Result<J, HostError>;

struct Route {
    method: &'static str,
    path: &'static str,
    max_body: usize,
    handler: RouteFn,
}

const fn r(method: &'static str, path: &'static str, max_body: usize, handler: RouteFn) -> Route {
    Route { method, path, max_body, handler }
}

/// method, path after `/__studio/api/`, largest body (0 = none is read), handler
const ROUTES: &[Route] = &[
    r("GET", "primitives", 0, |h, _| Ok(crate::jobj![("primitives", h.primitives()?)])),
    r("POST", "core-check", 64 * 1024, |h, i| h.check_core(i.body.get("path"))),
    r("GET", "settings", 0, |h, _| Ok(h.settings_view())),
    r("POST", "settings", 64 * 1024, |h, i| h.update_settings(&i.body)),
    r("POST", "create-video", 512 * 1024, |h, i| h.create_video(&i.body)),
    r("POST", "add-scene", 64 * 1024, |h, i| {
        let id = i.body.get("id").map(J::js_string);
        h.add_scene(&field(&i.body, "projectId"), &field(&i.body, "primitive"), id.as_deref())
    }),
    r("GET", "takes", 0, |h, i| h.takes(i.project.as_deref())),
    r("POST", "merge-preview", 512 * 1024, |h, i| h.merge_preview(&i.body)),
    r("POST", "merge-apply", 512 * 1024, |h, i| h.merge_apply(&i.body)),
    r("POST", "focus", FOCUS_MAX_BYTES, |h, i| h.set_focus(&i.body)),
    r("GET", "agent", 0, |h, i| {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        h.agent_presence(i.project.as_deref().unwrap_or_default(), now)
    }),
    r("GET", "info", 0, |h, _| Ok(h.info())),
    r("POST", "open", 64 * 1024, |h, i| h.open(&field(&i.body, "dir"), i.body.get("confirmOutside") == Some(&J::Bool(true)))),
    r("POST", "create", 64 * 1024, |h, i| h.create(&field(&i.body, "template"), &field(&i.body, "name"))),
];

/// `String(b.key ?? "")`
fn field(b: &J, key: &str) -> String {
    b.get(key).filter(|v| !matches!(v, J::Null)).map_or_default(J::js_string)
}

/// Host guard, path normalisation, then the Agent proxy, the API or the static Studio.
async fn entry(State(cfg): State<Arc<ApiConfig>>, req: Request) -> Response {
    let Some(path) = pathname_of(req.uri().path()) else { return web::status(400) };
    if path.starts_with(AGENT_PREFIX) || path == AGENT_PREFIX.trim_end_matches('/') {
        let guard = Guard { hosts: cfg.hosts(), origins: cfg.origins() };
        return cfg.agent.handle(req, &path, &guard).await;
    }
    let (parts, body) = req.into_parts();
    // a protocol switch is only for the Agent panel proxy
    if parts.headers.contains_key(header::UPGRADE) {
        return web::status(400);
    }
    if cfg.remote.is_some() && parts.method == Method::GET && path == "/__studio/health" {
        return send(200, &crate::jobj![("ok", true)]);
    }
    if let Some(rest) = path.strip_prefix(API_PREFIX) {
        return match authorize(&cfg, &parts) {
            Ok(auth) => api(&cfg, auth, &parts, rest, body).await,
            Err(refused) => refused.into_response(),
        };
    }
    if parts.method != Method::GET && parts.method != Method::HEAD {
        return web::status(405);
    }
    static_file(&cfg, &parts, &path).await
}

/// `JSON.stringify(body)` with the host's standard JSON headers
fn send(status: u16, body: &J) -> Response {
    let headers = [
        ("Content-Type", "application/json".to_string()),
        ("Cache-Control", "no-store".into()),
        ("X-Content-Type-Options", "nosniff".into()),
    ];
    web::bytes(status, &headers, body.compact().into_bytes())
}

/// `/^application\/json\s*(;|$)/i`
pub(super) fn is_json_type(v: &str) -> bool {
    let l = v.to_ascii_lowercase();
    l.strip_prefix("application/json").is_some_and(|r| {
        let r = r.trim_start();
        r.is_empty() || r.starts_with(';')
    })
}

fn token_ok(want: &str, got: &str) -> bool {
    let (a, b) = (want.as_bytes(), got.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// a header as Node reports it: repeated headers joined with ", "
fn joined(parts: &Parts, name: &str) -> Option<String> {
    let all: Vec<&str> = parts.headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// Proof that a request passed the API guards. Only [`authorize`] makes one.
struct Authed(());

/// The API guards, in the Node host's order: Sec-Fetch-Site, the Content-Type of a POST, the token (constant time),
/// the Origin. The refusal is the response to send.
fn authorize(cfg: &ApiConfig, parts: &Parts) -> Result<Authed, HostError> {
    if joined(parts, "sec-fetch-site").is_some_and(|s| s != "same-origin" && s != "none") {
        return Err(HostError::new("E_ORIGIN", "cross-site requests are not allowed", 403));
    }
    if parts.method == Method::POST && !is_json_type(header_str(&parts.headers, "content-type").unwrap_or_default()) {
        return Err(HostError::new("E_BAD_REQUEST", "request body must be application/json", 415));
    }
    if !token_ok(&cfg.token, &joined(parts, TOKEN_HEADER).unwrap_or_default()) {
        return Err(HostError::new("E_UNAUTHORIZED", "missing or wrong studio token", 401));
    }
    if let Some(origin) = joined(parts, "origin").filter(|o| !o.is_empty())
        && !cfg.origins().contains(&origin)
    {
        return Err(HostError::new("E_ORIGIN", format!("origin {origin} not allowed"), 403));
    }
    Ok(Authed(()))
}

/// the request body, at most `max` bytes, as a JSON object (or array: its fields read as absent)
async fn read_json(parts: &Parts, body: Body, max: usize) -> Result<J, HostError> {
    let too_large = || HostError::new("E_TOO_LARGE", "request body too large", 413);
    let declared = header_str(&parts.headers, "content-length").and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > max) {
        return Err(too_large());
    }
    let bytes = match tokio::time::timeout(BODY_TIMEOUT, axum::body::to_bytes(body, max)).await {
        Ok(Ok(b)) => b,
        Ok(Err(_)) => return Err(too_large()),
        Err(_) => return Err(HostError::new("E_TIMEOUT", "the request body did not arrive in time", 408)),
    };
    match J::parse(&String::from_utf8_lossy(&bytes)) {
        Ok(v @ (J::Obj(_) | J::Arr(_))) => Ok(v),
        _ => Err(HostError::bad("E_BAD_REQUEST", "body must be a JSON object")),
    }
}

async fn api(cfg: &ApiConfig, _auth: Authed, parts: &Parts, path: &str, body: Body) -> Response {
    let method = parts.method.as_str();
    match run_route(cfg, parts, path, body).await {
        Ok(v) => send(200, &v),
        Err(e) => {
            if !e.is_typed() {
                eprintln!("[studio host] {method} {path}");
            }
            e.into_response()
        }
    }
}

async fn run_route(cfg: &ApiConfig, parts: &Parts, path: &str, body: Body) -> Result<J, HostError> {
    let method = parts.method.as_str();
    let Some(route) = ROUTES.iter().find(|r| r.method == method && r.path == path) else {
        return Err(HostError::new("E_NOT_FOUND", format!("no API {method} {path}"), 404));
    };
    let body = if route.max_body > 0 { read_json(parts, body, route.max_body).await? } else { J::Null };
    let project = query_pairs(parts.uri.query().unwrap_or("")).into_iter().find(|(k, _)| k == "project").map(|(_, v)| v);
    let (host, handler) = (cfg.host.clone(), route.handler);
    // the handlers spawn `mosio` and touch the disk: they run off the async workers
    web::blocking(move || handler(&host, &Input { body, project }))
        .await
        .unwrap_or_else(|| Err(HostError::raw("the request handler failed")))
}

/// `new URL(target, base).pathname`: None when it does not parse (the caller answers 400)
fn pathname_of(raw: &str) -> Option<String> {
    let raw = raw.split('#').next().unwrap_or("").replace('\\', "/");
    let path = if let Some(rest) = raw.strip_prefix("//") {
        // protocol-relative: `//host/path`; an empty host does not parse
        let end = rest.find('/').unwrap_or(rest.len());
        if end == 0 {
            return None;
        }
        rest[end..].to_string()
    } else {
        raw
    };
    let segs: Vec<&str> = path.split('/').skip(1).collect();
    let mut out: Vec<&str> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let last = i + 1 == segs.len();
        let l = s.to_ascii_lowercase();
        if matches!(l.as_str(), ".." | ".%2e" | "%2e." | "%2e%2e") {
            out.pop();
            if last {
                out.push("");
            }
        } else if matches!(l.as_str(), "." | "%2e") {
            if last {
                out.push("");
            }
        } else {
            out.push(s);
        }
    }
    Some(format!("/{}", out.join("/")))
}

fn mime(ext: &str) -> &'static str {
    match ext {
        ".html" => "text/html; charset=utf-8",
        ".js" | ".mjs" => "text/javascript; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".json" | ".map" => "application/json",
        ".svg" => "image/svg+xml",
        ".png" => "image/png",
        ".woff2" => "font/woff2",
        ".woff" => "font/woff",
        ".ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

/// `path.extname`
fn extname(p: &str) -> &str {
    let base = p.rsplit('/').next().unwrap_or("");
    match base.rfind('.') {
        Some(i) if i > 0 => &base[i..],
        _ => "",
    }
}

async fn static_file(cfg: &ApiConfig, parts: &Parts, url_path: &str) -> Response {
    let Some(rel) = percent_decode(url_path) else { return web::status(400) };
    // lexical confinement to dist/ (the Studio build is trusted; a path never leaves it): no `..`, no drive or separator tricks
    let segments: Vec<&str> = rel.split('/').filter(|s| !s.is_empty() && *s != ".").collect();
    if segments.iter().any(|s| *s == ".." || s.contains(['\\', ':', '\0'])) {
        return web::status(404);
    }
    let file = segments.iter().fold(cfg.dist_root.clone(), |p, s| p.join(s));
    let is_index = rel == "/" || rel == "/index.html" || extname(&rel).is_empty();
    let base = |extra: &[(&'static str, String)]| {
        let mut h: Vec<(&'static str, String)> = vec![
            ("X-Content-Type-Options", "nosniff".into()),
            ("Referrer-Policy", "no-referrer".into()),
            ("X-Frame-Options", "DENY".into()),
        ];
        h.extend(extra.iter().cloned());
        h
    };
    if is_index {
        let Ok(html) = tokio::fs::read_to_string(cfg.dist_root.join("index.html")).await else { return web::status(500) };
        let body = html.replacen("%MOSIO_STUDIO_TOKEN%", &cfg.token, 1);
        return web::bytes(200, &base(&[("Content-Type", mime(".html").into()), ("Cache-Control", "no-store".into())]), body.into_bytes());
    }
    let opened = async {
        let f = tokio::fs::File::open(&file).await?;
        let md = f.metadata().await?;
        Ok::<_, std::io::Error>((f, md))
    };
    let (f, md) = match opened.await {
        Ok((f, md)) if md.is_file() => (f, md),
        _ => return web::bytes(404, &base(&[]), b"not found".to_vec()),
    };
    let mut head = base(&[("Content-Type", mime(extname(&rel)).into()), ("Cache-Control", "no-cache".into())]);
    head.push(("Content-Length", md.len().to_string()));
    let body = if parts.method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f, 64 * 1024))
    };
    let mut resp = Response::new(body);
    *resp.status_mut() = StatusCode::OK;
    for (k, v) in head {
        if let (Ok(k), Ok(v)) = (header::HeaderName::from_bytes(k.as_bytes()), header::HeaderValue::from_str(&v)) {
            resp.headers_mut().insert(k, v);
        }
    }
    resp
}

#[cfg(test)]
#[path = "api_tests.rs"]
mod tests;
