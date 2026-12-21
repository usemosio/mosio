//! CLI-level tests against the repository's own fixtures (no browser, no FFmpeg needed).

mod common;

use std::path::PathBuf;
use std::process::Command;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn mosio(args: &[&str]) -> (i32, serde_json::Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).current_dir(repo()).output().unwrap();
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON output ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v)
}

#[test]
fn every_fixture_manifest_is_valid() {
    let (code, v) = mosio(&["check", "--no-files", "fixtures"]);
    assert_eq!(code, 0, "{v:#}");
    // every mosio.json below fixtures/, counted here so components adding fixtures do not edit this test
    fn count(d: &std::path::Path) -> usize {
        let here = usize::from(d.join("mosio.json").is_file());
        here + std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_dir() && e.file_name() != "assets")
            .map(|e| count(&e.path()))
            .sum::<usize>()
    }
    assert_eq!(v["projects"], count(&repo().join("fixtures")), "{v:#}");
}

#[test]
fn w3_is_sixty_seconds() {
    let (_, v) = mosio(&["check", "--no-files", "fixtures/w3-promo"]);
    let r = &v["reports"][0];
    assert_eq!(r["total_frames"], 1800);
    assert_eq!(r["duration_s"], 60.0);
}

#[test]
fn broken_manifest_is_a_structured_error() {
    let dir = std::env::temp_dir().join(format!("mosio-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("mosio.json"), r#"{"mosio":0,"name":"x","width":640,"height":360,"fps":30,"scenes":[],"bogus":1}"#).unwrap();
    let (code, v) = mosio(&["check", "--no-files", dir.to_str().unwrap()]);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(code, 1);
    assert_eq!(v["reports"][0]["errors"][0]["code"], "E_MANIFEST");
}

#[test]
fn check_of_a_folder_without_a_project_is_an_error() {
    // `mosio check .` in the wrong folder used to answer ok with "projects": 0 and exit 0
    let dir = tempfile::tempdir().unwrap();
    let (code, v) = mosio(&["check", dir.path().to_str().unwrap()]);
    assert_eq!(code, 2, "{v:#}");
    assert_eq!(v["code"], "E_NOT_A_PROJECT", "{v:#}");
    assert!(v["fix"].as_str().is_some_and(|f| f.contains("mosio init")), "{v:#}");
}

#[test]
fn pull_without_a_remote_points_to_the_cloud_copy() {
    // after `render --share` people try `mosio pull P`: the answer names `--cloud` instead of only `remote add`
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("v");
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(["init", p.to_str().unwrap(), "--no-agents-md"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let (code, v) = mosio(&["pull", p.to_str().unwrap()]);
    assert_eq!(code, 2, "{v:#}");
    assert_eq!(v["code"], "E_REMOTE_UNKNOWN", "{v:#}");
    assert!(v["fix"].as_str().is_some_and(|f| f.contains("--cloud")), "{v:#}");
    let (code, v) = mosio(&["init", p.to_str().unwrap()]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_PROJECT_EXISTS")), "{v:#}");
    assert!(v["fix"].is_string(), "{v:#}");
}

#[test]
fn signed_out_answers_are_in_english() {
    // the CLI speaks English everywhere; `whoami` and every cloud command used to answer in Indonesian when signed out
    let home = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["whoami"])
        .env("HOME", home.path())
        .env("XDG_CONFIG_HOME", home.path())
        .env("APPDATA", home.path())
        .env_remove("MOSIO_API_KEY")
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["logged_in"], false, "{v:#}");
    let hint = v["hint"].as_str().unwrap();
    assert!(hint.contains("not signed in") && !hint.contains("belum"), "{hint}");
}

#[test]
fn no_home_variable_still_finds_the_home_directory() {
    // Windows PowerShell and cmd have no HOME: `whoami`/`login` answered E_LOGIN_STORE and `mcp install` E_USAGE
    let run = |args: &[&str]| -> (i32, serde_json::Value) {
        let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
            .args(args)
            .env_remove("HOME")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("MOSIO_API_KEY")
            .env("MOSIO_NO_FETCH", "1")
            .output()
            .unwrap();
        (out.status.code().unwrap(), serde_json::from_slice(&out.stdout).unwrap())
    };
    let (code, v) = run(&["mcp", "install", "--dry-run", "--client", "cursor"]);
    assert_eq!(code, 0, "{v:#}");
    let (code, v) = run(&["whoami"]);
    assert_eq!(code, 0, "{v:#}");
    assert_ne!(v["code"], "E_LOGIN_STORE", "{v:#}");
}

#[cfg(unix)]
#[test]
fn a_closed_stdout_is_not_a_panic() {
    // `mosio whoami | head -1`: the reader goes away before the document is written
    use std::process::Stdio;
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["--help"])
        .env("HOME", home.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "{err}");
    let mut child = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["check", "--no-files", "fixtures"])
        .current_dir(repo())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("panicked"), "{err}");
}

// ---- scene-move / scene-retime ------------------------------------------------------------------------------

fn scene_project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mosio-scene-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let mut scenes = Vec::new();
    for (id, frames) in [("a", 30), ("b", 60), ("c", 45), ("d", 30)] {
        std::fs::write(dir.join(format!("scenes/{id}.html")), format!("<html><body><h1 data-mosio-id=\"{id}/t\">{id}</h1></body></html>"))
            .unwrap();
        scenes.push(serde_json::json!({ "id": id, "src": format!("scenes/{id}.html"), "frames": frames }));
    }
    let manifest = serde_json::json!({ "mosio": 1, "name": "scenes", "width": 64, "height": 64, "fps": 30, "scenes": scenes,
        "transitions": [{ "from": "a", "to": "b", "kind": "crossfade", "frames": 10 }, { "from": "b", "to": "c", "kind": "wipe-left", "frames": 15 }] });
    std::fs::write(dir.join("mosio.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
    let (code, v) = mosio(&["commit", dir.to_str().unwrap(), "-m", "init"]);
    assert_eq!(code, 0, "{v:#}");
    dir
}

fn tree(dir: &std::path::Path) -> String {
    mosio(&["log", dir.to_str().unwrap()]).1["tree"].as_str().unwrap().to_string()
}

fn order(dir: &std::path::Path) -> String {
    let m: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("mosio.json")).unwrap()).unwrap();
    m["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect::<Vec<_>>().join("")
}

#[test]
fn scene_move_and_retime_through_the_guarded_revision_path() {
    let dir = scene_project("edit");
    let d = dir.to_str().unwrap();

    // a base is required
    let (code, v) = mosio(&["edit", d, "scene-move", "d", "--index", "0"]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_BASE_REQUIRED", "{v:#}");

    let stale = tree(&dir);
    let (code, v) = mosio(&["edit", d, "--base-tree", &stale, "scene-move", "d", "--index", "0"]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(order(&dir), "dabc");
    assert_eq!(v["edited"]["index"], serde_json::json!([3, 0]));
    assert_eq!(v["revision"]["created"], true);
    assert_eq!(v["scenes"][0]["id"], "d");
    assert_eq!(v["scenes"][2]["transition_in"]["kind"], "crossfade", "the a>b seam survived the move: {v:#}");
    assert_eq!(v["tree"], tree(&dir).as_str());

    // a stale base is a conflict and changes nothing
    let (code, v) = mosio(&["edit", d, "--base-tree", &stale, "scene-retime", "a", "--duration", "2s"]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_REVISION_CONFLICT", "{v:#}");
    assert_eq!(order(&dir), "dabc");

    // retime: seconds are rounded to whole frames and later scenes ripple
    let (code, v) = mosio(&["edit", d, "--base-tree", &tree(&dir), "scene-retime", "d", "--duration", "1.5s"]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["edited"]["frames"], serde_json::json!([30, 45]));
    assert_eq!(v["scenes"][1]["start"], 45);
    assert_eq!(v["total_frames"], 45 + 30 + 60 + 45 - 25);

    // what the format refuses is refused, and the revision log shows the ops that were recorded
    let (code, v) = mosio(&["edit", d, "--base-tree", &tree(&dir), "scene-retime", "b", "--duration", "25"]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_SCENE_FRAMES", "{v:#}");
    let (_, v) = mosio(&["log", d]);
    assert_eq!(v["revisions"].as_array().unwrap().len(), 3, "init + move + retime: {v:#}");
    let (code, v) = mosio(&["check", "--no-files", d]);
    assert_eq!(code, 0, "{v:#}");
    std::fs::remove_dir_all(&dir).ok();
}

/// `mosio cache explain` and `mosio plan` agree on which units a reorder touches: scene keys do not contain the
/// scene's position, so a pure reorder keeps every unit whose transition seams did not change.
#[test]
fn scene_move_invalidates_only_the_units_whose_seams_changed() {
    if !common::require_lock() {
        return;
    }
    let dir = scene_project("plan");
    let d = dir.to_str().unwrap();
    let keys = |dir: &str| -> Option<std::collections::BTreeMap<String, String>> {
        let (code, v) = mosio(&["cache", "explain", dir]);
        if code != 0 && v["error"].as_str().is_some_and(|e| e.contains("E_BROWSER_MISSING")) {
            return None; // no pinned toolchain on this host: the keys need its fingerprint
        }
        assert_eq!(code, 0, "{v:#}");
        Some(
            v["units"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| (u["id"].as_str().unwrap().to_string(), u["key"].as_str().unwrap().to_string()))
                .collect(),
        )
    };
    let Some(before) = keys(d) else {
        eprintln!("skipped: pinned browser not installed");
        return;
    };
    // d to the front: every pair that had a seam is still adjacent in the same order, so every unit keeps its key
    let (code, v) = mosio(&["edit", d, "--base-tree", &tree(&dir), "scene-move", "d", "--index", "0"]);
    assert_eq!(code, 0, "{v:#}");
    let after = keys(d).unwrap();
    assert_eq!(before, after, "a reorder that keeps every seam re-renders nothing");
    let (code, plan) = mosio(&["plan", d]);
    assert_eq!(code, 0, "{plan:#}");
    let ids: Vec<&str> = plan["units"].as_array().unwrap().iter().map(|u| u["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["body:d", "body:a", "transition:a>b", "body:b", "transition:b>c", "body:c"], "plan lists the units in the new order");

    // b to the front: a>b is gone and c is now entered from a (same wipe, so c's own frames are unchanged); a lost its
    // crossfade out and gained the wipe out, b lost both seams; d is untouched
    let (code, v) = mosio(&["edit", d, "--base-tree", &tree(&dir), "scene-move", "b", "--index", "0"]);
    assert_eq!(code, 0, "{v:#}");
    let moved = keys(d).unwrap();
    assert_eq!(moved["body:d"], before["body:d"], "a scene whose seams did not change keeps its key");
    assert_eq!(moved["body:c"], before["body:c"], "c is entered by the same 15 frame wipe: its own frames do not change");
    for id in ["body:a", "body:b"] {
        assert_ne!(moved[id], before[id], "{id} had a seam that changed");
    }
    assert!(moved.keys().any(|k| k == "transition:a>c"), "{moved:?}");
    std::fs::remove_dir_all(&dir).ok();
}

/// A project with `transitions` renders on master by default: the plan captures JPEG q95 and holds the blended
/// transition units next to the scene bodies.
#[test]
fn a_project_with_transitions_plans_on_master_by_default() {
    let dir = scene_project("master");
    let out = Command::new(env!("CARGO_BIN_EXE_mosio"))
        .args(["render", dir.to_str().unwrap(), "--plan"])
        .env_remove("MOSIO_QUALITY")
        .current_dir(repo())
        .output()
        .unwrap();
    let code = out.status.code().unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    if code != 0 && v["error"].as_str().is_some_and(|e| e.contains("E_BROWSER_MISSING") || e.contains("E_LOCK_NOT_FOUND")) {
        eprintln!("skipped: pinned browser not installed");
        return;
    }
    assert_eq!(code, 0, "{v:#}");
    assert_eq!((v["capture"].as_str(), v["capture_requested"].as_str()), (Some("jpeg:95"), Some("high")), "{v:#}");
    let ids: Vec<&str> = v["units"].as_array().unwrap().iter().map(|u| u["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["body:a", "transition:a>b", "body:b", "transition:b>c", "body:c", "body:d"]);
    std::fs::remove_dir_all(&dir).ok();
}
