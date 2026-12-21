use super::*;
use crate::studio_host::iface::HandlerCtx;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicUsize, Ordering};

struct FakeEngine {
    commits: Arc<AtomicUsize>,
}

impl Engine for FakeEngine {
    fn capabilities(&self) -> Value {
        let f = json!({"supported": true});
        json!({"protocol_version": 2, "features": {"project.snapshot": f, "preview.frame": f, "revisions.commit": f}})
    }
    fn handle(&self, method: &str, params: Value, ctx: &HandlerCtx) -> Option<Result<Value, RpcError>> {
        match method {
            "project.list" => Some(Ok(json!([{"project_id": "p", "name": "P"}]))),
            "revisions.commit" => {
                let n = self.commits.fetch_add(1, Ordering::SeqCst) + 1;
                Some(Ok(json!({"n": n, "message": params["message"], "key": ctx.idempotency_key})))
            }
            "preview.frame" => {
                let end = Instant::now() + Duration::from_secs(5);
                while Instant::now() < end {
                    if ctx.cancel.load(Ordering::Relaxed) {
                        return Some(Err(RpcError::new("E_CANCELLED", "stopped")));
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Some(Ok(json!({})))
            }
            _ => None,
        }
    }
}

type UrlsAndEmit = (Arc<dyn BridgeUrls>, Emit);

struct Rig {
    bridge: Bridge,
    urls: Arc<dyn BridgeUrls>,
    emit: Emit,
    commits: Arc<AtomicUsize>,
    dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("runtime.js"), "//rt").unwrap();
    let proj = dir.path().join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    let commits = Arc::new(AtomicUsize::new(0));
    let slot: Arc<Mutex<Option<UrlsAndEmit>>> = Arc::new(Mutex::new(None));
    let (s2, c2) = (slot.clone(), commits.clone());
    let bridge = start(
        BridgeOptions {
            project: proj,
            runtime_js_path: dir.path().join("runtime.js"),
            lib_dir: None,
            allowed_origins: vec!["http://studio.test".into()],
            timeout: None,
            token: Some("t0k".into()),
            remote: None,
        },
        Box::new(move |u, e| {
            *s2.lock().unwrap() = Some((u, e));
            Arc::new(FakeEngine { commits: c2 })
        }),
    )
    .unwrap();
    let (urls, emit) = slot.lock().unwrap().take().unwrap();
    Rig { bridge, urls, emit, commits, dir }
}

fn port(b: &Bridge) -> u16 {
    b.url.rsplit(':').next().unwrap().parse().unwrap()
}

/// one request with `Connection: close`: (status, lowercased headers, body)
fn http(port: u16, host: &str, req_line: &str, extra: &[&str]) -> (u16, Vec<(String, String)>, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut req = format!("{req_line} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for e in extra {
        req.push_str(e);
        req.push_str("\r\n");
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    let at = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&all[..at]).to_string();
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string())).collect();
    (status, headers, all[at + 4..].to_vec())
}

fn hv<'a>(h: &'a [(String, String)], k: &str) -> Option<&'a str> {
    h.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

struct Ws {
    s: TcpStream,
    buf: Vec<u8>,
}

/// websocket client by hand: handshake, masked text frames out, text frames in
fn ws_connect(port: u16, token: &str, origin: Option<&str>) -> Result<Ws, u16> {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut req = format!(
        "GET /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: mosio.v1, mosio.token.{token}\r\n"
    );
    if let Some(o) = origin {
        req.push_str(&format!("Origin: {o}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap_or(0) == 0 {
            break;
        }
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
    let status: u16 = head.split(' ').nth(1).and_then(|x| x.parse().ok()).unwrap_or(0);
    if status != 101 {
        return Err(status);
    }
    assert!(head.contains("sec-websocket-protocol: mosio.v1"), "{head}");
    assert!(head.contains("s3pplmbitxaq9kygzzhzrbk+xoo="), "{head}");
    Ok(Ws { s, buf: Vec::new() })
}

impl Ws {
    fn send(&mut self, v: Value) {
        let p = v.to_string().into_bytes();
        let mut f = vec![0x81u8];
        if p.len() < 126 {
            f.push(0x80 | p.len() as u8);
        } else {
            f.push(0x80 | 126);
            f.extend_from_slice(&(p.len() as u16).to_be_bytes());
        }
        f.extend_from_slice(&[1, 2, 3, 4]);
        f.extend(p.iter().enumerate().map(|(i, b)| b ^ [1u8, 2, 3, 4][i % 4]));
        self.s.write_all(&f).unwrap();
    }
    fn recv(&mut self) -> Value {
        let need = |n: usize, me: &mut Self| {
            while me.buf.len() < n {
                let mut c = [0u8; 4096];
                let k = me.s.read(&mut c).expect("ws read");
                assert!(k > 0, "ws closed");
                me.buf.extend_from_slice(&c[..k]);
            }
        };
        need(2, self);
        let mut len = (self.buf[1] & 0x7f) as usize;
        let mut off = 2;
        if len == 126 {
            need(4, self);
            len = u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
            off = 4;
        }
        need(off + len, self);
        let text = String::from_utf8(self.buf[off..off + len].to_vec()).unwrap();
        self.buf.drain(..off + len);
        serde_json::from_str(&text).unwrap()
    }
    fn hello(&mut self, resume: Option<(&str, u64)>) -> Value {
        let mut p = json!({"protocol": {"min": 2, "max": 2}, "client": {"name": "t", "version": "1"}});
        if let Some((s, l)) = resume {
            p["resume"] = json!({"session_id": s, "last_seq": l});
        }
        self.send(json!({"v": 2, "id": "hello", "method": "session.hello", "params": p}));
        self.recv()
    }
}

#[test]
fn auth_host_and_cors() {
    let r = rig();
    let p = port(&r.bridge);
    let host = format!("127.0.0.1:{p}");
    assert_eq!(http(p, "evil.test", "GET /health", &[]).0, 421);
    assert_eq!(http(p, &format!("localhost:{p}"), "GET /health", &[]).0, 200);
    let (st, h, body) = http(p, &host, "GET /health", &["Origin: http://studio.test"]);
    assert_eq!((st, body.as_slice()), (200, b"{\"ok\":true}".as_slice()));
    assert_eq!(hv(&h, "access-control-allow-origin"), Some("http://studio.test"));
    let (_, h, _) = http(p, &host, "GET /health", &["Origin: http://other.test"]);
    assert_eq!(hv(&h, "access-control-allow-origin"), None);
    assert_eq!(http(p, &host, "GET //x", &[]).0, 400);
    assert_eq!(http(p, &host, "GET /nope", &[]).0, 404);
    assert!(matches!(ws_connect(p, "wrong", None), Err(401)));
    assert!(matches!(ws_connect(p, "t0k", Some("http://other.test")), Err(401)));
    assert!(ws_connect(p, "t0k", Some("http://studio.test")).is_ok());
}

#[test]
fn rpc_hello_request_cancel_idempotency_resume() {
    let r = rig();
    let p = port(&r.bridge);
    let mut c = ws_connect(p, "t0k", None).unwrap();
    // a request before hello is refused
    c.send(json!({"v": 2, "id": "x0", "method": "project.list", "params": {}}));
    assert_eq!(c.recv()["error"]["code"], "E_BAD_REQUEST");
    let h = c.hello(None);
    assert_eq!(h["result"]["protocol"], 2);
    assert_eq!(h["result"]["resumed"], false);
    assert_eq!(h["result"]["last_seq"], 0);
    let sid = h["result"]["session_id"].as_str().unwrap().to_string();
    assert!(h["result"]["capabilities"]["features"]["project.snapshot"]["supported"].as_bool().unwrap());

    c.send(json!({"v": 2, "id": "r1", "method": "project.list", "params": {}}));
    let a = c.recv();
    assert_eq!((a["id"].as_str(), a["ok"].as_bool(), a["result"][0]["name"].as_str()), (Some("r1"), Some(true), Some("P")));
    c.send(json!({"v": 2, "id": "r2", "method": "nope.nothing", "params": {}}));
    assert_eq!(c.recv()["error"]["code"], "E_UNKNOWN_METHOD");
    c.send(json!({"v": 2, "id": "r3", "method": "notes.list", "params": {"project_id": "p"}}));
    let u = c.recv();
    assert_eq!((u["error"]["code"].as_str(), u["error"]["details"]["feature"].as_str()), (Some("E_UNSUPPORTED"), Some("notes.read")));
    c.send(json!({"v": 2, "id": "r4", "method": "project.snapshot", "params": {}}));
    assert_eq!(c.recv()["error"]["code"], "E_BAD_REQUEST");
    c.send(json!({"v": 2, "id": "r5", "method": "project.list", "params": {}, "bogus": 1}));
    assert_eq!(c.recv()["error"]["message"], "malformed request envelope");

    // cancel: the handler spins until its flag is raised
    c.send(json!({"v": 2, "id": "slow", "method": "preview.frame", "params": {"project_id": "p", "scene_id": "s", "frame": 1}}));
    c.send(json!({"v": 2, "id": "slow2", "method": "preview.frame", "params": {"project_id": "p", "scene_id": "s", "frame": 1}, "timeout_ms": 50}));
    let t = c.recv();
    assert_eq!(
        (t["id"].as_str(), t["error"]["code"].as_str(), t["error"]["retryable"].as_bool()),
        (Some("slow2"), Some("E_TIMEOUT"), Some(true))
    );
    c.send(json!({"v": 2, "cancel": "slow"}));
    let x = c.recv();
    assert_eq!((x["id"].as_str(), x["error"]["code"].as_str()), (Some("slow"), Some("E_CANCELLED")));

    // idempotent mutation: the second call returns the first outcome without running again
    let commit = |id: &str, msg: &str, key: &str| json!({"v": 2, "id": id, "method": "revisions.commit", "params": {"project_id": "p", "message": msg}, "idempotency_key": key});
    c.send(commit("m1", "one", "key-12345"));
    let m1 = c.recv();
    c.send(commit("m2", "one", "key-12345"));
    let m2 = c.recv();
    assert_eq!(m1["result"], m2["result"]);
    assert_eq!(m1["result"]["n"], 1);
    assert_eq!(r.commits.load(Ordering::SeqCst), 1);
    c.send(commit("m3", "other", "key-12345"));
    assert_eq!(c.recv()["error"]["code"], "E_BAD_REQUEST");
    assert_eq!(r.commits.load(Ordering::SeqCst), 1);

    // events are sequenced; a client that reconnects with its last seq gets the rest after the hello reply
    (r.emit)(json!({"type": "session.resynced", "reason": "a"}));
    (r.emit)(json!({"type": "session.resynced", "reason": "b"}));
    let e1 = c.recv();
    assert_eq!((e1["seq"].as_u64(), e1["event"]["reason"].as_str()), (Some(1), Some("a")));
    assert_eq!(c.recv()["seq"], 2);
    drop(c);
    std::thread::sleep(Duration::from_millis(100));
    (r.emit)(json!({"type": "session.resynced", "reason": "c"}));
    let mut c2 = ws_connect(p, "t0k", None).unwrap();
    let h2 = c2.hello(Some((&sid, 1)));
    assert_eq!(
        (h2["result"]["resumed"].as_bool(), h2["result"]["session_id"].as_str(), h2["result"]["last_seq"].as_u64()),
        (Some(true), Some(sid.as_str()), Some(1))
    );
    let (e2, e3) = (c2.recv(), c2.recv());
    assert_eq!((e2["seq"].as_u64(), e3["seq"].as_u64(), e3["event"]["reason"].as_str()), (Some(2), Some(3), Some("c")));
    // an unknown session starts fresh
    let mut c3 = ws_connect(p, "t0k", None).unwrap();
    assert_eq!(c3.hello(Some(("s-unknown", 0)))["result"]["resumed"], false);
}

#[test]
fn files_range_etag_media_stills() {
    let r = rig();
    let p = port(&r.bridge);
    let host = format!("127.0.0.1:{p}");
    let f = r.dir.path().join("out.txt");
    std::fs::write(&f, b"0123456789").unwrap();
    let url = r.urls.file_url(&f, None);
    assert!(url.starts_with(&format!("http://127.0.0.1:{p}/files/")) && url.ends_with(".txt"), "{url}");
    assert_eq!(r.urls.file_url(&f, None), url, "the same file keeps its URL");
    let path = url.strip_prefix(&format!("http://127.0.0.1:{p}")).unwrap().to_string();
    let (st, h, body) = http(p, &host, &format!("GET {path}"), &["Origin: http://studio.test"]);
    assert_eq!((st, body.as_slice()), (200, b"0123456789".as_slice()));
    assert_eq!(hv(&h, "cross-origin-resource-policy"), Some("cross-origin"));
    assert_eq!(hv(&h, "access-control-allow-origin"), Some("http://studio.test"));
    let etag = hv(&h, "etag").unwrap().to_string();
    let (st, h, body) = http(p, &host, &format!("GET {path}"), &["Range: bytes=2-5"]);
    assert_eq!((st, body.as_slice(), hv(&h, "content-range")), (206, b"2345".as_slice(), Some("bytes 2-5/10")));
    let (st, _, body) = http(p, &host, &format!("GET {path}"), &[&format!("If-None-Match: {etag}")]);
    assert_eq!((st, body.len()), (304, 0));
    let (_, h, _) = http(p, &host, &format!("GET {path}?download=a%20b/c.mp4"), &[]);
    assert_eq!(hv(&h, "content-disposition"), Some("attachment; filename=\"a b_c.mp4\""));
    assert_eq!(http(p, &host, "GET /files/00000000-0000-0000-0000-000000000000.txt", &[]).0, 404);
    // expired entries are gone
    let g = r.dir.path().join("gone.png");
    std::fs::write(&g, b"x").unwrap();
    let gu = r.urls.file_url(&g, Some(Duration::from_millis(1)));
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(http(p, &host, &format!("GET {}", gu.strip_prefix(&r.bridge.url).unwrap()), &[]).0, 404);

    // content-addressed stills
    let still = r.dir.path().join("s.jpg");
    std::fs::write(&still, b"jpegbytes").unwrap();
    let hash = "0123456789abcdef0123456789abcdef";
    let su = r.urls.stable_file_url(&still, hash, "jpg", None);
    let (st, h, body) = http(p, &host, &format!("GET {}", su.strip_prefix(&r.bridge.url).unwrap()), &[]);
    assert_eq!((st, body.as_slice()), (200, b"jpegbytes".as_slice()));
    assert_eq!(hv(&h, "cache-control"), Some("private, max-age=31536000, immutable"));
    assert_eq!(http(p, &host, "GET /stills/ffffffffffffffffffffffffffffffff.jpg", &[]).0, 404);

    // declared media only
    let proj = r.dir.path().join("proj");
    std::fs::write(proj.join("mosio.json"), r#"{"assets":["a b.wav",{"path":"v.mp4"},"notes.txt"]}"#).unwrap();
    std::fs::write(proj.join("a b.wav"), b"RIFF").unwrap();
    std::fs::write(proj.join("secret.wav"), b"no").unwrap();
    std::fs::write(proj.join("notes.txt"), b"t").unwrap();
    let mu = r.urls.media_url(&proj, "a b.wav");
    assert!(mu.ends_with("/a%20b.wav"), "{mu}");
    let mpath = mu.strip_prefix(&r.bridge.url).unwrap().to_string();
    let (st, h, body) = http(p, &host, &format!("GET {mpath}"), &["Origin: http://studio.test"]);
    assert_eq!((st, body.as_slice()), (200, b"RIFF".as_slice()));
    assert_eq!(hv(&h, "access-control-allow-origin"), Some("http://studio.test"));
    let tokpath = mpath.rsplit_once('/').unwrap().0.to_string();
    let (st, h, _) = http(p, &host, &format!("GET {tokpath}/secret.wav"), &[]);
    assert_eq!((st, hv(&h, "x-mosio-error")), (404, Some("E_UNDECLARED_READ")));
    assert_eq!(http(p, &host, &format!("GET {tokpath}/notes.txt"), &[]).0, 404);
    assert_eq!(http(p, &host, &format!("GET {tokpath}/..%2Fx.wav"), &[]).0, 404);
    assert_eq!(http(p, &host, "GET /media/00000000000000000000000000000000/a.wav", &[]).0, 404);
    assert_eq!(r.urls.media_url(&proj, "v.mp4").split('/').nth(4), mpath.split('/').nth(2));
}

#[test]
fn close_stops_everything() {
    let mut r = rig();
    let p = port(&r.bridge);
    let mut c = ws_connect(p, "t0k", None).unwrap();
    c.hello(None);
    r.bridge.close();
    // the socket is closed by the server
    let mut b = [0u8; 16];
    let n = c.s.read(&mut b).unwrap_or(0);
    assert!(n == 0 || b[0] == 0x88, "close frame or EOF");
    // the listener's task ends asynchronously after close(): give it up to 2 s to stop accepting
    let addr = format!("127.0.0.1:{p}").parse().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok() {
        assert!(std::time::Instant::now() < deadline, "the bridge port still accepts 2 s after close");
        std::thread::sleep(Duration::from_millis(50));
    }
    r.bridge.close();
}
