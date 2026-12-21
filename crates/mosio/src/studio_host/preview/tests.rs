//! Tests of the preview origin. Expectations marked "node" were recorded by running packages/runtime/src/node/preview-origin.ts
//! on the same fixtures (status, headers, bodies, seeds, error texts).

use super::proxy::{AudioInfo, MediaInfo, ProxyOptions, VideoInfo};
use super::timing::TIMING_MAX_BYTES;
use super::*;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Instant;

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Resp {
    fn h(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

fn request(origin: &str, method: &str, path: &str, host: Option<&str>, extra: &[(&str, &str)]) -> Resp {
    let hostport = origin.trim_start_matches("http://");
    let port: u16 = hostport.rsplit(':').next().unwrap().parse().unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", host.unwrap_or(hostport));
    for (k, v) in extra {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").expect("response head");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers = lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).collect();
    Resp { status, headers, body: raw[split + 4..].to_vec() }
}

fn get(o: &PreviewOrigin, path: &str) -> Resp {
    request(&o.origin(), "GET", path, None, &[])
}

fn opts(dir: &Path) -> PreviewOptions {
    let mut libs = HashMap::new();
    libs.insert("mosio-three@0.1.0/mosio-three.js".to_string(), "export const x=1;".to_string());
    libs.insert("other@1/o.js".to_string(), "x".to_string());
    PreviewOptions {
        dir: dir.to_path_buf(),
        runtime_js: Arc::new("/*RT*/window.RT=1;".into()),
        inspector_js: Some(Arc::new("/*INS*/".into())),
        unidentified_js: Some(Arc::new("/*UN*/".into())),
        lib_dir: None,
        embedded_libs: Arc::new(libs),
        timeout: Duration::from_secs(30),
        remote: None,
    }
}

fn start(dir: &Path) -> PreviewOrigin {
    PreviewOrigin::start_with(opts(dir), PreviewExtra { inline_proxy: InlineProxyMode::Off, on_blocked: None }).unwrap()
}

fn write(dir: &Path, rel: &str, content: &str) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, content).unwrap();
}

const MANIFEST1: &str = r#"{"mosio":0,"name":"t","width":1280,"height":720,"fps":30,"seed":7,"libraries":["mosio-three@0.1.0"],"shared":["shared/a.txt"],"assets":["assets/a.bin",{"path":"assets/b.png"},"assets/link.bin"],"scenes":[{"id":"s1","src":"scenes/s1.html","frames":30},{"id":"s2","src":"scenes/s1.html","frames":30}]}"#;

fn project1() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    write(d, "mosio.json", MANIFEST1);
    write(d, "scenes/s1.html", "<!doctype html><html><head><title>x</title></head><body><p>hi</p></body></html>");
    write(d, "shared/a.txt", "hello world 0123456789");
    write(d, "assets/a.bin", "0123456789abcdef");
    write(d, "assets/b.png", "png");
    write(d, "secret/x.txt", "nope");
    #[cfg(unix)]
    std::os::unix::fs::symlink("../secret/x.txt", d.join("assets/link.bin")).unwrap();
    t
}

const MANIFEST_SIMPLE: &str =
    r#"{"mosio":0,"name":"t","width":10,"height":10,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":3}]}"#;

fn project_with(manifest: &str) -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    write(t.path(), "mosio.json", manifest);
    write(t.path(), "scenes/a.html", "<p>x</p>");
    t
}

fn agent_call(nonce: &str) -> String {
    format!(")({},{},{});</script>", js_string(nonce), js_string("/*INS*/"), js_string("/*UN*/"))
}

#[test]
fn scene_documents_get_the_runtime_like_node() {
    let t = project1();
    let o = start(t.path());
    let r = get(&o, "/scenes/s1.html?mosio_nonce=abcdefgh12");
    assert_eq!(r.status, 200);
    // node: headers of a scene document
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert_eq!(r.h("cross-origin-resource-policy"), Some("same-origin"));
    assert_eq!(r.h("referrer-policy"), Some("no-referrer"));
    assert_eq!(r.h("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(r.h("cache-control"), Some("no-store"));
    assert_eq!(r.h("access-control-allow-origin"), None);
    let body = r.text();
    // node: __MOSIO_CFG, runtime, agent, in this order, right after <head>
    let prefix = "<!doctype html><html><head><script>window.__MOSIO_CFG={\"fps\":30,\"seed\":2708816236,\"timeoutMs\":30000,\"width\":1280,\"height\":720,\"timing\":{}};</script><script>/*RT*/window.RT=1;</script><script>(function agentMain(NONCE";
    assert!(body.starts_with(prefix), "{}", &body[..300.min(body.len())]);
    assert!(body.ends_with(&format!("{}<title>x</title></head><body><p>hi</p></body></html>", agent_call("abcdefgh12"))));
    assert!(body.contains("</script><script>(function agentMain"));
    // node: the second scene of one document has its own seed; texmax is passed through
    let r = get(&o, "/scenes/s1.html?mosio_scene=s2&mosio_nonce=abcdefgh12&mosio_texmax=512");
    assert!(r.text().contains("\"seed\":2512770033,\"timeoutMs\":30000,\"width\":1280,\"height\":720,\"timing\":{},\"texMax\":512};"));
    // texmax out of range or malformed is ignored
    for bad in ["63", "8193", "5", "12345", "1e3", "-100"] {
        let r = get(&o, &format!("/scenes/s1.html?mosio_nonce=abcdefgh12&mosio_texmax={bad}"));
        assert!(!r.text().contains("texMax"), "{bad}");
    }
    // HEAD: same headers, no body
    let r = request(&o.origin(), "HEAD", "/scenes/s1.html?mosio_nonce=abcdefgh12", None, &[]);
    assert_eq!((r.status, r.h("cache-control"), r.body.len()), (200, Some("no-store"), 0));
}

#[test]
fn nonce_and_document_without_head_like_node() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    write(
        d,
        "mosio.json",
        r#"{"mosio":0,"name":"t","width":1920,"height":1080,"fps":"30000/1001","scenes":[{"id":"a","src":"scenes/a.html","frames":30}],"videos":{"more":[{"id":"v2","width":720,"fps":24}]}}"#,
    );
    write(d, "scenes/a.html", "<html><body>no head</body></html>");
    write(d, "timing.json", r#"{"schema":"mosio.timing/1","scenes":{"a":{"hit":1.5,"end":2}}}"#);
    let o = start(d);
    // node: no <head>: one is made inside <html>; the video's own width and rate; timing from timing.json
    let r = get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12&mosio_video=v2&mosio_texmax=512");
    let b = r.text();
    assert!(b.starts_with("<html><head><script>window.__MOSIO_CFG={\"fps\":24,\"seed\":1532843205,\"timeoutMs\":30000,\"width\":720,\"height\":1080,\"timing\":{"), "{b:.200}");
    assert!(
        b.contains("\"hit\":1.5") && b.contains("\"end\":2") && b.contains("\"texMax\":512};</script><script>/*RT*/window.RT=1;</script>")
    );
    assert!(b.ends_with(&format!("{}</head><body>no head</body></html>", agent_call("abcdefgh12"))));
    // node: an id that is not a video of the project means the primary one (NTSC rate)
    let b = get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12&mosio_video=nope").text();
    assert!(b.starts_with("<html><head><script>window.__MOSIO_CFG={\"fps\":29.97002997002997,\"seed\":1532843205,\"timeoutMs\":30000,\"width\":1920,\"height\":1080,"), "{b:.200}");
    // node: a missing or malformed nonce is a 400 with this text, security headers set
    for q in ["", "?mosio_nonce=short", "?mosio_nonce=has%20space123"] {
        let r = get(&o, &format!("/scenes/a.html{q}"));
        assert_eq!((r.status, r.text().as_str()), (400, "E_BAD_REQUEST: invalid preview nonce"), "{q}");
        assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    }
}

#[test]
fn injection_cases() {
    let o = |nonce| InjectOptions {
        runtime_js: "R",
        inspector_js: None,
        unidentified_js: None,
        fps: 30.0,
        seed: 1,
        width: None,
        height: None,
        timeout_ms: 5,
        nonce,
        timing: &[],
        tex_max: None,
    };
    let a = |n: &str| agent_source(n, None, None).unwrap();
    // node: no <html> and no <head>
    let r = inject_preview_scripts("<p>x</p>", &o("abcdefgh12")).unwrap();
    assert_eq!(
        r,
        format!(
            "<!doctype html><head><script>window.__MOSIO_CFG={{\"fps\":30,\"seed\":1,\"timeoutMs\":5,\"timing\":{{}}}};</script><script>R</script><script>{}</script></head><p>x</p>",
            a("abcdefgh12")
        )
    );
    // <head> with attributes, any case; <header> is not <head>
    let r = inject_preview_scripts("<HEAD lang=x><header></header>", &o("abcdefgh12")).unwrap();
    assert!(r.starts_with("<HEAD lang=x><script>window.__MOSIO_CFG") && r.ends_with("</script><header></header>"));
    let r = inject_preview_scripts("<header>a</header>", &o("abcdefgh12")).unwrap();
    assert!(r.starts_with("<!doctype html><head><script>"));
    // `</script` inside the runtime cannot end the tag
    let mut oo = o("abcdefgh12");
    oo.runtime_js = "a</SCRIPT>b</script";
    let r = inject_preview_scripts("<head>", &oo).unwrap();
    assert!(r.contains("<script>a<\\/SCRIPT>b<\\/script</script>"));
    // an out of range size is left out of the config
    let big = serde_json::json!(20000);
    let mut oo = o("abcdefgh12");
    oo.width = Some(&big);
    oo.height = Some(&big);
    assert!(!inject_preview_scripts("<head>", &oo).unwrap().contains("\"width\""));
    assert!(agent_source("a", None, None).is_err());
    assert!(agent_source(&"a".repeat(65), None, None).is_err());
}

#[test]
fn scene_seed_matches_core_and_node() {
    // node (scene-seed.ts) and the Core's BLAKE3("<seed>/<id>") agree on these
    assert_eq!(scene_seed(Some(&serde_json::json!(7)), "s1"), Ok(2708816236));
    assert_eq!(scene_seed(Some(&serde_json::json!(7)), "s2"), Ok(2512770033));
    assert_eq!(scene_seed(None, "a"), Ok(1532843205));
    assert_eq!(scene_seed(Some(&serde_json::json!(-1)), "a"), Err("project seed must be a non-negative integer: -1".into()));
    assert!(scene_seed(Some(&serde_json::json!(1.5)), "a").is_err());
    assert!(scene_seed(Some(&serde_json::json!("7")), "a").is_err());
}

#[test]
fn embedded_libs_and_conditional_requests() {
    let t = project1();
    let o = start(t.path());
    let p = "/_lib/mosio-three@0.1.0/mosio-three.js";
    let r = get(&o, p);
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), "export const x=1;");
    // node: the ETag is the first 32 hex of the content's sha256
    assert_eq!(r.h("etag"), Some("\"5dd25e250435ab2d434e779fa4ece76e\""));
    assert_eq!(r.h("content-type"), Some("text/javascript; charset=utf-8"));
    assert_eq!(r.h("cache-control"), Some("no-cache"));
    assert_eq!(r.h("x-content-type-options"), Some("nosniff"));
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert_eq!(r.h("cross-origin-resource-policy"), Some("same-origin"));
    // node: strong, weak and wildcard validators give 304; another tag gives the body
    for inm in [
        "\"5dd25e250435ab2d434e779fa4ece76e\"",
        "W/\"5dd25e250435ab2d434e779fa4ece76e\"",
        "*",
        "\"x\", \"5dd25e250435ab2d434e779fa4ece76e\"",
    ] {
        let r = request(&o.origin(), "GET", p, None, &[("If-None-Match", inm)]);
        assert_eq!((r.status, r.body.len()), (304, 0), "{inm}");
        assert_eq!(r.h("etag"), Some("\"5dd25e250435ab2d434e779fa4ece76e\""));
    }
    assert_eq!(request(&o.origin(), "GET", p, None, &[("If-None-Match", "\"5dd25e25\"")]).status, 200);
    // node: HEAD has the headers and no body
    let r = request(&o.origin(), "HEAD", p, None, &[]);
    assert_eq!((r.status, r.body.len(), r.h("etag").is_some()), (200, 0, true));
    // node: an embedded library the project does not declare is not served (no libDir: 404 with the security headers)
    let r = get(&o, "/_lib/other@1/o.js");
    assert_eq!((r.status, r.body.len()), (404, 0));
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert_eq!(get(&o, "/_lib/nothing/x.js").status, 404);
}

#[test]
fn pinned_library_store_is_served_from_lib_dir() {
    let t = project1();
    let lib = tempfile::tempdir().unwrap();
    write(lib.path(), "pkg@1.0.0/a.js", "export default 1;");
    let mut op = opts(t.path());
    op.lib_dir = Some(lib.path().to_path_buf());
    let o = PreviewOrigin::start_with(op, PreviewExtra { inline_proxy: InlineProxyMode::Off, on_blocked: None }).unwrap();
    let r = get(&o, "/_lib/pkg@1.0.0/a.js");
    assert_eq!((r.status, r.text().as_str(), r.h("content-type")), (200, "export default 1;", Some("text/javascript; charset=utf-8")));
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert_eq!(get(&o, "/_lib/pkg@1.0.0/missing.js").status, 404);
    // a traversal out of the store is refused before the store is looked at
    assert_eq!(get(&o, "/_lib/a/..%2f..%2fx").status, 400);
}

#[test]
fn project_files_range_and_validators() {
    let t = project1();
    let o = start(t.path());
    let r = get(&o, "/shared/a.txt");
    assert_eq!((r.status, r.text().as_str()), (200, "hello world 0123456789"));
    assert_eq!(r.h("content-type"), Some("application/octet-stream"));
    assert_eq!(r.h("accept-ranges"), Some("bytes"));
    assert_eq!(r.h("cache-control"), Some("no-cache"));
    assert_eq!(r.h("content-length"), Some("22"));
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert_eq!(r.h("cross-origin-resource-policy"), Some("same-origin"));
    assert_eq!(get(&o, "/assets/b.png").h("content-type"), Some("image/png"));
    // an asset written as {"path": ...} is declared too
    assert_eq!(get(&o, "/assets/b.png").text(), "png");
    // node: ranges
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=2-5")]);
    assert_eq!((r.status, r.text().as_str(), r.h("content-range"), r.h("content-length")), (206, "llo ", Some("bytes 2-5/22"), Some("4")));
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=-4")]);
    assert_eq!((r.status, r.text().as_str(), r.h("content-range")), (206, "6789", Some("bytes 18-21/22")));
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=50-")]);
    assert_eq!((r.status, r.h("content-range"), r.body.len()), (416, Some("bytes */22"), 0));
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=0-99999")]);
    assert_eq!((r.status, r.h("content-range"), r.h("content-length")), (206, Some("bytes 0-21/22"), Some("22")));
    // node: validators: ETag and Last-Modified, 304 on If-None-Match and If-Modified-Since
    let first = get(&o, "/shared/a.txt");
    let etag = first.h("etag").unwrap().to_string();
    assert!(etag.starts_with('"') && etag.matches('-').count() == 3, "{etag}");
    assert!(first.h("last-modified").unwrap().ends_with(" GMT"));
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("If-None-Match", &etag)]);
    assert_eq!((r.status, r.body.len()), (304, 0));
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("If-Modified-Since", "Fri, 01 Jan 2100 00:00:00 GMT")]);
    assert_eq!(r.status, 304);
    // If-None-Match wins over If-Modified-Since
    let r = request(
        &o.origin(),
        "GET",
        "/shared/a.txt",
        None,
        &[("If-None-Match", "\"zzz\""), ("If-Modified-Since", "Fri, 01 Jan 2100 00:00:00 GMT")],
    );
    assert_eq!(r.status, 200);
    // If-Range that does not match: the whole file
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=2-5"), ("If-Range", "\"other\"")]);
    assert_eq!((r.status, r.body.len()), (200, 22));
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=2-5"), ("If-Range", &etag)]);
    assert_eq!(r.status, 206);
    // a changed file gets a new tag
    std::thread::sleep(Duration::from_millis(20));
    write(t.path(), "shared/a.txt", "changed content, longer");
    assert_ne!(get(&o, "/shared/a.txt").h("etag"), Some(etag.as_str()));
}

#[test]
fn open_ended_range_is_capped() {
    let t = project1();
    write(t.path(), "shared/a.txt", &"x".repeat(5 * 1024 * 1024));
    let o = start(t.path());
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=0-")]);
    assert_eq!((r.status, r.body.len() as u64), (206, OPEN_RANGE_CAP));
    assert_eq!(r.h("content-range"), Some(format!("bytes 0-{}/{}", OPEN_RANGE_CAP - 1, 5 * 1024 * 1024).as_str()));
    // a closed range is not capped by this rule
    let r = request(&o.origin(), "GET", "/shared/a.txt", None, &[("Range", "bytes=0-4999999")]);
    assert_eq!(r.body.len(), 5_000_000);
}

#[test]
fn undeclared_traversal_and_method_refusals() {
    let t = project1();
    let blocked = Arc::new(Mutex::new(Vec::<String>::new()));
    let b2 = blocked.clone();
    let hook: BlockedHook = Arc::new(move |p: &str| b2.lock().unwrap().push(p.to_string()));
    let o = PreviewOrigin::start_with(opts(t.path()), PreviewExtra { inline_proxy: InlineProxyMode::Off, on_blocked: Some(hook) }).unwrap();
    // node: a file the project does not declare
    let r = get(&o, "/secret/x.txt");
    assert_eq!((r.status, r.text().as_str(), r.h("x-mosio-error")), (404, "E_UNDECLARED_READ: secret/x.txt", Some("E_UNDECLARED_READ")));
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert_eq!(get(&o, "/mosio.json").text(), "E_UNDECLARED_READ: mosio.json");
    assert_eq!(get(&o, "/timing.json").status, 404);
    // node: the bare root is a 404 without a body or an error header
    let r = get(&o, "/");
    assert_eq!((r.status, r.body.len(), r.h("x-mosio-error")), (404, 0, None));
    assert_eq!(r.h("referrer-policy"), Some("no-referrer"));
    // node (WHATWG URL): dot segments are resolved before the path is looked at, so these are plain undeclared reads
    assert_eq!(get(&o, "/a/../b").text(), "E_UNDECLARED_READ: b");
    assert_eq!(get(&o, "/%2e%2e/x").text(), "E_UNDECLARED_READ: x");
    assert_eq!(get(&o, "/%2E%2e/%2e%2e/x").text(), "E_UNDECLARED_READ: x");
    assert_eq!(get(&o, "/shared/../secret/x.txt").text(), "E_UNDECLARED_READ: secret/x.txt");
    assert_eq!(get(&o, "/shared/a.txt?x=1#frag").status, 200);
    assert_eq!(get(&o, "/shared/a.txt#frag").status, 200);
    // node: a `..` or an empty component that survives (an encoded slash, a double slash) is a 400 with no headers
    for p in ["/a//b", "/shared/", "/a%2f..%2fb", "/..%2f..%2fetc%2fpasswd", "/shared%2fa.txt%2f", "/%zz", "/%c0%80"] {
        let r = get(&o, p);
        assert_eq!((r.status, r.body.len(), r.h("content-security-policy")), (400, 0, None), "{p}");
    }
    // a protocol-relative target drops its authority; an empty one does not parse (400)
    assert_eq!(get(&o, "//evil.example/shared/a.txt").status, 200);
    assert_eq!(get(&o, "///shared/a.txt").status, 400);
    assert_eq!(get(&o, "//").status, 400);
    // node: only GET and HEAD
    for m in ["POST", "PUT", "DELETE", "OPTIONS", "PATCH"] {
        let r = request(&o.origin(), m, "/shared/a.txt", None, &[]);
        assert_eq!((r.status, r.body.len(), r.h("access-control-allow-origin")), (405, 0, None), "{m}");
    }
    // the page's probes were recorded, and the observer was told
    let seen = blocked.lock().unwrap().clone();
    assert!(seen.contains(&"secret/x.txt".to_string()) && seen.contains(&"mosio.json".to_string()) && seen.contains(&"b".to_string()));
    assert_eq!(o.blocked(), seen);
}

#[test]
fn blocked_list_is_bounded() {
    let t = project1();
    let o = start(t.path());
    // many distinct probes on one keep-alive-free connection each would be slow: fill through the handler path directly
    for i in 0..30 {
        get(&o, &format!("/p{i}"));
    }
    assert_eq!(o.blocked().len(), 30);
    {
        let mut b = o.inner.blocked.lock().unwrap();
        while b.len() < 1000 {
            b.push("x".into());
        }
    }
    get(&o, "/one-more");
    assert_eq!(o.blocked().len(), 1000);
}

#[test]
fn host_header_is_checked() {
    let t = project1();
    let o = start(t.path());
    let origin = o.origin();
    let port: u16 = origin.rsplit(':').next().unwrap().parse().unwrap();
    let ok = |h: &str| request(&origin, "GET", "/shared/a.txt", Some(h), &[]).status;
    // node: the exact names of this origin, loopback addresses, and the per-document sites
    assert_eq!(ok(&format!("127.0.0.1:{port}")), 200);
    assert_eq!(ok(&format!("localhost:{port}")), 200);
    let doc = o.document_origin();
    assert_eq!(ok(doc.trim_start_matches("http://")), 200);
    assert_eq!(ok(o.document_origin().trim_start_matches("http://")), 200);
    // node: anything else is 421 "misdirected" with no security headers (DNS rebinding)
    let host = origin.trim_start_matches("http://").to_string();
    let label = host.split('.').next().unwrap().to_string();
    for h in [
        "evil.com".to_string(),
        "127.0.0.1:1".to_string(),
        format!("127.0.0.1:{}", port + 1),
        format!("{label}.localhost:{}", port.wrapping_add(1)),
        format!("{label}-x.localhost:{port}"),
        format!("{label}-.localhost:{port}"),
        format!("{label}-1234567890.localhost:{port}"),
        format!("pother-1.localhost:{port}"),
        format!("{label}.localhost"),
        String::new(),
    ] {
        let r = request(&origin, "GET", "/shared/a.txt", Some(&h), &[]);
        assert_eq!((r.status, r.text().as_str(), r.h("content-security-policy")), (421, "misdirected", None), "{h:?}");
    }
}

#[test]
fn origins() {
    let t = project1();
    let o = start(t.path());
    let origin = o.origin();
    // node: http://p<16 hex>.localhost:<port>
    let rest = origin.strip_prefix("http://p").unwrap();
    let (id, tail) = rest.split_once(".localhost:").unwrap();
    assert_eq!(id.len(), 16);
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(tail.parse::<u16>().unwrap() > 0);
    // node: a fresh site per document: p<id>-<n>.localhost, n from 1
    assert_eq!(o.document_origin(), format!("http://p{id}-1.localhost:{tail}"));
    assert_eq!(o.document_origin(), format!("http://p{id}-2.localhost:{tail}"));
    // two origins never share a host or port
    let o2 = start(t.path());
    assert_ne!(o.origin(), o2.origin());
    let mut o = o;
    o.close();
    assert!(TcpStream::connect_timeout(&format!("127.0.0.1:{tail}").parse().unwrap(), Duration::from_millis(300)).is_err());
}

#[test]
fn project_errors_like_node() {
    // node: a project whose mosio.json is missing, invalid or not a rate
    let t = tempfile::tempdir().unwrap();
    let o = start(t.path());
    let r = get(&o, "/x");
    assert_eq!(
        (r.status, r.text().as_str(), r.h("x-mosio-error")),
        (404, "E_NOT_A_PROJECT: mosio.json is missing or invalid", Some("E_NOT_A_PROJECT"))
    );
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    // the bare root does not look at the project at all
    assert_eq!(get(&o, "/").h("x-mosio-error"), None);
    // it recovers as soon as the file is valid again
    write(t.path(), "mosio.json", MANIFEST_SIMPLE);
    write(t.path(), "scenes/a.html", "<p>x</p>");
    assert_eq!(get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12").status, 200);
    write(t.path(), "mosio.json", "{not json");
    assert_eq!(get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12").h("x-mosio-error"), Some("E_NOT_A_PROJECT"));
    // a frame rate that is not a positive integer or ratio is an invalid project
    for fps in ["29.97", "0", "\"a/b\"", "{\"num\":30}", "null", "-30"] {
        write(t.path(), "mosio.json", &MANIFEST_SIMPLE.replace("\"fps\":30", &format!("\"fps\":{fps}")));
        assert_eq!(get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12").h("x-mosio-error"), Some("E_NOT_A_PROJECT"), "{fps}");
    }
    write(t.path(), "mosio.json", &MANIFEST_SIMPLE.replace("\"fps\":30", "\"fps\":{\"num\":30000,\"den\":1001}"));
    assert!(get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12").text().contains("\"fps\":29.97002997002997"));
    // node: a negative seed is a 400 with the RangeError's text
    write(t.path(), "mosio.json", &MANIFEST_SIMPLE.replace("\"fps\":30", "\"fps\":30,\"seed\":-1"));
    let r = get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12");
    assert_eq!((r.status, r.text().as_str()), (400, "project seed must be a non-negative integer: -1"));
    // a scene document that is gone: 400 with the file error
    write(t.path(), "mosio.json", MANIFEST_SIMPLE);
    std::fs::remove_file(t.path().join("scenes/a.html")).unwrap();
    let r = get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12");
    assert_eq!(r.status, 400);
    assert!(r.text().starts_with("ENOENT: no such file or directory, open '"), "{}", r.text());
}

#[test]
fn timing_json_rules_like_node() {
    let t = project_with(MANIFEST_SIMPLE);
    let o = start(t.path());
    let q = "/scenes/a.html?mosio_nonce=abcdefgh12";
    let body = |extra: &str| {
        write(t.path(), "timing.json", extra);
        get(&o, q)
    };
    // node: an unknown field refuses the whole file
    let r = body(r#"{"schema":"mosio.timing/1","zz":1,"scenes":{}}"#);
    assert_eq!((r.status, r.text().as_str()), (400, "E_TIMING_FORMAT: timing.json has an unknown field \"zz\""));
    assert_eq!(body("nope").text(), "E_TIMING_FORMAT: timing.json is not JSON");
    assert_eq!(body("[]").text(), "E_TIMING_FORMAT: timing.json is not an object");
    assert_eq!(body(r#"{"schema":"x"}"#).text(), "E_TIMING_FORMAT: timing.json is not a mosio.timing/1 document");
    assert_eq!(body(r#"{"schema":"mosio.timing/1","scenes":[]}"#).text(), "E_TIMING_FORMAT: timing.json scenes is not an object");
    assert_eq!(body(r#"{"schema":"mosio.timing/1","scenes":{"b":1}}"#).text(), "E_TIMING_FORMAT: timing.json scene b is not an object");
    assert_eq!(
        body(r#"{"schema":"mosio.timing/1","scenes":{"b":{"-x":1}}}"#).text(),
        "E_TIMING_FORMAT: timing.json scene b: bad label \"-x\""
    );
    assert_eq!(
        body(r#"{"schema":"mosio.timing/1","scenes":{"b":{"x":-1}}}"#).text(),
        "E_TIMING_FORMAT: timing.json b/x must be a finite number of seconds >= 0"
    );
    assert_eq!(body(r#"{"schema":"mosio.timing/1","scenes":{"b":{"x":"1"}}}"#).status, 400);
    // another scene's bad entry refuses the file for this scene too (the Core refuses the whole file)
    // node: a valid file with an entry for another scene, or no `scenes`, gives an empty map
    assert!(body(r#"{"schema":"mosio.timing/1","scenes":{"b":{"x":1}}}"#).text().contains("\"timing\":{}}"));
    assert!(body(r#"{"schema":"mosio.timing/1"}"#).text().contains("\"timing\":{}}"));
    let r = body(r#"{"schema":"mosio.timing/1","scenes":{"a":{"only":0.25}}}"#);
    assert!(r.text().contains("\"timing\":{\"only\":0.25}}"), "{}", r.text());
    // node: over a MiB
    let big = format!(r#"{{"schema":"mosio.timing/1","pad":"{}"}}"#, "x".repeat(1 << 20));
    assert_eq!(body(&big).text(), format!("E_TIMING_FORMAT: timing.json is larger than {TIMING_MAX_BYTES} bytes"));
    // node: too many overrides for one scene
    let many = (0..257).map(|i| format!("\"l{i}\":1")).collect::<Vec<_>>().join(",");
    assert_eq!(
        body(&format!(r#"{{"schema":"mosio.timing/1","scenes":{{"a":{{{many}}}}}}}"#)).text(),
        "E_TIMING_FORMAT: timing.json scene a has 257 overrides, at most 256"
    );
    // node: not a regular file (Windows refuses to open a directory as a file, with another message)
    #[cfg(unix)]
    {
        std::fs::remove_file(t.path().join("timing.json")).unwrap();
        std::fs::create_dir(t.path().join("timing.json")).unwrap();
        assert_eq!(get(&o, q).text(), "E_TIMING_FORMAT: timing.json is not a regular file");
    }
}

#[cfg(unix)]
#[test]
fn symlinks_are_not_followed_where_node_refuses() {
    let t = project_with(MANIFEST_SIMPLE);
    write(t.path(), "real.json", r#"{"schema":"mosio.timing/1","scenes":{"a":{"x":1}}}"#);
    std::os::unix::fs::symlink("real.json", t.path().join("timing.json")).unwrap();
    let o = start(t.path());
    // node: timing.json as a symlink is refused (O_NOFOLLOW)
    let r = get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12");
    assert_eq!((r.status, r.text().as_str()), (400, "E_TIMING_FORMAT: timing.json is a symlink; project files must be regular files"));
}

#[cfg(unix)]
#[test]
fn symlinks_leaving_the_project_are_refused() {
    // stricter than node (which follows a declared link): a link that resolves outside the project tree is a 404
    let t = project1();
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "x.txt", "outside");
    let target = outside.path().join("x.txt");
    std::fs::remove_file(t.path().join("assets/link.bin")).unwrap();
    std::os::unix::fs::symlink(&target, t.path().join("assets/link.bin")).unwrap();
    let o = start(t.path());
    assert_eq!(get(&o, "/assets/link.bin").status, 404);
    // a link inside the tree is fine
    std::os::unix::fs::symlink("a.bin", t.path().join("assets/inner.bin")).unwrap();
    write(t.path(), "mosio.json", &MANIFEST1.replace("assets/link.bin", "assets/inner.bin"));
    assert_eq!(get(&o, "/assets/inner.bin").text(), "0123456789abcdef");
    // an undeclared one is never read, link or not
    std::os::unix::fs::symlink(&target, t.path().join("assets/undeclared.bin")).unwrap();
    let r = get(&o, "/assets/undeclared.bin");
    assert_eq!((r.status, r.h("x-mosio-error")), (404, Some("E_UNDECLARED_READ")));
    // a scene document that is a link out of the tree is refused too
    std::fs::remove_file(t.path().join("scenes/s1.html")).unwrap();
    std::os::unix::fs::symlink(&target, t.path().join("scenes/s1.html")).unwrap();
    assert_eq!(get(&o, "/scenes/s1.html?mosio_nonce=abcdefgh12").status, 400);
}

#[test]
fn cross_origin_requests_are_refused() {
    let t = project1();
    let o = start(t.path());
    let origin = o.origin();
    assert_eq!(request(&origin, "GET", "/shared/a.txt", None, &[("Origin", "http://evil.example")]).status, 403);
    assert_eq!(request(&origin, "GET", "/shared/a.txt", None, &[("Origin", "null")]).status, 403);
    assert_eq!(request(&origin, "GET", "/shared/a.txt", None, &[("Origin", &origin)]).status, 200);
    assert_eq!(request(&origin, "GET", "/shared/a.txt", None, &[("Origin", o.document_origin().as_str())]).status, 200);
}

#[test]
fn bad_manifest_scenes_is_a_500() {
    // node: `m.scenes.find` throws outside the try: 500 with no body
    let t = project_with(&MANIFEST_SIMPLE.replace(r#""scenes":[{"id":"a","src":"scenes/a.html","frames":3}]"#, r#""scenes":{}"#));
    let o = start(t.path());
    assert_eq!(get(&o, "/scenes/a.html").status, 500);
    // but a library or the root never reads `scenes`
    assert_eq!(get(&o, "/_lib/x/y.js").status, 404);
}

// ---------------------------------------------------------------- inline media proxy

fn h264_1080(size: f64) -> MediaInfo {
    MediaInfo {
        size,
        duration_s: 10.0,
        bitrate: 8e6,
        video: Some(VideoInfo { codec: "h264".into(), width: 1920, height: 1080, alpha: false }),
        audio: Some(AudioInfo { codec: "aac".into(), bitrate: 128_000.0 }),
    }
}

fn wait_for(mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn inline_proxy_serves_a_ready_proxy_at_the_originals_url() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    write(
        d,
        "mosio.json",
        r#"{"mosio":0,"name":"t","width":10,"height":10,"fps":30,"assets":["assets/clip.mp4","assets/big.mp4","assets/pic.png"],"scenes":[{"id":"a","src":"scenes/a.html","frames":3}]}"#,
    );
    write(d, "scenes/a.html", r#"<video src="../assets/clip.mp4"></video>"#);
    write(d, "assets/clip.mp4", &"o".repeat(1000));
    write(d, "assets/big.mp4", &"b".repeat(1000));
    write(d, "assets/pic.png", "png");
    let probes = Arc::new(Mutex::new(Vec::<String>::new()));
    let runs = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let (p2, r2) = (probes.clone(), runs.clone());
    let po = ProxyOptions {
        probe: Some(Arc::new(move |abs: &Path| {
            p2.lock().unwrap().push(abs.file_name().unwrap().to_string_lossy().into_owned());
            Ok(h264_1080(1e8))
        })),
        run: Some(Arc::new(move |args: &[String]| {
            r2.lock().unwrap().push(args.to_vec());
            let out = args.last().unwrap();
            // clip.mp4 gets a small proxy; big.mp4's "proxy" is not smaller than the source
            let n = if args.iter().any(|a| a.ends_with("big.mp4")) { 2000 } else { 100 };
            std::fs::write(out, vec![b'p'; n])
        })),
        ..Default::default()
    };
    let o = PreviewOrigin::start_with(opts(d), PreviewExtra { inline_proxy: InlineProxyMode::On(po), on_blocked: None }).unwrap();
    let origin = o.origin();
    // the document mentions clip.mp4: its proxy is started when the document is served (not big.mp4, not the png)
    assert_eq!(get(&o, "/scenes/a.html?mosio_nonce=abcdefgh12").status, 200);
    // never waited for: until it is ready, the original is served at that URL
    let cache = d.join(".mosio/cache/preview-proxy");
    let mut hit = None;
    let ok = wait_for(|| {
        let r = request(&origin, "GET", "/assets/clip.mp4", None, &[]);
        if r.h("x-mosio-preview-proxy").is_some() {
            hit = Some(r);
            true
        } else {
            assert_eq!(r.body.len(), 1000, "the original is served until the proxy is ready");
            false
        }
    });
    assert!(ok, "proxy never became ready");
    let r = hit.unwrap();
    assert_eq!((r.status, r.body.len(), r.h("x-mosio-preview-proxy")), (200, 100, Some("1")));
    // the proxy's own validators and type, the same security headers
    assert!(r.h("etag").unwrap().starts_with("\"px-") && r.h("etag").unwrap().len() == 4 + 32 + 1, "{:?}", r.h("etag"));
    assert_eq!(r.h("content-type"), Some("video/mp4"));
    assert_eq!(r.h("content-security-policy"), Some(PREVIEW_CSP));
    assert!(r.h("last-modified").is_some());
    // validators work on the proxy; ranges are cut from the proxy file
    let etag = r.h("etag").unwrap().to_string();
    assert_eq!(request(&origin, "GET", "/assets/clip.mp4", None, &[("If-None-Match", &etag)]).status, 304);
    let r = request(&origin, "GET", "/assets/clip.mp4", None, &[("Range", "bytes=0-9")]);
    assert_eq!((r.status, r.body.len(), r.h("content-range")), (206, 10, Some("bytes 0-9/100")));
    // cache layout shared with the Node host: <key>.mp4 in .mosio/cache/preview-proxy, no leftovers
    let names: Vec<String> = std::fs::read_dir(&cache).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(names[0].ends_with(".mp4") && names[0].len() == 32 + 4 && format!("\"px-{}\"", &names[0][..32]) == etag, "{names:?}");
    // ffmpeg got the same arguments as the Node host builds
    let a = runs.lock().unwrap()[0].clone();
    assert_eq!(
        a[..11],
        [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-y",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            crate::ffjob::FORMATS,
            "-i",
            &format!("file:{}", d.join("assets/clip.mp4").display())
        ]
    );
    assert!(a.contains(&"scale=-2:720:flags=accurate_rnd+full_chroma_int:out_color_matrix=bt709:out_range=tv,format=yuv420p".to_string()));
    assert_eq!((a[a.len() - 3].as_str(), a[a.len() - 2].as_str()), ("-map_metadata", "-1"));
    // a file that is not a candidate is never probed; the original is served as it is
    assert_eq!(get(&o, "/assets/pic.png").text(), "png");
    assert!(!probes.lock().unwrap().iter().any(|p| p == "pic.png" || p == "big.mp4"));
    // a proxy that is not smaller is dropped, remembered with a marker, and the original keeps being served
    assert_eq!(get(&o, "/assets/big.mp4").body.len(), 1000);
    assert!(wait_for(|| std::fs::read_dir(&cache).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".orig"))));
    let r = get(&o, "/assets/big.mp4");
    assert_eq!((r.body.len(), r.h("x-mosio-preview-proxy")), (1000, None));
    assert!(std::fs::read_dir(&cache).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains(".part-")));
    // each version of a file is decided once: no second probe for an unchanged file
    let n = probes.lock().unwrap().len();
    get(&o, "/assets/big.mp4");
    get(&o, "/assets/clip.mp4");
    assert_eq!(probes.lock().unwrap().len(), n);
}

#[test]
fn inline_proxy_failures_serve_the_original() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    write(d, "mosio.json", r#"{"mosio":0,"name":"t","width":10,"height":10,"fps":30,"assets":["a.mp4"],"scenes":[]}"#);
    write(d, "a.mp4", "original");
    let calls = Arc::new(Mutex::new(0u32));
    let c2 = calls.clone();
    let po = ProxyOptions {
        probe: Some(Arc::new(|_| Ok(h264_1080(1e8)))),
        run: Some(Arc::new(move |_| {
            *c2.lock().unwrap() += 1;
            Err(std::io::Error::other("ffmpeg missing"))
        })),
        ..Default::default()
    };
    let o = PreviewOrigin::start_with(opts(d), PreviewExtra { inline_proxy: InlineProxyMode::On(po), on_blocked: None }).unwrap();
    assert_eq!(get(&o, "/a.mp4").text(), "original");
    assert!(wait_for(|| *calls.lock().unwrap() == 1));
    std::thread::sleep(Duration::from_millis(50));
    let r = get(&o, "/a.mp4");
    assert_eq!((r.text().as_str(), r.h("x-mosio-preview-proxy")), ("original", None));
    // decided once for this version: no retry storm
    assert_eq!(*calls.lock().unwrap(), 1);
    // an edited file is looked at again
    std::thread::sleep(Duration::from_millis(20));
    write(d, "a.mp4", "original, edited");
    get(&o, "/a.mp4");
    assert!(wait_for(|| *calls.lock().unwrap() == 2));
}

#[test]
fn inline_proxy_can_be_switched_off() {
    let t = project1();
    let o = PreviewOrigin::start_with(opts(t.path()), PreviewExtra { inline_proxy: InlineProxyMode::Off, on_blocked: None }).unwrap();
    assert!(o.inner.proxy.is_none());
    assert_eq!(get(&o, "/assets/a.bin").status, 200);
}

/// The inline proxy and links or playlists that lead out of the project.
#[cfg(unix)]
mod links;
