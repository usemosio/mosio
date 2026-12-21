//! `mosio notes` through the real binary, without a browser (`--no-capture`): add → list → show → reply → resolve, the
//! revision each edit records, and the refusals. The capture itself (a real Chromium frame with the region drawn on it)
//! is covered by scripts/acceptance/notes.sh.

mod common;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-notes-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    std::fs::write(
        d.join("mosio.json"),
        r#"{"mosio":1,"name":"t","width":640,"height":360,"fps":30,"scenes":[{"id":"a","src":"scenes/a.html","frames":90}]}"#,
    )
    .unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">Hello</h1>").unwrap();
    d
}

fn mosio(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).env_remove("MOSIO_LOCK").env_remove("MOSIO_HOME").output().unwrap();
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON output ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v)
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

#[test]
fn notes_are_added_listed_answered_and_resolved_through_revisions() {
    let d = project("flow");
    assert_eq!(mosio(&["commit", p(&d), "--message=base"]).0, 0);
    let (code, add) = mosio(&[
        "notes",
        "add",
        p(&d),
        "--time",
        "2.0",
        "--box",
        "10,20,200,50",
        "--text",
        "-50% is too loud",
        "--no-capture",
        "--author",
        "human:ana",
    ]);
    assert_eq!(code, 0, "{add:#}");
    let n = &add["note"];
    assert_eq!((n["id"].as_str(), n["time"]["frame"].as_u64(), n["status"].as_str()), (Some("n1"), Some(60), Some("open")));
    assert_eq!(n["text"], "-50% is too loud", "a text that starts with a dash is a value, not a flag");
    assert_eq!(n["shape"], json!({ "kind": "box", "rect": { "x": 10.0, "y": 20.0, "width": 200.0, "height": 50.0 } }));
    assert!(n["capture"].is_null() && !d.join("review/captures").exists());
    assert!(d.join("review/notes.json").is_file());

    let (_, st) = mosio(&["status", p(&d)]);
    assert_eq!((st["dirty"].clone(), st["head"].clone()), (json!(false), add["revision"].clone()), "the note edit is a revision");

    let (_, a2) =
        mosio(&["notes", "add", p(&d), "--frame", "10", "--end-frame", "40", "--arrow", "0,0,100,80", "--text", "second", "--no-capture"]);
    assert_eq!(a2["note"]["author"], json!({ "kind": "human", "id": "local" }));
    assert_eq!(a2["note"]["shape"]["kind"], "arrow");
    let (_, l) = mosio(&["notes", "list", p(&d)]);
    assert_eq!(l["counts"], json!({ "open": 2, "resolved": 0, "wont-fix": 0 }));
    assert_eq!(l["notes"][0]["id"], "n2", "same status: time order");
    let (_, full) = mosio(&["notes", "list", p(&d), "--full", "--status", "open"]);
    assert_eq!(full["notes"][1]["shape"]["kind"], "box");

    let (_, r) = mosio(&["notes", "reply", p(&d), "n1", "--text", "On it", "--author", "agent:claude"]);
    assert_eq!(r["note"]["replies"][0]["author"], json!({ "kind": "agent", "id": "claude" }));
    let (_, head) = mosio(&["status", p(&d)]);
    let rev = head["head"].as_str().unwrap().to_string();
    let (code, res) = mosio(&["notes", "resolve", p(&d), "n1", "--revision", &rev, "--text", "Fixed", "--author", "agent:claude"]);
    assert_eq!(code, 0, "{res:#}");
    assert_eq!((res["note"]["status"].as_str(), res["note"]["resolution"]["revision"].as_str()), (Some("resolved"), Some(rev.as_str())));
    let (_, log) = mosio(&["log", p(&d)]);
    let msgs: Vec<&str> = log["revisions"].as_array().unwrap().iter().map(|r| r["message"].as_str().unwrap()).collect();
    assert_eq!(msgs, ["base", "notes: add n1", "notes: add n2", "notes: reply n1", "notes: resolved n1"]);
    let (_, show) = mosio(&["notes", "show", p(&d), "n1"]);
    assert_eq!(show["note"]["status"], "resolved");
    assert_eq!(mosio(&["notes", "list", p(&d), "--status", "open"]).1["notes"].as_array().unwrap().len(), 1);
}

#[test]
fn refused_requests_say_why_and_write_nothing() {
    let d = project("refuse");
    mosio(&["commit", p(&d), "--message=base"]);
    let tree = mosio(&["status", p(&d)]).1["tree"].clone();
    let code_of = |args: &[&str]| {
        let (c, v) = mosio(args);
        assert_eq!(c, 2, "{v:#}");
        v["code"].as_str().unwrap().to_string()
    };
    let add = |extra: &[&str]| {
        let mut a = vec!["notes", "add", p(&d), "--text", "x", "--no-capture"];
        a.extend_from_slice(extra);
        code_of(&a)
    };
    assert_eq!(add(&["--time", "999"]), "E_NOTE_TIME");
    assert_eq!(add(&["--frame", "5", "--end-frame", "5"]), "E_NOTE_TIME");
    assert_eq!(add(&["--time", "1", "--box", "1,2,3"]), "E_NOTE_SHAPE");
    assert_eq!(add(&["--time", "1", "--shape", "{\"kind\":\"circle\"}"]), "E_NOTE_SHAPE");
    assert_eq!(add(&["--time", "1", "--base-tree", "0000000000000000"]), "E_REVISION_CONFLICT");
    assert_eq!(code_of(&["notes", "add", p(&d), "--frame", "1", "--text", "  ", "--no-capture"]), "E_NOTE_TEXT");
    assert_eq!(code_of(&["notes", "show", p(&d), "n7"]), "E_NOTE_NOT_FOUND");
    assert_eq!(code_of(&["notes", "resolve", p(&d), "n1", "--revision", "HEAD"]), "E_NOTE_NOT_FOUND");
    assert!(!d.join("review").exists(), "nothing was written");
    assert_eq!(mosio(&["status", p(&d)]).1["tree"], tree);
    let (_, l) = mosio(&["notes", "list", p(&d)]);
    assert_eq!(l["counts"]["open"], 0);
    mosio(&["notes", "add", p(&d), "--time", "1", "--text", "ok", "--no-capture"]);
    assert_eq!(code_of(&["notes", "resolve", p(&d), "n1", "--revision", "zzzz"]), "E_NOTE_REVISION");
    assert_eq!(code_of(&["notes", "resolve", p(&d), "n1", "--revision", "HEAD", "--status", "open"]), "E_NOTE_STATUS");
}

#[test]
fn a_deferred_add_returns_at_once_and_a_failed_capture_leaves_the_note() {
    let d = project("defer");
    assert_eq!(mosio(&["commit", p(&d), "--message=base"]).0, 0);
    let t = std::time::Instant::now();
    let (code, add) = mosio(&["notes", "add", p(&d), "--time", "1.0", "--box", "10,20,200,50", "--text", "later", "--defer-capture"]);
    let took = t.elapsed();
    assert_eq!(code, 0, "{add:#}");
    assert!(took < std::time::Duration::from_millis(300), "add --defer-capture took {took:?}");
    assert_eq!((add["capture"].as_str(), add["note"]["capture_status"].as_str()), (Some("pending"), Some("pending")));
    let (_, list) = mosio(&["notes", "list", p(&d)]);
    assert_eq!(list["notes"][0]["capture_status"], "pending");
    // the capture is recorded as failed with its reason; the note stays open and listed
    let (code, failed) = mosio(&["notes", "capture", p(&d), "n1", "--fail", "the browser did not start"]);
    assert_eq!(code, 0, "{failed:#}");
    assert_eq!((failed["capture"].as_str(), failed["note"]["capture_status"].as_str()), (Some("failed"), Some("failed")));
    assert_eq!(failed["note"]["capture_error"], "the browser did not start");
    let (_, show) = mosio(&["notes", "show", p(&d), "n1"]);
    assert_eq!((show["note"]["status"].as_str(), show["note"]["capture_status"].as_str()), (Some("open"), Some("failed")));
    // a note that was stored without a capture has nothing to capture
    let (_, plain) = mosio(&["notes", "add", p(&d), "--time", "1.0", "--text", "none", "--no-capture"]);
    assert_eq!(plain["capture"], "none");
    let (code, err) = mosio(&["notes", "capture", p(&d), "n2", "--fail", "x"]);
    assert_ne!(code, 0, "{err:#}");
}

#[test]
fn a_directory_without_a_project_is_refused_and_left_untouched() {
    if !common::require_lock() {
        return;
    }
    let d = std::env::temp_dir().join(format!("mosio-notproject-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("stray.txt"), "x").unwrap();
    for cmd in ["commit", "status", "log", "render", "plan", "ids", "inspect"] {
        let (code, v) = mosio(&[cmd, p(&d)]);
        assert_eq!((code, v["code"].as_str()), (2, Some("E_NOT_A_PROJECT")), "{cmd}: {v}");
    }
    assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "a failed command must not create .mosio");
    let (code, v) = mosio(&["no-such-command"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_USAGE")), "{v}");
    let (code, v) = mosio(&["frames", p(&d), "--frames", "abc"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_NOT_A_PROJECT")), "{v}");
}

#[test]
fn a_broken_manifest_is_e_manifest_and_a_base_follows_the_edit_subcommand() {
    let d = project("manifest");
    assert_eq!(mosio(&["commit", p(&d), "--message=base"]).0, 0);
    let (_, st) = mosio(&["status", p(&d)]);
    let tree = st["head_tree"].as_str().unwrap().to_string();
    let (code, v) = mosio(&["edit", p(&d), "scene-meta", "a", "--title", "Intro", "--base-tree", &tree]);
    assert_eq!((code, v["ok"].as_bool()), (0, Some(true)), "{v}");
    std::fs::write(d.join("mosio.json"), "{not json").unwrap();
    let (code, v) = mosio(&["plan", p(&d)]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_MANIFEST")), "{v}");
}
