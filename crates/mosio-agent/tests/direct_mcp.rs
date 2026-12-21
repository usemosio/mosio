//! `mosio-agent mcp-direct` (what `mosio mcp` runs): the MCP stdio protocol and the tools, against the real `mosio`
//! Core CLI. Requires the Core binary (`cargo build --workspace`, or MOSIO_BIN). `check`, the file tools and the
//! revision tools need no Chromium; `inspect` and `stills` run only with MOSIO_MCP_TEST_RENDER=1 (they need the
//! pinned Chromium and an unprivileged user, as in `scripts/mcp-ci.sh`).
//!
//! `#[ignore]`d in a plain `cargo test --workspace`, like the other Core-backed suites: `scripts/agent-ci.sh` and
//! `scripts/mcp-ci.sh` run them with `--include-ignored`.
#![expect(clippy::disallowed_methods, reason = "integration tests set up projects in temp dirs and inspect them from outside")]

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct Client {
    child: Child,
    tx: Option<ChildStdin>,
    rx: BufReader<ChildStdout>,
    next: u64,
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn mosio_bin() -> PathBuf {
    std::env::var_os("MOSIO_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/mosio"))
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let (s, d) = (e.path(), dst.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            copy_dir(&s, &d)
        } else {
            std::fs::copy(&s, &d).unwrap();
        }
    }
}

fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/agent-mini"), t.path());
    t
}

impl Client {
    fn start(project: &Path) -> Client {
        Client::start_with(project, &["--allow-new"], None)
    }

    fn start_with(project: &Path, extra: &[&str], home: Option<&Path>) -> Client {
        assert!(mosio_bin().is_file(), "build the Core first: cargo build --workspace (missing {})", mosio_bin().display());
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mosio-agent"));
        cmd.args(["mcp-direct", "--project", project.to_str().unwrap()]).args(extra).env("MOSIO_BIN", mosio_bin());
        if let Some(h) = home {
            cmd.env("HOME", h);
        }
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().unwrap();
        let (tx, rx) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Client { child, tx: Some(tx), rx, next: 1 }
    }

    fn send(&mut self, v: Value) {
        let tx = self.tx.as_mut().unwrap();
        writeln!(tx, "{v}").unwrap();
        tx.flush().unwrap();
    }

    fn rpc(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let mut line = String::new();
            assert!(self.rx.read_line(&mut line).unwrap() > 0, "server closed stdout");
            let v: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("stdout must carry only JSON-RPC: {e}: {line}"));
            if v["id"] == json!(id) {
                return v;
            }
        }
    }

    fn init(&mut self) -> Value {
        let r = self.rpc(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "0" } }),
        );
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        r
    }

    /// The `tools/call` result (`isError` calls included).
    fn call(&mut self, name: &str, args: Value) -> Value {
        let r = self.rpc("tools/call", json!({ "name": name, "arguments": args }));
        assert!(r.get("error").is_none(), "{name}: protocol error {r}");
        r["result"].clone()
    }

    fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.call(name, args);
        assert_ne!(r["isError"], json!(true), "{name} failed: {r}");
        r["structuredContent"].clone()
    }

    fn err(&mut self, name: &str, args: Value) -> Value {
        let r = self.call(name, args);
        assert_eq!(r["isError"], json!(true), "{name} should fail: {r}");
        r["structuredContent"]["error"].clone()
    }
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn protocol_handshake_and_tool_list() {
    let t = fixture();
    let mut c = Client::start(t.path());
    let init = c.init();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "mosio");
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["instructions"].as_str().unwrap().contains("revision"));
    // an unknown protocol version negotiates to the newest this server speaks
    let mut c2 = Client::start(t.path());
    let r =
        c2.rpc("initialize", json!({ "protocolVersion": "2099-01-01", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } }));
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");

    let list = c.rpc("tools/list", json!({}));
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for want in [
        "get_project",
        "create_project",
        "list_files",
        "read_file",
        "write_file",
        "edit_file",
        "check",
        "inspect",
        "stills",
        "render",
        "plan",
        "diff",
        "rollback",
        "history",
        "primitives_list",
        "primitives_install",
        "registry_search",
        "registry_get",
        "registry_show",
        "registry_add",
        "list_review_notes",
        "get_review_note",
        "reply_review_note",
        "resolve_review_note",
        "studio_focus",
        "media_probe",
        "media_silences",
        "media_waveform",
        "media_stills",
    ] {
        assert!(names.contains(&want), "missing {want}: {names:?}");
    }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["description"].as_str().unwrap().len() > 40, "{} has no agent-facing description", t["name"]);
        assert!(t["annotations"]["readOnlyHint"].is_boolean());
    }
    assert_eq!(tools.iter().find(|t| t["name"] == "check").unwrap()["annotations"]["readOnlyHint"], true);
    assert_eq!(tools.iter().find(|t| t["name"] == "write_file").unwrap()["annotations"]["readOnlyHint"], false);

    assert_eq!(c.rpc("ping", json!({}))["result"], json!({}));
    assert_eq!(c.rpc("nope/method", json!({}))["error"]["code"], -32601);
    assert_eq!(c.rpc("tools/call", json!({ "name": "no_such_tool", "arguments": {} }))["error"]["code"], -32602);
    // a malformed line is skipped (the SDK does not answer it), the stream stays usable
    writeln!(c.tx.as_mut().unwrap(), "{{ not json").unwrap();
    assert_eq!(c.rpc("ping", json!({}))["result"], json!({}));
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn check_edit_history_diff_rollback_on_a_fixture() {
    let t = fixture();
    let mut c = Client::start(t.path());
    c.init();

    let p = c.ok("get_project", json!({}));
    assert_eq!(p["has_project"], true);
    assert_eq!(p["manifest"]["name"], "agent-mini");
    assert_eq!(p["uncommitted_changes"], true, "a fresh fixture has no revision yet");
    let tree0 = p["tree"].as_str().unwrap().to_string();

    let chk = c.ok("check", json!({}));
    assert_eq!(chk["ok"], true, "{chk}");
    assert!(chk["next"].as_str().unwrap().contains("inspect"));

    let files = c.ok("list_files", json!({ "prefix": "scenes" }));
    assert_eq!(files["count"], 2);
    let hook = c.ok("read_file", json!({ "path": "scenes/01-hook.html" }));
    let content = hook["content"].as_str().unwrap().to_string();
    assert!(content.contains("data-mosio-id"));

    // an edit is a revision, and the human's uncommitted state was snapshotted first
    let edited = c.ok(
        "edit_file",
        json!({ "path": "scenes/01-hook.html", "edits": [{ "old_text": "<body", "new_text": "<!-- edited by an agent -->\n<body" }],
                "message": "agent: mark the hook scene", "base_tree": tree0 }),
    );
    assert!(edited["revision"].is_string() && edited["tree"].is_string());
    assert!(std::fs::read_to_string(t.path().join("scenes/01-hook.html")).unwrap().contains("edited by an agent"));
    let hist = c.ok("history", json!({}));
    let text = hist.to_string();
    assert!(text.contains("mark the hook scene") && text.contains("before agent edit"), "{text}");

    // optimistic concurrency: the old tree token is refused and nothing is written
    let e = c.err("write_file", json!({ "path": "notes.txt", "content": "x", "base_tree": tree0 }));
    assert_eq!(e["code"], "E_REVISION_CONFLICT", "{e}");
    assert!(!t.path().join("notes.txt").exists());

    // a new file through write_file, with the fresh token
    let w = c.ok("write_file", json!({ "path": "shared/extra.css", "content": ".a{color:red}\n", "base_tree": edited["tree"] }));
    assert_eq!(w["created"], true);

    // what changed last
    let d = c.ok("diff", json!({}));
    assert!(d.to_string().contains("extra.css"), "{d}");

    // rollback to the revision before the css file
    let rev = edited["revision"].as_str().unwrap();
    let rb = c.ok("rollback", json!({ "revision": rev }));
    assert!(rb.get("head").is_some() || rb.get("revision").is_some(), "{rb}");
    assert!(!t.path().join("shared/extra.css").exists(), "rollback removed the later file");
    assert!(std::fs::read_to_string(t.path().join("scenes/01-hook.html")).unwrap().contains("edited by an agent"));

    // a failed edit leaves the file alone and records nothing
    let before = c.ok("history", json!({})).to_string();
    let e = c.err("edit_file", json!({ "path": "scenes/01-hook.html", "edits": [{ "old_text": "NOT THERE", "new_text": "y" }] }));
    assert_eq!(e["code"], "E_INVALID_ARGUMENT");
    assert_eq!(c.ok("history", json!({})).to_string(), before);

    let plan = c.ok("plan", json!({}));
    assert!(plan.is_object());
    let notes = c.ok("list_review_notes", json!({}));
    // the real review-notes tools (the Agent Host's module): none yet, a missing note is a typed error, bad ids never reach the Core
    assert_eq!(notes["counts"]["open"], 0);
    assert!(c.err("get_review_note", json!({ "id": "n1" }))["code"].is_string());
    assert_eq!(c.err("get_review_note", json!({ "id": "n1; rm" }))["code"], "E_INVALID_ARGUMENT");
    assert_eq!(c.err("resolve_review_note", json!({ "id": "n1" }))["code"], "E_INVALID_ARGUMENT");
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn studio_focus_reports_what_studio_wrote() {
    let t = fixture();
    let mut c = Client::start(t.path());
    c.init();
    let tree = c.ok("get_project", json!({}))["tree"].clone();
    let none = c.ok("studio_focus", json!({}));
    assert_eq!((none["status"].as_str(), none["studio_open"].as_bool()), (Some("not_open"), Some(false)), "{none}");
    // what the Studio host writes (mosio.focus/1), from a live process
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let mut doc = json!({ "schema": "mosio.focus/1", "updated_at": "now", "updated_unix_ms": now, "host_pid": std::process::id(),
        "selection": { "schema": "mosio.selection/1", "project_id": t.path(), "element_id": "hook/title", "frame": 12 },
        "playhead": { "frame": 12, "time_s": 0.4 }, "scene_id": "hook", "note_id": null });
    std::fs::create_dir_all(t.path().join(".mosio")).unwrap();
    std::fs::write(t.path().join(".mosio/focus.json"), doc.to_string()).unwrap();
    let fresh = c.ok("studio_focus", json!({}));
    assert_eq!(
        (fresh["status"].as_str(), fresh["focus"]["selection"]["element_id"].as_str()),
        (Some("fresh"), Some("hook/title")),
        "{fresh}"
    );
    assert!(!fresh.to_string().contains(t.path().to_str().unwrap()), "host path leaked: {fresh}");
    doc["updated_unix_ms"] = json!(now - 120_000);
    std::fs::write(t.path().join(".mosio/focus.json"), doc.to_string()).unwrap();
    assert_eq!(c.ok("studio_focus", json!({ "stale_after_s": 60 }))["status"], "stale");
    for bad in [json!(0), json!("60"), json!(1.5), json!(-1), json!(86_401)] {
        let e = c.err("studio_focus", json!({ "stale_after_s": bad }));
        assert_eq!(e["code"], "E_INVALID_ARGUMENT", "{bad}: {e}");
        assert!(e["message"].as_str().unwrap_or_default().contains("stale_after_s"), "{e}");
    }
    // focus is Core state: it never makes the project dirty
    assert_eq!(c.ok("get_project", json!({}))["tree"], tree);
}

#[cfg(unix)] // plants symlinks; Windows refusal of links is covered by mosio-winfs tests
#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn writes_are_confined_to_the_project() {
    let t = fixture();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.html"), "host secret").unwrap();
    std::os::unix::fs::symlink(outside.path(), t.path().join("link")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret.html"), t.path().join("scenes/leak.html")).unwrap();
    let mut c = Client::start(t.path());
    c.init();
    for path in ["../escape.html", "/tmp/abs.html", ".mosio/HEAD", "out/a.mp4", ".env", "link/x.html", "scenes/../../x.html"] {
        let e = c.err("write_file", json!({ "path": path, "content": "pwn" }));
        assert!(e["code"].is_string(), "{path} was writable: {e}");
    }
    for path in ["link/secret.html", "scenes/leak.html", ".mosio/HEAD", "/etc/passwd"] {
        assert!(c.err("read_file", json!({ "path": path }))["code"].is_string(), "{path} was readable");
    }
    let e = c.err("edit_file", json!({ "path": "scenes/leak.html", "edits": [{ "old_text": "host", "new_text": "pwn" }] }));
    assert!(e["code"].is_string());
    assert_eq!(std::fs::read_to_string(outside.path().join("secret.html")).unwrap(), "host secret");
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1);
    // results never carry the host path of the project
    let all = c.ok("get_project", json!({})).to_string() + &c.ok("check", json!({})).to_string();
    assert!(!all.contains(t.path().to_str().unwrap()), "host path leaked: {all}");
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn create_project_in_an_empty_directory_then_check() {
    let t = tempfile::tempdir().unwrap();
    let mut c = Client::start(t.path());
    c.init();
    assert_eq!(c.ok("get_project", json!({}))["has_project"], false);
    let r = c.ok(
        "create_project",
        json!({ "name": "Promo", "brief": "a 6 s title card", "recipe": "title_cards", "scenes": [{ "id": "hook", "frames": 90, "title": "Hello" }] }),
    );
    assert!(r["revision"].is_string(), "{r}");
    assert!(t.path().join("mosio.json").is_file() && t.path().join("scenes/01-hook.html").is_file());
    assert_eq!(c.ok("check", json!({}))["ok"], true);
    let p = c.ok("get_project", json!({}));
    assert_eq!(p["uncommitted_changes"], false, "the new project is committed: {p}");
    // not over an existing project
    assert!(c.err("create_project", json!({ "name": "again", "brief": "x" }))["code"].is_string());
    // a revision exists
    assert!(c.ok("history", json!({})).to_string().contains("create project"));
}

/// Needs the pinned Chromium, run as an unprivileged user: `MOSIO_MCP_TEST_RENDER=1` (set by scripts/mcp-ci.sh).
#[test]
#[ignore = "needs Chromium: scripts/mcp-ci.sh"]
fn inspect_and_stills_return_findings_and_images() {
    if std::env::var_os("MOSIO_MCP_TEST_RENDER").is_none() {
        eprintln!("skipped: MOSIO_MCP_TEST_RENDER is not set");
        return;
    }
    let t = fixture();
    let mut c = Client::start(t.path());
    c.init();
    let i = c.ok("inspect", json!({ "include_images": true }));
    assert!(i.get("findings").is_some() && i.get("stills").is_some(), "{i}");
    let s = c.call("stills", json!({ "at": "scene.start,scene.end,transition.end" }));
    assert_ne!(s["isError"], json!(true), "{s}");
    let content = s["content"].as_array().unwrap();
    let img = content.iter().find(|b| b["type"] == "image").unwrap_or_else(|| panic!("no image content: {s}"));
    assert_eq!(img["mimeType"], "image/png");
    assert!(img["data"].as_str().unwrap().len() > 100);
    assert!(s["structuredContent"]["stills"].as_array().unwrap().len() >= 3);
    assert!(c.err("stills", json!({ "at": "--evil" }))["code"].is_string());
    // render is a job: it either finishes inside wait_s or hands back a job id that job can follow
    let r = c.ok("render", json!({ "wait_s": 120 }));
    assert!(["completed", "running"].contains(&r["status"].as_str().unwrap()), "{r}");
    eprintln!("render result: {r}");
    let mut done = r.clone();
    for _ in 0..10 {
        if done["status"] != "running" {
            break;
        }
        done = c.ok("job", json!({ "job_id": r["id"], "wait_s": 60 }));
    }
    assert_eq!(done["status"], "completed", "{done}");
    assert!(done["output"].as_str().unwrap_or("").ends_with(".mp4"), "{done}");
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn outside_a_project_the_server_starts_but_only_explains() {
    // a client configured for every directory must connect; the server then answers get_project with the reason,
    // refuses every other tool, and writes nothing into the directory
    let limited = |dir: &Path, extra: &[&str], home: Option<&Path>, why: &str| {
        let mut c = Client::start_with(dir, extra, home);
        c.init();
        let list = c.rpc("tools/list", json!({}));
        let names: Vec<&str> = list["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["get_project"], "{}", dir.display());
        let p = c.ok("get_project", json!({}));
        assert_eq!((p["has_project"].as_bool(), p["usable"].as_bool()), (Some(false), Some(false)), "{p}");
        assert!(p["reason"].as_str().unwrap().contains(why), "{p}");
        if dir != Path::new("/") {
            assert!(!p["reason"].as_str().unwrap().contains(&dir.display().to_string()), "no host path: {p}");
        }
        assert_eq!(c.err("write_file", json!({ "path": "x.txt", "content": "x" }))["code"], "E_NOT_A_PROJECT");
        assert_eq!(c.err("list_files", json!({}))["code"], "E_NOT_A_PROJECT");
    };
    // an arbitrary non-empty directory
    let t = tempfile::tempdir().unwrap();
    std::fs::write(t.path().join("notes.txt"), "x").unwrap();
    limited(t.path(), &["--allow-new"], None, "not a Mosio project");
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 1, "nothing written: no .mosio, no x.txt");
    // the home directory, even when it holds a project
    let home = fixture();
    limited(home.path(), &["--allow-new"], Some(home.path()), "home directory");
    assert!(!home.path().join(".mosio/agents").exists(), "no presence file outside a usable project");
    // `/`
    limited(Path::new("/"), &["--allow-new"], None, "E_MCP_ROOT");
    // an empty directory needs the explicit flag
    let empty = tempfile::tempdir().unwrap();
    limited(empty.path(), &[], None, "--allow-new");
    let mut c = Client::start_with(empty.path(), &["--allow-new"], None);
    c.init();
    assert_eq!(c.ok("get_project", json!({}))["has_project"], false);
    assert!(c.rpc("tools/list", json!({}))["result"]["tools"].as_array().unwrap().len() > 1);
    // a real project needs nothing
    let p = fixture();
    let mut c = Client::start_with(p.path(), &[], None);
    c.init();
    assert_eq!(c.ok("get_project", json!({}))["has_project"], true);
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn presence_file_follows_the_server_and_two_servers_do_not_clash() {
    let t = fixture();
    let status = |args: &[&str]| -> Value {
        let o = Command::new(mosio_bin()).args(["agent", "status"]).arg(t.path()).args(args).arg("--json").output().unwrap();
        serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&o.stdout)))
    };
    assert_eq!(status(&[])["connected"], false, "nothing before a server runs");
    let mut a = Client::start(t.path());
    a.init();
    let (pid_a, pid_b);
    {
        let v = status(&[]);
        assert_eq!(
            (v["connected"].as_bool(), v["client"].as_str(), v["agents"][0]["client_version"].as_str()),
            (Some(true), Some("test"), Some("0"))
        );
        pid_a = a.child.id();
        assert_eq!(v["agents"][0]["pid"], pid_a);
    }
    let tree = a.ok("get_project", json!({}))["tree"].clone();
    assert_eq!(status(&[])["last_tool"], "get_project");
    let mut b = Client::start(t.path());
    b.init();
    pid_b = b.child.id();
    assert_eq!(status(&[])["count"], 2);
    assert!(
        t.path().join(format!(".mosio/agents/{pid_a}.json")).is_file() && t.path().join(format!(".mosio/agents/{pid_b}.json")).is_file()
    );
    // stdin closed = a clean exit: that server's file goes, the other stays
    drop(a.tx.take());
    let _ = a.child.wait();
    assert!(!t.path().join(format!(".mosio/agents/{pid_a}.json")).exists(), "removed on a clean exit");
    assert_eq!(status(&[])["count"], 1);
    // a presence file is never part of the project's revision state
    assert_eq!(b.ok("get_project", json!({}))["tree"], tree, "presence must not change the project's tree");
}

/// A 3 s clip with a 1 s silence in the middle (blue picture, 220 Hz tone), made with FFmpeg; None when FFmpeg
/// cannot write it here.
#[cfg(unix)]
fn make_clip(dir: &Path) -> Option<()> {
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    let st = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=blue:s=128x72:d=3:r=10", "-f", "lavfi", "-i"])
        .arg("aevalsrc=if(between(t\\,1\\,2)\\,0\\,0.3*sin(2*PI*220*t)):s=48000:d=3")
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
        .arg(dir.join("assets/talk.mp4"))
        .status()
        .ok()?;
    st.success().then_some(())
}

#[cfg(unix)] // plants symlinks; Windows refusal of links is covered by mosio-winfs tests
#[test]
#[ignore = "needs the Core binary and ffmpeg (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn media_read_tools_see_footage_and_stay_in_the_project() {
    let t = fixture();
    if make_clip(t.path()).is_none() {
        eprintln!("skipped: ffmpeg cannot write the test clip here");
        return;
    }
    let outside = tempfile::tempdir().unwrap();
    std::fs::copy(t.path().join("assets/talk.mp4"), outside.path().join("o.mp4")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("o.mp4"), t.path().join("assets/link.mp4")).unwrap();
    let mut c = Client::start(t.path());
    c.init();

    let p = c.ok("media_probe", json!({ "path": "assets/talk.mp4" }));
    assert_eq!(p["media"]["video"]["width"], 128, "{p}");
    assert!(p["media"]["audio"].is_object(), "{p}");

    let s = c.ok("media_silences", json!({ "path": "assets/talk.mp4" }));
    assert_eq!(s["schema"], "mosio.silences/1");
    let sil = s["silences"].as_array().unwrap();
    assert_eq!(sil.len(), 1, "{s}");
    assert!((sil[0]["start_s"].as_f64().unwrap() - 1.08).abs() < 0.2 && (sil[0]["end_s"].as_f64().unwrap() - 1.92).abs() < 0.2, "{s}");
    let strict = c.ok("media_silences", json!({ "path": "assets/talk.mp4", "min_ms": 1500, "pad_ms": 0 }));
    assert!(strict["silences"].as_array().unwrap().is_empty(), "{strict}");
    assert_eq!(
        c.err("media_silences", json!({ "path": "assets/talk.mp4", "min_ms": 100, "pad_ms": 80 }))["details"]["core_code"],
        "E_SILENCE_ARGS"
    );
    assert!(c.err("media_silences", json!({ "path": "assets/talk.mp4", "threshold_db": 5 }))["code"].is_string());

    let w = c.ok("media_waveform", json!({ "path": "assets/talk.mp4", "buckets": 30 }));
    let n = w["peaks"].as_array().unwrap().len();
    assert!((1..=30).contains(&n), "{w}");
    assert!(w["peaks"][0][1].as_f64().unwrap() > 0.1, "{w}");

    let r = c.call("media_stills", json!({ "path": "assets/talk.mp4", "times_s": [0.5, 2.5], "width": 96 }));
    assert_ne!(r["isError"], json!(true), "{r}");
    let st = r["structuredContent"]["stills"].as_array().unwrap();
    assert_eq!(st.len(), 2, "{r}");
    assert_eq!(st[0]["image"], "out/stills/media-talk-500.png");
    assert_eq!(r["content"].as_array().unwrap().iter().filter(|b| b["type"] == "image").count(), 2);
    assert!(t.path().join("out/stills/media-talk-2500.png").is_file());
    let none = c.call("media_stills", json!({ "path": "assets/talk.mp4", "times_s": [0.5], "images": false }));
    assert_eq!(none["content"].as_array().unwrap().iter().filter(|b| b["type"] == "image").count(), 0);

    // confinement: outside the project, links, reserved folders, missing files, bad arguments
    for path in [
        "/etc/passwd",
        "../x.mp4",
        "assets/../../x.mp4",
        "assets/link.mp4",
        ".mosio/HEAD",
        "out/stills/media-talk-500.png",
        "assets/none.mp4",
    ] {
        for tool in ["media_probe", "media_silences", "media_waveform"] {
            assert!(c.err(tool, json!({ "path": path }))["code"].is_string(), "{tool} read {path}");
        }
        assert!(c.err("media_stills", json!({ "path": path, "times_s": [0] }))["code"].is_string(), "media_stills read {path}");
    }
    assert!(c.err("media_stills", json!({ "path": "assets/talk.mp4", "times_s": [] }))["code"].is_string());
    assert!(c.err("media_stills", json!({ "path": "assets/talk.mp4", "times_s": [-1] }))["code"].is_string());
    let all = s.to_string() + &w.to_string() + &r.to_string();
    assert!(!all.contains(t.path().to_str().unwrap()), "host path leaked: {all}");
}

// ------------------------------------------------------------------------------------------------ golden answers

/// Replace what differs between runs (the temp project path, revision ids and times) so an answer can be compared.
fn normalize(v: &Value, root: &str) -> Value {
    match v {
        Value::String(s) => {
            let s = s.replace(root, "<PROJECT>");
            // the text block of a result is the JSON of structuredContent: normalise it the same way
            match serde_json::from_str::<Value>(&s).ok().filter(Value::is_object) {
                Some(inner) => Value::String(normalize(&inner, root).to_string()),
                None => Value::String(s),
            }
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| normalize(x, root)).collect()),
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| {
                    let volatile = matches!(
                        k.as_str(),
                        "revision" | "head" | "created_at" | "created_unix" | "time" | "ts" | "duration_ms" | "elapsed_ms"
                    );
                    (k.clone(), if volatile && !x.is_null() { json!("<VOLATILE>") } else { normalize(x, root) })
                })
                .collect(),
        ),
        o => o.clone(),
    }
}

fn golden_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name)
}

fn check_golden(name: &str, got: &Value) {
    let path = golden_path(name);
    let text = format!("{}\n", serde_json::to_string_pretty(got).unwrap());
    if std::env::var_os("MOSIO_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing golden {name}; run with MOSIO_UPDATE_GOLDEN=1"));
    assert_eq!(text, want, "{name} differs from the recorded answer of the hand-written server");
}

#[test]
#[ignore = "needs the Core binary (scripts/agent-ci.sh, scripts/mcp-ci.sh)"]
fn answers_match_the_recorded_golden_files() {
    let t = fixture();
    let root = t.path().canonicalize().unwrap().display().to_string();
    let mut c = Client::start(t.path());
    let init = c.init();
    check_golden("mcp_initialize.json", &normalize(&init["result"], &root));
    let list = c.rpc("tools/list", json!({}));
    check_golden("mcp_tools_list.json", &list["result"]);

    let mut calls = serde_json::Map::new();
    let mut record = |c: &mut Client, label: &str, name: &str, args: Value| {
        let r = c.call(name, args);
        calls.insert(label.into(), normalize(&r, &root));
    };
    record(&mut c, "get_project", "get_project", json!({}));
    record(&mut c, "check", "check", json!({}));
    record(&mut c, "list_files", "list_files", json!({ "prefix": "scenes" }));
    record(&mut c, "read_file", "read_file", json!({ "path": "scenes/01-hook.html", "limit_lines": 5 }));
    record(&mut c, "read_file_missing", "read_file", json!({ "path": "scenes/nope.html" }));
    record(&mut c, "read_file_escape", "read_file", json!({ "path": "../outside.txt" }));
    record(
        &mut c,
        "edit_file_no_match",
        "edit_file",
        json!({ "path": "scenes/01-hook.html", "edits": [{ "old_text": "NOT THERE", "new_text": "y" }] }),
    );
    record(&mut c, "write_file_bad_args", "write_file", json!({ "path": 7 }));
    record(&mut c, "list_review_notes", "list_review_notes", json!({}));
    record(&mut c, "get_review_note_bad_id", "get_review_note", json!({ "id": "n1; rm" }));
    record(&mut c, "history_before_any_write", "history", json!({}));
    // protocol-level errors
    let unknown = c.rpc("tools/call", json!({ "name": "no_such_tool", "arguments": {} }));
    calls.insert("unknown_tool".into(), json!({ "code": unknown["error"]["code"] }));
    check_golden("mcp_tool_calls.json", &Value::Object(calls));
}
