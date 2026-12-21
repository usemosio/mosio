//! `mosio fsck` and `mosio gc` through the real binary on a real project: commit, edit, commit, rollback, gc dry run,
//! gc, fsck clean, and the render cache entries the current render uses are still there. (That a render then hits is
//! covered by scripts/acceptance/revisions.sh, which needs Chromium.)

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

fn mosio(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).env_remove("MOSIO_LOCK").env_remove("MOSIO_HOME").output().unwrap();
    let v =
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON output ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v)
}

fn text(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).env_remove("MOSIO_LOCK").env_remove("MOSIO_HOME").output().unwrap();
    (out.status.code().unwrap(), String::from_utf8_lossy(&out.stdout).into_owned())
}

fn p(d: &Path) -> &str {
    d.to_str().unwrap()
}

fn age(f: &Path, days: u64) {
    let t = SystemTime::now() - Duration::from_secs(days * 86_400);
    std::fs::File::options().write(true).open(f).unwrap().set_modified(t).unwrap();
}

fn blob(d: &Path, id: &str) -> PathBuf {
    d.join(".mosio/cache/cas").join(&id[..2]).join(id)
}

/// Write a blob straight into the store, as an earlier render would have.
fn plant_blob(d: &Path, bytes: &[u8], days: u64) -> String {
    let id = blake3::hash(bytes).to_hex().to_string();
    let f = blob(d, &id);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, bytes).unwrap();
    age(&f, days);
    id
}

fn first_scene(d: &Path) -> PathBuf {
    std::fs::read_dir(d.join("scenes")).unwrap().flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "html")).unwrap()
}

#[test]
fn commit_edit_commit_rollback_gc_fsck_keeps_the_render_cache() {
    let d = std::env::temp_dir().join(format!("mosio-fsck-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let (code, v) = mosio(&["init", p(&d), "--name", "fsck"]);
    assert_eq!(code, 0, "{v:#}");
    let rev1 = v["revision"].as_str().unwrap().to_string();
    let scene = first_scene(&d);
    let original = std::fs::read_to_string(&scene).unwrap();

    std::fs::write(&scene, format!("{original}\n<!-- edit one -->")).unwrap();
    let (code, v) = mosio(&["commit", p(&d), "-m", "edit one"]);
    assert_eq!(code, 0, "{v:#}");
    let rev2 = v["revision"].as_str().unwrap().to_string();
    std::fs::write(&scene, format!("{original}\n<!-- edit two -->")).unwrap();
    assert_eq!(mosio(&["commit", p(&d), "-m", "edit two"]).0, 0);
    let (code, v) = mosio(&["rollback", p(&d), &rev1]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!(std::fs::read_to_string(&scene).unwrap(), original);

    // the render cache of the current render: a scene run (manifest -> frame) and a segment, in last-render.json
    let frame = plant_blob(&d, b"frame png bytes", 30);
    let manifest = plant_blob(&d, &serde_json::to_vec(&[&frame]).unwrap(), 30);
    let seg = plant_blob(&d, b"segment mp4 bytes", 30);
    let key = blake3::hash(b"segment key").to_hex().to_string();
    let entry = |blob: &str| json!({ "schema": "mosio-key/1", "blob": blob, "frames": [], "stateful": false, "inputs": null, "head": [], "tail": [] });
    let ac = d.join(".mosio/cache/ac").join(&key[..2]);
    std::fs::create_dir_all(&ac).unwrap();
    std::fs::write(ac.join(format!("{key}.json")), entry(&seg).to_string()).unwrap();
    age(&ac.join(format!("{key}.json")), 30);
    std::fs::write(d.join(".mosio/last-render.json"), json!({ "segments": [{ "id": "s", "key": key }] }).to_string()).unwrap();
    // an old scene-run entry that no render uses any more, a stray old blob and a new one
    let key2 = blake3::hash(b"old scene run").to_hex().to_string();
    let ac2 = d.join(".mosio/cache/ac").join(&key2[..2]);
    std::fs::create_dir_all(&ac2).unwrap();
    std::fs::write(ac2.join(format!("{key2}.json")), entry(&manifest).to_string()).unwrap();
    age(&ac2.join(format!("{key2}.json")), 30);
    let old = plant_blob(&d, b"stray old blob", 30);
    let young = plant_blob(&d, b"stray new blob", 0);

    let (code, dry) = mosio(&["gc", p(&d), "--dry-run", "--json"]);
    assert_eq!(code, 0, "{dry:#}");
    assert_eq!(dry["dry_run"], true);
    assert_eq!(dry["would_free"]["blobs"], 3, "stray old blob, manifest and frame of the dropped scene run: {dry:#}");
    assert!(blob(&d, &old).exists() && blob(&d, &manifest).exists(), "a dry run deletes nothing");

    let (code, real) = mosio(&["gc", p(&d), "--json"]);
    assert_eq!(code, 0, "{real:#}");
    assert_eq!(real["freed"], dry["would_free"]);
    assert!(!blob(&d, &old).exists() && !blob(&d, &manifest).exists() && !blob(&d, &frame).exists());
    assert!(blob(&d, &young).exists(), "a young unreachable blob stays");
    assert!(blob(&d, &seg).exists() && ac.join(format!("{key}.json")).exists(), "the current render's cache entry stays");

    let (code, f) = mosio(&["fsck", p(&d), "--json"]);
    assert_eq!(code, 0, "{f:#}");
    assert_eq!(f["ok"], true);
    assert_eq!(f["summary"]["errors"], 0);

    // every revision is still restorable after the sweep
    assert_eq!(mosio(&["rollback", p(&d), &rev2]).0, 0);
    assert_eq!(mosio(&["rollback", p(&d), &rev1]).0, 0);

    // the terminal report and the exit code
    let (code, out) = text(&["fsck", p(&d)]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("fsck ok"), "{out}");

    // damage: flip a bit in a blob a revision needs
    let needed = blake3::hash(std::fs::read(&scene).unwrap().as_slice()).to_hex().to_string();
    let f = blob(&d, &needed);
    let mut b = std::fs::read(&f).unwrap();
    b[0] ^= 1;
    std::fs::write(&f, b).unwrap();
    let (code, v) = mosio(&["fsck", p(&d), "--json"]);
    assert_eq!(code, 1, "{v:#}");
    assert_eq!(v["ok"], false);
    assert!(v["findings"].as_array().unwrap().iter().any(|x| x["code"] == "E_FSCK_BLOB_CORRUPT" && x["severity"] == "error"));
    let (code, out) = text(&["fsck", p(&d)]);
    assert_eq!(code, 1);
    assert!(out.contains("E_FSCK_BLOB_CORRUPT") && out.contains("fix:"), "{out}");
    // gc does not stop on a bit flip it cannot see without hashing, but it does on a missing blob
    std::fs::remove_file(&f).unwrap();
    let (code, v) = mosio(&["gc", p(&d), "--json"]);
    assert_eq!(code, 2, "{v:#}");
    assert_eq!(v["code"], "E_GC_DAMAGED");
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn bad_expire_is_a_usage_error_and_not_a_project_is_refused() {
    let d = std::env::temp_dir().join(format!("mosio-fsck-cli-args-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("keep.txt"), "x").unwrap();
    let (code, v) = mosio(&["gc", p(&d)]);
    assert_eq!(code, 2, "{v:#}");
    assert_eq!(v["code"], "E_NOT_A_PROJECT");
    assert!(!d.join(".mosio").exists(), "refusing leaves the directory untouched");
    let (code, v) = mosio(&["init", p(&d.join("p"))]);
    assert_eq!(code, 0, "{v:#}");
    let (code, v) = mosio(&["gc", p(&d.join("p")), "--expire", "soon"]);
    assert_eq!(code, 2);
    assert_eq!(v["code"], "E_ARGS");
    std::fs::remove_dir_all(&d).ok();
}
