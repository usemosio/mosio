//! `mosio videos` and the `videos` block through the real binary, without a browser: schema validation, duplicate (a
//! 9:16 copy of a 16:9 video), set-active, selection, and the `E_VIDEO_UNSUPPORTED` guard. Rendering per video is
//! covered by scripts/acceptance/videos.sh.

mod common;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn project(tag: &str, extra: Value) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-videos-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("scenes")).unwrap();
    for id in ["a", "b", "c"] {
        std::fs::write(d.join(format!("scenes/{id}.html")), format!("<h1 data-mosio-id=\"{id}/t\">{id}</h1>")).unwrap();
    }
    let mut m = json!({ "mosio": 1, "name": "v", "width": 1920, "height": 1080, "fps": 30,
        "scenes": [{ "id": "a", "src": "scenes/a.html", "frames": 60 }, { "id": "b", "src": "scenes/b.html", "frames": 90 },
                   { "id": "c", "src": "scenes/c.html", "frames": 30 }],
        "transitions": [{ "from": "a", "to": "b", "kind": "crossfade", "frames": 10 }] });
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        m[k] = v;
    }
    std::fs::write(d.join("mosio.json"), serde_json::to_vec_pretty(&m).unwrap()).unwrap();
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

fn committed(tag: &str, extra: Value) -> PathBuf {
    let d = project(tag, extra);
    assert_eq!(mosio(&["commit", p(&d), "--message=base"]).0, 0);
    d
}

fn tree(d: &Path) -> String {
    mosio(&["log", p(d)]).1["tree"].as_str().unwrap().to_string()
}

fn manifest(d: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(d.join("mosio.json")).unwrap()).unwrap()
}

fn first_error(d: &Path) -> (String, String) {
    let (code, v) = mosio(&["check", "--no-files", p(d)]);
    assert_eq!(code, 1, "{v:#}");
    let e = &v["reports"][0]["errors"][0];
    (e["code"].as_str().unwrap().into(), e["message"].as_str().unwrap().into())
}

fn two_videos() -> Value {
    json!({ "requires": ["videos>=1"], "videos": { "primary": { "id": "wide", "name": "16:9" }, "more": [
        { "id": "vertical", "name": "9:16 short", "width": 1080, "height": 1920,
          "scenes": [{ "scene": "a", "frames": 30 }, { "scene": "c" }] } ] } })
}

#[test]
fn a_project_without_videos_is_one_video_called_main_and_is_unchanged() {
    let d = committed("absent", json!({}));
    let before = std::fs::read(d.join("mosio.json")).unwrap();
    let (code, v) = mosio(&["videos", p(&d), "list"]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(v["videos"].as_array().unwrap().len(), 1);
    assert_eq!((v["videos"][0]["id"].as_str(), v["videos"][0]["primary"].as_bool()), (Some("main"), Some(true)));
    assert_eq!((v["videos"][0]["width"].as_u64(), v["videos"][0]["frames"].as_u64()), (Some(1920), Some(170)));
    assert_eq!(mosio(&["check", "--no-files", p(&d)]).0, 0);
    assert_eq!(std::fs::read(d.join("mosio.json")).unwrap(), before);
    assert!(!d.join(".mosio/active-video").exists());
    // `--video main` names the only video; anything else is unknown and says what exists
    let (code, e) = mosio(&["plan", p(&d), "--video", "nope"]);
    assert_eq!(code, 2);
    assert_eq!(e["code"], "E_VIDEO_UNKNOWN");
    assert!(e["error"].as_str().unwrap().contains("main"), "{e:#}");
}

#[test]
fn a_valid_videos_block_checks_and_lists_every_video() {
    let d = committed("valid", two_videos());
    assert_eq!(mosio(&["check", "--no-files", p(&d)]).0, 0);
    let (_, v) = mosio(&["videos", p(&d), "list"]);
    let ids: Vec<&str> = v["videos"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["wide", "vertical"]);
    let vert = &v["videos"][1];
    // 30 + 30 frames, no transitions (a video's transitions never inherit)
    assert_eq!(
        (vert["width"].as_u64(), vert["height"].as_u64(), vert["frames"].as_u64(), vert["primary"].as_bool()),
        (Some(1080), Some(1920), Some(60), Some(false))
    );
    assert_eq!(v["videos"][0]["frames"], 170);
    assert_eq!((v["selected"].as_str(), v["active"].is_null()), (Some("wide"), true));
}

#[test]
fn an_invalid_videos_block_is_refused_with_its_own_code() {
    let mut no_requires = two_videos();
    no_requires.as_object_mut().unwrap().remove("requires");
    assert_eq!(first_error(&project("norequires", no_requires)).0, "E_VIDEO_REQUIRES");

    let mut bad = two_videos();
    bad["videos"]["more"][0]["id"] = json!("Bad_Id");
    assert_eq!(first_error(&project("badid", bad)).0, "E_VIDEO_ID");

    let mut dup = two_videos();
    dup["videos"]["more"][0]["id"] = json!("wide");
    assert_eq!(first_error(&project("dup", dup)).0, "E_VIDEO_EXISTS");

    let mut scene = two_videos();
    scene["videos"]["more"][0]["scenes"] = json!([{ "scene": "zzz" }]);
    assert_eq!(first_error(&project("scene", scene)).0, "E_VIDEO_SCENE_UNKNOWN");

    let mut frames = two_videos();
    frames["videos"]["more"][0]["transitions"] = json!([{ "from": "a", "to": "c", "kind": "crossfade", "frames": 40 }]);
    let (code, msg) = first_error(&project("frames", frames));
    assert_eq!(code, "E_TRANSITION_FRAMES");
    assert!(msg.starts_with("video 'vertical':"), "{msg}");

    let mut default = two_videos();
    default["videos"]["default"] = json!("ghost");
    assert_eq!(first_error(&project("default", default)).0, "E_VIDEO_UNKNOWN");

    let mut pool = json!({});
    pool["scenes"] = json!([{ "id": "a", "src": "scenes/a.html", "frames": 60, "primary": false }]);
    assert_eq!(first_error(&project("pool", pool)).0, "E_VIDEO_POOL");
}

#[test]
fn duplicate_makes_a_9x16_copy_of_a_16x9_video_in_one_revision() {
    let d = committed("dup916", json!({}));
    let head = |d: &Path| mosio(&["log", p(d)]).1["head"].as_str().unwrap().to_string();
    let (h0, t0) = (head(&d), tree(&d));
    // a base is required
    let (code, e) = mosio(&["videos", p(&d), "duplicate", "main", "--as", "vertical", "--ratio", "9:16"]);
    assert_eq!((code, e["code"].as_str()), (2, Some("E_BASE_REQUIRED")));
    let (code, v) =
        mosio(&["videos", p(&d), "duplicate", "main", "--as", "vertical", "--ratio", "9:16", "--name", "9:16 cut", "--base-tree", &t0]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!((v["video"]["width"].as_u64(), v["video"]["height"].as_u64()), (Some(1080), Some(1920)));
    assert_eq!(v["files"], json!(["mosio.json"]));
    assert_ne!(head(&d), h0, "one revision");
    assert_eq!(v["tree"], tree(&d));
    let m = manifest(&d);
    assert_eq!(m["requires"], json!(["videos>=1"]));
    assert_eq!((m["width"].as_u64(), m["height"].as_u64()), (Some(1920), Some(1080)), "the primary video is untouched");
    let more = &m["videos"]["more"][0];
    assert_eq!(
        (more["id"].as_str(), more["name"].as_str(), more["width"].as_u64(), more["height"].as_u64()),
        (Some("vertical"), Some("9:16 cut"), Some(1080), Some(1920))
    );
    assert_eq!(more["scenes"].as_array().unwrap().len(), 3);
    assert_eq!(more["transitions"].as_array().unwrap().len(), 1, "program and transitions are copied");
    assert_eq!(mosio(&["check", "--no-files", p(&d)]).0, 0);
    let (_, l) = mosio(&["videos", p(&d), "list"]);
    assert_eq!(l["videos"][1]["frames"], 170, "same program, same length");
    // the id is taken now; a stale base is a conflict; a bad id is refused
    let t1 = tree(&d);
    let (_, e) = mosio(&["videos", p(&d), "duplicate", "main", "--as", "vertical", "--base-tree", &t1]);
    assert_eq!(e["code"], "E_VIDEO_EXISTS");
    let (_, e) = mosio(&["videos", p(&d), "duplicate", "main", "--as", "Square", "--base-tree", &t1]);
    assert_eq!(e["code"], "E_VIDEO_ID");
    let (_, e) = mosio(&["videos", p(&d), "duplicate", "main", "--as", "square", "--base-tree", &t0]);
    assert_eq!(e["code"], "E_REVISION_CONFLICT");
    let (_, e) = mosio(&["videos", p(&d), "duplicate", "ghost", "--as", "square", "--base-tree", &t1]);
    assert_eq!(e["code"], "E_VIDEO_UNKNOWN");
    assert_eq!(tree(&d), t1, "refusals write nothing");
    // an explicit size and a copy of a copy
    let (code, v) = mosio(&["videos", p(&d), "duplicate", "vertical", "--as", "tall", "--size", "720x1280", "--base-tree", &t1]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!((v["video"]["width"].as_u64(), v["video"]["height"].as_u64()), (Some(720), Some(1280)));
}

#[test]
fn set_active_is_untracked_state_that_commands_without_video_follow() {
    let d = committed("active", two_videos());
    let t0 = tree(&d);
    let (code, v) = mosio(&["videos", p(&d), "set-active", "vertical"]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!((v["active"].as_str(), v["previous"].as_str()), (Some("vertical"), Some("wide")));
    assert_eq!(std::fs::read_to_string(d.join(".mosio/active-video")).unwrap().trim(), "vertical");
    assert_eq!(tree(&d), t0, "the active video is not content");
    let (_, l) = mosio(&["videos", p(&d), "list"]);
    assert_eq!(
        (l["active"].as_str(), l["selected"].as_str(), l["videos"][1]["active"].as_bool()),
        (Some("vertical"), Some("vertical"), Some(true))
    );
    // compare-and-set and unknown ids
    let (_, e) = mosio(&["videos", p(&d), "set-active", "wide", "--expect", "wide"]);
    assert_eq!(e["code"], "E_REVISION_CONFLICT");
    let (_, e) = mosio(&["videos", p(&d), "set-active", "ghost"]);
    assert_eq!(e["code"], "E_VIDEO_UNKNOWN");
    // a stale record falls back to the default with a warning instead of failing
    std::fs::write(d.join(".mosio/active-video"), "deleted\n").unwrap();
    let (code, l) = mosio(&["videos", p(&d), "list"]);
    assert_eq!((code, l["selected"].as_str(), l["warnings"][0]["code"].as_str()), (0, Some("wide"), Some("W_VIDEO_ACTIVE_STALE")));
    // garbage is ignored, never followed
    std::fs::write(d.join(".mosio/active-video"), "../../etc\n").unwrap();
    assert_eq!(mosio(&["videos", p(&d), "list"]).1["selected"], "wide");
}

#[test]
fn commands_that_are_not_video_aware_refuse_a_project_with_several_videos() {
    if !common::require_lock() {
        return;
    }
    let d = committed("guard", two_videos());
    let t = tree(&d);
    for args in [
        vec!["inspect", p(&d)],
        vec!["stills", p(&d), "--at", "0"],
        vec!["review-sheet", p(&d)],
        vec!["preview", p(&d), "--scene", "a"],
        vec!["notes", "add", p(&d), "--time", "0", "--text", "x", "--no-capture"],
        vec!["media", "clips", p(&d)],
        vec!["scene", "times", p(&d)],
    ] {
        let (code, e) = mosio(&args);
        assert_eq!((code, e["code"].as_str()), (2, Some("E_VIDEO_UNSUPPORTED")), "{args:?}: {e:#}");
    }
    let (code, e) = mosio(&["edit", p(&d), "--base-tree", &t, "scene-retime", "a", "--duration", "45"]);
    assert_eq!((code, e["code"].as_str()), (2, Some("E_VIDEO_UNSUPPORTED")), "{e:#}");
    assert_eq!(tree(&d), t);
    let (code, e) = mosio(&["edit", p(&d), "--base-tree", &t, "time-point", "--", "a", "x", "1"]);
    assert_eq!((code, e["code"].as_str()), (2, Some("E_VIDEO_UNSUPPORTED")), "{e:#}");
    assert_eq!(tree(&d), t);
    // a one-video project that still carries the block works as before
    let one = committed("guard-one", json!({ "requires": ["videos>=1"], "videos": { "primary": { "id": "wide" } } }));
    assert_eq!(mosio(&["videos", p(&one), "list"]).1["videos"].as_array().unwrap().len(), 1);
    assert_eq!(mosio(&["edit", p(&one), "--base-tree", &tree(&one), "scene-retime", "a", "--duration", "45"]).0, 0);
}

#[test]
fn pool_scenes_no_video_plays_and_extension_keys_are_validated() {
    // scene c is only in the pool and has 0 frames: still an error
    let mut pool = two_videos();
    pool["scenes"] = json!([{ "id": "a", "src": "scenes/a.html", "frames": 60 }, { "id": "b", "src": "scenes/b.html", "frames": 90 },
        { "id": "c", "src": "scenes/c.html", "frames": 0, "primary": false }]);
    pool["videos"]["more"][0]["scenes"] = json!([{ "scene": "a" }]);
    let (code, msg) = first_error(&project("unused-pool", pool));
    assert_eq!(code, "E_SCENE_FRAMES");
    assert!(msg.contains("unused pool scene"), "{msg}");

    let mut ext = two_videos();
    ext["videos"]["more"][0]["extensions"] = json!({ "plain": {} });
    assert_eq!(first_error(&project("ext", ext)).0, "E_EXTENSION_NAME");
}

#[test]
fn sizes_are_capped_and_a_duplicate_retry_with_the_same_key_is_replayed() {
    let d = committed("caps", json!({}));
    let t = tree(&d);
    for args in [["--size", "20000x1080"], ["--ratio", "1:9999"], ["--ratio", "0:1"]] {
        let (code, e) = mosio(&["videos", p(&d), "duplicate", "main", "--as", "x", args[0], args[1], "--base-tree", &t]);
        assert_eq!((code, e["code"].as_str()), (2, Some("E_VIDEO_SIZE")), "{args:?}: {e:#}");
    }
    assert_eq!(tree(&d), t);
    let run = || {
        mosio(&[
            "videos",
            p(&d),
            "duplicate",
            "main",
            "--as",
            "tall",
            "--ratio",
            "9:16",
            "--base-tree",
            &t,
            "--idempotency-key",
            "dup-key-0001",
        ])
    };
    let (c1, a) = run();
    let (c2, b) = run();
    assert_eq!((c1, c2), (0, 0), "{a:#} {b:#}");
    assert_eq!(b["replayed"], true);
    assert_eq!((b["video"]["width"].as_u64(), b["video"]["height"].as_u64()), (Some(1080), Some(1920)), "a replay reports the size too");
    assert_eq!(a["revision"]["id"], b["revision"]["id"]);
    assert_eq!(manifest(&d)["videos"]["more"].as_array().unwrap().len(), 1);
    // the same key for another copy is refused, not replayed
    let (code, e) = mosio(&[
        "videos",
        p(&d),
        "duplicate",
        "main",
        "--as",
        "square",
        "--ratio",
        "1:1",
        "--base-tree",
        &t,
        "--idempotency-key",
        "dup-key-0001",
    ]);
    assert_eq!(code, 2, "{e:#}");
}

#[test]
fn hand_written_sizes_and_duplicate_pool_ids_are_refused() {
    let mut big = two_videos();
    big["videos"]["more"][0]["width"] = json!(20000);
    assert_eq!(first_error(&project("big", big)).0, "E_VIDEO_SIZE");

    // a pool scene that shares its id with a played scene
    let mut dup = two_videos();
    dup["scenes"] =
        json!([{ "id": "a", "src": "scenes/a.html", "frames": 60 }, { "id": "a", "src": "scenes/b.html", "frames": 60, "primary": false }]);
    dup["transitions"] = json!([]);
    dup["videos"]["more"][0]["scenes"] = json!([{ "scene": "a" }]);
    assert_eq!(first_error(&project("dup-pool", dup)).0, "E_DUPLICATE_SCENE");
}

#[test]
fn resolve_returns_the_selected_video_as_a_plain_manifest() {
    let d = committed("resolve", two_videos());
    let (code, r) = mosio(&["videos", p(&d), "resolve"]);
    assert_eq!(code, 0, "{r:#}");
    assert_eq!(r["video"]["id"], "wide");
    assert!(r["manifest"].get("videos").is_none(), "a resolved video has no videos block");
    mosio(&["videos", p(&d), "set-active", "vertical"]);
    let (_, r) = mosio(&["videos", p(&d), "resolve"]);
    assert_eq!(
        (r["video"]["id"].as_str(), r["manifest"]["width"].as_u64(), r["manifest"]["height"].as_u64()),
        (Some("vertical"), Some(1080), Some(1920))
    );
    let ids: Vec<&str> = r["manifest"]["scenes"].as_array().unwrap().iter().map(|s| s["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["a", "c"]);
    assert_eq!(r["selected"], "vertical", "the list fields are still reported");
    // an explicit video wins over the active one
    let (_, r) = mosio(&["videos", p(&d), "resolve", "--video", "wide"]);
    assert_eq!((r["video"]["id"].as_str(), r["manifest"]["width"].as_u64()), (Some("wide"), Some(1920)));
    let (_, e) = mosio(&["videos", p(&d), "resolve", "--video", "ghost"]);
    assert_eq!(e["code"], "E_VIDEO_UNKNOWN");
}
