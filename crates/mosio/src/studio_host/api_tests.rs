use super::*;
use crate::studio_host::host::{BridgeLauncher, OpenedBridge, StudioOptions};
use crate::studio_host::iface::RpcError;
use crate::studio_host::scaffold::Prims;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::Mutex;

#[derive(Default)]
struct Fake {
    started: Mutex<Vec<(String, PathBuf)>>,
    closed: Mutex<usize>,
}
struct FakeLauncher(Arc<Fake>);
impl BridgeLauncher for FakeLauncher {
    fn start(&self, dir: &Path, core_bin: &Path) -> Result<OpenedBridge, RpcError> {
        self.0.started.lock().unwrap().push((dir.display().to_string(), core_bin.to_path_buf()));
        let f = self.0.clone();
        Ok(OpenedBridge {
            url: "http://127.0.0.1:9".into(),
            ws_url: "ws://127.0.0.1:9/rpc".into(),
            token: "bridgetoken".into(),
            close: Box::new(move || *f.closed.lock().unwrap() += 1),
        })
    }
}

struct Resp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}
impl Resp {
    fn h(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
    fn j(&self) -> J {
        J::parse(&self.body).unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.body))
    }
}

fn raw(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        req.push_str(&format!("Host: 127.0.0.1:{port}\r\n"));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("Connection: close\r\n\r\n");
    req.push_str(body.unwrap_or(""));
    let _ = s.write_all(req.as_bytes());
    // the server may reset the connection after answering without reading a refused body: keep what arrived
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    while let Ok(n) = s.read(&mut chunk) {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
    }
    let text = String::from_utf8_lossy(&out).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    let headers = lines.filter_map(|l| l.split_once(": ")).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    Resp { status, headers, body: body.to_string() }
}

const TOKEN: &str = "testtoken0123456789";

struct Env {
    dir: tempfile::TempDir,
    server: HostServer,
    fake: Arc<Fake>,
    host: Arc<StudioHost>,
}

impl Env {
    fn new(allow_core: bool, core_script: Option<&str>) -> Env {
        let dir = tempfile::tempdir().unwrap();
        // the real path: on Windows the temp dir comes as an 8.3 short name
        let pc = crate::platform::canonicalize(dir.path()).unwrap();
        let p = pc.as_path();
        for d in ["dist/assets", "workspace", "state", "fixtures/tpl-a", "fixtures/faults", "fixtures/not-a-template", "fonts"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        std::fs::write(p.join("dist/index.html"), "<meta name=\"mosio-studio-token\" content=\"%MOSIO_STUDIO_TOKEN%\">").unwrap();
        std::fs::write(p.join("dist/assets/app.js"), "console.log(1)").unwrap();
        std::fs::write(p.join("dist/assets/data.bin"), "bin").unwrap();
        std::fs::write(p.join("secret.txt"), "outside").unwrap();
        std::fs::write(
                p.join("fixtures/tpl-a/mosio.json"),
                r#"{"mosio":0,"name":"Template A","description":"d","width":1280,"height":720,"fps":24,"scenes":[{"id":"a","src":"scenes/a.html","frames":30},{"id":"b","src":"scenes/b.html","frames":12}]}"#,
            )
            .unwrap();
        std::fs::create_dir_all(p.join("fixtures/tpl-a/scenes")).unwrap();
        std::fs::create_dir_all(p.join("fixtures/tpl-a/.mosio")).unwrap();
        std::fs::create_dir_all(p.join("fixtures/tpl-a/out")).unwrap();
        std::fs::write(p.join("fixtures/tpl-a/scenes/a.html"), "<a>").unwrap();
        std::fs::write(p.join("fixtures/tpl-a/.mosio/HEAD"), "x").unwrap();
        std::fs::write(p.join("fixtures/tpl-a/out/video.mp4"), "x").unwrap();
        std::fs::write(p.join("fixtures/faults/mosio.json"), "{}").unwrap();
        for (i, f) in ["Inter-Regular.otf", "Inter-Bold.otf", "Inter-ExtraBold.otf"].iter().enumerate() {
            std::fs::write(p.join("fonts").join(f), format!("font {i}")).unwrap();
        }
        let mosio_bin = match core_script {
            Some(s) => {
                let b = p.join("core.sh");
                std::fs::write(&b, s).unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
                }
                b
            }
            None => p.join("no-such-mosio"),
        };
        let kit = crate::platform::canonicalize(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
        let fake = Arc::new(Fake::default());
        let host = StudioHost::new(
            StudioOptions {
                mosio_bin,
                lock: None,
                templates_dir: p.join("fixtures"),
                workspace_dir: p.join("workspace"),
                state_dir: p.join("state"),
                repo_dir: kit.clone(),
                core_commit: Some("abc123".into()),
                telemetry: None,
                allow_core_override: allow_core,
                mcp_command: None,
                template_filter: None,
                remote: false,
            },
            Arc::new(FakeLauncher(fake.clone())),
        );
        let mut prims = Prims::new(&kit);
        prims.font_dirs = vec![p.join("fonts")];
        let host = Arc::new(host.with_prims(prims));
        let agent = AgentProxy::new(None, Arc::new(String::new), p.join("state/agent-token"), TOKEN.to_string()).unwrap();
        let server = serve(
            host.clone(),
            ServeOptions {
                dist_dir: p.join("dist"),
                token: TOKEN.to_string(),
                port: 0,
                extra_origins: vec!["http://localhost:5173".into()],
                remote: None,
                agent: Arc::new(agent),
            },
        )
        .unwrap();
        Env { dir, server, fake, host }
    }

    fn port(&self) -> u16 {
        self.server.port
    }

    fn get(&self, path: &str) -> Resp {
        raw(self.port(), "GET", path, &[(TOKEN_HEADER, TOKEN)], None)
    }

    fn post(&self, path: &str, body: &str) -> Resp {
        raw(self.port(), "POST", path, &[(TOKEN_HEADER, TOKEN), ("Content-Type", "application/json")], Some(body))
    }

    fn p(&self, rel: &str) -> PathBuf {
        let mut p = crate::platform::canonicalize(self.dir.path()).unwrap();
        p.extend(rel.split('/'));
        p
    }
}

fn code(r: &Resp) -> (u16, String) {
    (r.status, r.j().get("code").and_then(J::as_str).unwrap_or("").to_string())
}

#[test]
fn static_studio_and_host_guard() {
    let e = Env::new(false, None);
    let port = e.port();
    let r = raw(port, "GET", "/", &[], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, format!("<meta name=\"mosio-studio-token\" content=\"{TOKEN}\">"));
    assert_eq!(r.h("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(r.h("cache-control"), Some("no-store"));
    assert_eq!(r.h("x-content-type-options"), Some("nosniff"));
    assert_eq!(r.h("referrer-policy"), Some("no-referrer"));
    assert_eq!(r.h("x-frame-options"), Some("DENY"));
    // any path without an extension is the app shell
    assert_eq!(raw(port, "GET", "/project/42", &[], None).body, r.body);
    let js = raw(port, "GET", "/assets/app.js", &[], None);
    assert_eq!((js.status, js.body.as_str()), (200, "console.log(1)"));
    assert_eq!(js.h("content-type"), Some("text/javascript; charset=utf-8"));
    assert_eq!(js.h("cache-control"), Some("no-cache"));
    assert_eq!(js.h("content-length"), Some("14"));
    assert_eq!(raw(port, "GET", "/assets/data.bin", &[], None).h("content-type"), Some("application/octet-stream"));
    let head = raw(port, "HEAD", "/assets/app.js", &[], None);
    assert_eq!((head.status, head.body.as_str()), (200, ""));
    let miss = raw(port, "GET", "/assets/missing.js", &[], None);
    assert_eq!((miss.status, miss.body.as_str()), (404, "not found"));
    // nothing outside dist/
    for p in ["/../secret.txt", "/assets/../../secret.txt", "/%2e%2e/secret.txt", "/assets/%2e%2e%2f%2e%2e%2fsecret.txt"] {
        let r = raw(port, "GET", p, &[], None);
        assert!(r.status == 404 || r.body != "outside", "{p}: {}", r.status);
        assert_ne!(r.body, "outside", "{p}");
    }
    assert_eq!(raw(port, "GET", "/%zz", &[], None).status, 400);
    assert_eq!(raw(port, "POST", "/", &[], Some("{}")).status, 405);
    // DNS rebinding: only the loopback name with this port
    assert_eq!(raw(port, "GET", "/", &[("Host", "evil.example")], None).status, 421);
    assert_eq!(raw(port, "GET", "/", &[("Host", "127.0.0.1")], None).status, 421);
    assert_eq!(raw(port, "GET", "/__studio/api/info", &[("Host", "evil.example:80"), (TOKEN_HEADER, TOKEN)], None).status, 421);
    assert_eq!(raw(port, "GET", "/", &[("Host", &format!("localhost:{port}"))], None).status, 200);
    // the Agent panel proxy is not part of this host
    // the agent proxy is not ported; its routes sit behind the same token check
    assert_eq!(raw(port, "GET", "/__studio/agent/health", &[], None).status, 401);
}

#[test]
fn every_api_route_without_a_token_answers_401() {
    let e = Env::new(false, None);
    let port = e.port();
    for route in ROUTES {
        let path = format!("{API_PREFIX}{}", route.path);
        let body = (route.method == "POST").then_some("{}");
        let r = raw(port, route.method, &path, &[("Content-Type", "application/json")], body);
        assert_eq!(r.status, 401, "{} {path}", route.method);
        let r = raw(port, route.method, &path, &[("Content-Type", "application/json"), (TOKEN_HEADER, "wrong")], body);
        assert_eq!(r.status, 401, "{} {path} with a wrong token", route.method);
    }
}

#[test]
fn every_api_route_with_a_foreign_host_answers_421_even_with_the_token() {
    let e = Env::new(false, None);
    let port = e.port();
    for route in ROUTES {
        let path = format!("{API_PREFIX}{}", route.path);
        let body = (route.method == "POST").then_some("{}");
        let headers = [("Host", "evil.example"), ("Content-Type", "application/json"), (TOKEN_HEADER, TOKEN)];
        assert_eq!(raw(port, route.method, &path, &headers, body).status, 421, "{} {path}", route.method);
    }
}

#[test]
fn api_guards_in_order() {
    let e = Env::new(false, None);
    let port = e.port();
    let body = |r: &Resp| (r.status, r.body.clone());
    // 1. Sec-Fetch-Site (before the token)
    let r = raw(port, "GET", "/__studio/api/info", &[("Sec-Fetch-Site", "cross-site")], None);
    assert_eq!(body(&r), (403, r#"{"ok":false,"code":"E_ORIGIN","message":"cross-site requests are not allowed"}"#.into()));
    assert_eq!(r.h("content-type"), Some("application/json"));
    assert_eq!(r.h("cache-control"), Some("no-store"));
    assert_eq!(r.h("x-content-type-options"), Some("nosniff"));
    for site in ["same-origin", "none"] {
        assert_eq!(raw(port, "GET", "/__studio/api/info", &[("Sec-Fetch-Site", site), (TOKEN_HEADER, TOKEN)], None).status, 200);
    }
    assert_eq!(raw(port, "GET", "/__studio/api/info", &[("Sec-Fetch-Site", "same-site"), (TOKEN_HEADER, TOKEN)], None).status, 403);
    // 2. Content-Type of a POST (before the token)
    let r = raw(port, "POST", "/__studio/api/open", &[("Content-Type", "text/plain")], Some("{}"));
    assert_eq!(body(&r), (415, r#"{"ok":false,"code":"E_BAD_REQUEST","message":"request body must be application/json"}"#.into()));
    assert_eq!(raw(port, "POST", "/__studio/api/open", &[], Some("{}")).status, 415);
    assert_eq!(raw(port, "POST", "/__studio/api/open", &[("Content-Type", "application/jsonx")], Some("{}")).status, 415);
    assert_eq!(raw(port, "POST", "/__studio/api/open", &[("Content-Type", "Application/JSON ; charset=utf-8")], Some("{}")).status, 401);
    // 3. token
    for t in [None, Some("wrong"), Some("testtoken012345678"), Some("testtoken01234567890")] {
        let h: Vec<(&str, &str)> = t.map(|t| (TOKEN_HEADER, t)).into_iter().collect();
        let r = raw(port, "GET", "/__studio/api/info", &h, None);
        assert_eq!(body(&r), (401, r#"{"ok":false,"code":"E_UNAUTHORIZED","message":"missing or wrong studio token"}"#.into()));
    }
    // 4. Origin
    let r = raw(port, "GET", "/__studio/api/info", &[(TOKEN_HEADER, TOKEN), ("Origin", "http://evil.example")], None);
    assert_eq!(body(&r), (403, r#"{"ok":false,"code":"E_ORIGIN","message":"origin http://evil.example not allowed"}"#.into()));
    for o in [format!("http://127.0.0.1:{port}"), format!("http://localhost:{port}"), "http://localhost:5173".to_string()] {
        assert_eq!(raw(port, "GET", "/__studio/api/info", &[(TOKEN_HEADER, TOKEN), ("Origin", &o)], None).status, 200, "{o}");
    }
    // routes
    let r = e.get("/__studio/api/nope");
    assert_eq!(body(&r), (404, r#"{"ok":false,"code":"E_NOT_FOUND","message":"no API GET nope"}"#.into()));
    assert_eq!(code(&e.post("/__studio/api/info", "{}")), (404, "E_NOT_FOUND".into()));
    // bodies
    assert_eq!(code(&e.post("/__studio/api/open", "not json")), (400, "E_BAD_REQUEST".into()));
    assert_eq!(code(&e.post("/__studio/api/open", "null")), (400, "E_BAD_REQUEST".into()));
    let big = format!("{{\"dir\":\"{}\"}}", "a".repeat(70 * 1024));
    assert_eq!(code(&e.post("/__studio/api/open", &big)), (413, "E_TOO_LARGE".into()));
}

#[test]
fn info_templates_create_open_and_recents() {
    let e = Env::new(false, None);
    let info = e.get("/__studio/api/info").j();
    assert_eq!(
        info.get("templates").unwrap().compact(),
        r#"[{"id":"tpl-a","name":"Template A","description":"d","width":1280,"height":720,"fps":24,"scenes":2,"frames":42}]"#
    );
    assert_eq!(info.get("recents").unwrap().compact(), "[]");
    assert_eq!(info.get("projects").unwrap().compact(), "[]");
    assert_eq!(info.get("open").unwrap().compact(), "[]");
    assert_eq!(info.get("workspaceDir").and_then(J::as_str), Some(e.p("workspace").to_str().unwrap()));
    assert_eq!(info.get("coreCommit").and_then(J::as_str), Some("abc123"));
    assert_eq!(info.get("telemetry"), Some(&J::Null));

    // create from a template: sources and assets, never .mosio or out
    let r = e.post("/__studio/api/create", r#"{"template":"tpl-a","name":"My Video"}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let o = r.j();
    let dest = e.p("workspace/My Video");
    assert_eq!(o.get("projectId").and_then(J::as_str), Some(dest.to_str().unwrap()));
    assert_eq!(o.get("name").and_then(J::as_str), Some("Template A"));
    assert_eq!(o.get("ws").and_then(J::as_str), Some("ws://127.0.0.1:9/rpc"));
    assert_eq!(o.get("token").and_then(J::as_str), Some("bridgetoken"));
    assert_eq!(o.get("bridgeUrl").and_then(J::as_str), Some("http://127.0.0.1:9"));
    assert!(dest.join("mosio.json").is_file() && dest.join("scenes/a.html").is_file());
    assert!(!dest.join(".mosio").exists() && !dest.join("out").exists());
    assert_eq!(e.fake.started.lock().unwrap().len(), 1);
    // opening it again reuses the bridge
    let again = e.post("/__studio/api/open", &format!("{{\"dir\":{}}}", J::from(dest.to_str().unwrap()).compact())).j();
    assert_eq!(again.get("token").and_then(J::as_str), Some("bridgetoken"));
    assert_eq!(e.fake.started.lock().unwrap().len(), 1);

    let info = e.get("/__studio/api/info").j();
    assert_eq!(
        info.get("open").unwrap().compact(),
        format!("[{{\"projectId\":{},\"name\":\"Template A\"}}]", J::from(dest.to_str().unwrap()).compact())
    );
    let recents = info.get("recents").unwrap().as_arr().unwrap().clone();
    assert_eq!(recents.len(), 1);
    assert_eq!(recents[0].get("projectId").and_then(J::as_str), Some(dest.to_str().unwrap()));
    let opened = recents[0].get("openedAt").and_then(J::as_str).unwrap();
    assert!(opened.len() == 24 && opened.ends_with('Z') && opened.as_bytes()[10] == b'T', "{opened}");
    let projects = info.get("projects").unwrap().as_arr().unwrap().clone();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].get("folder").and_then(J::as_str), Some("My Video"));
    assert_eq!(projects[0].get("name").and_then(J::as_str), Some("Template A"));
    assert_eq!(projects[0].get("width"), Some(&J::from(1280usize)));
    let text = std::fs::read_to_string(e.p("state/recents.json")).unwrap();
    assert!(text.starts_with("[\n  {\n    \"projectId\": ") && text.ends_with("}\n]\n"), "{text}");

    // errors
    assert_eq!(code(&e.post("/__studio/api/create", r#"{"template":"tpl-a","name":"My Video"}"#)), (409, "E_EXISTS".into()));
    assert_eq!(code(&e.post("/__studio/api/create", r#"{"template":"nope","name":"X"}"#)), (404, "E_UNKNOWN_TEMPLATE".into()));
    assert_eq!(code(&e.post("/__studio/api/create", r#"{"template":"faults","name":"X"}"#)), (404, "E_UNKNOWN_TEMPLATE".into()));
    assert_eq!(code(&e.post("/__studio/api/create", r#"{"template":"tpl-a","name":"../x"}"#)), (400, "E_BAD_NAME".into()));
    assert_eq!(code(&e.post("/__studio/api/create", r#"{"template":"tpl-a"}"#)), (400, "E_BAD_NAME".into()));

    // a deleted project drops out of recents
    std::fs::remove_dir_all(&dest).unwrap();
    assert_eq!(e.get("/__studio/api/info").j().get("recents").unwrap().compact(), "[]");
}

#[test]
fn open_is_confined() {
    let e = Env::new(false, None);
    let outside = e.p("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("mosio.json"), r#"{"mosio":0,"name":"Out"}"#).unwrap();
    let open = |dir: &str, confirm: bool| {
        e.post("/__studio/api/open", &format!("{{\"dir\":{},\"confirmOutside\":{confirm}}}", J::from(dir).compact()))
    };
    assert_eq!(code(&open("relative/path", false)), (400, "E_BAD_REQUEST".into()));
    assert_eq!(code(&open(e.p("missing").to_str().unwrap(), false)), (404, "E_NOT_FOUND".into()));
    assert_eq!(code(&open(outside.to_str().unwrap(), false)), (403, "E_OUTSIDE_WORKSPACE".into()));
    assert_eq!(
        code(&e.post(
            "/__studio/api/open",
            &format!("{{\"dir\":{},\"confirmOutside\":\"true\"}}", J::from(outside.to_str().unwrap()).compact())
        )),
        (403, "E_OUTSIDE_WORKSPACE".into())
    );
    // a symlink inside the workspace to an outside folder is judged by its target
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, e.p("workspace/link")).unwrap();
        assert_eq!(code(&open(e.p("workspace/link").to_str().unwrap(), false)), (403, "E_OUTSIDE_WORKSPACE".into()));
    }
    // a file is not a project, a folder without mosio.json neither
    assert_eq!(code(&open(e.p("secret.txt").to_str().unwrap(), true)), (400, "E_NOT_A_PROJECT".into()));
    let empty = e.p("workspace/empty");
    std::fs::create_dir_all(&empty).unwrap();
    let r = open(empty.to_str().unwrap(), false);
    assert_eq!(code(&r), (400, "E_NOT_A_PROJECT".into()));
    assert!(r.j().get("message").and_then(J::as_str).unwrap().contains("has no readable mosio.json ("));
    // confirmed: opens, and is then known (recents) so it opens again without confirmation
    assert_eq!(open(outside.to_str().unwrap(), true).status, 200);
    assert_eq!(open(outside.to_str().unwrap(), false).status, 200);
    // a folder in the workspace needs no confirmation
    let inside = e.p("workspace/inside");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::write(inside.join("mosio.json"), r#"{"mosio":0}"#).unwrap();
    let r = open(inside.to_str().unwrap(), false);
    assert_eq!(r.status, 200);
    // no name in the manifest: the folder name
    assert_eq!(r.j().get("name").and_then(J::as_str), Some("inside"));
}

#[test]
fn settings_and_core_override() {
    let e = Env::new(false, None);
    let r = e.get("/__studio/api/settings").j();
    assert_eq!(r.get("settings").unwrap().compact(), r#"{"theme":"dark","renderPreset":"default","agentHostUrl":"","coreBin":null}"#);
    assert_eq!(r.get("coreOverrideAllowed"), Some(&J::Bool(false)));
    assert_eq!(r.get("core").unwrap().get("source").and_then(J::as_str), Some("host"));
    assert_eq!(r.get("core").unwrap().get("status").and_then(J::as_str), Some("missing"));
    let r = e.post("/__studio/api/settings", r#"{"theme":"light","renderPreset":"hq"}"#).j();
    assert_eq!(r.get("settings").unwrap().get("theme").and_then(J::as_str), Some("light"));
    assert_eq!(e.get("/__studio/api/settings").j().get("settings").unwrap().get("renderPreset").and_then(J::as_str), Some("hq"));
    let bad = e.post("/__studio/api/settings", r#"{"theme":"red"}"#);
    assert_eq!(
        (bad.status, bad.body.as_str()),
        (400, r#"{"ok":false,"code":"E_BAD_SETTINGS","message":"theme must be \"dark\" or \"light\""}"#)
    );
    assert_eq!(code(&e.post("/__studio/api/settings", r#"{"agentHostUrl":"http://example.com"}"#)), (400, "E_BAD_SETTINGS".into()));
    // the override is off: neither a check nor a save
    assert_eq!(code(&e.post("/__studio/api/core-check", r#"{"path":"/bin/sh"}"#)), (403, "E_CORE_OVERRIDE_DISABLED".into()));
    assert_eq!(
        code(&e.post("/__studio/api/settings", r#"{"coreBin":"/bin/sh","confirmCore":true}"#)),
        (403, "E_CORE_OVERRIDE_DISABLED".into())
    );

    // on: static check, confirmation, canonical storage; it is used for the next bridge
    let e = Env::new(true, None);
    assert_eq!(e.get("/__studio/api/settings").j().get("coreOverrideAllowed"), Some(&J::Bool(true)));
    assert_eq!(code(&e.post("/__studio/api/core-check", r#"{"path":"relative"}"#)), (400, "E_BAD_SETTINGS".into()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(e.dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let bin = e.p("mycore.sh");
        std::fs::write(&bin, "#!/bin/sh\necho 'mosio 1.2.3'\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let chk = e.post("/__studio/api/core-check", &format!("{{\"path\":{}}}", J::from(bin.to_str().unwrap()).compact())).j();
        assert_eq!(chk.get("safe"), Some(&J::Bool(true)), "{}", chk.compact());
        let body = |confirm: &str| format!("{{\"coreBin\":{}{confirm}}}", J::from(bin.to_str().unwrap()).compact());
        assert_eq!(code(&e.post("/__studio/api/settings", &body(""))), (409, "E_CONFIRM_REQUIRED".into()));
        let saved = e.post("/__studio/api/settings", &body(",\"confirmCore\":true")).j();
        assert_eq!(saved.get("settings").unwrap().get("coreBin").and_then(J::as_str), Some(bin.to_str().unwrap()));
        assert_eq!(saved.get("core").unwrap().get("source").and_then(J::as_str), Some("settings"));
        assert_eq!(saved.get("core").unwrap().get("version").and_then(J::as_str), Some("mosio 1.2.3"));
        let r = e.post("/__studio/api/create", r#"{"template":"tpl-a","name":"WithOverride"}"#);
        assert_eq!(r.status, 200);
        assert_eq!(e.fake.started.lock().unwrap()[0].1, bin);
        // a writable override no longer passes
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(code(&e.post("/__studio/api/settings", &body(",\"confirmCore\":true"))), (400, "E_BAD_SETTINGS".into()));
        assert_eq!(e.get("/__studio/api/settings").j().get("core").unwrap().get("source").and_then(J::as_str), Some("host"));
    }
}

#[test]
fn primitives_create_video_and_add_scene() {
    let e = Env::new(false, None);
    let list = e.get("/__studio/api/primitives").j();
    let prims = list.get("primitives").unwrap().as_arr().unwrap();
    assert!(prims.len() >= 70);
    assert_eq!(prims[0].as_arr(), None);
    let tc = prims.iter().find(|p| p.get("id").and_then(J::as_str) == Some("title-card")).unwrap();
    assert!(tc.get("frames").and_then(J::as_f64).is_some());

    let bad = |body: &str| code(&e.post("/__studio/api/create-video", body));
    assert_eq!(bad(r#"{"kind":"blank","name":"","ratio":"16:9","fps":30,"duration_s":10}"#), (400, "E_BAD_NAME".into()));
    assert_eq!(bad(r#"{"kind":"blank","name":"V","ratio":"4:3","fps":30,"duration_s":10}"#), (400, "E_BAD_REQUEST".into()));
    assert!(!e.p("workspace/V").exists(), "a refused video leaves no folder");
    assert_eq!(bad(r#"{"kind":"movie","name":"V","ratio":"16:9","fps":30,"duration_s":10}"#), (400, "E_BAD_REQUEST".into()));
    assert!(!e.p("workspace/V").exists());
    let r = e.post("/__studio/api/create-video", r#"{"kind":"blank","name":"V","ratio":"9:16","fps":30,"duration_s":5}"#);
    assert_eq!(r.status, 200, "{}", r.body);
    let o = r.j();
    let dir = e.p("workspace/V");
    assert_eq!(o.get("projectId").and_then(J::as_str), Some(dir.to_str().unwrap()));
    assert_eq!(o.get("name").and_then(J::as_str), Some("V"));
    let m = J::parse(&std::fs::read_to_string(dir.join("mosio.json")).unwrap()).unwrap();
    assert_eq!((m.get("width"), m.get("height")), (Some(&J::from(1080usize)), Some(&J::from(1920usize))));
    assert_eq!(m.get("scenes").unwrap().as_arr().unwrap().len(), 1);
    assert_eq!(
        code(&e.post("/__studio/api/create-video", r#"{"kind":"blank","name":"V","ratio":"9:16","fps":30,"duration_s":5}"#)),
        (409, "E_EXISTS".into())
    );

    let add = |p: &str, prim: &str, id: Option<&str>| {
        let idp = id.map(|i| format!(",\"id\":\"{i}\"")).unwrap_or_default();
        e.post("/__studio/api/add-scene", &format!("{{\"projectId\":{},\"primitive\":\"{prim}\"{idp}}}", J::from(p).compact()))
    };
    let r = add(dir.to_str().unwrap(), "title-card", None);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.j().get("sceneId").and_then(J::as_str), Some("title-card"));
    assert_eq!(add(dir.to_str().unwrap(), "title-card", None).j().get("sceneId").and_then(J::as_str), Some("title-card-2"));
    assert_eq!(code(&add(dir.to_str().unwrap(), "title-card", Some("intro"))), (409, "E_EXISTS".into()));
    assert_eq!(code(&add(dir.to_str().unwrap(), "no-such", None)), (404, "E_UNKNOWN_PRIMITIVE".into()));
    // never to a project this host has not opened, or by another spelling of the path
    assert_eq!(code(&add(e.p("workspace").to_str().unwrap(), "title-card", None)), (409, "E_NOT_OPEN".into()));
    assert_eq!(code(&add(&format!("{}/../V", dir.display()), "title-card", None)), (409, "E_NOT_OPEN".into()));
    assert_eq!(code(&e.post("/__studio/api/add-scene", "{}")), (409, "E_NOT_OPEN".into()));
}

#[test]
#[cfg(unix)]
fn takes_and_merge_run_the_core() {
    let script = r#"#!/bin/sh
case "$1 $2" in
  "take list") echo '{"ok":true,"current":"main","takes":[{"name":"main","current":true}]}';;
  "merge --dry-run") echo "{\"merge\":\"clean\",\"dry_run\":true,\"args\":\"$*\",\"conflicts\":[]}";;
  "merge --author=human:studio") case "$*" in
      *conflicted*) echo '{"ok":false,"code":"E_MERGE_CONFLICT","error":"conflicts"}'; exit 2;;
      *dirty*) echo '{"ok":false,"code":"E_TAKE_DIRTY","error":"uncommitted changes in /home/u/a/b"}'; exit 2;;
      *unrelated*) echo '{"ok":false,"code":"E_MERGE_UNRELATED","error":"no common base"}'; exit 2;;
      *) echo "{\"merge\":\"clean\",\"args\":\"$*\"}";;
    esac;;
  *) echo "{\"ok\":false,\"code\":\"E_WEIRD\",\"error\":\"boom\"}"; exit 2;;
esac
"#;
    let e = Env::new(false, Some(script));
    let dir = e.p("workspace/P");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mosio.json"), r#"{"mosio":0,"name":"P"}"#).unwrap();
    let dir_s = dir.to_str().unwrap().to_string();
    let dj = J::from(dir_s.as_str()).compact();
    // not open yet
    assert_eq!(code(&e.get(&format!("/__studio/api/takes?project={dir_s}"))), (409, "E_NOT_OPEN".into()));
    assert_eq!(code(&e.get("/__studio/api/takes")), (409, "E_NOT_OPEN".into()));
    assert_eq!(
        code(&e.post("/__studio/api/merge-preview", &format!("{{\"projectId\":{dj},\"target\":\"t\"}}"))),
        (409, "E_NOT_OPEN".into())
    );
    assert_eq!(e.post("/__studio/api/open", &format!("{{\"dir\":{dj}}}")).status, 200);
    let enc = dir_s.replace('/', "%2F");
    assert_eq!(e.get(&format!("/__studio/api/takes?project={enc}")).body, r#"{"current":"main","takes":[{"current":true,"name":"main"}]}"#);

    let prev = |extra: &str| e.post("/__studio/api/merge-preview", &format!("{{\"projectId\":{dj},\"target\":\"feature/x\"{extra}}}"));
    let r = prev("");
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.j().get("args").and_then(J::as_str), Some(format!("merge --dry-run -- {dir_s} feature/x").as_str()));
    let r = prev(r##","resolutions":[{"key":"f#1","choice":"ours"},{"key":"f#2","choice":{"json":"5"}}]"##);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(
        r.j().get("args").and_then(J::as_str),
        Some(format!("merge --dry-run --resolve=f#1=ours --resolve=f#2=5 -- {dir_s} feature/x").as_str())
    );
    // resolutions are checked before the target
    assert_eq!(code(&prev(r##","resolutions":[{"key":"nohash","choice":"ours"}]"##)), (400, "E_BAD_REQUEST".into()));
    assert_eq!(code(&prev(r#","resolutions":"x""#)), (400, "E_BAD_REQUEST".into()));
    assert_eq!(
        code(&e.post("/__studio/api/merge-preview", &format!("{{\"projectId\":{dj},\"target\":\"-bad\"}}"))),
        (400, "E_BAD_REQUEST".into())
    );
    assert_eq!(code(&e.post("/__studio/api/merge-preview", &format!("{{\"projectId\":{dj}}}"))), (400, "E_BAD_REQUEST".into()));

    let apply =
        |target: &str, extra: &str| e.post("/__studio/api/merge-apply", &format!("{{\"projectId\":{dj},\"target\":\"{target}\"{extra}}}"));
    let r = apply("feature", r#","message":"  ship it  ""#);
    assert_eq!(
        r.j().get("args").and_then(J::as_str),
        Some(format!("merge --author=human:studio --message=ship it -- {dir_s} feature").as_str())
    );
    // a message with a line break is dropped, not an error
    let r = apply("feature", r#","message":"a\nb""#);
    assert_eq!(r.j().get("args").and_then(J::as_str), Some(format!("merge --author=human:studio -- {dir_s} feature").as_str()));
    // conflicts are the answer: the dry-run document
    let r = apply("conflicted", "");
    assert_eq!((r.status, r.j().get("dry_run")), (200, Some(&J::Bool(true))));
    // Core errors keep their code, map to a status, and lose host paths
    let r = apply("dirty", "");
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(r.body, r#"{"ok":false,"code":"E_TAKE_DIRTY","message":"uncommitted changes in <path>"}"#);
    let r = apply("unrelated", "");
    assert_eq!((r.status, r.body.as_str().contains("E_MERGE_UNRELATED")), (400, true), "{}", r.body);
}

#[test]
#[cfg(unix)]
fn core_failure_is_a_500_with_the_core_code() {
    let e = Env::new(false, Some("#!/bin/sh\necho '{\"ok\":false,\"code\":\"E_WEIRD\",\"error\":\"boom\"}'\nexit 2\n"));
    let dir = e.p("workspace/P");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mosio.json"), "{}").unwrap();
    let dj = J::from(dir.to_str().unwrap()).compact();
    assert_eq!(e.post("/__studio/api/open", &format!("{{\"dir\":{dj}}}")).status, 200);
    let r = e.get(&format!("/__studio/api/takes?project={}", dir.to_str().unwrap()));
    assert_eq!((r.status, r.body.as_str()), (500, r#"{"ok":false,"code":"E_WEIRD","message":"boom"}"#));
}

#[test]
fn focus_is_written_coalesced_and_cleared() {
    let e = Env::new(false, None);
    let dir = e.p("workspace/F");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mosio.json"), "{}").unwrap();
    let ds = dir.to_str().unwrap().to_string();
    let dj = J::from(ds.as_str()).compact();
    let focus = |body: &str| e.post("/__studio/api/focus", body);
    // unknown project
    assert_eq!(
        code(&focus(&format!("{{\"projectId\":{dj},\"selection\":null,\"playhead\":null,\"scene_id\":null}}"))),
        (409, "E_NOT_OPEN".into())
    );
    assert_eq!(e.post("/__studio/api/open", &format!("{{\"dir\":{dj}}}")).status, 200);
    // validation (strict)
    assert_eq!(
        code(&focus(&format!("{{\"projectId\":{dj},\"selection\":null,\"playhead\":null,\"scene_id\":null,\"extra\":1}}"))),
        (400, "E_BAD_FOCUS".into())
    );
    assert_eq!(code(&focus("{}")), (400, "E_BAD_FOCUS".into()));
    assert_eq!(
        code(&focus(&format!("{{\"projectId\":{dj},\"selection\":null,\"playhead\":{{\"frame\":-1,\"time_s\":0}},\"scene_id\":null}}"))),
        (400, "E_BAD_FOCUS".into())
    );
    let other = r#"{"schema":"mosio.selection/1","project_id":"/somewhere/else","revision_id":null,"composition_id":"timeline","element_id":null,"frame":0,"scene_frame":null,"time_range":null,"bounding_box":null,"viewport_transform":null,"source_reference":null,"annotation":null,"preview":{"provider":"live-html","exact":false},"mapping":"coordinates"}"#;
    let r = focus(&format!("{{\"projectId\":{dj},\"selection\":{other},\"playhead\":null,\"scene_id\":null}}"));
    assert_eq!(r.body, r#"{"ok":false,"code":"E_BAD_FOCUS","message":"focus: selection.project_id must be the posted projectId"}"#);
    // a write
    let r = focus(&format!(
        "{{\"projectId\":{dj},\"selection\":null,\"playhead\":{{\"frame\":12,\"time_s\":0.4}},\"scene_id\":\"intro\",\"note_id\":\"n3\"}}"
    ));
    assert_eq!(r.status, 200, "{}", r.body);
    let o = r.j();
    assert_eq!((o.get("ok"), o.get("path").and_then(J::as_str)), (Some(&J::Bool(true)), Some(".mosio/focus.json")));
    let file = dir.join(".mosio/focus.json");
    let doc = J::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(doc.get("schema").and_then(J::as_str), Some("mosio.focus/1"));
    assert_eq!(doc.get("updated_at"), o.get("updated_at"));
    assert_eq!(doc.get("host_pid").and_then(J::as_f64), Some(f64::from(std::process::id())));
    assert_eq!(doc.get("scene_id").and_then(J::as_str), Some("intro"));
    assert_eq!(doc.get("note_id").and_then(J::as_str), Some("n3"));
    assert_eq!(doc.get("selection"), Some(&J::Null));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("{\n  \"schema\": \"mosio.focus/1\",\n  \"updated_at\": ") && text.ends_with("\n}\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // no temp files are left behind
    let left: Vec<_> =
        std::fs::read_dir(dir.join(".mosio")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(left, vec!["focus.json".to_string()]);
    // a burst: every request is answered and the file holds a complete, latest-wins document
    let port = e.port();
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let body = format!("{{\"projectId\":{dj},\"selection\":null,\"playhead\":null,\"scene_id\":\"s{i}\"}}");
            std::thread::spawn(move || {
                raw(port, "POST", "/__studio/api/focus", &[(TOKEN_HEADER, TOKEN), ("Content-Type", "application/json")], Some(&body)).status
            })
        })
        .collect();
    for h in handles {
        assert_eq!(h.join().unwrap(), 200);
    }
    assert!(
        J::parse(&std::fs::read_to_string(&file).unwrap()).unwrap().get("scene_id").and_then(J::as_str).is_some_and(|s| s.starts_with('s'))
    );
    // an .mosio that is a link is refused
    #[cfg(unix)]
    {
        let l = e.p("workspace/L");
        std::fs::create_dir_all(&l).unwrap();
        std::fs::write(l.join("mosio.json"), "{}").unwrap();
        let lj = J::from(l.to_str().unwrap()).compact();
        assert_eq!(e.post("/__studio/api/open", &format!("{{\"dir\":{lj}}}")).status, 200);
        std::os::unix::fs::symlink(e.p("workspace"), l.join(".mosio")).unwrap();
        let r = focus(&format!("{{\"projectId\":{lj},\"selection\":null,\"playhead\":null,\"scene_id\":null}}"));
        assert_eq!(code(&r), (409, "E_FOCUS_WRITE".into()));
    }
    // closing the host removes the focus files it wrote, and only those
    let foreign = e.p("workspace/F2");
    std::fs::create_dir_all(foreign.join(".mosio")).unwrap();
    std::fs::write(foreign.join("mosio.json"), "{}").unwrap();
    let fj = J::from(foreign.to_str().unwrap()).compact();
    assert_eq!(e.post("/__studio/api/open", &format!("{{\"dir\":{fj}}}")).status, 200);
    std::fs::write(foreign.join(".mosio/focus.json"), r#"{"host_pid":1}"#).unwrap();
    e.host.close();
    assert!(!file.exists(), "our focus file is removed on close");
    assert!(foreign.join(".mosio/focus.json").exists(), "another host's file is left");
    // F, F2 and, where links exist, L
    assert_eq!(*e.fake.closed.lock().unwrap(), if cfg!(unix) { 3 } else { 2 });
    assert_eq!(e.get("/__studio/api/info").j().get("open").unwrap().compact(), "[]");
}

#[test]
fn agent_presence_reads_heartbeats() {
    let e = Env::new(false, None);
    let dir = e.p("workspace/A");
    std::fs::create_dir_all(dir.join(".mosio/agents")).unwrap();
    std::fs::write(dir.join("mosio.json"), "{}").unwrap();
    let ds = dir.to_str().unwrap().to_string();
    let dj = J::from(ds.as_str()).compact();
    assert_eq!(code(&e.get(&format!("/__studio/api/agent?project={ds}"))), (409, "E_NOT_OPEN".into()));
    assert_eq!(e.post("/__studio/api/open", &format!("{{\"dir\":{dj}}}")).status, 200);
    let r = e.get(&format!("/__studio/api/agent?project={ds}")).j();
    assert_eq!(r.get("connected"), Some(&J::Bool(false)));
    assert_eq!(r.get("connect").and_then(J::as_str), Some("mosio mcp"));
    assert_eq!(r.get("stale_after_s").and_then(J::as_f64), Some(30.0));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let hb = |pid: u64, seen: u64, client: &str| {
        format!(
            "{{\"schema\":\"mosio.agent/1\",\"client\":\"{client}\",\"pid\":{pid},\"started\":{},\"last_seen\":{seen},\"last_tool\":\"edit\"}}",
            now - 100
        )
    };
    std::fs::write(dir.join(".mosio/agents/11.json"), hb(11, now - 2, "claude-code")).unwrap();
    std::fs::write(dir.join(".mosio/agents/12.json"), hb(12, now - 200, "stale-one")).unwrap();
    std::fs::write(dir.join(".mosio/agents/13.json"), "not json").unwrap();
    std::fs::write(dir.join(".mosio/agents/notes.json"), hb(14, now, "ignored-name")).unwrap();
    std::fs::write(dir.join(".mosio/agents/15.json"), format!("{}{}", hb(15, now, "huge"), " ".repeat(20_000))).unwrap();
    #[cfg(unix)]
    {
        std::fs::write(e.p("elsewhere.json"), hb(16, now, "linked")).unwrap();
        std::os::unix::fs::symlink(e.p("elsewhere.json"), dir.join(".mosio/agents/16.json")).unwrap();
    }
    let r = e.get(&format!("/__studio/api/agent?project={ds}")).j();
    assert_eq!(r.get("connected"), Some(&J::Bool(true)));
    assert_eq!(r.get("count").and_then(J::as_f64), Some(1.0));
    assert_eq!(r.get("client").and_then(J::as_str), Some("claude-code"));
    assert_eq!(r.get("last_tool").and_then(J::as_str), Some("edit"));
    let agents = r.get("agents").unwrap().as_arr().unwrap();
    assert_eq!(agents.iter().filter_map(|a| a.get("client").and_then(J::as_str)).collect::<Vec<_>>(), vec!["claude-code", "stale-one"]);
    assert_eq!(agents[1].get("connected"), Some(&J::Bool(false)));
    // `.mosio/agents` as a link is nobody home
    #[cfg(unix)]
    {
        std::fs::rename(dir.join(".mosio/agents"), e.p("real-agents")).unwrap();
        std::os::unix::fs::symlink(e.p("real-agents"), dir.join(".mosio/agents")).unwrap();
        assert_eq!(e.get(&format!("/__studio/api/agent?project={ds}")).j().get("count").and_then(J::as_f64), Some(0.0));
    }
}

#[test]
fn path_and_extension_helpers() {
    assert_eq!(pathname_of("/a/../b").as_deref(), Some("/b"));
    assert_eq!(pathname_of("/a/./b/").as_deref(), Some("/a/b/"));
    assert_eq!(pathname_of("/a/%2e%2E/b").as_deref(), Some("/b"));
    assert_eq!(pathname_of("//").as_deref(), None);
    assert_eq!(pathname_of("//host/x").as_deref(), Some("/x"));
    assert_eq!(pathname_of("/..").as_deref(), Some("/"));
    assert_eq!(extname("/a/b.js"), ".js");
    assert_eq!(extname("/a/.hidden"), "");
    assert_eq!(extname("/a.b/c"), "");
    assert!(token_ok("abc", "abc") && !token_ok("abc", "abd") && !token_ok("abc", "ab"));
}
