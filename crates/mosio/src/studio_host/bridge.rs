//! startBridge (port of packages/runtime/src/node/bridge.ts): the local runtime server for Studio in a browser.
//!   <ws://127.0.0.1>:<port>/rpc            protocol envelopes (token in Sec-WebSocket-Protocol: mosio.token.<t>)
//!   <http://127.0.0.1>:<port>/files/<id>   stills/renders the Core produced (opaque ids, Range, CORS for allowed origins only)
//!   <http://127.0.0.1>:<port>/stills/<hash>.jpg   content-addressed still thumbnails (immutable cache)
//!   <http://127.0.0.1>:<port>/media/<token>/<rel> declared audio/video of a project
//!   <http://127.0.0.1>:<random>            one isolated preview origin per project tree (preview.rs)
//! Loopback only, Host header checked, Origin allowlist, per-process random token. The bridge never edits project files
//! itself; every mutation is a Core command. Remote mode (`remote`): the range, the public names and URLs of `net.rs`.

use super::iface::{BridgeUrls, Emit, Engine, RpcError};
use super::net::PublicNet;
use super::preview::{PreviewOptions, PreviewOrigin};
use super::rpc::{RpcServer, token_hex, uuid_v4};
use super::web::{self, SendFileOpts, Server};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequest, Request, State, ws::WebSocketUpgrade};
use axum::http::{HeaderMap, Method, Response};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub struct BridgeOptions {
    pub project: PathBuf,
    /// crates/mosio/src/runtime.js (the page runtime injected into previews); inspect/ and adapters/ sit next to it
    pub runtime_js_path: PathBuf,
    pub lib_dir: Option<PathBuf>,
    pub allowed_origins: Vec<String>,
    pub timeout: Option<Duration>,
    /// fixed token (tests); default: random
    pub token: Option<String>,
    /// remote mode: listen in the proxied port range, answer only to `p<port>.<base>`, hand out public URLs
    pub remote: Option<Arc<PublicNet>>,
}

pub struct Bridge {
    pub url: String,
    pub ws_url: String,
    pub token: String,
    server: Option<Server>,
    shared: Arc<Shared>,
    engine: Arc<dyn Engine>,
    rpc: RpcServer,
}

impl Bridge {
    /// Stop the engine, the preview origins, the websocket clients and the HTTP server. Safe to call twice.
    pub fn close(&mut self) {
        let Some(mut server) = self.server.take() else { return };
        self.engine.close();
        let origins: Vec<PreviewOrigin> =
            self.shared.origins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain().map(|(_, o)| o).collect();
        for mut o in origins {
            o.close();
        }
        self.rpc.close_all();
        server.stop();
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.close();
    }
}

type Expiry = Option<Instant>;

#[derive(Default)]
struct Files {
    by_id: HashMap<String, (PathBuf, Expiry)>,
    by_path: HashMap<PathBuf, String>,
}

struct Shared {
    token: String,
    allowed: Vec<String>,
    port: OnceLock<u16>,
    /// the Host values this bridge answers to (`127.0.0.1:port`, `localhost:port`)
    hosts: OnceLock<Vec<String>>,
    rpc: OnceLock<RpcServer>,
    files: Mutex<Files>,
    blobs: Mutex<HashMap<String, (PathBuf, Expiry)>>,
    /// token -> project dir
    media: Mutex<HashMap<String, PathBuf>>,
    origins: Mutex<HashMap<PathBuf, PreviewOrigin>>,
    runtime_js: Arc<String>,
    inspector_js: Option<Arc<String>>,
    unidentified_js: Option<Arc<String>>,
    embedded_libs: Arc<HashMap<String, String>>,
    lib_dir: Option<PathBuf>,
    timeout: Duration,
    remote: Option<Arc<PublicNet>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn expiry(ttl: Option<Duration>) -> Expiry {
    ttl.map(|t| Instant::now() + t)
}

fn live(e: &Expiry) -> bool {
    e.is_none_or(|t| Instant::now() < t)
}

/// `encodeURIComponent`
fn encode_component(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl Shared {
    fn base(&self) -> String {
        let port = self.port.get().copied().unwrap_or(0);
        self.remote.as_ref().map_or_else(|| format!("http://127.0.0.1:{port}"), |n| n.origin(port, None))
    }

    fn host_ok(&self, h: &HeaderMap) -> bool {
        match (&self.remote, self.port.get()) {
            (Some(n), Some(port)) => n.bridge_host_ok(web::header_str(h, "host").unwrap_or(""), *port),
            (Some(_), None) => false,
            (None, _) => self.hosts.get().is_some_and(|hosts| web::host_allowed(h, hosts)),
        }
    }

    /// CORS for allowed origins only
    fn cors(&self, h: &HeaderMap) -> Vec<(&'static str, String)> {
        match web::header_str(h, "origin") {
            Some(o) if self.allowed.iter().any(|a| a == o) => {
                vec![("Access-Control-Allow-Origin", o.to_string()), ("Vary", "Origin".to_string())]
            }
            _ => vec![],
        }
    }
}

impl BridgeUrls for Shared {
    fn file_url(&self, abs: &Path, ttl: Option<Duration>) -> String {
        let mut f = lock(&self.files);
        // served files expire with their temp dirs: no stale ids pointing at deleted files
        let dead: Vec<String> = f.by_id.iter().filter(|(_, (_, e))| !live(e)).map(|(k, _)| k.clone()).collect();
        for k in dead {
            if let Some((p, _)) = f.by_id.remove(&k)
                && f.by_path.get(&p) == Some(&k)
            {
                f.by_path.remove(&p);
            }
        }
        let id = if let Some(id) = f.by_path.get(abs) {
            id.clone()
        } else {
            let id = uuid_v4();
            f.by_path.insert(abs.to_path_buf(), id.clone());
            id
        };
        f.by_id.insert(id.clone(), (abs.to_path_buf(), expiry(ttl)));
        let ext = abs
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_alphanumeric()));
        match ext {
            Some(e) => format!("{}/files/{id}.{e}", self.base()),
            None => format!("{}/files/{id}", self.base()),
        }
    }

    fn stable_file_url(&self, abs: &Path, hash: &str, ext: &str, ttl: Option<Duration>) -> String {
        let mut b = lock(&self.blobs);
        b.retain(|_, (_, e)| live(e));
        // a re-render of identical bytes repoints the hash at the live temp file
        b.insert(hash.to_string(), (abs.to_path_buf(), expiry(ttl)));
        format!("{}/stills/{hash}.{ext}", self.base())
    }

    fn media_url(&self, dir: &Path, rel: &str) -> String {
        let mut m = lock(&self.media);
        let tok = if let Some((t, _)) = m.iter().find(|(_, d)| d.as_path() == dir) {
            t.clone()
        } else {
            let t = token_hex();
            m.insert(t.clone(), dir.to_path_buf());
            t
        };
        let rel = rel.split('/').map(encode_component).collect::<Vec<_>>().join("/");
        format!("{}/media/{tok}/{rel}", self.base())
    }

    fn preview_origin(&self, dir: &Path) -> Result<String, RpcError> {
        let mut o = lock(&self.origins);
        if let Some(po) = o.get(dir) {
            return Ok(po.origin());
        }
        let po = PreviewOrigin::start(PreviewOptions {
            dir: dir.to_path_buf(),
            runtime_js: self.runtime_js.clone(),
            inspector_js: self.inspector_js.clone(),
            unidentified_js: self.unidentified_js.clone(),
            lib_dir: self.lib_dir.clone(),
            embedded_libs: self.embedded_libs.clone(),
            timeout: self.timeout,
            remote: self.remote.clone(),
        })
        .map_err(|e| RpcError::new("E_PREVIEW_UNAVAILABLE", format!("preview origin: {e}")))?;
        let origin = po.origin();
        o.insert(dir.to_path_buf(), po);
        Ok(origin)
    }

    fn document_origin(&self, dir: &Path) -> Result<String, RpcError> {
        match lock(&self.origins).get(dir) {
            Some(po) => Ok(po.document_origin()),
            None => Err(RpcError::new("E_INTERNAL", "preview origin not started")),
        }
    }
}

/// comparison that does not stop at the first differing byte (the token is the only secret of the bridge)
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut d = u8::from(a.len() != b.len());
    for i in 0..a.len().max(b.len()) {
        d |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    d == 0
}

const CORP: (&str, &str) = ("Cross-Origin-Resource-Policy", "cross-origin");

fn is_hex32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn is_media_ext(rel: &str) -> bool {
    let ext = rel.rsplit_once('.').map_or_default(|(_, e)| e.to_ascii_lowercase());
    matches!(ext.as_str(), "wav" | "mp3" | "ogg" | "m4a" | "flac" | "mp4" | "webm" | "mov")
}

/// `\w.\- ` kept, every other run becomes `_`; at most 120 characters
fn download_name(raw: &str) -> String {
    let mut out = String::new();
    let mut in_bad = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | ' ') {
            out.push(c);
            in_bad = false;
        } else if !in_bad {
            out.push('_');
            in_bad = true;
        }
    }
    out.chars().take(120).collect()
}

/// Proof that the request carried the bridge token, the right Host and an allowed Origin: the upgrade route takes it,
/// so no code path can reach the RPC socket without the check.
struct Authed(());

fn authorize(sh: &Shared, path: &str, h: &HeaderMap) -> Option<Authed> {
    let origin_ok = web::header_str(h, "origin").is_none_or(|o| sh.allowed.iter().any(|a| a == o));
    let token_ok = web::header_str(h, "sec-websocket-protocol").is_some_and(|v| {
        v.split(',').any(|p| p.trim().strip_prefix("mosio.token.").is_some_and(|t| ct_eq(t.as_bytes(), sh.token.as_bytes())))
    });
    (sh.host_ok(h) && path == "/rpc" && token_ok && origin_ok).then_some(Authed(()))
}

async fn handle(State(sh): State<Arc<Shared>>, req: Request) -> Response<Body> {
    if req.headers().contains_key("upgrade") {
        return upgrade(&sh, req).await;
    }
    // the request target must be an origin-form path (`GET // HTTP/1.1` is not one)
    let path = req.uri().path().to_string();
    if path.starts_with("//") {
        return web::status(400);
    }
    let (method, headers) = (req.method().clone(), req.headers().clone());
    let get_head = method == Method::GET || method == Method::HEAD;
    if method == Method::GET && path == "/health" {
        let mut h = vec![("Content-Type", "application/json".to_string())];
        h.extend(sh.cors(&headers));
        return web::bytes(200, &h, b"{\"ok\":true}".to_vec());
    }
    if !get_head {
        return web::status(404);
    }
    let query = req.uri().query().unwrap_or("").to_string();
    if let Some(rest) = path.strip_prefix("/media/")
        && rest.len() > 33
        && rest.is_char_boundary(32)
        && rest.as_bytes()[32] == b'/'
        && is_hex32(&rest[..32])
    {
        return serve_media(&sh, &method, &headers, &rest[..32], &rest[33..]).await;
    }
    if let Some(hash) = path.strip_prefix("/stills/").and_then(|r| r.strip_suffix(".jpg")).filter(|h| is_hex32(h)) {
        let abs = lock(&sh.blobs).get(hash).filter(|(_, e)| live(e)).map(|(p, _)| p.clone());
        let Some(abs) = abs else { return web::status(404) };
        // the URL names the content, so it never goes stale
        let mut h = sh.cors(&headers);
        h.push((CORP.0, CORP.1.to_string()));
        h.push(("Cache-Control", "private, max-age=31536000, immutable".into()));
        return web::send_file(&method, &headers, &abs, &h, &SendFileOpts::default()).await;
    }
    if let Some(rest) = path.strip_prefix("/files/") {
        let (id, ext_ok) = match rest.split_once('.') {
            Some((id, ext)) => (id, !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_lowercase())),
            None => (rest, true),
        };
        if ext_ok && id.len() == 36 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-') {
            let abs = lock(&sh.files).by_id.get(id).filter(|(_, e)| live(e)).map(|(p, _)| p.clone());
            let Some(abs) = abs else { return web::status(404) };
            // ?download=name.mp4 saves the file instead of opening it
            let name = web::query_pairs(&query)
                .into_iter()
                .find(|(k, _)| k == "download")
                .map(|(_, n)| download_name(&n))
                .filter(|n| !n.is_empty());
            let mut h = sh.cors(&headers);
            h.push((CORP.0, CORP.1.to_string()));
            if let Some(n) = name {
                h.push(("Content-Disposition", format!("attachment; filename=\"{n}\"")));
            }
            return web::send_file(&method, &headers, &abs, &h, &SendFileOpts::default()).await;
        }
    }
    web::status(404)
}

/// Why a media URL is not served: a bare status, or 404 with the `E_UNDECLARED_READ` marker.
enum MediaRefusal {
    Status(u16),
    Undeclared,
}

impl MediaRefusal {
    fn into_response(self) -> Response<Body> {
        match self {
            MediaRefusal::Status(s) => web::status(s),
            MediaRefusal::Undeclared => web::bytes(404, &[("X-Mosio-Error", "E_UNDECLARED_READ".into())], Vec::new()),
        }
    }
}

/// The file behind a media URL: declared in mosio.json, an audio/video type, and not a symlink out of the project.
fn resolve_media(dir: &Path, rel: &str) -> Result<PathBuf, MediaRefusal> {
    if rel.split('/').any(|c| c.is_empty() || c == ".." || c == ".") {
        return Err(MediaRefusal::Status(404));
    }
    let man: Option<Value> = std::fs::read(dir.join("mosio.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let Some(man) = man else { return Err(MediaRefusal::Status(500)) };
    let declared = man.get("assets").and_then(Value::as_array).is_some_and(|a| {
        a.iter().any(|e| match e {
            Value::String(s) => s == rel,
            Value::Object(o) => o.get("path").and_then(Value::as_str) == Some(rel),
            _ => false,
        })
    });
    if !declared || !is_media_ext(rel) {
        return Err(MediaRefusal::Undeclared);
    }
    let (Ok(root), Ok(file)) = (dir.canonicalize(), dir.join(rel).canonicalize()) else { return Err(MediaRefusal::Status(404)) };
    if file.starts_with(&root) { Ok(file) } else { Err(MediaRefusal::Undeclared) }
}

async fn serve_media(sh: &Shared, method: &Method, headers: &HeaderMap, tok: &str, enc_rel: &str) -> Response<Body> {
    let Some(rel) = web::percent_decode(enc_rel) else { return web::status(400) };
    let dir = lock(&sh.media).get(tok).cloned();
    let Some(dir) = dir else { return web::status(404) };
    let file = match web::blocking(move || resolve_media(&dir, &rel)).await {
        Some(Ok(f)) => f,
        Some(Err(refusal)) => return refusal.into_response(),
        None => return web::status(500),
    };
    let mut h = sh.cors(headers);
    h.push((CORP.0, CORP.1.to_string()));
    web::send_file(method, headers, &file, &h, &SendFileOpts::default()).await
}

/// `/rpc`: refused with 401 unless token, Host and Origin check out; the subprotocol `mosio.v1` is echoed when offered.
async fn upgrade(sh: &Arc<Shared>, req: Request) -> Response<Body> {
    let Some(_authed) = authorize(sh, req.uri().path(), req.headers()) else {
        return web::bytes(401, &[("Connection", "close".into())], Vec::new());
    };
    let Some(rpc) = sh.rpc.get().cloned() else { return web::status(503) };
    match WebSocketUpgrade::from_request(req, &()).await {
        Ok(ws) => ws
            .protocols(["mosio.v1"])
            .max_message_size(32 * 1024 * 1024)
            .on_upgrade(move |socket| async move { rpc.serve_socket(socket).await }),
        Err(_) => web::status(400),
    }
}

fn bridge_err(msg: String) -> RpcError {
    RpcError::new("E_BRIDGE", msg)
}

pub type MakeEngine = Box<dyn FnOnce(Arc<dyn BridgeUrls>, Emit) -> Arc<dyn Engine> + Send>;

/// `make_engine` receives the bridge's URL service and the event emitter, and returns the engine to serve
pub fn start(o: BridgeOptions, make_engine: MakeEngine) -> Result<Bridge, RpcError> {
    let token = o.token.clone().unwrap_or_else(token_hex);
    let runtime_js =
        std::fs::read_to_string(&o.runtime_js_path).map_err(|e| bridge_err(format!("cannot read {}: {e}", o.runtime_js_path.display())))?;
    let rt_dir = o.runtime_js_path.parent().map_or_default(Path::to_path_buf);
    // Core's inspector probes sit in inspect/ next to runtime.js; a bridge without them just has no `inspect` op
    let probe = |f: &str| std::fs::read_to_string(rt_dir.join("inspect").join(f)).ok().map(Arc::new);
    let (inspector_js, unidentified_js) = (probe("inspector.js"), probe("unidentified_text.js"));
    let mut libs = HashMap::new();
    for (publish, rel) in [
        ("mosio-three@0.1.0/mosio-three.js", "adapters/mosio-three.js"),
        ("mosio-three@0.1.0/room-env-pmrem.json", "adapters/room-env-pmrem.json"),
    ] {
        let src = rt_dir.join(rel);
        match std::fs::read_to_string(&src) {
            Ok(s) => {
                libs.insert(publish.to_string(), s);
            }
            Err(_) => eprintln!("[mosio bridge] {publish} not found at {}: live previews of scenes that use it will 404", src.display()),
        }
    }
    let shared = Arc::new(Shared {
        token: token.clone(),
        allowed: o.allowed_origins.clone(),
        port: OnceLock::new(),
        hosts: OnceLock::new(),
        rpc: OnceLock::new(),
        files: Mutex::new(Files::default()),
        blobs: Mutex::new(HashMap::new()),
        media: Mutex::new(HashMap::new()),
        origins: Mutex::new(HashMap::new()),
        runtime_js: Arc::new(runtime_js),
        inspector_js,
        unidentified_js,
        embedded_libs: Arc::new(libs),
        lib_dir: o.lib_dir.clone(),
        timeout: o.timeout.unwrap_or(Duration::from_secs(15)),
        remote: o.remote.clone(),
    });
    let sh_emit = shared.clone();
    let emit: Emit = Arc::new(move |e: Value| {
        if let Some(r) = sh_emit.rpc.get() {
            r.emit(e);
        }
    });
    let urls: Arc<dyn BridgeUrls> = shared.clone();
    let engine = make_engine(urls, emit);
    let rpc = RpcServer::new(engine.clone());
    let _ = shared.rpc.set(rpc.clone());
    // no request of this bridge carries a body
    let guard_sh = shared.clone();
    let app = web::with_host_guard(
        axum::Router::new().fallback(handle).layer(DefaultBodyLimit::max(1024)).with_state(shared.clone()),
        Arc::new(move |h: &axum::http::HeaderMap| guard_sh.host_ok(h)),
        "",
    );
    let server = match &o.remote {
        Some(n) => {
            let l = n.listen().map_err(|e| RpcError::new("E_NO_PORT", e.to_string()))?;
            Server::start_on(l, app).map_err(|e| bridge_err(format!("cannot listen on {}: {e}", n.bind)))?
        }
        None => Server::start("127.0.0.1", 0, app).map_err(|e| bridge_err(format!("cannot listen on 127.0.0.1: {e}")))?,
    };
    let _ = shared.port.set(server.port);
    let _ = shared.hosts.set(vec![format!("127.0.0.1:{}", server.port), format!("localhost:{}", server.port)]);
    engine.watch(&o.project);
    let port = server.port;
    let (url, ws_url) = match &o.remote {
        Some(n) => (n.origin(port, None), format!("{}/rpc", n.ws_origin(port))),
        None => (format!("http://127.0.0.1:{port}"), format!("ws://127.0.0.1:{port}/rpc")),
    };
    Ok(Bridge { url, ws_url, token, server: Some(server), shared, engine, rpc })
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
