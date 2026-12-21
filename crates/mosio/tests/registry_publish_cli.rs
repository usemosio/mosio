//! `mosio registry publish` against a local fake of the cloud's publishing API, and `@handle` resolving to a hosted
//! namespace. The credentials file is written by the test; no sign-in happens.

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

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
    let mut chunk = [0u8; 8192];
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
    /// The publishing API: `existing` is the handle the caller already has (none: claiming works unless the name is `taken`).
    fn start(existing: Option<&str>) -> Mock {
        let uploaded: Arc<Mutex<Vec<String>>> = Default::default();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let log: Arc<Mutex<Vec<Req>>> = Default::default();
        let lg = log.clone();
        let handle: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(existing.map(String::from)));
        let slot_base = base.clone();
        std::thread::spawn(move || {
            for stream in l.incoming() {
                let Ok(mut s) = stream else { break };
                let Some(req) = read_request(&mut s) else { continue };
                lg.lock().unwrap().push(req.clone());
                let scoped = req.auth.as_deref() != Some("Bearer no-scope");
                let doc: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
                let (status, body) = if !scoped {
                    (
                        403,
                        json!({ "error": "insufficient_scope", "message": "Akses ini butuh izin tambahan.", "details": { "scope": "registry:publish" } }),
                    )
                } else {
                    match (req.method.as_str(), req.path.as_str()) {
                        ("GET", "/api/registry/handle") => {
                            let h = handle.lock().unwrap().clone();
                            (200, json!({ "handle": h, "namespace": h.as_ref().map(|h| format!("@{h}")) }))
                        }
                        ("POST", "/api/registry/handle") if doc["handle"] == "taken" => {
                            (409, json!({ "error": "handle_taken", "message": "Handle ini sudah dipakai. Pilih nama lain." }))
                        }
                        ("POST", "/api/registry/handle") => {
                            *handle.lock().unwrap() = doc["handle"].as_str().map(String::from);
                            (201, json!({ "handle": doc["handle"] }))
                        }
                        ("POST", "/api/registry/publish") if doc["name"] == "dupe" => (
                            409,
                            json!({ "error": "version_exists", "message": "Versi ini sudah terbit dan tidak bisa diganti. Naikkan versinya." }),
                        ),
                        ("PUT", p) if p.starts_with("/upload/") => {
                            uploaded.lock().unwrap().push(p.trim_start_matches("/upload/").to_string());
                            (200, json!({}))
                        }
                        ("GET", "/api/registry/items") => (
                            200,
                            json!({ "handle": "sari", "namespace": "@sari", "items": [{ "name": "calm-look", "type": "mosio:recipe", "taken_down": false, "versions": [
                                { "version": "1.1.0", "status": "pending", "scan": "review", "reject_reason": null, "yanked": false, "published_at": "2026-12-02T00:00:00.000Z" },
                                { "version": "1.0.0", "status": "rejected", "scan": "flagged", "reject_reason": "no licence file", "yanked": false, "published_at": "2026-12-01T00:00:00.000Z" } ] }] }),
                        ),
                        ("POST", "/api/registry/publish") => {
                            let h = handle.lock().unwrap().clone().unwrap_or_default();
                            let n = doc["name"].as_str().unwrap_or("");
                            // a file sent by reference needs its bytes in the storage first
                            let missing: Vec<Value> = doc["files"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter(|f| f.get("content").is_none())
                                .filter(|f| !uploaded.lock().unwrap().contains(&f["sha256"].as_str().unwrap_or("").to_string()))
                                .map(|f| json!({ "sha256": f["sha256"], "size": f["size"], "method": "PUT", "url": format!("{slot_base}/upload/{}", f["sha256"].as_str().unwrap_or("")) }))
                                .collect();
                            if !missing.is_empty() {
                                (409, json!({ "error": "upload_required", "message": "Unggah dulu.", "details": { "uploads": missing } }))
                            } else {
                                let scripts: Vec<Value> = doc["files"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter(|f| f["path"].as_str().is_some_and(|p| p.ends_with(".py") || p.ends_with(".cjs")))
                                    .map(|f| json!({ "path": f["path"] }))
                                    .collect();
                                (
                                    201,
                                    json!({ "ok": true, "id": format!("@{h}/{n}"), "version": doc["version"], "sha256": doc["sha256"], "status": "pending", "scan": "review", "scripts": scripts,
                                        "url": format!("https://mosio.me/r/@{h}/{n}.json"), "install": format!("mosio add @{h}/{n}") }),
                                )
                            }
                        }
                        _ => (404, json!({ "error": "not_found" })),
                    }
                };
                let body = body.to_string();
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

    fn login(&self, m: &Mock, token: &str) {
        let host = m.base.strip_prefix("http://").unwrap();
        let exp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 3600;
        let e = json!({ "issuer": m.base, "client_id": "mosio-cli", "token_endpoint": format!("{}/oauth/token", m.base),
            "access_token": token, "expires_at": exp, "scope": "openid registry:publish" });
        let f: PathBuf = self.dir.path().join("mosio/credentials.json");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, json!({ host: e }).to_string()).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn run(&self, args: &[&str], extra: &[(&str, String)]) -> (i32, Value) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_mosio"));
        c.args(args)
            .env("XDG_CONFIG_HOME", self.dir.path())
            .env("HOME", self.dir.path())
            .env("MOSIO_HOME", self.path("home"))
            .env("MOSIO_REGISTRY_DIRECTORY", "off")
            .env_remove("MOSIO_ISSUER")
            .env_remove("MOSIO_LOCK")
            .env_remove("MOSIO_REMOTE_TOKEN")
            .env_remove("MOSIO_HOSTED_REGISTRY_URL")
            .env_remove("MOSIO_REGISTRY_URL")
            .current_dir(self.dir.path())
            .stdin(std::process::Stdio::null());
        for (k, v) in extra {
            c.env(k, v);
        }
        let o: Output = c.output().unwrap();
        let v = serde_json::from_slice(&o.stdout)
            .unwrap_or_else(|e| panic!("non-JSON ({e}): {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)));
        (o.status.code().unwrap(), v)
    }
}

fn recipe_dir(e: &Env, name: &str) -> PathBuf {
    e.write(
        &format!("{name}/RECIPE.md"),
        "---\ntitle: Calm look\ndescription: A calm look\ntags: [edukasi]\nversion: 1.2.0\n---\n# Calm look\nSoft light.\n",
    );
    e.write(&format!("{name}/example/index.html"), "<html><body><h1>Halo</h1></body></html>");
    e.path(name)
}

fn url_env(e: &Env, m: &Mock) -> [(&'static str, String); 1] {
    let _ = e;
    [("MOSIO_ISSUER", m.base.clone())]
}

#[test]
fn a_dry_run_builds_and_shows_the_plan_without_a_login_or_a_request() {
    let e = Env::new();
    let dir = recipe_dir(&e, "calm-look");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--dry-run", "--handle", "sari", "--json"],
        &[],
    );
    assert_eq!(c, 0, "{v}");
    assert_eq!((v["dry_run"].clone(), v["uploaded"].clone(), v["namespace"].as_str()), (json!(true), json!(false), Some("@sari")));
    assert_eq!(
        (v["items"][0]["id"].as_str(), v["items"][0]["version"].as_str(), v["items"][0]["type"].as_str()),
        (Some("@sari/calm-look"), Some("1.2.0"), Some("mosio:recipe"))
    );
    assert_eq!(v["items"][0]["license"], "CC-BY-4.0");
}

#[test]
fn publishing_claims_the_handle_once_then_uploads_the_built_item_with_the_login_token() {
    let e = Env::new();
    let m = Mock::start(None);
    e.login(&m, "tok-live");
    let dir = recipe_dir(&e, "calm-look");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "Sari", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!(c, 0, "{v}");
    assert_eq!(v["handle_claimed"], true);
    assert_eq!(v["published"][0]["install"], "mosio add @sari/calm-look");
    assert_eq!(
        (v["status"].as_str(), v["message"].as_str(), v["published"][0]["status"].as_str()),
        (Some("pending"), Some("dikirim untuk review"), Some("pending"))
    );
    let reqs = m.requests();
    let kinds: Vec<String> = reqs.iter().map(|r| format!("{} {}", r.method, r.path)).collect();
    assert_eq!(kinds, ["GET /api/registry/handle", "POST /api/registry/handle", "POST /api/registry/publish"]);
    assert!(reqs.iter().all(|r| r.auth.as_deref() == Some("Bearer tok-live")));
    let sent: Value = serde_json::from_str(&reqs[2].body).unwrap();
    assert_eq!(
        (sent["name"].as_str(), sent["type"].as_str(), sent["version"].as_str(), sent["author"].as_str()),
        (Some("calm-look"), Some("mosio:recipe"), Some("1.2.0"), Some("sari"))
    );
    assert!(sent["sha256"].as_str().is_some_and(|h| h.len() == 64));
    let paths: Vec<&str> = sent["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["RECIPE.md", "example/index.html"]);

    // the second time the handle is known: no claim, and a different --handle is refused
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["handle_claimed"].clone()), (0, json!(false)), "{v}");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "other", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_HANDLE")), "{v}");
}

#[test]
fn a_source_folder_publishes_every_item() {
    let e = Env::new();
    let m = Mock::start(Some("sari"));
    e.login(&m, "tok-live");
    e.write("reg/registry.source.json", r#"{"namespace":"@sari","homepage":"https://example.org","author":"Sari","license":"MIT"}"#);
    e.write("reg/recipes/one/RECIPE.md", "# One\n");
    e.write("reg/guides/two/GUIDE.md", "# Two\n");
    let (c, v) =
        e.run(&["registry", "publish", e.path("reg").to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m));
    assert_eq!(c, 0, "{v}");
    let ids: Vec<&str> = v["published"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["@sari/one", "@sari/two"]);
    let (c, v) = e.run(
        &[
            "registry",
            "publish",
            e.path("reg").to_str().unwrap(),
            "--source",
            "https://example.org/s",
            "--item",
            "two",
            "--dry-run",
            "--json",
        ],
        &[],
    );
    assert_eq!((c, v["items"].as_array().unwrap().len()), (0, 1));
}

#[cfg(unix)] // plants a symlink or checks Unix mode bits
#[test]
fn native_code_archives_and_trust_are_refused_but_scripts_are_published() {
    let e = Env::new();
    let m = Mock::start(None);
    e.login(&m, "tok-live");
    for (file, code) in [("scene.blend", "E_REGISTRY_FILETYPE"), ("m.wasm", "E_REGISTRY_FILETYPE"), ("a.zip", "E_REGISTRY_FILETYPE")] {
        let dir = recipe_dir(&e, "bad");
        e.write(&format!("bad/example/{file}"), "x");
        let (c, v) = e.run(
            &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "sari", "--json"],
            &url_env(&e, &m),
        );
        assert_eq!((c, v["code"].as_str()), (2, Some(code)), "{file}: {v}");
        std::fs::remove_file(e.path(&format!("bad/example/{file}"))).unwrap();
    }
    // a request for trust outside the sandbox, in the metadata or in a JSON file
    let dir = recipe_dir(&e, "bad");
    e.write("bad/example/mosio.json", r#"{"scenes":[],"trust":"trusted"}"#);
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "sari", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_TRUST")), "{v}");
    std::fs::remove_file(e.path("bad/example/mosio.json")).unwrap();
    // code that loads over the network is refused by the build itself
    e.write("bad/example/index.html", r#"<script src="https://cdn.example/x.js"></script>"#);
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "sari", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_BUILD_NETWORK")), "{v}");
    // a symbolic link
    e.write("bad/example/index.html", "<html></html>");
    std::os::unix::fs::symlink("/etc/passwd", e.path("bad/example/link.md")).unwrap();
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "sari", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!(c, 2, "{v}");
    assert!(v["error"].as_str().unwrap().contains("symbolic link"), "{v}");
    assert!(m.requests().iter().all(|r| r.method == "GET"), "no claim and no upload for a refused item: {:?}", m.requests());
    // a version that is not semver
    let dir = recipe_dir(&e, "calm");
    e.write("calm/RECIPE.md", "---\nversion: 1.0.0-beta\n---\n# x\n");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "sari", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_VERSION")), "{v}");
    // a missing source is refused before anything is sent
    let dir = recipe_dir(&e, "nosrc");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--handle", "sari", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_SOURCE")), "{v}");
    assert!(m.requests().iter().all(|r| r.method == "GET"));
    // scripts are allowed: they are listed by the cloud and never run
    let dir = recipe_dir(&e, "withscripts");
    e.write("withscripts/example/run.py", "print('hi')\n");
    e.write("withscripts/example/setup.sh", "#!/bin/sh\necho hi\n");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "sari", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!(c, 0, "{v}");
}

#[test]
fn cloud_refusals_come_back_with_a_fix() {
    let e = Env::new();
    let m = Mock::start(Some("sari"));
    e.login(&m, "tok-live");
    let dir = recipe_dir(&e, "dupe");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_PUBLISH_VERSION_EXISTS")), "{v}");

    let m2 = Mock::start(None);
    e.login(&m2, "tok-live");
    let dir = recipe_dir(&e, "calm-look");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "taken", "--json"],
        &url_env(&e, &m2),
    );
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_PUBLISH_HANDLE_TAKEN")), "{v}");
    assert!(!m2.requests().iter().any(|r| r.path == "/api/registry/publish"), "an item is not sent without a handle");

    let m3 = Mock::start(Some("sari"));
    e.login(&m3, "no-scope");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m3));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_PUBLISH_INSUFFICIENT_SCOPE")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("mosio login"), "{v}");
}

#[test]
fn publishing_needs_a_login_and_a_handle_without_a_terminal() {
    let e = Env::new();
    let m = Mock::start(None);
    let dir = recipe_dir(&e, "calm-look");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_NOT_LOGGED_IN")), "{v}");
    assert!(m.requests().is_empty());
    e.login(&m, "tok-live");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_HANDLE_REQUIRED")), "{v}");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--handle", "mosio-x_y", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_HANDLE")), "{v}");
}

/// The documented item hash, as the cloud computes it.
fn item_sha(files: &[(&str, &str)]) -> String {
    let mut f = files.to_vec();
    f.sort_by_key(|(p, _)| p.as_bytes().to_vec());
    let mut h = Sha256::new();
    for (p, c) in f {
        h.update(p.as_bytes());
        h.update([0]);
        h.update(c.as_bytes());
        h.update([0]);
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn hosted_fixture(e: &Env) -> String {
    let recipe = "# Calm look\nSoft light.\n";
    let doc = json!({ "$schema": "https://mosio.me/schema/registry-item.json", "name": "calm-look", "type": "mosio:recipe", "version": "1.0.0",
        "license": "CC-BY-4.0", "author": "Sari", "title": "Calm look", "description": "A calm look", "publisher": "@sari", "official": false,
        "sha256": item_sha(&[("RECIPE.md", recipe)]),
        "files": [{ "path": "RECIPE.md", "role": "instructions", "content": recipe, "size": recipe.len() }] });
    e.write("hosted/@sari/calm-look.json", &doc.to_string());
    e.write("hosted/@sari/registry.json", &json!({ "name": "sari", "homepage": "https://mosio.me/@sari", "items": [{ "name": "calm-look", "type": "mosio:recipe", "title": "Calm look", "version": "1.0.0" }] }).to_string());
    format!("file://{}/", e.path("hosted").display())
}

#[test]
fn a_handle_resolves_to_its_hosted_namespace_and_is_shown_as_the_publishers() {
    let e = Env::new();
    let base = hosted_fixture(&e);
    let env = [("MOSIO_HOSTED_REGISTRY_URL", base)];
    let (c, v) = e.run(&["registry", "show", "@sari/calm-look"], &env);
    assert_eq!(c, 0, "{v}");
    assert_eq!((v["publisher"].as_str(), v["official"].clone(), v["verified"].clone()), (Some("@sari"), json!(false), json!(true)));
    let (c, v) = e.run(&["registry", "get", "@sari/calm-look", "--json"], &env);
    assert_eq!(c, 0, "{v}");
    assert!(v["text"].as_str().unwrap().contains("Soft light."));
    // a namespace nobody published is not found
    let (c, v) = e.run(&["registry", "show", "@nobody/calm-look"], &env);
    assert_eq!(c, 2, "{v}");
}

#[test]
fn without_the_hosted_default_an_unknown_namespace_keeps_its_old_error() {
    let e = Env::new();
    let (c, v) = e.run(&["registry", "show", "@nobody/x"], &[("MOSIO_REGISTRY_URL", format!("file://{}/", e.path("builtin").display()))]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{v}");
}

// ---- skills: publishing -------------------------------------------------------------------------------------------

const CLIP: &[u8] = b"\x00\x00\x00\x18ftypmp42 pretend video bytes";
const STILL: &[u8] = b"\x89PNG\r\n\x1a\n pretend image bytes";

/// A skill shaped like the real ones: SKILL.md, kit scripts in two languages, dependency files, media.
fn skill_dir(e: &Env, name: &str, front: &str) -> PathBuf {
    e.write(
        &format!("{name}/SKILL.md"),
        &format!("---\nname: stick\ndescription: Directs stick videos\n{front}---\n# Stick\nRun kit/shot.cjs then motion.py.\n"),
    );
    e.write(&format!("{name}/kit/shot.cjs"), "module.exports = () => 1;\n");
    e.write(&format!("{name}/motion.py"), "print('motion')\n");
    e.write(&format!("{name}/requirements.txt"), "pillow\n");
    e.write(&format!("{name}/package.json"), r#"{"dependencies":{"sharp":"1"}}"#);
    e.write(&format!("{name}/LICENSE"), "MIT License\n");
    std::fs::create_dir_all(e.path(&format!("{name}/assets"))).unwrap();
    std::fs::write(e.path(&format!("{name}/assets/clip.mp4")), CLIP).unwrap();
    std::fs::write(e.path(&format!("{name}/assets/still.png")), STILL).unwrap();
    e.path(name)
}

fn sha_of(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn a_skill_folder_is_submitted_with_uploads_for_its_media_and_says_it_awaits_review() {
    let e = Env::new();
    let m = Mock::start(Some("kao"));
    e.login(&m, "tok-live");
    let dir = skill_dir(&e, "stick", "license: MIT\nversion: 1.0.0\n");
    let (c, v) = e
        .run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/stick", "--yes", "--json"], &url_env(&e, &m));
    assert_eq!(c, 0, "{v}");
    assert_eq!(
        (v["status"].as_str(), v["published"][0]["status"].as_str(), v["published"][0]["id"].as_str()),
        (Some("pending"), Some("pending"), Some("@kao/stick"))
    );
    let reqs = m.requests();
    let puts: Vec<&str> = reqs.iter().filter(|r| r.method == "PUT").map(|r| r.path.as_str()).collect();
    let mut want = vec![format!("/upload/{}", sha_of(CLIP)), format!("/upload/{}", sha_of(STILL))];
    want.sort();
    let mut got: Vec<String> = puts.iter().map(|p| p.to_string()).collect();
    got.sort();
    assert_eq!(got, want, "each media file is uploaded once");
    let posts: Vec<&Req> = reqs.iter().filter(|r| r.method == "POST" && r.path == "/api/registry/publish").collect();
    assert_eq!(posts.len(), 2, "the first request is answered upload_required, the second goes through");
    let sent: Value = serde_json::from_str(&posts[1].body).unwrap();
    assert_eq!(
        (sent["type"].as_str(), sent["license"].as_str(), sent["source"]["url"].as_str()),
        (Some("mosio:skill"), Some("MIT"), Some("https://example.org/stick"))
    );
    let file = |p: &str| sent["files"].as_array().unwrap().iter().find(|f| f["path"] == p).cloned().unwrap();
    assert!(file("SKILL.md")["content"].as_str().unwrap().contains("# Stick"));
    assert!(file("motion.py").get("content").is_some(), "small scripts travel inline");
    assert!(
        file("assets/clip.mp4").get("content").is_none() && file("assets/clip.mp4")["sha256"] == sha_of(CLIP).as_str(),
        "media goes by hash"
    );
    // text output
    let (c, _) =
        e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/stick", "--dry-run", "--json"], &[]);
    assert_eq!(c, 0);
}

#[cfg(unix)] // plants a symlink or checks Unix mode bits
#[test]
fn a_skill_needs_a_licence_and_a_source_and_refuses_native_files_and_archives() {
    let e = Env::new();
    let m = Mock::start(Some("kao"));
    e.login(&m, "tok-live");
    let dir = skill_dir(&e, "stick", "");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/s", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_LICENSE")), "{v}");
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--license", "MIT", "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_SOURCE")), "{v}");
    // an ELF binary under an innocent name, and a zip: refused by content
    for (file, bytes) in [("tool", &b"\x7fELF\x02\x01\x01\0rest"[..]), ("data.dat", b"PK\x03\x04zipbytes"), ("m.wasm", b"\0asm\x01\0\0\0")]
    {
        std::fs::write(e.path(&format!("stick/{file}")), bytes).unwrap();
        let (c, v) = e.run(
            &["registry", "publish", dir.to_str().unwrap(), "--license", "MIT", "--source", "https://example.org/s", "--json"],
            &url_env(&e, &m),
        );
        assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_FILETYPE")), "{file}: {v}");
        std::fs::remove_file(e.path(&format!("stick/{file}"))).unwrap();
    }
    std::os::unix::fs::symlink("/etc/passwd", e.path("stick/link.md")).unwrap();
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--license", "MIT", "--source", "https://example.org/s", "--json"],
        &url_env(&e, &m),
    );
    assert!(c == 2 && v["error"].as_str().unwrap().contains("symbolic link"), "{v}");
    assert!(
        !m.requests().iter().any(|r| r.method == "POST" || r.method == "PUT"),
        "nothing is sent for a refused skill: {:?}",
        m.requests()
    );
}

#[test]
fn status_tells_what_review_decided() {
    let e = Env::new();
    let m = Mock::start(Some("sari"));
    e.login(&m, "tok-live");
    let mut c = Command::new(env!("CARGO_BIN_EXE_mosio"));
    c.args(["registry", "status", "@sari/calm-look"])
        .env("XDG_CONFIG_HOME", e.dir.path())
        .env("HOME", e.dir.path())
        .env("MOSIO_HOME", e.path("home"))
        .env("MOSIO_ISSUER", &m.base)
        .stdin(std::process::Stdio::null());
    let o = c.output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "{out}{}", String::from_utf8_lossy(&o.stderr));
    assert!(out.contains("1.1.0  pending (menunggu review)"), "{out}");
    assert!(out.contains("1.0.0  rejected: no licence file"), "{out}");
}

// ---- skills: installing from a hosted namespace ------------------------------------------------------------------

/// The item hash with URL files, as the cloud computes it.
fn doc_sha(files: &[Value]) -> String {
    let mut f: Vec<&Value> = files.iter().collect();
    f.sort_by_key(|x| x["path"].as_str().unwrap().as_bytes().to_vec());
    let mut h = Sha256::new();
    for x in f {
        h.update(x["path"].as_str().unwrap().as_bytes());
        h.update([0]);
        match x.get("url") {
            Some(u) => {
                h.update(u.as_str().unwrap().as_bytes());
                h.update([0]);
                h.update(x["sha256"].as_str().unwrap().as_bytes());
                h.update([0]);
            }
            None => {
                h.update(x["content"].as_str().unwrap().as_bytes());
                h.update([0]);
            }
        }
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A hosted skill: inline text files, media as `file://` URL files with their sha256 (what the cloud serves by hash).
fn hosted_skill(e: &Env, version: &str, extra: &[(&str, &str)], drop: &[&str]) -> String {
    std::fs::create_dir_all(e.path("blobsrc")).unwrap();
    std::fs::write(e.path("blobsrc/clip.mp4"), CLIP).unwrap();
    std::fs::write(e.path("blobsrc/still.png"), STILL).unwrap();
    let mut files: Vec<Value> = vec![
        json!({ "path": "SKILL.md", "role": "instructions", "content": "---\nname: stick\n---\n# Stick\n" }),
        json!({ "path": "kit/shot.cjs", "content": "module.exports = () => 1;\n" }),
        json!({ "path": "motion.py", "content": "print('motion')\n" }),
        json!({ "path": "requirements.txt", "content": "pillow\n" }),
        json!({ "path": "package.json", "content": "{\"dependencies\":{\"sharp\":\"1\"}}" }),
        json!({ "path": "LICENSE", "content": "MIT License\n" }),
        json!({ "path": "assets/clip.mp4", "url": format!("file://{}", e.path("blobsrc/clip.mp4").display()), "sha256": sha_of(CLIP), "size": CLIP.len() }),
        json!({ "path": "assets/still.png", "url": format!("file://{}", e.path("blobsrc/still.png").display()), "sha256": sha_of(STILL), "size": STILL.len() }),
    ];
    files.retain(|f| !drop.contains(&f["path"].as_str().unwrap()));
    for (p, c) in extra {
        files.push(json!({ "path": p, "content": c }));
    }
    let doc = json!({ "name": "stick", "type": "mosio:skill", "version": version, "license": "MIT", "author": "Kao", "title": "Stick", "description": "Directs stick videos",
        "source": { "url": "https://example.org/stick" }, "publisher": "@kao", "official": false,
        "scripts": [{ "path": "kit/shot.cjs", "language": "javascript" }, { "path": "motion.py", "language": "python" }],
        "sha256": doc_sha(&files), "files": files });
    e.write("hosted/@kao/stick.json", &doc.to_string());
    format!("file://{}/", e.path("hosted").display())
}

#[cfg(unix)]
fn mode(p: &std::path::Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o111
}

#[cfg(unix)] // plants a symlink or checks Unix mode bits
#[test]
fn add_installs_the_whole_skill_into_the_agent_folder_with_a_lock_and_a_gitignore_for_big_files() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    // scripts need a yes: with no terminal and no --yes nothing is written
    let (c, v) = e.run(&["add", "@kao/stick"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_CONFIRM")), "{v}");
    assert!(!e.path(".claude").exists());
    let (c, v) = e.run(&["add", "@kao/stick", "--dry-run", "--yes"], &env);
    assert_eq!((c, v["written"].clone()), (0, json!(false)), "{v}");
    assert!(!e.path(".claude").exists(), "a dry run writes nothing");

    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &env);
    assert_eq!(c, 0, "{v}");
    let skill = e.path(".claude/skills/stick");
    for f in ["SKILL.md", "kit/shot.cjs", "motion.py", "requirements.txt", "LICENSE", "assets/clip.mp4", "assets/still.png"] {
        assert!(skill.join(f).is_file(), "{f}");
    }
    assert_eq!(std::fs::read(skill.join("assets/clip.mp4")).unwrap(), CLIP);
    assert_eq!(mode(&skill.join("motion.py")) | mode(&skill.join("kit/shot.cjs")), 0, "scripts get no executable bit");
    // what the person is told
    assert_eq!(v["scripts"], json!(["kit/shot.cjs", "motion.py"]));
    assert!(v["warning"].as_str().unwrap().contains("never runs them"), "{v}");
    let line = v["license_line"].as_str().unwrap();
    assert!(
        line.contains("license MIT") && line.contains("https://example.org/stick") && line.contains("author Kao") && line.contains("@kao"),
        "{line}"
    );
    assert_eq!(
        v["dependency_commands"],
        json!(["pip install -r .claude/skills/stick/requirements.txt", "npm install --prefix .claude/skills/stick"])
    );
    assert_eq!((v["agents"].clone(), v["install_dirs"][0].as_str()), (json!(["claude"]), Some(".claude/skills/stick")));
    assert!(!e.path("requirements.txt").exists() && !skill.join("node_modules").exists(), "nothing is installed for the person");
    // big files are kept out of git, small ones are not
    let ig = std::fs::read_to_string(skill.join(".gitignore")).unwrap();
    assert!(
        ig.contains("/assets/clip.mp4") && ig.contains("/assets/still.png") && !ig.contains("SKILL.md") && !ig.contains("motion.py"),
        "{ig}"
    );
    // the lock: version, publisher and a sha256 for every file
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(e.path(".mosio/skills.lock.json")).unwrap()).unwrap();
    let entry = &lock["skills"][0];
    assert_eq!(
        (entry["id"].as_str(), entry["version"].as_str(), entry["publisher"].as_str()),
        (Some("@kao/stick"), Some("1.0.0"), Some("@kao"))
    );
    let clip = entry["files"].as_array().unwrap().iter().find(|f| f["path"] == "assets/clip.mp4").unwrap();
    assert_eq!((clip["sha256"].as_str(), clip["large"].clone()), (Some(sha_of(CLIP).as_str()), json!(true)));
    assert!(entry["files"].as_array().unwrap().iter().all(|f| f["sha256"].as_str().is_some_and(|s| s.len() == 64)));
    // the big files are in the cache too
    assert!(e.path(&format!("home/registry/blobs/{}", sha_of(CLIP))).is_file());
}

#[test]
fn agents_are_chosen_with_agent_or_detected_and_the_report_says_where() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    let (c, v) = e.run(&["add", "@kao/stick", "--yes", "--agent", "codex,agents"], &env);
    assert_eq!(c, 0, "{v}");
    assert!(e.path(".codex/skills/stick/SKILL.md").is_file() && e.path(".agents/skills/stick/SKILL.md").is_file());
    assert!(!e.path(".claude/skills/stick").exists());
    assert_eq!(v["install_dirs"], json!([".codex/skills/stick", ".agents/skills/stick"]));
    let (c, v) = e.run(&["add", "@kao/stick", "--yes", "--agent", "bogus"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_USAGE")), "{v}");

    // without --agent: Claude plus the agents whose folder is there
    let e2 = Env::new();
    let env2 = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e2, "1.0.0", &[], &[]))];
    std::fs::create_dir_all(e2.path(".cursor")).unwrap();
    let (c, v) = e2.run(&["add", "@kao/stick", "--yes"], &env2);
    assert_eq!(c, 0, "{v}");
    assert_eq!((v["agents"].clone(), v["agents_detected"].clone()), (json!(["claude", "cursor"]), json!(["cursor"])));
    assert!(e2.path(".cursor/skills/stick/SKILL.md").is_file());

    // --global goes to the home folder (HOME is the test folder), with its lock there
    let e3 = Env::new();
    let env3 = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e3, "1.0.0", &[], &[]))];
    e3.write("proj/keep.txt", "x");
    let mut args = vec!["add", "@kao/stick", "--yes", "--global"];
    let proj = e3.path("proj");
    args.extend(["--to", proj.to_str().unwrap()]);
    let (c, v) = e3.run(&args, &env3);
    assert_eq!(c, 0, "{v}");
    assert!(e3.path(".claude/skills/stick/SKILL.md").is_file() && e3.path(".mosio/skills.lock.json").is_file());
    assert!(!e3.path(".claude/skills/stick/.gitignore").exists(), "a global install is not in a repository");
}

#[test]
fn adding_again_updates_and_remove_deletes_exactly_what_was_installed() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    assert_eq!(e.run(&["add", "@kao/stick", "--yes"], &env).0, 0);
    // a file of your own next to the skill, and a folder that is not ours
    e.write(".claude/skills/stick/notes.txt", "mine");
    e.write(".claude/skills/other/SKILL.md", "other skill");
    // 1.1.0 drops motion.py and adds a file
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.1.0", &[("kit/extra.cjs", "x\n")], &["motion.py"]))];
    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &env);
    assert_eq!((c, v["updated"].clone(), v["version"].as_str()), (0, json!(true), Some("1.1.0")), "{v}");
    assert!(!e.path(".claude/skills/stick/motion.py").exists() && e.path(".claude/skills/stick/kit/extra.cjs").is_file());
    assert_eq!(v["removed_old_files"], json!([".claude/skills/stick/motion.py"]));
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(e.path(".mosio/skills.lock.json")).unwrap()).unwrap();
    assert_eq!((lock["skills"].as_array().unwrap().len(), lock["skills"][0]["version"].as_str()), (1, Some("1.1.0")));

    // a folder that mosio did not install is never overwritten
    e.write(".claude/skills/stick2/SKILL.md", "mine");
    // remove: the recorded files go, a file you edited and a file of yours stay
    std::fs::write(e.path(".claude/skills/stick/LICENSE"), "I changed this").unwrap();
    let (c, v) = e.run(&["remove", "@kao/stick"], &[]);
    assert_eq!(c, 0, "{v}");
    assert_eq!(v["kept_because_changed"], json!([".claude/skills/stick/LICENSE"]));
    assert!(
        !e.path(".claude/skills/stick/SKILL.md").exists()
            && !e.path(".claude/skills/stick/kit").exists()
            && !e.path(".claude/skills/stick/assets").exists()
    );
    assert!(e.path(".claude/skills/stick/notes.txt").is_file() && e.path(".claude/skills/stick/LICENSE").is_file());
    assert!(e.path(".claude/skills/other/SKILL.md").is_file());
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(e.path(".mosio/skills.lock.json")).unwrap()).unwrap();
    assert!(lock["skills"].as_array().unwrap().is_empty());
    let (c, v) = e.run(&["remove", "@kao/stick"], &[]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_NOT_INSTALLED")), "{v}");

    // a folder that exists and was not installed by mosio blocks the add
    e.write(".claude/skills/stick-x/SKILL.md", "mine");
    std::fs::remove_dir_all(e.path(".claude/skills/stick")).unwrap();
    e.write(".claude/skills/stick/SKILL.md", "mine");
    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_TARGET_EXISTS")), "{v}");
    assert_eq!(std::fs::read_to_string(e.path(".claude/skills/stick/SKILL.md")).unwrap(), "mine");
}

#[test]
fn install_restores_missing_files_from_the_cache_and_verifies_every_hash() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    assert_eq!(e.run(&["add", "@kao/stick", "--yes"], &env).0, 0);
    let skill = e.path(".claude/skills/stick");
    // a fresh checkout: the big files (ignored by git) and a script are gone; the registry copy of the media is gone too
    std::fs::remove_file(skill.join("assets/clip.mp4")).unwrap();
    std::fs::remove_file(skill.join("assets/still.png")).unwrap();
    std::fs::remove_file(e.path("blobsrc/clip.mp4")).unwrap();
    let (c, v) = e.run(&["install"], &[]);
    assert_eq!(c, 0, "{v}");
    assert_eq!(std::fs::read(skill.join("assets/clip.mp4")).unwrap(), CLIP, "restored from the cache, no network");
    assert_eq!(v["restored"].as_array().unwrap().len(), 2, "{v}");
    assert!(v["verified"].as_u64().unwrap() >= 6);
    // a file you changed is reported, not overwritten
    std::fs::write(skill.join("SKILL.md"), "edited").unwrap();
    let (c, v) = e.run(&["install"], &[]);
    assert_eq!(c, 1, "{v}");
    assert_eq!(v["modified"], json!([".claude/skills/stick/SKILL.md"]));
    assert_eq!(std::fs::read_to_string(skill.join("SKILL.md")).unwrap(), "edited");
    // a restored file must match the lock: a poisoned cache entry is not used
    std::fs::remove_file(skill.join("assets/still.png")).unwrap();
    std::fs::write(e.path(&format!("home/registry/blobs/{}", sha_of(STILL))), b"poison").unwrap();
    let (c, v) = e.run(&["install"], &env);
    assert_eq!(c, 1, "the edited SKILL.md still fails the check, but the poisoned entry is ignored and the registry copy used: {v}");
    assert_eq!(v["restored"], json!([".claude/skills/stick/assets/still.png"]));
    assert_eq!(std::fs::read(skill.join("assets/still.png")).unwrap(), STILL);
}

#[test]
fn a_skill_with_a_native_file_a_wrong_hash_or_no_source_installs_nothing() {
    let e = Env::new();
    // an ELF file served as a media-looking URL file with the right hash: refused by content
    let elf: &[u8] = b"\x7fELF\x02\x01\x01\0 not really";
    let base = hosted_skill(&e, "1.0.0", &[], &[]);
    let env = [("MOSIO_HOSTED_REGISTRY_URL", base)];
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(e.path("hosted/@kao/stick.json")).unwrap()).unwrap();
    std::fs::write(e.path("blobsrc/elf.png"), elf).unwrap();
    let mut files = doc["files"].as_array().unwrap().clone();
    files.push(json!({ "path": "assets/elf.png", "url": format!("file://{}", e.path("blobsrc/elf.png").display()), "sha256": sha_of(elf), "size": elf.len() }));
    doc["sha256"] = json!(doc_sha(&files));
    doc["files"] = json!(files.clone());
    e.write("hosted/@kao/stick.json", &doc.to_string());
    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_UNSAFE_FILE")), "{v}");
    assert!(!e.path(".claude").exists() && !e.path(".mosio").exists(), "nothing was written");

    // a URL file whose bytes differ from its sha256
    files.pop();
    files.iter_mut().find(|f| f["path"] == "assets/clip.mp4").unwrap()["sha256"] = json!("0".repeat(64));
    doc["sha256"] = json!(doc_sha(&files));
    doc["files"] = json!(files.clone());
    e.write("hosted/@kao/stick.json", &doc.to_string());
    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_HASH")), "{v}");
    assert!(!e.path(".claude").exists());

    // no source: an item must say where it comes from
    files.iter_mut().find(|f| f["path"] == "assets/clip.mp4").unwrap()["sha256"] = json!(sha_of(CLIP));
    doc["sha256"] = json!(doc_sha(&files));
    doc["files"] = json!(files);
    doc.as_object_mut().unwrap().remove("source");
    e.write("hosted/@kao/stick.json", &doc.to_string());
    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_SOURCE")), "{v}");

    // an item that is not approved (the cloud answers 404) says so
    let (c, v) = e.run(&["add", "@nobody/x", "--yes"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_NOT_FOUND")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("menunggu review"), "{v}");
}

#[test]
fn show_prints_the_licence_source_author_and_publisher() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    let (c, v) = e.run(&["registry", "show", "@kao/stick"], &env);
    assert_eq!(c, 0, "{v}");
    assert_eq!(
        (v["license"].as_str(), v["author"].as_str(), v["publisher"].as_str(), v["source"]["url"].as_str()),
        (Some("MIT"), Some("Kao"), Some("@kao"), Some("https://example.org/stick"))
    );
    assert_eq!(v["scripts"][1]["path"], "motion.py");
}

// ---- lineage: remixes and addons ----------------------------------------------------------------------------------

#[test]
fn a_remix_is_scaffolded_with_the_licence_and_credits_kept_and_published_with_its_base() {
    let e = Env::new();
    let m = Mock::start(Some("me"));
    e.login(&m, "tok-live");
    let hosted = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    let (c, v) = e.run(&["registry", "remix", "@kao/stick", "--as", "@me/stick-plus", "--json"], &hosted);
    assert_eq!(c, 0, "{v}");
    assert_eq!((v["version"].as_str(), v["lineage"][0].as_str()), (Some("0.1.0"), Some("remix dari @kao/stick v1.0.0")));
    let dir = e.path("stick-plus");
    let skill = std::fs::read_to_string(dir.join("SKILL.md")).unwrap();
    assert!(
        skill.contains("name: stick-plus")
            && skill.contains("version: 0.1.0")
            && skill.contains("basedOn: \"@kao/stick@1.0.0 remix\"")
            && skill.contains("license: MIT"),
        "{skill}"
    );
    assert!(!skill.contains("source:"), "the remix has its own source, to be set");
    assert_eq!(std::fs::read_to_string(dir.join("LICENSE")).unwrap(), "MIT License\n", "the base's LICENSE is copied");
    assert!(std::fs::read_to_string(dir.join("CREDITS.md")).unwrap().contains("author: Kao"));
    let credits: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("credits.json")).unwrap()).unwrap();
    assert_eq!(credits[0]["author"], "Kao");
    assert!(dir.join("kit/shot.cjs").is_file() && dir.join("assets/clip.mp4").is_file());
    let (c, v) = e.run(&["registry", "remix", "@kao/stick", "--as", "@me/stick-plus"], &hosted);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_TARGET_EXISTS")), "{v}");
    let (c, v) = e.run(&["registry", "remix", "@kao/stick", "--as", "me/x"], &hosted);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_ID")), "{v}");

    // publishing it sends basedOn; without a source of its own it is refused
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--json"], &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_SOURCE")), "{v}");
    let (c, v) = e.run(
        &["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/stick-plus", "--yes", "--json"],
        &url_env(&e, &m),
    );
    assert_eq!(c, 0, "{v}");
    let reqs = m.requests();
    let sent: Value =
        serde_json::from_str(&reqs.iter().rev().find(|r| r.method == "POST" && r.path == "/api/registry/publish").unwrap().body).unwrap();
    assert_eq!(sent["basedOn"], json!([{ "item": "@kao/stick", "version": "1.0.0", "relation": "remix" }]));
    assert_eq!((sent["version"].as_str(), sent["name"].as_str()), (Some("0.1.0"), Some("stick-plus")));
}

#[test]
fn based_on_flags_are_checked_and_an_addon_depends_on_its_base() {
    let e = Env::new();
    let m = Mock::start(Some("me"));
    e.login(&m, "tok-live");
    let dir = skill_dir(&e, "extra", "license: MIT\n");
    let post = |extra: &[&str]| {
        let mut a = vec!["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/x", "--yes", "--json"];
        a.extend_from_slice(extra);
        e.run(&a, &url_env(&e, &m))
    };
    let (c, v) = post(&["--based-on", "@kao/stick clone"]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_LINEAGE")), "{v}");
    let (c, v) = post(&["--based-on", "stick"]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_LINEAGE")), "{v}");
    let (c, v) = post(&["--based-on", "@kao/stick@1.2.0 addon"]);
    assert_eq!(c, 0, "{v}");
    let sent: Value =
        serde_json::from_str(&m.requests().iter().rev().find(|r| r.method == "POST" && r.path == "/api/registry/publish").unwrap().body)
            .unwrap();
    assert_eq!(sent["basedOn"][0]["relation"], "addon");
    assert_eq!(sent["registryDependencies"], json!(["@kao/stick"]), "an addon requires its base");
}

#[test]
fn show_prints_the_lineage_and_an_addon_installs_next_to_its_base() {
    let e = Env::new();
    let base = hosted_skill(&e, "1.0.0", &[], &[]);
    let env = [("MOSIO_HOSTED_REGISTRY_URL", base)];
    // the base is itself a remix of something and has two derivatives
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(e.path("hosted/@kao/stick.json")).unwrap()).unwrap();
    doc["basedOn"] = json!([{ "item": "@orig/base", "version": "1.2", "relation": "remix", "publisher": "@orig" }]);
    e.write("hosted/@kao/stick.json", &doc.to_string());
    e.write("hosted/@kao/stick/derivatives", &json!({ "count": 2, "derivatives": [] }).to_string());
    let (c, v) = e.run(&["registry", "show", "@kao/stick"], &env);
    assert_eq!(c, 0, "{v}");
    assert_eq!(v["lineage"], json!(["remix dari @orig/base v1.2"]));
    assert_eq!(v["derivatives"], 2);

    // an addon: depends on the base, which is installed first
    let files = vec![json!({ "path": "SKILL.md", "role": "instructions", "content": "---\nname: addon\n---\n# Extra scenes\n" })];
    let addon = json!({ "name": "addon", "type": "mosio:skill", "version": "1.0.0", "license": "MIT", "author": "Kao", "title": "Extra", "description": "",
        "source": { "url": "https://example.org/addon" }, "publisher": "@kao", "official": false,
        "basedOn": [{ "item": "@kao/stick", "version": "1.0.0", "relation": "addon", "publisher": "@kao" }], "registryDependencies": ["@kao/stick"],
        "scripts": [], "sha256": doc_sha(&files), "files": files });
    e.write("hosted/@kao/addon.json", &addon.to_string());
    // `--yes` covers the addon, not the base it depends on: the base has scripts, so it asks, and with no terminal nothing is written
    let (c, v) = e.run(&["add", "@kao/addon", "--yes"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_DEPENDENCY")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("E_REGISTRY_CONFIRM"), "{v}");
    assert!(!e.path(".claude").exists(), "nothing was written");
    let (c, v) = e.run(&["add", "@kao/addon", "--yes-all"], &env);
    assert_eq!(c, 0, "{v}");
    assert_eq!((v["dependencies"].clone(), v["dependencies_installed"].clone()), (json!(["@kao/stick"]), json!(["@kao/stick"])));
    assert_eq!(v["lineage"], json!(["addon untuk @kao/stick v1.0.0"]));
    assert!(e.path(".claude/skills/stick/SKILL.md").is_file() && e.path(".claude/skills/addon/SKILL.md").is_file());
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(e.path(".mosio/skills.lock.json")).unwrap()).unwrap();
    let ids: Vec<&str> = lock["skills"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["@kao/addon", "@kao/stick"]);
    // removing the addon leaves its base
    assert_eq!(e.run(&["remove", "@kao/addon"], &[]).0, 0);
    assert!(e.path(".claude/skills/stick/SKILL.md").is_file() && !e.path(".claude/skills/addon").exists());
}

#[test]
fn a_publish_lists_its_files_asks_first_and_leaves_out_secrets_ignored_files_and_fifos() {
    let e = Env::new();
    let m = Mock::start(Some("kao"));
    e.login(&m, "tok-live");
    let dir = skill_dir(&e, "tidy", "license: MIT\nversion: 1.0.0\n");
    for (p, c) in [
        ("node_modules/x/index.js", "x"),
        ("key.pem", "-----BEGIN"),
        ("credentials.json", "{}"),
        (".env", "TOKEN=1"),
        (".env.local", "TOKEN=2"),
        ("scratch/notes.md", "n"),
        ("out.log", "l"),
        ("kept.md", "k"),
    ] {
        let f = dir.join(p);
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, c).unwrap();
    }
    std::fs::write(dir.join(".gitignore"), "scratch/\n*.log\n").unwrap();
    assert!(Command::new("mkfifo").arg(dir.join("pipe")).status().unwrap().success());
    let args = |extra: &[&'static str]| {
        let mut a = vec!["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/t", "--json"];
        a.extend_from_slice(extra);
        a
    };
    // no terminal and no --yes: nothing is sent
    let (c, v) = e.run(&args(&[]), &url_env(&e, &m));
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_CONFIRM")), "{v}");
    assert!(m.requests().iter().all(|r| r.path != "/api/registry/publish"));
    // the plan names the files and what was left out
    let (c, v) = e.run(&args(&["--dry-run"]), &[]);
    assert_eq!(c, 0, "{v}");
    let listed: Vec<&str> = v["items"][0]["file_list"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert!(listed.contains(&"kept.md") && listed.contains(&"SKILL.md"), "{listed:?}");
    for gone in ["node_modules/x/index.js", "key.pem", "credentials.json", ".env", ".env.local", "scratch/notes.md", "out.log", "pipe"] {
        assert!(!listed.contains(&gone), "{gone} must not be sent");
    }
    let skipped = v["items"][0]["skipped"].to_string();
    for why in ["node_modules", "key.pem", "credentials.json", "scratch", "out.log", "pipe"] {
        assert!(skipped.contains(why), "{why} is reported as skipped: {skipped}");
    }
    let (c, v) = e.run(&args(&["--yes"]), &url_env(&e, &m));
    assert_eq!(c, 0, "{v}");
    let all = m.requests();
    let sent = &all.iter().rev().find(|r| r.path == "/api/registry/publish").unwrap().body;
    assert!(!sent.contains("TOKEN=") && !sent.contains("BEGIN") && !sent.contains("scratch"), "{sent}");
}

#[test]
fn an_oversize_file_is_refused_from_its_size_alone() {
    let e = Env::new();
    let dir = skill_dir(&e, "huge", "license: MIT\n");
    let f = std::fs::File::create(dir.join("big.dat")).unwrap();
    f.set_len(51 << 20).unwrap();
    let (c, v) = e.run(&["registry", "publish", dir.to_str().unwrap(), "--source", "https://example.org/h", "--dry-run", "--json"], &[]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_SIZE")), "{v}");
}

#[cfg(unix)] // plants a symlink or checks Unix mode bits
#[test]
fn a_symlinked_agent_folder_or_a_forged_lock_cannot_make_remove_touch_anything_else() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", hosted_skill(&e, "1.0.0", &[], &[]))];
    assert_eq!(e.run(&["add", "@kao/stick", "--yes"], &env).0, 0);
    // `.claude` is replaced by a link to a folder that holds a file with the very bytes the lock records
    let outside = e.path("elsewhere");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::rename(e.path(".claude"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, e.path(".claude")).unwrap();
    let (c, v) = e.run(&["remove", "@kao/stick"], &[]);
    assert_eq!(c, 2, "{v}");
    assert!(outside.join("skills/stick/SKILL.md").is_file(), "nothing outside the project was deleted");
    let lock = std::fs::read_to_string(e.path(".mosio/skills.lock.json")).unwrap();
    assert!(lock.contains("@kao/stick"), "and the lock still records it");
    // a forged folder in the lock is refused before anything is touched
    std::fs::remove_file(e.path(".claude")).unwrap();
    std::fs::rename(&outside, e.path(".claude")).unwrap();
    std::fs::write(e.path("victim.txt"), "keep").unwrap();
    let forged = lock.replace(".claude/skills/stick", "../../etc");
    std::fs::write(e.path(".mosio/skills.lock.json"), forged).unwrap();
    let (c, v) = e.run(&["remove", "@kao/stick"], &[]);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_LOCK")), "{v}");
    assert!(e.path("victim.txt").is_file() && e.path(".claude/skills/stick/SKILL.md").is_file());
}

#[test]
fn an_unreadable_community_directory_is_a_failure_not_a_guess() {
    let e = Env::new();
    let base = hosted_skill(&e, "1.0.0", &[], &[]);
    e.write("bad-directory.json", "not json at all");
    let env = [("MOSIO_HOSTED_REGISTRY_URL", base), ("MOSIO_REGISTRY_DIRECTORY", e.path("bad-directory.json").display().to_string())];
    let (c, v) = e.run(&["registry", "show", "@kao/stick"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_NAMESPACE")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("community directory was not available"), "{v}");
}

#[test]
fn a_skill_over_the_total_size_is_refused_before_anything_is_fetched() {
    let e = Env::new();
    let base = hosted_skill(&e, "1.0.0", &[], &[]);
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(e.path("hosted/@kao/stick.json")).unwrap()).unwrap();
    let files = doc["files"].as_array_mut().unwrap();
    for i in 0..11 {
        files.push(json!({ "path": format!("big/{i}.mp4"), "url": format!("https://raw.githubusercontent.com/kao/stick/0123456789abcdef0123456789abcdef01234567/big/{i}.mp4"), "sha256": sha_of(format!("{i}").as_bytes()), "size": 48 << 20 }));
    }
    doc["sha256"] = json!(doc_sha(doc["files"].as_array().unwrap()));
    e.write("hosted/@kao/stick.json", &doc.to_string());
    let (c, v) = e.run(&["add", "@kao/stick", "--yes"], &[("MOSIO_HOSTED_REGISTRY_URL", base)]);
    assert_eq!(c, 2, "{v}");
    assert!(v["error"].as_str().unwrap().contains("E_REGISTRY_SIZE"), "{v}");
    assert!(!e.path(".claude").exists());
}

/// A hosted skill with one file and the given dependencies.
fn tiny_skill(e: &Env, name: &str, deps: &[&str]) {
    let files = vec![json!({ "path": "SKILL.md", "role": "instructions", "content": format!("---\nname: {name}\n---\n# {name}\n") })];
    let doc = json!({ "name": name, "type": "mosio:skill", "version": "1.0.0", "license": "MIT", "author": "Kao", "title": name, "description": "",
        "source": { "url": "https://example.org/t" }, "publisher": "@kao", "official": false, "registryDependencies": deps,
        "scripts": [], "sha256": doc_sha(&files), "files": files });
    e.write(&format!("hosted/@kao/{name}.json"), &doc.to_string());
}

#[test]
fn a_dependency_cycle_or_a_chain_that_is_too_deep_is_refused_before_anything_is_written() {
    let e = Env::new();
    let env = [("MOSIO_HOSTED_REGISTRY_URL", format!("file://{}/", e.path("hosted").display()))];
    tiny_skill(&e, "ping", &["@kao/pong"]);
    tiny_skill(&e, "pong", &["@kao/ping"]);
    let (c, v) = e.run(&["add", "@kao/ping", "--yes-all"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_DEPENDENCY")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("cycle"), "{v}");
    assert!(!e.path(".claude").exists() && !e.path(".mosio/skills.lock.json").exists());

    for i in 0..7 {
        let next = format!("@kao/link{}", i + 1);
        let deps: Vec<&str> = if i < 6 { vec![next.as_str()] } else { vec![] };
        tiny_skill(&e, &format!("link{i}"), &deps);
    }
    let (c, v) = e.run(&["add", "@kao/link0", "--yes-all"], &env);
    assert_eq!((c, v["code"].as_str()), (2, Some("E_REGISTRY_DEPENDENCY")), "{v}");
    assert!(v["error"].as_str().unwrap().contains("deep"), "{v}");
    assert!(!e.path(".claude").exists());
}

#[test]
fn a_publisher_cannot_put_escape_sequences_on_the_terminal() {
    let e = Env::new();
    let base = hosted_skill(&e, "1.0.0", &[], &[]);
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(e.path("hosted/@kao/stick.json")).unwrap()).unwrap();
    doc["author"] = json!("Kao\u{1b}[2J\u{1b}[31mFAKE");
    doc["source"] = json!({ "url": "https://example.org/stick\u{1b}]0;owned\u{7}" });
    e.write("hosted/@kao/stick.json", &doc.to_string());
    let (c, v) = e.run(&["add", "@kao/stick", "--yes", "--dry-run"], &[("MOSIO_HOSTED_REGISTRY_URL", base)]);
    assert_eq!(c, 0, "{v}");
    let line = v["license_line"].as_str().unwrap();
    assert!(!line.chars().any(char::is_control), "{line:?}");
}
