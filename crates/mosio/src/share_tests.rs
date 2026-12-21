//! Tests of `share`: the path rule, the tree packing, the link file, error mapping, the auth header and the
//! `--share` / `--cloud` request sequences against a mock cloud on 127.0.0.1.

use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::{Arc, Mutex};

fn project(files: &[(&str, &[u8])]) -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    for (p, b) in files {
        let f = d.path().join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, b).unwrap();
    }
    d
}

#[test]
fn the_path_rule_is_the_clouds() {
    for ok in ["mosio.json", "scenes/a b.html", "assets/img/Logo-2@2x_final.png", &"a".repeat(240)] {
        assert!(path_ok(ok), "{ok}");
    }
    for bad in
        ["", "/abs.html", "a//b", "a/./b", "../x", "a/..", "dir/", "caf\u{e9}.png", "a\\b", "a:b", "a#b.png", "a+b", &"a".repeat(241)]
    {
        assert!(!path_ok(bad), "{bad:?}");
    }
}

#[test]
fn packing_skips_review_mosio_and_out_and_hashes_the_json() {
    let d = project(&[
        ("mosio.json", b"{\"name\":\"x\"}"),
        ("scenes/a.html", b"<p>hi</p>"),
        ("review/notes.json", b"{}"),
        ("review/deep/more.json", b"{}"),
        (".mosio/cloud.json", b"{}"),
        ("out/final.mp4", b"video"),
        ("reviewer.txt", b"kept"),
    ]);
    let p = pack(d.path(), &[]).unwrap();
    let v: Value = serde_json::from_slice(&p.json).unwrap();
    assert_eq!(v["entry"], "mosio.json");
    let paths: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["mosio.json", "reviewer.txt", "scenes/a.html"]);
    let a = v["files"].as_array().unwrap().iter().find(|f| f["path"] == "scenes/a.html").unwrap();
    assert_eq!(a["base64"], "PHA+aGk8L3A+");
    assert_eq!(p.sha256, hex(&Sha256::digest(&p.json)));
    assert_eq!(p.sha256.len(), 64);
    assert_eq!((p.files, p.raw_bytes), (3, 12 + 4 + 9));
}

#[test]
fn the_render_output_inside_the_project_is_not_packed() {
    let d =
        project(&[("mosio.json", b"{}"), ("video.mp4", b"v"), ("video.frames.json", b"{}"), ("video.trace.json", b"{}"), ("a.html", b"a")]);
    let out = d.path().join("video.mp4");
    let files = tree_files(d.path(), &crate::cli::own_outputs(&out)).unwrap();
    assert_eq!(files, ["a.html", "mosio.json"]);
}

#[test]
fn bad_names_fail_with_the_list_and_a_fix() {
    let d = project(&[("mosio.json", b"{}"), ("assets/caf\u{e9}.png", b"x"), ("assets/a+b.png", b"x")]);
    let e = pack(d.path(), &[]).err().unwrap().to_string();
    assert!(e.starts_with("E_SHARE_PATH:") && e.contains("caf\u{e9}.png") && e.contains("a+b.png") && e.contains("Rename"), "{e}");
}

#[test]
fn a_project_without_a_manifest_is_refused() {
    let d = project(&[("a.html", b"x")]);
    assert!(pack(d.path(), &[]).err().unwrap().to_string().starts_with("E_NOT_A_PROJECT"));
}

#[test]
fn too_large_names_the_five_biggest_files() {
    let d = project(&[("mosio.json", b"{}")]);
    for (i, mib) in [10u64, 9, 8, 7, 6, 5, 4].iter().enumerate() {
        let f = std::fs::File::create(d.path().join(format!("assets/f{i}.bin")).tap_dir()).unwrap();
        f.set_len(mib * MIB).unwrap();
    }
    let e = pack(d.path(), &[]).err().unwrap().to_string();
    assert!(e.starts_with("E_SHARE_TOO_LARGE:") && e.contains("mosio media upload FILE"), "{e}");
    for big in ["f0.bin", "f1.bin", "f2.bin", "f3.bin", "f4.bin"] {
        assert!(e.contains(big), "{big}: {e}");
    }
    assert!(!e.contains("f5.bin") && !e.contains("f6.bin"), "{e}");
}

trait TapDir {
    fn tap_dir(self) -> Self;
}
impl TapDir for PathBuf {
    fn tap_dir(self) -> PathBuf {
        std::fs::create_dir_all(self.parent().unwrap()).unwrap();
        self
    }
}

#[test]
fn the_title_is_the_flag_then_the_manifest_then_the_folder() {
    let d = project(&[("mosio.json", b"{\"name\":\"From name\"}")]);
    assert_eq!(default_title(d.path(), Some("  Given  ")), "Given");
    assert_eq!(default_title(d.path(), None), "From name");
    std::fs::write(d.path().join("mosio.json"), "{\"name\":\"n\",\"title\":\"From title\"}").unwrap();
    assert_eq!(default_title(d.path(), None), "From title");
    std::fs::write(d.path().join("mosio.json"), "{}").unwrap();
    let dir = d.path().file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(default_title(d.path(), Some("")), dir);
}

#[test]
fn the_link_file_is_written_merged_and_read_per_host() {
    let d = project(&[("mosio.json", b"{}")]);
    assert_eq!(read_link(d.path(), "app.mosio.me"), None);
    write_link(d.path(), "app.mosio.me", "prj_1", None).unwrap();
    write_link(d.path(), "localhost:3000", "prj_2", None).unwrap();
    assert_eq!(read_link(d.path(), "app.mosio.me").as_deref(), Some("prj_1"));
    assert_eq!(read_link(d.path(), "localhost:3000").as_deref(), Some("prj_2"));
    write_link(d.path(), "app.mosio.me", "prj_3", None).unwrap();
    assert_eq!(read_link(d.path(), "app.mosio.me").as_deref(), Some("prj_3"));
    assert_eq!(read_link(d.path(), "localhost:3000").as_deref(), Some("prj_2"), "the other host is kept");
    let v: Value = serde_json::from_slice(&std::fs::read(d.path().join(".mosio/cloud.json")).unwrap()).unwrap();
    assert!(v["links"]["app.mosio.me"]["updated_at"].as_u64().unwrap() > 1_600_000_000);
    // a damaged file is replaced, not fatal
    std::fs::write(d.path().join(".mosio/cloud.json"), "not json").unwrap();
    assert_eq!(read_link(d.path(), "app.mosio.me"), None);
    write_link(d.path(), "app.mosio.me", "prj_4", None).unwrap();
    assert_eq!(read_link(d.path(), "app.mosio.me").as_deref(), Some("prj_4"));
    assert_eq!(merge_link(None, "h", "p", None, 7), json!({ "links": { "h": { "project_id": "p", "updated_at": 7 } } }));
    assert_eq!(
        merge_link(None, "h", "p", Some("v9"), 7),
        json!({ "links": { "h": { "project_id": "p", "updated_at": 7, "version": "v9" } } })
    );
}

#[test]
fn cloud_refusals_keep_their_code_and_a_credit_shortage_is_clear() {
    let e = cloud_error(402, &json!({ "error": "insufficient_credits", "message": "Not enough credits" })).to_string();
    assert!(e.starts_with("E_CLOUD_INSUFFICIENT_CREDITS:") && e.contains("Not enough credits") && e.contains("402"), "{e}");
    let e = cloud_error(401, &json!({ "error": "unauthorized", "message": "no" })).to_string();
    assert!(e.starts_with("E_CLOUD_UNAUTHORIZED:") && e.contains("mosio login"), "{e}");
}

// ---------------------------------------------------------------------------------------------------- the mock cloud

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Seen {
    fn header(&self, k: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str())
    }
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn line(&self) -> String {
        format!("{} {}", self.method, self.path.split('?').next().unwrap_or(""))
    }
}

/// A mock of Mosio Cloud and its storage on 127.0.0.1: one request per connection, answered by `reply`.
fn serve(reply: impl Fn(&Seen) -> (u16, String) + Send + 'static) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", l.local_addr().expect("addr"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { continue };
            let mut r = BufReader::new(c.try_clone().expect("clone"));
            let mut line = String::new();
            r.read_line(&mut line).expect("request line");
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
            let mut headers = Vec::new();
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).expect("header") <= 2 {
                    break;
                }
                if let Some((k, v)) = h.trim_end().split_once(':') {
                    headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
            let len = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0);
            let mut body = vec![0u8; len];
            r.read_exact(&mut body).expect("body");
            let s = Seen { method, path, headers, body };
            let (code, text) = reply(&s);
            log.lock().expect("log").push(s);
            let head = format!(
                "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                text.len()
            );
            let _ = c.write_all(head.as_bytes()).and_then(|()| c.write_all(text.as_bytes()));
        }
    });
    (base, seen)
}

fn session(base: &str, credential: &str) -> Session {
    Session { origin: base.to_string(), host: host_of(base), credential: credential.to_string() }
}

fn opts(draft: bool) -> Opts {
    let mut o = Opts::new(None, false, draft, true);
    o.poll = Duration::ZERO;
    o.timeout = Duration::from_secs(20);
    o
}

fn view(status: &str) -> Value {
    json!({ "id": "vid_1", "status": status, "project_id": "prj_1", "output_url": null, "error": null })
}

/// The cloud side of the sequence: uploads to `/store/<kind>`, then the given project, render and video answers.
fn cloud(
    project_status: u16,
    state: Arc<Mutex<u32>>,
    output_url_of: impl Fn(&str) -> String + Send + 'static,
) -> impl Fn(&Seen) -> (u16, String) + Send + 'static {
    move |s| {
        let host = s.header("host").unwrap_or("").to_string();
        match (s.method.as_str(), s.path.split('?').next().unwrap_or("")) {
            ("POST", "/v1/cli/uploads") => {
                let kind = s.json()["kind"].as_str().unwrap_or("").to_string();
                let ct = if kind == "video" { "video/mp4" } else { "application/json" };
                (
                    200,
                    json!({ "upload": format!("tok_{kind}"), "upload_url": format!("http://{host}/store/{kind}?sig=secret"),
                        "content_type": ct, "content_length": s.json()["bytes"] })
                    .to_string(),
                )
            }
            ("PUT", p) if p.starts_with("/store/") => (200, String::new()),
            ("POST", "/v1/cli/projects") => (
                project_status,
                json!({ "project_id": "prj_1", "created": project_status == 201, "changed": true, "version": "v1",
                    "studio_url": "https://app.test/studio/prj_1", "review_url": "https://app.test/r/abc", "video_url": "https://app.test/v/vid_1" })
                .to_string(),
            ),
            ("POST", "/v1/cli/projects/prj_1/renders") => {
                (202, json!({ "video": view("queued"), "studio_url": "https://app.test/studio/prj_1", "review_url": "https://app.test/r/abc" }).to_string())
            }
            ("POST", "/v1/cli/projects/prj_1/videos") => {
                (201, json!({ "video": view("done"), "studio_url": "https://app.test/studio/prj_1", "review_url": "https://app.test/r/abc" }).to_string())
            }
            ("GET", "/v1/videos/vid_1") => {
                let mut n = state.lock().unwrap();
                *n += 1;
                let mut v = view(if *n < 2 { "rendering" } else { "done" });
                if *n >= 2 {
                    v["output_url"] = json!(output_url_of(&host));
                }
                (200, v.to_string())
            }
            ("GET", "/dl/out.mp4") => (200, "MP4BYTES".into()),
            _ => (404, json!({ "error": "not_found", "message": "no route" }).to_string()),
        }
    }
}

#[test]
fn cloud_renders_waits_downloads_and_remembers_the_project() {
    let (base, seen) = serve(cloud(201, Arc::new(Mutex::new(0)), |h| format!("http://{h}/dl/out.mp4?sig=secret")));
    let d = project(&[("mosio.json", b"{\"name\":\"Promo\"}"), ("scenes/a.html", b"a"), ("review/notes.json", b"{}")]);
    let dl = tempfile::tempdir().unwrap();
    let mut o = opts(true);
    o.out = Some(dl.path().join("final.mp4"));
    let out = run_cloud(&session(&base, "ms_keysecret"), d.path(), &o).unwrap();
    assert_eq!(out["ok"], true);
    assert_eq!(out["cloud"]["project_id"], "prj_1");
    assert_eq!(out["cloud"]["video_id"], "vid_1");
    assert_eq!(out["cloud"]["status"], "done");
    assert_eq!(out["cloud"]["studio_url"], "https://app.test/studio/prj_1");
    assert_eq!(out["cloud"]["review_url"], "https://app.test/r/abc");
    assert_eq!(std::fs::read(dl.path().join("final.mp4")).unwrap(), b"MP4BYTES");
    assert_eq!(out["output"], json!(dl.path().join("final.mp4")));
    assert!(!out.to_string().contains("secret"), "no signature or key in the output: {out}");

    let seen = seen.lock().unwrap().clone();
    let calls: Vec<String> = seen.iter().map(Seen::line).collect();
    assert_eq!(
        calls,
        [
            "POST /v1/cli/uploads",
            "PUT /store/tree",
            "POST /v1/cli/projects",
            "POST /v1/cli/projects/prj_1/renders",
            "GET /v1/videos/vid_1",
            "GET /v1/videos/vid_1",
            "GET /dl/out.mp4"
        ]
    );
    let reserve = seen[0].json();
    assert_eq!(reserve["kind"], "tree");
    assert_eq!(reserve["bytes"], seen[1].body.len());
    assert_eq!(reserve["sha256"], hex(&Sha256::digest(&seen[1].body)));
    let tree: Value = serde_json::from_slice(&seen[1].body).unwrap();
    let paths: Vec<&str> = tree["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["mosio.json", "scenes/a.html"]);
    assert_eq!(seen[1].header("content-type"), Some("application/json"));
    assert_eq!(seen[1].header("x-api-key"), None, "nothing secret goes to the storage");
    assert_eq!(seen[1].header("authorization"), None);
    assert_eq!(seen[2].json(), json!({ "upload": "tok_tree", "title": "Promo" }));
    assert_eq!(seen[3].json(), json!({ "draft": true }));
    let key = seen[3].header("idempotency-key").unwrap();
    assert!(key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()), "{key}");
    for (i, s) in seen.iter().enumerate() {
        let api = s.path.starts_with("/v1/");
        assert_eq!(s.header("x-api-key"), api.then_some("ms_keysecret"), "call {i}");
        assert_eq!(s.header("authorization"), None, "call {i}");
    }
    assert_eq!(read_link(d.path(), &host_of(&base)).as_deref(), Some("prj_1"));
}

#[test]
fn a_linked_project_is_updated_unless_new_and_a_deleted_one_is_replaced_once() {
    let d = project(&[("mosio.json", b"{}")]);
    let host = String::new();
    let _ = host;
    let state = Arc::new(Mutex::new(0u32));
    let calls_to_projects = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = calls_to_projects.clone();
    let inner = cloud(200, state, |h| format!("http://{h}/dl/out.mp4"));
    let (base, seen) = serve(move |s| {
        if s.line() == "POST /v1/cli/projects" {
            log.lock().unwrap().push(s.json());
            // the linked project is gone from the cloud
            if s.json().get("project_id").is_some_and(|p| p == "prj_gone") {
                return (404, json!({ "error": "not_found", "message": "no such project" }).to_string());
            }
        }
        inner(s)
    });
    write_link(d.path(), &host_of(&base), "prj_gone", None).unwrap();
    let s = session(&base, "tok");
    let out = run_share_for_test(&s, d.path(), &opts(false));
    assert_eq!(out["share"]["project_id"], "prj_1");
    {
        let sent = calls_to_projects.lock().unwrap().clone();
        assert_eq!(sent.len(), 2, "one try with the link, one without: {sent:?}");
        assert_eq!(sent[0]["project_id"], "prj_gone");
        assert!(sent[1].get("project_id").is_none());
    }
    let n_uploads = seen.lock().unwrap().iter().filter(|s| s.line() == "POST /v1/cli/uploads").count();
    assert_eq!(n_uploads, 3, "the tree is sent again for the retry, then the video");
    assert_eq!(read_link(d.path(), &host_of(&base)).as_deref(), Some("prj_1"), "the link now points at the new project");

    // the next run sends the link; --new does not
    calls_to_projects.lock().unwrap().clear();
    run_share_for_test(&s, d.path(), &opts(false));
    let mut o = opts(false);
    o.new = true;
    run_share_for_test(&s, d.path(), &o);
    let sent = calls_to_projects.lock().unwrap().clone();
    assert_eq!(sent[0]["project_id"], "prj_1");
    assert!(sent[1].get("project_id").is_none(), "{sent:?}");
}

// ------------------------------------------------------------------------------- newer edits in Studio, and pull

/// A cloud whose video `prj_1` is at `version` (GET), refusing an update from another base with 409 studio_newer.
fn cloud_at(version: &'static str) -> impl Fn(&Seen) -> (u16, String) + Send + 'static {
    let inner = cloud(200, Arc::new(Mutex::new(0)), |_| String::new());
    move |s| match s.line().as_str() {
        "GET /v1/cli/projects/prj_1" => (200, json!({ "project_id": "prj_1", "version": version, "title": "T" }).to_string()),
        "POST /v1/cli/projects" => {
            let base = s.json()["base_version"].as_str().map(String::from);
            if base.as_deref().is_some_and(|b| b != version) {
                return (
                    409,
                    json!({ "error": "studio_newer", "message": "newer", "details": { "version": version, "base_version": base } })
                        .to_string(),
                );
            }
            inner(s)
        }
        _ => inner(s),
    }
}

#[test]
fn newer_studio_edits_stop_the_share_before_the_render_unless_forced() {
    let (base, seen) = serve(cloud_at("v2"));
    let s = session(&base, "tok");
    let d = project(&[("mosio.json", b"{}")]);
    let host = host_of(&base);

    // never shared: nothing to ask
    guard(&s, d.path(), &opts(false)).unwrap();
    assert!(seen.lock().unwrap().is_empty(), "no call without a link");

    // shared at v2 and the cloud is still at v2: go on
    write_link(d.path(), &host, "prj_1", Some("v2")).unwrap();
    guard(&s, d.path(), &opts(false)).unwrap();

    // shared at v1, Studio made v2 since: stop, naming pull and --force
    write_link(d.path(), &host, "prj_1", Some("v1")).unwrap();
    let e = guard(&s, d.path(), &opts(false)).err().unwrap().to_string();
    assert!(e.starts_with("E_SHARE_STUDIO_NEWER:") && e.contains("mosio pull") && e.contains("--cloud") && e.contains("--force"), "{e}");
    assert!(e.contains("v2"), "{e}");

    // a link an older CLI wrote (no version) cannot tell: stop as well
    write_link(d.path(), &host, "prj_1", None).unwrap();
    assert!(guard(&s, d.path(), &opts(false)).err().unwrap().to_string().starts_with("E_SHARE_STUDIO_NEWER:"));

    // --force and --new do not ask
    let n = seen.lock().unwrap().len();
    let mut forced = opts(false);
    forced.force = true;
    guard(&s, d.path(), &forced).unwrap();
    let mut new = opts(false);
    new.new = true;
    guard(&s, d.path(), &new).unwrap();
    assert_eq!(seen.lock().unwrap().len(), n, "neither asks the cloud");
}

#[test]
fn the_update_names_its_base_and_a_refusal_is_studio_newer_while_force_overwrites() {
    let (base, seen) = serve(cloud_at("v2"));
    let s = session(&base, "tok");
    let d = project(&[("mosio.json", b"{}")]);
    let host = host_of(&base);
    write_link(d.path(), &host, "prj_1", Some("v1")).unwrap();
    let vid = d.path().join("out/render.mp4");
    std::fs::create_dir_all(vid.parent().unwrap()).unwrap();
    std::fs::write(&vid, b"fake mp4 bytes").unwrap();

    // the cloud's own check (Studio saved between the guard and the upload)
    let e = run_share(&s, d.path(), json!({ "ok": true, "output": vid }), &opts(false)).err().unwrap().to_string();
    assert!(e.starts_with("E_SHARE_STUDIO_NEWER:"), "{e}");
    let sent: Vec<Value> = seen.lock().unwrap().iter().filter(|c| c.line() == "POST /v1/cli/projects").map(Seen::json).collect();
    assert_eq!(sent[0]["base_version"], "v1");
    assert_eq!(read_link_full(d.path(), &host).unwrap().version.as_deref(), Some("v1"), "a refused share changes no link");

    // --force leaves the base out; the link then remembers the version the share made
    let mut forced = opts(false);
    forced.force = true;
    run_share(&s, d.path(), json!({ "ok": true, "output": vid }), &forced).unwrap();
    let sent: Vec<Value> = seen.lock().unwrap().iter().filter(|c| c.line() == "POST /v1/cli/projects").map(Seen::json).collect();
    assert!(sent[1].get("base_version").is_none(), "{:?}", sent[1]);
    assert_eq!(read_link_full(d.path(), &host), Some(Link { id: "prj_1".into(), version: Some("v1".into()) }));
}

#[test]
fn pull_brings_studios_files_back_keeps_the_local_ones_as_a_revision_and_remembers_the_version() {
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let files = json!([
        { "path": "mosio.json", "base64": b64(b"{\"title\":\"Studio\"}") },
        { "path": "scenes/a.html", "base64": b64(b"<p>edited in Studio</p>") },
    ]);
    let (base, _) = serve(move |s| match s.line().as_str() {
        "GET /v1/cli/projects/prj_1" => (
            200,
            json!({ "project_id": "prj_1", "version": "v7", "files": files, "media": [], "studio_url": "https://app.test/studio/prj_1" })
                .to_string(),
        ),
        _ => (404, json!({ "error": "not_found", "message": "no route" }).to_string()),
    });
    let s = session(&base, "tok");
    let d = project(&[
        ("mosio.json", b"{\"title\":\"Local\"}"),
        ("scenes/a.html", b"<p>local</p>"),
        ("scenes/old.html", b"<p>gone in Studio</p>"),
        ("review/notes.json", b"{\"notes\":[]}"),
    ]);
    // not linked yet: says how to link
    assert!(pull_cloud(&s, d.path()).err().unwrap().to_string().starts_with("E_PULL_NO_LINK:"));
    write_link(d.path(), &host_of(&base), "prj_1", Some("v3")).unwrap();

    let out = pull_cloud(&s, d.path()).unwrap();
    assert_eq!(out["version"], "v7");
    assert_eq!(std::fs::read_to_string(d.path().join("scenes/a.html")).unwrap(), "<p>edited in Studio</p>");
    assert_eq!(std::fs::read_to_string(d.path().join("mosio.json")).unwrap(), "{\"title\":\"Studio\"}");
    assert!(!d.path().join("scenes/old.html").exists(), "a file Studio removed goes");
    assert!(d.path().join("review/notes.json").exists(), "review/ is left alone");
    assert_eq!(out["removed"], json!(["scenes/old.html"]));
    assert_eq!(read_link_full(d.path(), &host_of(&base)).unwrap().version.as_deref(), Some("v7"), "the next share is not asked");
    assert_eq!(out["changed"], true);
    assert_ne!(out["before"], out["revision"], "the local files are a revision of their own");
    let store = crate::revision::Store::open(d.path()).unwrap();
    assert_eq!(store.head().as_deref(), out["revision"].as_str());
    let pulled = store.load(out["revision"].as_str().unwrap()).unwrap();
    assert_eq!(pulled.parents, [out["before"].as_str().unwrap().to_string()], "the pull follows the local revision");
}

fn run_share_for_test(s: &Session, project: &Path, o: &Opts) -> Value {
    let vid = project.join("out/render.mp4");
    std::fs::create_dir_all(vid.parent().unwrap()).unwrap();
    std::fs::write(&vid, b"fake mp4 bytes").unwrap();
    run_share(s, project, json!({ "ok": true, "output": vid, "frames_rendered": 3 }), o).unwrap()
}

#[test]
fn share_sends_the_tree_then_the_video_and_keeps_the_local_document() {
    let (base, seen) = serve(cloud(201, Arc::new(Mutex::new(0)), |_| String::new()));
    let d = project(&[("mosio.json", b"{\"title\":\"Launch\"}"), ("a.html", b"a")]);
    let out = run_share_for_test(&session(&base, "eyJtoken"), d.path(), &opts(true));
    assert_eq!(out["ok"], true);
    assert_eq!(out["frames_rendered"], 3, "the local render's own fields stay");
    assert_eq!(
        out["share"],
        json!({ "project_id": "prj_1", "video_id": "vid_1", "created": true, "studio_url": "https://app.test/studio/prj_1",
            "review_url": "https://app.test/r/abc", "video_url": "https://app.test/v/vid_1" })
    );
    let seen = seen.lock().unwrap().clone();
    let calls: Vec<String> = seen.iter().map(Seen::line).collect();
    assert_eq!(
        calls,
        [
            "POST /v1/cli/uploads",
            "PUT /store/tree",
            "POST /v1/cli/projects",
            "POST /v1/cli/uploads",
            "PUT /store/video",
            "POST /v1/cli/projects/prj_1/videos"
        ]
    );
    assert_eq!(seen[2].json()["title"], "Launch");
    let reserve = seen[3].json();
    assert_eq!(reserve, json!({ "kind": "video", "bytes": 14, "sha256": hex(&Sha256::digest(b"fake mp4 bytes")) }));
    assert_eq!(seen[4].body, b"fake mp4 bytes");
    assert_eq!(seen[4].header("content-type"), Some("video/mp4"));
    assert_eq!(seen[5].json(), json!({ "upload": "tok_video", "draft": true }));
    assert_eq!(seen[0].header("authorization"), Some("Bearer eyJtoken"), "a login token is a bearer");
    assert_eq!(seen[0].header("x-api-key"), None);
    assert!(!out.to_string().contains("secret"));
}

#[test]
fn a_failed_video_upload_still_leaves_the_link_for_the_retry() {
    let inner = cloud(201, Arc::new(Mutex::new(0)), |_| String::new());
    let (base, _) = serve(move |s| if s.line() == "PUT /store/video" { (403, String::new()) } else { inner(s) });
    let d = project(&[("mosio.json", b"{}")]);
    let vid = d.path().join("v.mp4");
    std::fs::write(&vid, b"x").unwrap();
    let e = run_share(&session(&base, "t"), d.path(), json!({ "output": vid }), &opts(false)).err().unwrap().to_string();
    assert!(e.starts_with("E_CLOUD_UPLOAD:") && !e.contains("secret"), "{e}");
    assert_eq!(read_link(d.path(), &host_of(&base)).as_deref(), Some("prj_1"));
}

#[test]
fn a_failed_cloud_render_and_a_timeout_say_what_happened() {
    let (base, _) = serve(|s| match s.line().as_str() {
        "POST /v1/cli/uploads" => {
            (200, json!({ "upload": "t", "upload_url": format!("http://{}/store/x", s.header("host").unwrap()) }).to_string())
        }
        "PUT /store/x" => (200, String::new()),
        "POST /v1/cli/projects" => {
            (201, json!({ "project_id": "prj_1", "created": true, "studio_url": "https://app.test/studio/prj_1" }).to_string())
        }
        "POST /v1/cli/projects/prj_1/renders" => (202, json!({ "video": view("rendering") }).to_string()),
        "GET /v1/videos/vid_1" => {
            let mut v = view("failed");
            v["error"] = json!({ "code": "scene_error", "message": "scene a.html threw" });
            (200, v.to_string())
        }
        _ => (404, "{}".into()),
    });
    let d = project(&[("mosio.json", b"{}")]);
    let e = run_cloud(&session(&base, "t"), d.path(), &opts(false)).err().unwrap().to_string();
    assert_eq!(e, "E_CLOUD_RENDER_FAILED: scene_error: scene a.html threw");

    let (base, _) = serve(|s| match s.line().as_str() {
        "POST /v1/cli/uploads" => {
            (200, json!({ "upload": "t", "upload_url": format!("http://{}/store/x", s.header("host").unwrap()) }).to_string())
        }
        "PUT /store/x" => (200, String::new()),
        "POST /v1/cli/projects" => {
            (201, json!({ "project_id": "prj_1", "created": true, "studio_url": "https://app.test/studio/prj_1" }).to_string())
        }
        "POST /v1/cli/projects/prj_1/renders" => (402, json!({ "error": "insufficient_credits", "message": "Top up" }).to_string()),
        _ => (404, "{}".into()),
    });
    let e = run_cloud(&session(&base, "t"), d.path(), &opts(false)).err().unwrap().to_string();
    assert!(e.starts_with("E_CLOUD_INSUFFICIENT_CREDITS:"), "{e}");

    let (base, _) = serve(|s| match s.line().as_str() {
        "POST /v1/cli/uploads" => {
            (200, json!({ "upload": "t", "upload_url": format!("http://{}/store/x", s.header("host").unwrap()) }).to_string())
        }
        "PUT /store/x" => (200, String::new()),
        "POST /v1/cli/projects" => {
            (201, json!({ "project_id": "prj_1", "created": true, "studio_url": "https://app.test/studio/prj_1" }).to_string())
        }
        "POST /v1/cli/projects/prj_1/renders" => (202, json!({ "video": view("queued") }).to_string()),
        _ => (200, view("rendering").to_string()),
    });
    let mut o = opts(false);
    o.timeout = Duration::from_millis(50);
    let e = run_cloud(&session(&base, "t"), d.path(), &o).err().unwrap().to_string();
    assert!(e.starts_with("E_CLOUD_TIMEOUT:") && e.contains("keeps going") && e.contains("https://app.test/studio/prj_1"), "{e}");
}

#[test]
fn the_upload_url_is_never_in_an_error() {
    let (base, _) = serve(|s| match s.method.as_str() {
        "POST" => {
            (200, json!({ "upload": "t", "upload_url": format!("http://{}/store/x?sig=secret", s.header("host").unwrap()) }).to_string())
        }
        _ => (500, String::new()),
    });
    let d = project(&[("mosio.json", b"{}")]);
    let e = run_cloud(&session(&base, "t"), d.path(), &opts(false)).err().unwrap().to_string();
    assert!(e.starts_with("E_CLOUD_UPLOAD:") && !e.contains("secret") && !e.contains("/store/"), "{e}");
}

#[test]
fn the_destination_flags_exclude_each_other_and_the_extras_need_one() {
    // clap's derived parser needs more than the test thread's stack
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            use crate::cli::{Cli, Cmd};
            use clap::Parser;
            let ok = |a: &[&str]| Cli::try_parse_from([&["mosio", "render", "p"][..], a].concat()).is_ok();
            assert!(ok(&[]));
            assert!(ok(&["--share"]));
            assert!(ok(&["--share", "--draft", "-o", "x.mp4", "--title", "T", "--new"]));
            assert!(ok(&["--cloud", "--draft", "--timeout", "5", "--title", "T", "--new"]));
            assert!(ok(&["--hub", "origin", "--final", "--hub-timeout", "5"]));
            assert!(!ok(&["--share", "--cloud"]));
            assert!(!ok(&["--share", "--hub", "origin"]));
            assert!(!ok(&["--cloud", "--hub", "origin"]));
            assert!(!ok(&["--title", "T"]), "--title needs --share or --cloud");
            assert!(!ok(&["--new"]), "--new needs --share or --cloud");
            assert!(!ok(&["--share", "--timeout", "5"]), "--timeout is for --cloud");
            assert!(!ok(&["--cloud", "--fresh"]));
            assert!(!ok(&["--final"]));
            let Cmd::Render { share, cloud, new_video, timeout, .. } =
                Cli::try_parse_from(["mosio", "render", "p", "--cloud", "--new"]).unwrap().cmd
            else {
                panic!("not a render")
            };
            assert_eq!((share, cloud, new_video, timeout), (false, true, true, 30));
            // the render daemon only runs plain local renders
            let argv = |a: &[&str]| [&["mosio", "render", "p"][..], a].concat().iter().map(|s| s.to_string()).collect::<Vec<_>>();
            assert!(crate::cli::daemon_project(&argv(&[])).is_some());
            for flags in [&["--share"][..], &["--cloud"], &["--hub", "origin"]] {
                assert!(crate::cli::daemon_project(&argv(flags)).is_none(), "{flags:?}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}
