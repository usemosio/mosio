//! `mosio cloud` against a local mock of Mosio Cloud's `/v1` REST API (fixtures in tests/fixtures/cloud, shaped like
//! the cloud's recorded contract answers). The credentials file is written by the test; no sign-in happens.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cloud").join(name)).unwrap()
}

#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    auth: Option<String>,
    body: String,
}

struct Mock {
    base: String,
    log: Arc<Mutex<Vec<Req>>>,
}

fn read_request(s: &mut std::net::TcpStream) -> Option<Req> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let len: usize =
        head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
    while buf.len() < head_end + len {
        let n = s.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let mut first = head.lines().next()?.split_whitespace();
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let auth =
        head.lines().find_map(|l| l.strip_prefix("Authorization: ").or_else(|| l.strip_prefix("authorization: "))).map(str::to_string);
    Some(Req { method, path, auth, body: String::from_utf8_lossy(&buf[head_end..head_end + len]).to_string() })
}

impl Mock {
    /// `/v1` answers; a request with the stale token `old-token` gets the cloud's 401, `/oauth/token` refreshes.
    fn start() -> Mock {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let log: Arc<Mutex<Vec<Req>>> = Default::default();
        let lg = log.clone();
        std::thread::spawn(move || {
            for stream in l.incoming() {
                let Ok(mut s) = stream else { break };
                let Some(req) = read_request(&mut s) else { continue };
                lg.lock().unwrap().push(req.clone());
                let (path, query) = req.path.split_once('?').unwrap_or((req.path.as_str(), ""));
                let _ = query;
                let (status, body) = if req.path.starts_with("/oauth/token") {
                    (200, json!({ "access_token": "fresh-token", "expires_in": 3600, "refresh_token": "rotated-refresh" }).to_string())
                } else if req.auth.as_deref() == Some("Bearer old-token") {
                    (401, fixture("unauthorized.json"))
                } else {
                    match (req.method.as_str(), path) {
                        ("GET", "/v1/videos/vid_done") => (200, fixture("video_done.json")),
                        ("GET", "/v1/videos/vid_missing") => (404, fixture("video_not_found.json")),
                        ("POST", "/v1/videos/vid_queued/cancel") => (200, fixture("video_canceled.json")),
                        ("GET", "/v1/media/upl_ready") => (200, fixture("media_detail.json")),
                        ("GET", "/v1/media/assets%2Fmedia%2Fupl_ready.mp4") => (200, fixture("media_detail.json")),
                        ("GET", "/v1/media/upl_ready/transcript") => (200, fixture("transcript.json")),
                        ("GET", "/v1/media") => (200, fixture("media_list.json")),
                        ("POST", "/v1/media/upl_ready/cutouts") => (202, fixture("cutout.json")),
                        ("POST", "/v1/notes/promote") => (200, fixture("promoted.json")),
                        ("POST", "/v1/media/links") if req.body.contains("busy.example") => (429, fixture("link_busy.json")),
                        ("POST", "/v1/media/links") => (202, fixture("link_accepted.json")),
                        ("POST", "/v1/compositions") => (201, fixture("composition_queued.json")),
                        ("GET", "/v1/notes") => (200, fixture("notes_list.json")),
                        ("GET", p) if p.starts_with("/v1/notes?") => (200, fixture("notes_list.json")),
                        ("POST", "/v1/notes") => (201, fixture("note.json")),
                        ("PATCH", "/v1/notes/cnv_0000000000000000") => (404, fixture("note_not_found.json")),
                        ("PATCH", "/v1/notes/cnv_765f05b00c4e7661") if req.body.contains("red") => (400, fixture("note_invalid.json")),
                        ("PATCH", "/v1/notes/cnv_765f05b00c4e7661") => (200, fixture("note.json")),
                        ("DELETE", "/v1/notes/cnv_765f05b00c4e7661") => (200, json!({ "ok": true }).to_string()),
                        _ => (404, fixture("video_not_found.json")),
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes());
            }
        });
        Mock { base, log }
    }

    fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }
}

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        Env { dir: tempfile::tempdir().unwrap() }
    }
    /// A login as `mosio login` leaves it, for the mock as issuer.
    fn login(&self, m: &Mock, token: &str, expires_at: u64, refresh: Option<&str>) {
        let host = m.base.strip_prefix("http://").unwrap();
        let mut e = json!({ "issuer": m.base, "client_id": "mosio-cli", "token_endpoint": format!("{}/oauth/token", m.base),
            "access_token": token, "expires_at": expires_at, "scope": "openid" });
        if let Some(r) = refresh {
            e["refresh_token"] = json!(r);
        }
        let f: PathBuf = self.dir.path().join("mosio/credentials.json");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, json!({ host: e }).to_string()).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mosio"))
            .args(args)
            .env("XDG_CONFIG_HOME", self.dir.path())
            .env("HOME", self.dir.path())
            .env_remove("MOSIO_ISSUER")
            .env_remove("MOSIO_REMOTE_TOKEN")
            .output()
            .unwrap()
    }
}

fn out(o: &Output) -> Value {
    serde_json::from_slice(&o.stdout).unwrap_or_else(|_| panic!("stdout is not JSON: {}", String::from_utf8_lossy(&o.stdout)))
}

fn far() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3600
}

fn call(e: &Env, m: &Mock, tool: &str, args: Value) -> Output {
    e.run(&["cloud", "call", tool, "--args", &args.to_string(), "--issuer", &m.base])
}

#[test]
fn without_a_login_a_cloud_tool_says_to_run_mosio_login() {
    let m = Mock::start();
    let e = Env::new();
    let s = out(&e.run(&["cloud", "status", "--issuer", &m.base]));
    assert_eq!((s["logged_in"].clone(), s["tools"].clone()), (json!(false), json!([])));
    let o = call(&e, &m, "get_status", json!({ "id": "vid_done" }));
    assert!(!o.status.success());
    let v = out(&o);
    assert_eq!(v["code"], "E_NOT_LOGGED_IN");
    assert!(v["error"].as_str().unwrap().contains("mosio login") && v["error"].as_str().unwrap().contains("MOSIO_API_KEY"), "{v}");
    assert!(m.requests().is_empty(), "nothing is sent without a token");
}

#[test]
fn the_video_and_media_tools_call_the_v1_routes_with_the_login_token() {
    let m = Mock::start();
    let e = Env::new();
    e.login(&m, "tok-live", far(), None);
    let s = out(&e.run(&["cloud", "status", "--issuer", &m.base]));
    assert_eq!(s["logged_in"], true);
    assert_eq!(s["tools"], json!(mosio_tools::cloud::NAMES));

    let v = out(&call(&e, &m, "get_status", json!({ "id": "vid_done" })));
    assert_eq!(v["status"], "done");
    assert_eq!(v["output_url"], "https://files.example.test/video.mp4?signature=fixture");

    let v = out(&call(&e, &m, "cancel_video", json!({ "id": "vid_queued" })));
    assert_eq!(v["status"], "canceled");

    let v = out(&call(&e, &m, "inspect_media", json!({ "media_id": "upl_ready" })));
    assert_eq!(v["transcript"]["phrases"][0]["text"], "Halo semua.");
    // a path is one escaped segment; `words` answers from the transcript route with its REST option
    let v = out(&call(&e, &m, "inspect_media", json!({ "media_id": "assets/media/upl_ready.mp4" })));
    assert_eq!(v["status"], "ready");
    out(&call(&e, &m, "inspect_media", json!({ "media_id": "upl_ready", "words": { "from": 0 } })));
    let v = out(&call(&e, &m, "list_media", json!({ "kind": "video" })));
    assert_eq!(v["media"][0]["id"], "upl_ready");
    out(&call(&e, &m, "list_media", json!({})));
    let v = out(&call(&e, &m, "make_cutout", json!({ "media_id": "upl_ready", "from": 1, "to": 4 })));
    assert_eq!(v["status"], "processing");
    let v = out(&call(&e, &m, "promote_notes", json!({ "note_ids": ["cnv_765f05b00c4e7661"], "plan_id": "pln_1123456789abcdef" })));
    assert_eq!(v["revision"], 2);

    let v = out(&call(&e, &m, "import_reference", json!({ "url": "https://www.instagram.com/reel/xyz/" })));
    assert_eq!(v["status"], "processing");

    let reqs = m.requests();
    assert!(reqs.iter().all(|r| r.auth.as_deref() == Some("Bearer tok-live")), "every call carries the login token");
    let line = |i: usize| format!("{} {}", reqs[i].method, reqs[i].path);
    assert_eq!(line(0), "GET /v1/videos/vid_done");
    assert_eq!(line(1), "POST /v1/videos/vid_queued/cancel");
    assert_eq!(line(2), "GET /v1/media/upl_ready");
    assert_eq!(line(3), "GET /v1/media/assets%2Fmedia%2Fupl_ready.mp4");
    assert_eq!(line(4), "GET /v1/media/upl_ready/transcript?words=true");
    assert_eq!(line(5), "GET /v1/media?kind=video");
    assert_eq!(line(6), "GET /v1/media");
    assert_eq!(line(7), "POST /v1/media/upl_ready/cutouts");
    assert_eq!(serde_json::from_str::<Value>(&reqs[7].body).unwrap(), json!({ "from": 1.0, "to": 4.0 }));
    assert_eq!(line(8), "POST /v1/notes/promote");
    assert_eq!(
        serde_json::from_str::<Value>(&reqs[8].body).unwrap(),
        json!({ "note_ids": ["cnv_765f05b00c4e7661"], "plan_id": "pln_1123456789abcdef" })
    );
    assert_eq!(serde_json::from_str::<Value>(&reqs[9].body).unwrap(), json!({ "url": "https://www.instagram.com/reel/xyz/" }));
}

#[test]
fn cloud_errors_keep_their_code_and_a_refused_token_says_to_log_in_again() {
    let m = Mock::start();
    let e = Env::new();
    e.login(&m, "tok-live", far(), None);
    let v = out(&call(&e, &m, "get_status", json!({ "id": "vid_missing" })));
    assert_eq!(v["code"], "E_CLOUD_NOT_FOUND");
    assert!(v["error"].as_str().unwrap().contains("Video tidak ditemukan"));
    let v = out(&call(&e, &m, "import_reference", json!({ "url": "https://busy.example/v" })));
    assert_eq!(v["code"], "E_CLOUD_MEDIA_BUSY");
    // a bad argument never reaches the network
    let n = m.requests().len();
    let v = out(&call(&e, &m, "get_status", json!({})));
    assert_eq!(v["code"], "E_INVALID_ARGUMENT");
    assert_eq!(m.requests().len(), n);
    // the cloud refuses the token
    e.login(&m, "old-token", far(), None);
    let v = out(&call(&e, &m, "get_status", json!({ "id": "vid_done" })));
    assert_eq!(v["code"], "E_CLOUD_UNAUTHORIZED");
    assert!(v["error"].as_str().unwrap().contains("mosio login"));
}

#[test]
fn an_expired_token_is_refreshed_before_the_call() {
    let m = Mock::start();
    let e = Env::new();
    e.login(&m, "old-token", 1, Some("refresh-1"));
    let v = out(&call(&e, &m, "get_status", json!({ "id": "vid_done" })));
    assert_eq!(v["status"], "done");
    let reqs = m.requests();
    assert!(reqs[0].path.starts_with("/oauth/token"), "refresh first");
    assert_eq!(reqs[1].auth.as_deref(), Some("Bearer fresh-token"));
    let f: Value = serde_json::from_slice(&std::fs::read(e.dir.path().join("mosio/credentials.json")).unwrap()).unwrap();
    assert_eq!(f[m.base.strip_prefix("http://").unwrap()]["refresh_token"], "rotated-refresh");
}

#[test]
fn only_cloud_tools_can_be_called() {
    let m = Mock::start();
    let e = Env::new();
    e.login(&m, "tok-live", far(), None);
    let v = out(&call(&e, &m, "write_file", json!({})));
    assert_eq!(v["code"], "E_INVALID_ARGUMENT");
}

#[test]
fn render_and_notes_tools_call_the_v1_routes() {
    let m = Mock::start();
    let e = Env::new();
    e.login(&m, "tok-live", far(), None);

    // `preview_id` is for the cloud's video card only: the REST body never carries it
    let v =
        out(&call(&e, &m, "render_composition", json!({ "html": "<html></html>", "title": "T", "quality": "draft", "preview_id": "x" })));
    assert_eq!(v["status"], "queued");
    let n = out(&call(&e, &m, "render_composition", json!({ "title": "no html" })));
    assert_eq!(n["code"], "E_INVALID_ARGUMENT");

    let v = out(&call(&e, &m, "list_notes", json!({ "q": "riset baru", "kind": "idea", "limit": 5, "include_promoted": true })));
    assert_eq!(v["notes"][0]["id"], "cnv_765f05b00c4e7661");
    out(&call(&e, &m, "list_notes", json!({})));
    let v = out(&call(&e, &m, "add_note", json!({ "kind": "idea", "title": "Dari API", "tags": ["api"] })));
    assert_eq!(v["source"], "API");
    let v = out(&call(&e, &m, "update_note", json!({ "id": "cnv_765f05b00c4e7661", "title": "Baru" })));
    assert_eq!(v["id"], "cnv_765f05b00c4e7661");
    let v = out(&call(&e, &m, "delete_note", json!({ "id": "cnv_765f05b00c4e7661" })));
    assert_eq!(v["ok"], true);

    let reqs = m.requests();
    assert!(reqs.iter().all(|r| r.auth.as_deref() == Some("Bearer tok-live")));
    let line = |i: usize| format!("{} {}", reqs[i].method, reqs[i].path);
    assert_eq!(line(0), "POST /v1/compositions");
    assert_eq!(serde_json::from_str::<Value>(&reqs[0].body).unwrap(), json!({ "html": "<html></html>", "title": "T", "quality": "draft" }));
    assert_eq!(line(1), "GET /v1/notes?q=riset%20baru&kind=idea&limit=5&include_promoted=true");
    assert_eq!(line(2), "GET /v1/notes");
    assert_eq!(line(3), "POST /v1/notes");
    assert_eq!(line(4), "PATCH /v1/notes/cnv_765f05b00c4e7661");
    assert_eq!(serde_json::from_str::<Value>(&reqs[4].body).unwrap(), json!({ "title": "Baru" }), "the id is in the path only");
    assert_eq!(line(5), "DELETE /v1/notes/cnv_765f05b00c4e7661");
}

#[test]
fn note_errors_keep_the_cloud_code_and_without_a_login_notes_say_to_log_in() {
    let m = Mock::start();
    let e = Env::new();
    let v = out(&call(&e, &m, "add_note", json!({ "kind": "idea", "title": "x" })));
    assert_eq!(v["code"], "E_NOT_LOGGED_IN");
    assert!(m.requests().is_empty());
    e.login(&m, "tok-live", far(), None);
    let v = out(&call(&e, &m, "update_note", json!({ "id": "cnv_0000000000000000", "title": "x" })));
    assert_eq!(v["code"], "E_CLOUD_NOT_FOUND");
    let v = out(&call(&e, &m, "update_note", json!({ "id": "cnv_765f05b00c4e7661", "color": "red" })));
    assert_eq!(v["code"], "E_CLOUD_INVALID_INPUT");
    let v = out(&call(&e, &m, "add_note", json!({ "title": "no kind" })));
    assert_eq!(v["code"], "E_INVALID_ARGUMENT");
}
