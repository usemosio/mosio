//! `PreviewOrigin`: the isolated origin serving a project's scenes (port of packages/runtime/src/node/preview-origin.ts,
//! http-util.ts' sendBuffered, preview-agent.ts' injection and scene-seed.ts), plus the inline media proxy (`proxy.rs`).
//!
//! One loopback HTTP server per project tree (distinct port = distinct origin from the Studio and the bridge). Serves
//! ONLY files the project declares (scene srcs, "shared", "assets") plus the pinned libraries under `/_lib/` and the
//! libraries the Core embeds — the policy the Core enforces through CDP Fetch (`E_UNDECLARED_READ`). Scene documents get
//! `__MOSIO_CFG` + runtime.js + the preview agent injected and a restrictive CSP. No CORS headers.
//!
//! Remote mode (`PublicNet`) is not ported: loopback only.

pub mod proxy;
pub mod timing;

use timing::{io_message, read_scene_timing};

use super::net::PublicNet;
use super::web::{self, SendFileOpts, Server, header_str, percent_decode};
use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Response, Uri};
use proxy::{InlineMediaProxy, ProxyOptions};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// longest response to an open-ended `Range: bytes=N-` (originals and proxies): a seek must not pull the rest of the file
pub const OPEN_RANGE_CAP: u64 = 4 * 1024 * 1024;

/// the page agent: the function text of `agentMain` in packages/runtime/src/preview-agent.ts, bound to a nonce by `agent_source`
const AGENT_JS: &str = include_str!("preview/agent.js");

/// CSP for live composition documents served by a preview origin (no network beyond 'self')
pub const PREVIEW_CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' data: blob:; frame-src 'none'; object-src 'none'; worker-src 'self' blob:; base-uri 'self'; form-action 'none'";

pub struct PreviewOptions {
    pub dir: PathBuf,
    pub runtime_js: Arc<String>,
    pub inspector_js: Option<Arc<String>>,
    pub unidentified_js: Option<Arc<String>>,
    pub lib_dir: Option<PathBuf>,
    /// published path (e.g. "mosio-three@0.1.0/mosio-three.js") -> content
    pub embedded_libs: Arc<HashMap<String, String>>,
    pub timeout: Duration,
    /// remote mode: listen in the proxied port range and answer to `p<port>[-<n>].<base>` instead of `p<id>.localhost`
    pub remote: Option<Arc<PublicNet>>,
}

/// Whether the preview proxies for declared video/audio are on.
#[derive(Clone, Default)]
pub enum InlineProxyMode {
    /// on unless `MOSIO_PREVIEW_INLINE_PROXY=0` (the Node default)
    #[default]
    Env,
    #[cfg(test)]
    Off,
    #[cfg(test)]
    On(ProxyOptions),
}

pub type BlockedHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Settings the Node `PreviewOriginOptions` has beyond `PreviewOptions` (kept apart so `PreviewOptions` literals stay valid).
#[derive(Default, Clone)]
pub struct PreviewExtra {
    pub inline_proxy: InlineProxyMode,
    /// called with the path of every undeclared read the page attempts
    pub on_blocked: Option<BlockedHook>,
}

struct Inner {
    o: PreviewOptions,
    host: String,
    port: AtomicU16,
    doc_seq: AtomicU64,
    proxy: Option<InlineMediaProxy>,
    lib_etags: Mutex<HashMap<String, String>>,
    blocked: Mutex<Vec<String>>,
    on_blocked: Option<BlockedHook>,
}

pub struct PreviewOrigin {
    inner: Arc<Inner>,
    server: Option<Server>,
    origin: String,
}

impl PreviewOrigin {
    pub fn start(o: PreviewOptions) -> std::io::Result<PreviewOrigin> {
        PreviewOrigin::start_with(o, PreviewExtra::default())
    }

    pub fn start_with(o: PreviewOptions, extra: PreviewExtra) -> std::io::Result<PreviewOrigin> {
        let proxy = match &extra.inline_proxy {
            #[cfg(test)]
            InlineProxyMode::Off => None,
            InlineProxyMode::Env if std::env::var("MOSIO_PREVIEW_INLINE_PROXY").as_deref() == Ok("0") => None,
            InlineProxyMode::Env => Some(InlineMediaProxy::new(&o.dir, ProxyOptions::default())),
            #[cfg(test)]
            InlineProxyMode::On(po) => Some(InlineMediaProxy::new(&o.dir, po.clone())),
        };
        // site-distinct host: p<random>.localhost resolves to loopback in Chromium-based browsers
        let mut rnd = [0u8; 8];
        getrandom::fill(&mut rnd).map_err(|e| std::io::Error::other(e.to_string()))?;
        let host = format!("p{}.localhost", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>());
        let inner = Arc::new(Inner {
            o,
            host,
            port: AtomicU16::new(0),
            doc_seq: AtomicU64::new(0),
            proxy,
            lib_etags: Mutex::new(HashMap::new()),
            blocked: Mutex::new(Vec::new()),
            on_blocked: extra.on_blocked,
        });
        let guard = inner.clone();
        let app = web::with_host_guard(
            Router::new().fallback(serve).with_state(inner.clone()),
            Arc::new(move |h: &HeaderMap| guard.host_ok(header_str(h, "host").unwrap_or(""), guard.port.load(Ordering::Acquire))),
            "misdirected",
        );
        let server = match &inner.o.remote {
            Some(n) => Server::start_on(n.listen().map_err(|e| std::io::Error::other(e.to_string()))?, app)?,
            None => Server::start("127.0.0.1", 0, app)?,
        };
        inner.port.store(server.port, Ordering::Release);
        let origin = match &inner.o.remote {
            Some(n) => n.origin(server.port, None),
            None => format!("http://{}:{}", inner.host, server.port),
        };
        Ok(PreviewOrigin { inner, server: Some(server), origin })
    }

    pub fn origin(&self) -> String {
        self.origin.clone()
    }

    /// A fresh SITE for one scene document (`p<id>-<n>.localhost`): a document that hangs keeps its renderer process
    /// busy, so its replacement must not share that site.
    pub fn document_origin(&self) -> String {
        let n = self.inner.doc_seq.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(net) = &self.inner.o.remote {
            return net.origin(self.inner.port.load(Ordering::Acquire), Some(n));
        }
        let label = self.inner.host.trim_end_matches(".localhost");
        format!("http://{label}-{n}.localhost:{}", self.inner.port.load(Ordering::Acquire))
    }

    /// paths the page asked for that the project does not declare (at most 1000)
    #[cfg(test)]
    pub fn blocked(&self) -> Vec<String> {
        self.inner.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn close(&mut self) {
        if let Some(mut s) = self.server.take() {
            s.stop();
        }
    }
}

impl Drop for PreviewOrigin {
    fn drop(&mut self) {
        self.close();
    }
}

// ---------------------------------------------------------------- request target

/// `new URL(req.url, origin)` as far as it matters here: the percent-encoded pathname (dot segments resolved, a
/// leading `//authority` dropped) and the raw query. None = the URL does not parse (answer 400).
fn split_target(target: &str) -> Option<(String, String)> {
    let t = target.split('#').next().unwrap_or("");
    let (p, q) = t.split_once('?').map_or((t, ""), |(p, q)| (p, q));
    let mut p = p.replace('\\', "/");
    if let Some(rest) = p.strip_prefix("//") {
        // `//host/path` is a protocol-relative URL: the host is dropped; an empty host does not parse
        let (auth, path) = rest.split_once('/').map_or((rest, ""), |(a, r)| (a, r));
        if auth.is_empty() {
            return None;
        }
        p = format!("/{path}");
    }
    Some((normalize_dots(&p), q.to_string()))
}

fn dot_kind(seg: &str) -> u8 {
    match seg.to_ascii_lowercase().as_str() {
        "." | "%2e" => 1,
        ".." | ".%2e" | "%2e." | "%2e%2e" => 2,
        _ => 0,
    }
}

/// WHATWG path normalization: `.` and `..` (also written `%2e`) segments are resolved, `..` never climbs above the root
fn normalize_dots(p: &str) -> String {
    let segs: Vec<&str> = p.strip_prefix('/').unwrap_or(p).split('/').collect();
    let mut out: Vec<&str> = Vec::new();
    for (i, s) in segs.iter().enumerate() {
        let last = i == segs.len() - 1;
        match dot_kind(s) {
            2 => {
                out.pop();
                if last {
                    out.push("");
                }
            }
            1 => {
                if last {
                    out.push("");
                }
            }
            _ => out.push(s),
        }
    }
    format!("/{}", out.join("/"))
}

/// `URLSearchParams` decoding: `+` is a space, a malformed escape stays as it is
fn form_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() => {
                out.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("0"), 16).unwrap_or(0));
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_get(q: &str, key: &str) -> Option<String> {
    q.split('&').filter(|p| !p.is_empty()).find_map(|p| {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        (form_decode(k) == key).then(|| form_decode(v))
    })
}

// ---------------------------------------------------------------- manifest

fn is_safe_int(n: f64) -> bool {
    n.is_finite() && n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0
}

/// a number the way JavaScript prints it in a message
#[expect(
    clippy::cast_possible_truncation,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn js_num(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i128)
    } else {
        format!("{n}")
    }
}

/// JS `Number(string)`
fn js_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if t.chars().any(|c| c.is_ascii_alphabetic() && c != 'e' && c != 'E') {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

fn rational(num: f64, den: f64) -> Result<f64, String> {
    if !is_safe_int(num) || num <= 0.0 || !is_safe_int(den) || den <= 0.0 {
        return Err(format!("E_RATE: {}/{} must be positive integers", js_num(num), js_num(den)));
    }
    Ok(num / den)
}

/// `manifestRate(fps)` as the frame rate number (`num / den`), or the error message the TS throws
fn manifest_rate(fps: Option<&Value>) -> Result<f64, String> {
    match fps {
        Some(Value::Number(n)) => rational(n.as_f64().unwrap_or(f64::NAN), 1.0),
        Some(Value::String(s)) => {
            let (n, d) = s.split_once('/').map_or((s.as_str(), "1"), |(n, d)| (n, d));
            rational(js_number(n), js_number(d))
        }
        Some(Value::Null) => Err("Cannot read properties of null (reading 'num')".into()),
        None => Err("Cannot read properties of undefined (reading 'num')".into()),
        Some(o) => {
            let f = |k: &str| match o.get(k) {
                Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
                _ => f64::NAN,
            };
            let show = |k: &str| if o.get(k).is_none() { "undefined".to_string() } else { js_num(f(k)) };
            if o.get("num").is_none() || o.get("den").is_none() {
                return Err(format!("E_RATE: {}/{} must be positive integers", show("num"), show("den")));
            }
            rational(f("num"), f("den"))
        }
    }
}

struct Manifest {
    raw: Value,
    fps: f64,
}

impl Manifest {
    fn field(&self, k: &str) -> Option<&Value> {
        self.raw.get(k)
    }
    /// shared + assets (an asset entry is a path or `{path}`), without duplicates, in order
    fn declared(&self) -> Vec<String> {
        let mut out: Vec<String> = match self.field("shared") {
            Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            _ => vec![],
        };
        if let Some(Value::Array(a)) = self.field("assets") {
            for v in a {
                match v {
                    Value::String(s) => out.push(s.clone()),
                    o => {
                        if let Some(p) = o.get("path").and_then(Value::as_str) {
                            out.push(p.to_string());
                        }
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        out.retain(|p| seen.insert(p.clone()));
        out
    }
}

/// `normalizeManifest(JSON.parse(readFile(mosio.json)))`: an error is a missing or invalid project
fn read_manifest(dir: &Path) -> Result<Manifest, ()> {
    let text = std::fs::read(dir.join("mosio.json")).map_err(|_| ())?;
    let raw: Value = serde_json::from_slice(&text).map_err(|_| ())?;
    if !raw.is_object() {
        return Err(());
    }
    let fps = manifest_rate(raw.get("fps")).map_err(|_| ())?;
    if matches!(raw.get("assets"), Some(v) if !v.is_array() && !v.is_null()) {
        return Err(());
    }
    Ok(Manifest { raw, fps })
}

struct Geometry {
    width: Option<Value>,
    height: Option<Value>,
    fps: f64,
}

/// size and rate the page of a scene gets: the project's, or those of the video named by `mosio_video`
fn video_geometry(m: &Manifest, id: Option<&str>) -> Result<Geometry, String> {
    let more = m.field("videos").and_then(|v| v.get("more")).and_then(Value::as_array);
    let v = id.and_then(|id| more.and_then(|a| a.iter().find(|x| x.get("id").and_then(Value::as_str) == Some(id))));
    let pick = |k: &str| v.and_then(|v| v.get(k)).filter(|x| !x.is_null()).or_else(|| m.field(k)).cloned();
    let fps = match v.and_then(|v| v.get("fps")) {
        None => m.fps,
        Some(f) => manifest_rate(Some(f))?,
    };
    Ok(Geometry { width: pick("width"), height: pick("height"), fps })
}

/// `mosio_texmax`: a whole number of pixels in 64..8192, else off
fn tex_max_param(v: Option<&str>) -> Option<u32> {
    let v = v?;
    if !(2..=4).contains(&v.len()) || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = v.parse().ok()?;
    (64..=8192).contains(&n).then_some(n)
}

// ---------------------------------------------------------------- scene seed and injection

/// The per-scene seed exactly as the Core derives it: the first four bytes (little-endian) of
/// BLAKE3("<project seed>/<scene id>"). `seed` is the manifest's value (None = 0).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
pub fn scene_seed(seed: Option<&Value>, scene_id: &str) -> Result<u32, String> {
    let n = match seed {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => return Err(format!("project seed must be a non-negative integer: {s}")),
        Some(o) => return Err(format!("project seed must be a non-negative integer: {o}")),
    };
    if !is_safe_int(n) || n < 0.0 {
        return Err(format!("project seed must be a non-negative integer: {}", js_num(n)));
    }
    let h = blake3::hash(format!("{}/{scene_id}", n as u64).as_bytes());
    let b = h.as_bytes();
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// `</script` in any letter case becomes `<\/script`
fn script_safe(js: &str) -> String {
    let b = js.as_bytes();
    let mut out = String::with_capacity(js.len());
    let mut last = 0;
    let mut i = 0;
    while i + 8 <= b.len() {
        if b[i] == b'<' && b[i + 1] == b'/' && b[i + 2..i + 8].eq_ignore_ascii_case(b"script") {
            out.push_str(&js[last..=i]);
            out.push('\\');
            last = i + 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    out.push_str(&js[last..]);
    out
}

fn js_string(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Source of the agent with its nonce bound, for injection as an inline <script>
pub fn agent_source(nonce: &str, inspector_js: Option<&str>, unidentified_js: Option<&str>) -> Result<String, String> {
    let ok = (8..=64).contains(&nonce.len()) && nonce.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !ok {
        return Err("E_BAD_REQUEST: invalid preview nonce".into());
    }
    Ok(format!(
        "({})({},{},{});",
        AGENT_JS,
        js_string(nonce),
        js_string(inspector_js.unwrap_or("")),
        js_string(unidentified_js.unwrap_or(""))
    ))
}

pub struct InjectOptions<'a> {
    pub runtime_js: &'a str,
    pub inspector_js: Option<&'a str>,
    pub unidentified_js: Option<&'a str>,
    pub fps: f64,
    pub seed: u32,
    pub width: Option<&'a Value>,
    pub height: Option<&'a Value>,
    pub timeout_ms: u128,
    pub nonce: &'a str,
    pub timing: &'a [(String, f64)],
    pub tex_max: Option<u32>,
}

/// a JSON number the way `JSON.stringify` writes it
#[expect(
    clippy::cast_possible_truncation,
    reason = "JS number semantics of the Node host: floats saturate and are range-checked; timings and ids fit"
)]
fn json_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i128)
    } else {
        serde_json::Number::from_f64(n).map_or("null".into(), |x| x.to_string())
    }
}

/// Inject `__MOSIO_CFG`, the Core runtime and the preview agent before any scene script (preview-agent.ts)
pub fn inject_preview_scripts(html: &str, o: &InjectOptions) -> Result<String, String> {
    // only positive finite sizes pass
    let dim = |v: Option<&Value>| v.and_then(Value::as_f64).filter(|n| n.is_finite() && *n > 0.0 && *n <= 16384.0).map(f64::round);
    let size = match (dim(o.width), dim(o.height)) {
        (Some(w), Some(h)) if w > 0.0 && h > 0.0 => format!(",\"width\":{},\"height\":{}", json_num(w), json_num(h)),
        _ => String::new(),
    };
    let timing = o.timing.iter().map(|(k, v)| format!("{}:{}", js_string(k), json_num(*v))).collect::<Vec<_>>().join(",");
    let tex = o.tex_max.map_or(String::new(), |t| format!(",\"texMax\":{t}"));
    let cfg = script_safe(&format!(
        "window.__MOSIO_CFG={{\"fps\":{},\"seed\":{},\"timeoutMs\":{}{size},\"timing\":{{{timing}}}{tex}}};",
        json_num(o.fps),
        o.seed,
        o.timeout_ms
    ));
    let agent = agent_source(o.nonce, o.inspector_js, o.unidentified_js)?;
    let tags = format!("<script>{cfg}</script><script>{}</script><script>{}</script>", script_safe(o.runtime_js), script_safe(&agent));
    if let Some((_, e)) = find_open_tag(html, "head") {
        return Ok(format!("{}{tags}{}", &html[..e], &html[e..]));
    }
    if let Some((_, e)) = find_open_tag(html, "html") {
        return Ok(format!("{}<head>{tags}</head>{}", &html[..e], &html[e..]));
    }
    Ok(format!("<!doctype html><head>{tags}</head>{html}"))
}

/// first match of `/<name(\s[^>]*)?>/i`: (start, end)
fn find_open_tag(html: &str, name: &str) -> Option<(usize, usize)> {
    let b = html.as_bytes();
    let n = name.as_bytes();
    let mut i = 0;
    while i + 1 + n.len() < b.len() {
        if b[i] == b'<' && b[i + 1..i + 1 + n.len()].eq_ignore_ascii_case(n) {
            let j = i + 1 + n.len();
            if b[j] == b'>' {
                return Some((i, j + 1));
            }
            if matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
                && let Some(k) = b[j..].iter().position(|c| *c == b'>')
            {
                return Some((i, j + k + 1));
            }
        }
        i += 1;
    }
    None
}

// ---------------------------------------------------------------- the handler

/// `root/rel` resolved through symlinks and confined to `root`: a link that leads outside the tree is refused (None)
fn confined(root: &Path, rel: &str) -> Option<PathBuf> {
    let base = crate::platform::canonicalize(root).ok()?;
    let full = crate::platform::canonicalize(&base.join(rel)).ok()?;
    full.starts_with(&base).then_some(full)
}

fn none_match(header: &str, etag: &str) -> bool {
    if header.trim() == "*" {
        return true;
    }
    header.split(',').any(|t| t.trim().trim_start_matches("W/") == etag)
}

impl Inner {
    fn host_ok(&self, h: &str, port: u16) -> bool {
        if let Some(net) = &self.o.remote {
            // exactly this server's own public names (`p<port>`, `p<port>-<n>`)
            return net.preview_host_ok(h, port);
        }
        if h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}") || h == format!("{}:{port}", self.host) {
            return true;
        }
        // p<id>-<n>.localhost:<port>, n of 1..9 digits
        let label = self.host.trim_end_matches(".localhost");
        let Some(rest) = h.strip_prefix(label).and_then(|r| r.strip_prefix('-')) else { return false };
        let Some(n) = rest.strip_suffix(&format!(".localhost:{port}")) else { return false };
        (1..=9).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
    }

    /// the CSP of a document; remote previews are framed by the Studio page's public origin
    fn csp(&self) -> String {
        match &self.o.remote {
            Some(n) => format!("{PREVIEW_CSP}; frame-ancestors {}", n.public_origin),
            None => PREVIEW_CSP.to_string(),
        }
    }

    /// strong `ETag` of an embedded library: its content hash
    fn lib_etag(&self, src: &str) -> String {
        let mut m = self.lib_etags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        m.entry(src.to_string())
            .or_insert_with(|| {
                let hex: String = Sha256::digest(src.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                format!("\"{}\"", &hex[..32])
            })
            .clone()
    }

    fn handle(&self, method: &Method, headers: &HeaderMap, uri: &Uri) -> Out {
        if *method != Method::GET && *method != Method::HEAD {
            return reply(405, &[], b"");
        }
        // cross-origin requests are refused: an Origin, when sent, must be one of this server's own names
        if let Some(org) = header_str(headers, "origin") {
            let own = org.strip_prefix("http://").is_some_and(|h| self.host_ok(h, self.port.load(Ordering::Acquire)));
            if !own {
                return reply(403, &[], b"E_CROSS_ORIGIN");
            }
        }
        let Some((path, query)) = split_target(uri.path_and_query().map_or("/", |p| p.as_str())) else { return reply(400, &[], b"") };
        let Some(decoded) = percent_decode(&path) else { return reply(400, &[], b"") };
        let rel = decoded.trim_start_matches('/').to_string();
        if !rel.is_empty() && rel.split('/').any(|c| c == ".." || c.is_empty()) {
            return reply(400, &[], b"");
        }
        #[cfg(windows)]
        if rel.contains(['\\', ':']) {
            return reply(400, &[], b"");
        }
        let mut security: Vec<(&str, String)> = vec![
            ("Content-Security-Policy", self.csp()),
            ("Cross-Origin-Resource-Policy", "same-origin".into()),
            ("Referrer-Policy", "no-referrer".into()),
        ];
        if self.o.remote.is_some() {
            security.push(("Origin-Agent-Cluster", "?1".into()));
        }
        // the bare root is not a page and not a read
        if rel.is_empty() {
            return reply(404, &security, b"");
        }
        // a project whose mosio.json is missing or invalid answers every request with a clear 404; nothing is cached
        let Ok(m) = read_manifest(&self.o.dir) else {
            let mut h = security.clone();
            h.push(("X-Mosio-Error", "E_NOT_A_PROJECT".into()));
            return reply(404, &h, b"E_NOT_A_PROJECT: mosio.json is missing or invalid");
        };
        if let Some(lib) = rel.strip_prefix("_lib/") {
            let embedded = self.o.embedded_libs.get(lib);
            // an embedded library is served only to projects that declare it in "libraries"
            let first = lib.split('/').next().unwrap_or("");
            let declared = matches!(m.field("libraries"), Some(Value::Array(a)) if a.iter().any(|v| v.as_str() == Some(first)));
            if let (Some(src), true) = (embedded, declared) {
                return self.send_buffered(headers, src, &security);
            }
            let Some(lib_dir) = &self.o.lib_dir else { return reply(404, &security, b"") };
            let Some(file) = confined(lib_dir, lib) else { return reply(404, &security, b"") };
            return Out::file(file, &security, SendFileOpts::default());
        }
        // two scenes may share one document: `mosio_scene` names the one being previewed (its id seeds the page)
        let named = query_get(&query, "mosio_scene");
        let Some(Value::Array(scenes)) = m.field("scenes") else { return reply(500, &[], b"") };
        let src_is = |s: &Value| s.get("src").and_then(Value::as_str) == Some(rel.as_str());
        let scene = scenes
            .iter()
            .find(|s| src_is(s) && named.is_some() && s.get("id").and_then(Value::as_str) == named.as_deref())
            .or_else(|| scenes.iter().find(|s| src_is(s)));
        let declared = m.declared();
        if let Some(scene) = scene {
            let scene_id = scene.get("id").and_then(Value::as_str).unwrap_or("").to_string();
            let nonce = query_get(&query, "mosio_nonce").unwrap_or_default();
            let html = (|| -> Result<String, String> {
                let v = video_geometry(&m, query_get(&query, "mosio_video").as_deref())?;
                let timing = read_scene_timing(&self.o.dir, &scene_id)?;
                let abs = confined(&self.o.dir, &rel).ok_or_else(|| format!("ENOENT: no such file or directory, open '{rel}'"))?;
                let bytes = std::fs::read(&abs).map_err(|e| io_message(&e, "open", &abs))?;
                let doc = String::from_utf8_lossy(&bytes);
                let seed = scene_seed(m.field("seed"), &scene_id)?;
                inject_preview_scripts(
                    &doc,
                    &InjectOptions {
                        runtime_js: &self.o.runtime_js,
                        inspector_js: self.o.inspector_js.as_deref().map(String::as_str),
                        unidentified_js: self.o.unidentified_js.as_deref().map(String::as_str),
                        fps: v.fps,
                        seed,
                        width: v.width.as_ref(),
                        height: v.height.as_ref(),
                        timeout_ms: self.o.timeout.as_millis(),
                        nonce: &nonce,
                        timing: &timing,
                        tex_max: tex_max_param(query_get(&query, "mosio_texmax").as_deref()),
                    },
                )
            })();
            let html = match html {
                Ok(h) => h,
                Err(e) => return reply(400, &security, e.as_bytes()),
            };
            // start the proxies of the media this document mentions, so they are ready when the page asks for them
            if let Some(p) = &self.proxy {
                p.warm(&html, &declared);
            }
            let mut h = security.clone();
            h.push(("Content-Type", "text/html; charset=utf-8".into()));
            h.push(("Cache-Control", "no-store".into()));
            return reply(200, &h, html.as_bytes());
        }
        if !declared.contains(&rel) {
            {
                // bounded: the page is untrusted and can probe any number of distinct paths
                let mut b = self.blocked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if b.len() < 1000 {
                    b.push(rel.clone());
                }
            }
            if let Some(cb) = &self.on_blocked {
                // an observer must not turn the 404 into a 500
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| cb(&rel)));
            }
            let mut h = security.clone();
            h.push(("X-Mosio-Error", "E_UNDECLARED_READ".into()));
            return reply(404, &h, format!("E_UNDECLARED_READ: {rel}").as_bytes());
        }
        // the proxy when it is ready, else the original (never waited for); same URL, its own validators.
        // `mosio_original=1`: the original, for a browser that cannot decode the proxy (no AAC in an open-source Chromium)
        let original = query_get(&query, "mosio_original").is_some_and(|v| v == "1");
        if let Some(hit) = self.proxy.as_ref().filter(|_| !original).and_then(|p| p.lookup(&rel)) {
            let mut h = security.clone();
            h.push(("X-Mosio-Preview-Proxy", "1".into()));
            return Out::file(
                hit.file,
                &h,
                SendFileOpts {
                    open_range_cap: Some(OPEN_RANGE_CAP),
                    etag: Some(hit.etag),
                    mtime_s: Some(hit.mtime_s),
                    mime: Some(hit.mime),
                },
            );
        }
        let Some(file) = confined(&self.o.dir, &rel) else { return reply(404, &security, b"not found") };
        Out::file(file, &security, SendFileOpts { open_range_cap: Some(OPEN_RANGE_CAP), ..Default::default() })
    }

    /// Answer for in-memory content (an embedded library): same validators, `ETag` from the content hash.
    fn send_buffered(&self, req: &HeaderMap, body: &str, security: &[(&str, String)]) -> Out {
        let etag = self.lib_etag(body);
        let mut h: Vec<(&str, String)> = vec![
            ("Content-Type", "text/javascript; charset=utf-8".into()),
            ("Cache-Control", "no-cache".into()),
            ("X-Content-Type-Options", "nosniff".into()),
            ("ETag", etag.clone()),
        ];
        h.extend(security.iter().cloned());
        if header_str(req, "if-none-match").is_some_and(|inm| none_match(inm, &etag)) {
            return reply(304, &h, b"");
        }
        reply(200, &h, body.as_bytes())
    }
}

/// what a request resolved to: an answer, or a file to stream (validators and Range are the web layer's job)
enum Out {
    Resp(Response<Body>),
    File { path: PathBuf, headers: Vec<(String, String)>, opts: SendFileOpts },
}

impl Out {
    fn file(path: PathBuf, headers: &[(&str, String)], opts: SendFileOpts) -> Out {
        Out::File { path, headers: headers.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect(), opts }
    }
}

fn reply(status: u16, headers: &[(&str, String)], body: &[u8]) -> Out {
    Out::Resp(web::bytes(status, headers, body.to_vec()))
}

/// the axum entry: the blocking part (manifest, files, injection) runs off the async workers, files stream
async fn serve(State(inner): State<Arc<Inner>>, method: Method, headers: HeaderMap, uri: Uri) -> Response<Body> {
    let (m, h) = (method.clone(), headers.clone());
    let routed = web::blocking(move || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner.handle(&m, &h, &uri)))).await;
    match routed {
        Some(Ok(Out::Resp(r))) => r,
        Some(Ok(Out::File { path, headers: extra, opts })) => {
            let extra: Vec<(&str, String)> = extra.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
            web::send_file(&method, &headers, &path, &extra, &opts).await
        }
        _ => web::status(500),
    }
}

#[cfg(test)]
mod tests;
