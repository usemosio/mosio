//! Local asset origin (127.0.0.1, ephemeral port). Serves the project directory and the pinned
//! optional-library store under `/_lib/`. Which paths a page may read is decided by the CDP Fetch
//! policy (cdp.rs); this server only refuses path traversal and serves bytes (with HTTP Range,
//! which `<video>` needs). A per-path delay can be injected for fault fixtures (f1-slow-font).
//!
//! Resource limits: a fixed pool of `WORKERS` threads serves connections from a queue of `QUEUE`; when the queue
//! is full the accept thread answers 503 at once, so no load creates threads or unbounded memory. Requests are
//! GET/HEAD, the request head is capped (`MAX_HEAD` bytes, `MAX_HEADERS` lines), reads and writes time out,
//! and bodies are streamed from disk. This server only ever talks to the local Chromium it launched; the
//! persistent service will replace it with tower-http (see docs/adr/0001-core-concurrency.md).

use crate::lifecycle::LockRecover;
use anyhow::Result;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// Worker threads serving requests (Chromium opens ≤ 6 connections per origin and page).
pub const WORKERS: usize = 32;
/// Accepted connections waiting for a worker; beyond this a request gets 503.
pub const QUEUE: usize = 256;
/// Request line + headers, bytes.
pub const MAX_HEAD: u64 = 16 * 1024;
pub const MAX_HEADERS: usize = 64;
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Ports of the asset servers alive in this process: the browser may reach exactly these on loopback.
static ACTIVE_PORTS: Mutex<Vec<u16>> = Mutex::new(Vec::new());

pub fn active_ports() -> Vec<u16> {
    ACTIVE_PORTS.lock_or_recover().clone()
}

pub struct AssetServer {
    pub origin: String,
    port: u16,
    stop: Arc<AtomicBool>,
    accept: Option<std::thread::JoinHandle<()>>,
}

struct Roots {
    project: PathBuf,
    lib: PathBuf,
    delays: HashMap<String, u64>,
    /// render id -> artifact directory (frames NNNNNN.png), served at /_render/<id>/
    renders: HashMap<String, PathBuf>,
    /// the port this server listens on: the only Host it answers is `127.0.0.1:<port>` (or `localhost:<port>`)
    port: u16,
}

/// Mosio-authored adapter libraries compiled into the binary (part of the renderer fingerprint via render.rs).
pub const EMBEDDED_LIBS: &[(&str, &str)] = &[
    ("mosio-three@0.1.0/mosio-three.js", include_str!("adapters/mosio-three.js")),
    // the RoomEnvironment PMREM cube mosio-three uploads on the software GPU instead of recomputing it (scripts/3d-bake-room-env.mjs)
    ("mosio-three@0.1.0/room-env-pmrem.json", include_str!("adapters/room-env-pmrem.json")),
    // Mosio.camera, captions, counter, spring, safe zones and ease presets on a GSAP timeline: built from adapters/mosio.js
    // by scripts/build-mosio-lib.mjs. Built in (BUILTIN_LIB): a scene loads it without listing it in "libraries".
    ("mosio/mosio.min.js", include_str!("adapters/mosio.min.js")),
];

/// The `/_lib/<name>/` the engine serves to every scene without a `libraries` entry: its own scene primitives
/// (`/_lib/mosio/mosio.min.js`). Part of the engine like the runtime, so it carries no version a project could pin.
pub const BUILTIN_LIB: &str = "mosio";

fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel.trim_start_matches('/'));
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(root.join(rel))
}

/// Open a file to serve without following links: O_NOFOLLOW on the last component, then the canonical path must stay
/// below the canonical root (no symlinked directory on the way), and it must be a regular file. A renderer or a
/// script can plant symlinks inside the project; they are never served.
#[cfg(windows)]
fn open_served(root: &Path, file: &Path) -> Option<std::fs::File> {
    // FILE_FLAG_OPEN_REPARSE_POINT: a final symlink or junction is opened as itself and refused; the final path of the
    // handle (no second lookup) must stay below the canonical root
    let f = crate::platform::windows::open_nofollow_read(file).ok()?;
    if !f.metadata().ok()?.file_type().is_file() {
        return None;
    }
    let real = crate::platform::windows::path_of(&f).ok()?;
    real.starts_with(root.canonicalize().ok()?).then_some(f)
}

#[cfg(unix)]
fn open_served(root: &Path, file: &Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC).open(file).ok()?;
    if !f.metadata().ok()?.file_type().is_file() {
        return None;
    }
    // the path of the file actually opened, not a second lookup of `file` that a concurrent swap could change
    let real = crate::unixfd::path_of(&f).ok()?;
    real.starts_with(root.canonicalize().ok()?).then_some(f)
}

/// Project paths that are never served: Mosio's own state (cache, revisions, render jobs) under `.mosio/`, version
/// control metadata and `.env*` files.
fn private_project_path(path: &str) -> bool {
    path.split('/').any(|c| crate::safefs::control_name(c) || c.to_ascii_lowercase().starts_with(".env"))
}

fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "gif" => "image/gif",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "webm" => "video/webm",
        "mp4" => "video/mp4",
        "wav" => "audio/wav",
        "mp3" => "audio/mpeg",
        "glb" => "model/gltf-binary",
        "gltf" => "model/gltf+json",
        "bin" => "application/octet-stream",
        "wasm" => "application/wasm",
        "hdr" => "image/vnd.radiance",
        "exr" => "image/x-exr",
        "ktx2" => "image/ktx2",
        _ => "application/octet-stream",
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 3 <= b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `Range: bytes=a-b` (or `a-`) → (start, optional inclusive end). Reversed ranges are ignored (served whole).
fn parse_range(header_line: &str) -> Option<(u64, Option<u64>)> {
    let lower = header_line.to_ascii_lowercase();
    let spec = lower.strip_prefix("range:")?.trim().strip_prefix("bytes=")?;
    let (a, b) = spec.split_once('-').unwrap_or((spec, ""));
    let a = a.trim().parse::<u64>().ok()?;
    let b = b.trim().parse::<u64>().ok();
    b.is_none_or(|b| b >= a).then_some((a, b))
}

/// A parsed request head.
struct Head {
    line: String,
    range: Option<(u64, Option<u64>)>,
    host: Option<String>,
}

/// Whether a request is addressed to this server by its loopback name. A web page in the user's own browser that
/// re-points its domain at 127.0.0.1 (DNS rebinding) sends its own name as Host, so it is refused (421) and cannot
/// read the project while a render runs.
fn host_ok(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| {
        let h = h.trim().to_ascii_lowercase();
        h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}")
    })
}

/// Read the request line and headers within the size limits. `Err(status)` = answer with that status.
fn read_head(r: &mut impl BufRead) -> std::result::Result<Head, &'static str> {
    let mut limited = r.take(MAX_HEAD);
    let mut line = String::new();
    match limited.read_line(&mut line) {
        Ok(0) | Err(_) => return Err("400 Bad Request"),
        Ok(_) if !line.ends_with('\n') => return Err("431 Request Header Fields Too Large"),
        Ok(_) => {}
    }
    let (mut range, mut host) = (None, None);
    for n in 0.. {
        let mut h = String::new();
        match limited.read_line(&mut h) {
            Ok(0) if limited.limit() == 0 => return Err("431 Request Header Fields Too Large"),
            Ok(0) | Err(_) => return Err("400 Bad Request"),
            Ok(_) if !h.ends_with('\n') => return Err("431 Request Header Fields Too Large"),
            Ok(_) => {}
        }
        if h == "\r\n" || h == "\n" {
            break;
        }
        if n >= MAX_HEADERS {
            return Err("431 Request Header Fields Too Large");
        }
        if let Some(x) = parse_range(&h) {
            range = Some(x);
        }
        if let Some((k, v)) = h.split_once(':')
            && k.eq_ignore_ascii_case("host")
        {
            if host.is_some() {
                return Err("400 Bad Request");
            }
            host = Some(v.trim().to_string());
        }
    }
    Ok(Head { line, range, host })
}

fn status_only(s: &mut TcpStream, status: &str) -> Result<()> {
    s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes())?;
    Ok(())
}

fn handle(mut s: TcpStream, roots: &Roots, stop: &AtomicBool) -> Result<()> {
    s.set_read_timeout(Some(READ_TIMEOUT))?;
    s.set_write_timeout(Some(WRITE_TIMEOUT))?;
    let mut r = BufReader::new(s.try_clone()?);
    let Head { line, range, host } = match read_head(&mut r) {
        Ok(h) => h,
        Err(status) => return status_only(&mut s, status),
    };
    if !host_ok(host.as_deref(), roots.port) {
        return status_only(&mut s, "421 Misdirected Request");
    }
    let mut parts = line.split_whitespace();
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or("/"));
    if method != "GET" && method != "HEAD" {
        return status_only(&mut s, "405 Method Not Allowed");
    }
    let path = percent_decode(target.split(['?', '#']).next().unwrap_or("/"));
    if let Some(ms) = roots.delays.get(&path) {
        // injected delay (fault fixtures), interruptible by shutdown
        let until = std::time::Instant::now() + Duration::from_millis(*ms);
        while std::time::Instant::now() < until {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    if let Some(rest) = path.strip_prefix("/_lib/")
        && let Some((_, body)) = EMBEDDED_LIBS.iter().find(|(p, _)| *p == rest)
    {
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/javascript; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            body.len()
        );
        s.write_all(head.as_bytes())?;
        if method != "HEAD" {
            s.write_all(body.as_bytes())?;
        }
        return Ok(());
    }
    let target = if let Some(rest) = path.strip_prefix("/_lib/") {
        safe_join(&roots.lib, rest).map(|f| (roots.lib.clone(), f))
    } else if let Some(rest) = path.strip_prefix("/_render/") {
        let (id, f) = rest.split_once('/').unwrap_or((rest, ""));
        roots.renders.get(id).and_then(|d| safe_join(d, f).map(|f| (d.clone(), f)))
    } else if private_project_path(&path) {
        None
    } else {
        safe_join(&roots.project, &path).map(|f| (roots.project.clone(), f))
    };
    let Some((file, mut f)) = target.and_then(|(root, file)| open_served(&root, &file).map(|f| (file, f))) else {
        return status_only(&mut s, "404 Not Found");
    };
    let len = f.metadata()?.len();
    let (status, start, end) = match range {
        Some((a, b)) if a < len => ("206 Partial Content", a, b.unwrap_or(len - 1).min(len - 1)),
        _ => ("200 OK", 0, len.saturating_sub(1)),
    };
    let n = if len == 0 { 0 } else { end - start + 1 };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {n}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n",
        mime(&file)
    );
    if status.starts_with("206") {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{len}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    if method != "HEAD" && n > 0 {
        f.seek(SeekFrom::Start(start))?;
        std::io::copy(&mut f.take(n), &mut s)?;
    }
    Ok(())
}

impl AssetServer {
    pub fn start(project: &Path, lib: &Path, delays: HashMap<String, u64>, renders: &HashMap<String, PathBuf>) -> Result<AssetServer> {
        // a declared library that is not installed would only show up in the page as a failed import
        crate::libstore::require(project, lib)?;
        let l = TcpListener::bind("127.0.0.1:0")?;
        let port = l.local_addr()?.port();
        let origin = format!("http://127.0.0.1:{port}");
        let stop = Arc::new(AtomicBool::new(false));
        let roots = Arc::new(Roots { project: project.canonicalize()?, lib: lib.to_path_buf(), delays, renders: renders.clone(), port });
        let (tx, rx) = mpsc::sync_channel::<TcpStream>(QUEUE);
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..WORKERS {
            let (rx, roots, stop) = (rx.clone(), roots.clone(), stop.clone());
            std::thread::Builder::new().name(format!("mosio-asset-{i}")).spawn(move || {
                loop {
                    // the lock is held only while waiting for the next connection
                    let next = rx.lock_or_recover().recv();
                    let Ok(c) = next else { break };
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = handle(c, &roots, &stop);
                }
            })?;
        }
        let st = stop.clone();
        let accept = std::thread::Builder::new().name("mosio-asset-accept".into()).spawn(move || {
            for conn in l.incoming() {
                if st.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(c) = conn else { continue };
                if let Err(mpsc::TrySendError::Full(mut c)) = tx.try_send(c) {
                    // overloaded: answer instead of queueing without bound
                    let _ = c.set_write_timeout(Some(Duration::from_millis(200)));
                    let _ = status_only(&mut c, "503 Service Unavailable");
                }
            }
            // dropping `tx` lets idle workers exit
        })?;
        ACTIVE_PORTS.lock_or_recover().push(port);
        Ok(AssetServer { origin, port, stop, accept: Some(accept) })
    }
}

impl Drop for AssetServer {
    fn drop(&mut self) {
        {
            let mut ports = ACTIVE_PORTS.lock_or_recover();
            if let Some(i) = ports.iter().position(|p| *p == self.port) {
                ports.remove(i);
            }
        }
        self.stop.store(true, Ordering::Relaxed);
        // wake the accept loop, then wait for it; workers finish their current request (bounded by the timeouts)
        let _ = TcpStream::connect(self.origin.trim_start_matches("http://"));
        if let Some(h) = self.accept.take() {
            let _ = h.join();
        }
    }
}

/// Held by the tests that count process threads, and by every test that starts many (see `sync`'s tests).
#[cfg(test)]
pub(crate) static THREAD_GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    /// The baked RoomEnvironment cube (mosio-three uploads it on the software GPU) is keyed to one three revision and one
    /// Chromium major. A pin bump must re-bake it (scripts/3d-bake-room-env.mjs), or the adapter silently falls back to the
    /// slower live path: this test is the reminder.
    #[test]
    fn baked_room_env_matches_the_pinned_toolchain() {
        let baked: serde_json::Value = serde_json::from_str(include_str!("adapters/room-env-pmrem.json")).unwrap();
        let lock: serde_json::Value = serde_json::from_str(include_str!("../../../toolchain.lock.json")).unwrap();
        let chrome = lock["chrome_headless_shell"]["version"].as_str().unwrap();
        assert_eq!(baked["meta"]["chrome"].as_str().unwrap(), chrome.split('.').next().unwrap(), "re-bake: scripts/3d-bake-room-env.mjs");
        let three = lock["libraries"]["three"]["version"].as_str().unwrap();
        assert_eq!(baked["meta"]["three"].as_str().unwrap(), three.split('.').nth(1).unwrap(), "re-bake for three {three}");
        assert!(baked["data"].as_str().is_some_and(|d| d.len() > 1000));
    }

    /// The served `/_lib/mosio/mosio.min.js` is built from adapters/mosio.js: its banner names the source's sha256, so an
    /// edit to the source without `node scripts/build-mosio-lib.mjs` fails here instead of shipping the old build.
    #[test]
    fn mosio_lib_min_is_built_from_the_current_source() {
        use sha2::{Digest, Sha256};
        let src = include_str!("adapters/mosio.js");
        let sha: String = Sha256::digest(src.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        let (_, min) = EMBEDDED_LIBS.iter().find(|(p, _)| *p == "mosio/mosio.min.js").expect("served");
        let banner = min.lines().next().unwrap_or_default();
        assert!(banner.contains(&format!("src sha256 {sha}")), "rebuild: node scripts/build-mosio-lib.mjs ({banner})");
        let version = src.split("const VERSION = \"").nth(1).and_then(|r| r.split('"').next()).unwrap();
        assert!(banner.starts_with(&format!("/*! mosio {version} ")), "{banner}");
        assert!(EMBEDDED_LIBS.iter().any(|(p, _)| p.split('/').next() == Some(BUILTIN_LIB)));
    }

    #[test]
    fn range_header_is_parsed_and_reversed_ranges_rejected() {
        assert_eq!(parse_range("Range: bytes=100-199\r\n"), Some((100, Some(199))));
        assert_eq!(parse_range("range: bytes=5-"), Some((5, None)));
        assert_eq!(parse_range("Range: bytes=100-50"), None);
        assert_eq!(parse_range("Accept: */*"), None);
    }

    #[test]
    fn traversal_is_refused() {
        let root = Path::new("/srv/p");
        assert_eq!(safe_join(root, "/assets/a.png"), Some(PathBuf::from("/srv/p/assets/a.png")));
        assert_eq!(safe_join(root, "/../etc/passwd"), None);
        assert_eq!(safe_join(root, "/assets/./a.png"), Some(PathBuf::from("/srv/p/assets/a.png")));
    }

    /// `req` sent as is, with `Host: 127.0.0.1:<port>` added after the request line when it names no Host
    fn get(origin: &str, req: &[u8]) -> String {
        let addr = origin.trim_start_matches("http://");
        let mut c = TcpStream::connect(addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let text = String::from_utf8_lossy(req);
        let req = match text.split_once("\r\n") {
            Some((first, rest)) if !text.to_ascii_lowercase().contains("\r\nhost:") => format!("{first}\r\nHost: {addr}\r\n{rest}"),
            _ => text.into_owned(),
        };
        c.write_all(req.as_bytes()).unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        out
    }

    /// server tests measure thread counts: run them one at a time
    static SERIAL: Mutex<()> = Mutex::new(());

    fn fixture() -> (PathBuf, AssetServer) {
        let dir = std::env::temp_dir().join(format!("mosio-srv-test-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"0123456789").unwrap();
        let srv = AssetServer::start(&dir, &dir, HashMap::new(), &HashMap::new()).unwrap();
        (dir, srv)
    }

    #[test]
    fn only_its_own_loopback_host_is_answered() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, srv) = fixture();
        let port = srv.origin.rsplit(':').next().unwrap().to_string();
        let ask = |host: &str| get(&srv.origin, format!("GET /a.txt HTTP/1.1\r\n{host}\r\nConnection: close\r\n\r\n").as_bytes());
        assert!(ask(&format!("Host: 127.0.0.1:{port}")).starts_with("HTTP/1.1 200"));
        assert!(ask(&format!("host: LOCALHOST:{port}")).starts_with("HTTP/1.1 200"));
        // a rebound public name, another port, no port, two Host lines: refused before any file is looked at
        for bad in [format!("Host: attacker.example:{port}"), "Host: 127.0.0.1:1".into(), "Host: 127.0.0.1".into()] {
            assert!(ask(&bad).starts_with("HTTP/1.1 421"), "{bad}");
        }
        let two = format!("Host: 127.0.0.1:{port}\r\nHost: attacker.example:{port}");
        assert!(ask(&two).starts_with("HTTP/1.1 400"));
        let mut c = TcpStream::connect(srv.origin.trim_start_matches("http://")).unwrap();
        c.write_all(b"GET /a.txt HTTP/1.0\r\n\r\n").unwrap();
        let mut out = String::new();
        let _ = c.read_to_string(&mut out);
        assert!(out.starts_with("HTTP/1.1 421"), "{out}");
        drop(srv);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn serves_ranges_and_rejects_bad_requests() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, srv) = fixture();
        let ok = get(&srv.origin, b"GET /a.txt HTTP/1.1\r\nRange: bytes=2-4\r\n\r\n");
        assert!(ok.starts_with("HTTP/1.1 206") && ok.ends_with("234"), "{ok}");
        assert!(get(&srv.origin, b"POST /a.txt HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 405"));
        assert!(get(&srv.origin, b"GET /../x HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        let huge = format!("GET /a.txt HTTP/1.1\r\nX: {}\r\n\r\n", "y".repeat(20_000));
        assert!(get(&srv.origin, huge.as_bytes()).starts_with("HTTP/1.1 431"));
        let many = format!("GET /a.txt HTTP/1.1\r\n{}\r\n", "X: 1\r\n".repeat(MAX_HEADERS + 1));
        assert!(get(&srv.origin, many.as_bytes()).starts_with("HTTP/1.1 431"));
        drop(srv);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)] // plants a symlink, FIFO or Unix mode
    #[test]
    fn symlinks_and_mosio_state_are_never_served() {
        use std::os::unix::fs::symlink;
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, srv) = fixture();
        let outside = std::env::temp_dir().join(format!("mosio-srv-outside-{}", std::process::id()));
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), b"host secret").unwrap();
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::create_dir_all(dir.join(".mosio/renders/r/k/out")).unwrap();
        symlink(outside.join("secret.txt"), dir.join("assets/leak.png")).unwrap();
        symlink(&outside, dir.join("assets/dirlink")).unwrap();
        symlink(outside.join("secret.txt"), dir.join(".mosio/renders/r/k/out/leak")).unwrap();
        std::fs::write(dir.join(".mosio/renders/r/k/out/plain.png"), b"renderer leftover").unwrap();
        let fifo = std::ffi::CString::new(dir.join("assets/fifo.png").to_str().unwrap()).unwrap();
        // SAFETY: valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0);
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/config"), b"secret").unwrap();
        std::fs::write(dir.join(".env.local"), b"secret").unwrap();
        let t0 = std::time::Instant::now();
        for p in [
            "/assets/leak.png",
            "/assets/dirlink/secret.txt",
            "/.mosio/renders/r/k/out/leak",
            "/.mosio/renders/r/k/out/plain.png",
            "/assets/%2e%2e/x",
            "/assets/fifo.png",
            "/.git/config",
            "/.env.local",
        ] {
            let r = get(&srv.origin, format!("GET {p} HTTP/1.1\r\n\r\n").as_bytes());
            assert!(r.starts_with("HTTP/1.1 404") && !r.contains("secret"), "{p}: {r}");
        }
        assert!(t0.elapsed() < Duration::from_secs(5), "a FIFO must not block the worker");
        assert!(get(&srv.origin, b"GET /a.txt HTTP/1.1\r\n\r\n").ends_with("0123456789"));
        drop(srv);
        std::fs::remove_dir_all(dir).unwrap();
        std::fs::remove_dir_all(outside).unwrap();
    }

    /// Counts threads through /proc/self/status (Linux); the server code under test is the same on macOS.
    #[test]
    #[cfg(target_os = "linux")]
    fn idle_connections_do_not_create_threads() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // no test that starts worker threads (the sync tests: upload pools, `remote serve`) runs while threads are counted
        let _gate = THREAD_GATE.lock().unwrap_or_else(|e| e.into_inner());
        let (dir, srv) = fixture();
        let threads = || -> usize {
            std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("Threads:")).unwrap()[8..]
                .trim()
                .parse()
                .unwrap()
        };
        let before = threads();
        // more silent connections than workers: they occupy workers and the queue, never new threads
        let idle: Vec<TcpStream> =
            (0..WORKERS * 2).map(|_| TcpStream::connect(srv.origin.trim_start_matches("http://")).unwrap()).collect();
        std::thread::sleep(Duration::from_millis(300));
        // the old thread-per-connection server would add one thread per idle connection (2 x WORKERS); allow for the
        // runtime and blocking-pool threads of the Studio host tests running in parallel
        assert!(threads() < before + WORKERS + WORKERS / 2, "thread count grew from {before} to {}", threads());
        drop(idle);
        // a real request is still served once the idle ones are gone
        assert!(get(&srv.origin, b"GET /a.txt HTTP/1.1\r\n\r\n").ends_with("0123456789"));
        drop(srv);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn percent_escapes_are_decoded() {
        assert_eq!(percent_decode("/assets/my%20file.png"), "/assets/my file.png");
        assert_eq!(percent_decode("/bad%zz"), "/bad%zz");
    }
}
