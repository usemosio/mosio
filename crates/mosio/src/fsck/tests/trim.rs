use super::*;
use crate::cache::ENGINE_VERSION;

/// Store a scene run of `frames` (as a hybrid render does), `days` ago; returns its key.
fn run(d: &Path, name: &str, frames: &[&[u8]], days: u64) -> String {
    run_with_tail(d, name, frames, &[], days)
}

/// A scene run whose entry also names `tail` frames (the transition-out PNGs an entry may carry).
fn run_with_tail(d: &Path, name: &str, frames: &[&[u8]], tail: &[&[u8]], days: u64) -> String {
    let st = Store::open(d).unwrap();
    let c = st.cache();
    let ids: Vec<String> = frames.iter().map(|b| c.put_bytes(b).unwrap()).collect();
    let tail: Vec<String> = tail.iter().map(|b| c.put_bytes(b).unwrap()).collect();
    let blob_id = c.put_bytes(&serde_json::to_vec(&ids).unwrap()).unwrap();
    let key = entry_with(d, name, "scene_frames", &blob_id, tail.clone());
    for id in ids.iter().chain(&tail).chain([&blob_id]) {
        age(&blob(d, id), days);
    }
    age(&d.join(".mosio/cache/ac").join(&key[..2]).join(format!("{key}.json")), days);
    key
}

fn entry(d: &Path, name: &str, unit: &str, blob: &str) -> String {
    entry_with(d, name, unit, blob, vec![])
}

fn entry_with(d: &Path, name: &str, unit: &str, blob: &str, tail: Vec<String>) -> String {
    let key = blake3::hash(name.as_bytes()).to_hex().to_string();
    let e = Entry {
        schema: KEY_SCHEMA.into(),
        blob: blob.into(),
        frames: vec![],
        stateful: false,
        inputs: json!({ "unit": unit, "engine": ENGINE_VERSION }),
        head: vec![],
        tail,
    };
    Store::open(d).unwrap().cache().put(&key, &e).unwrap();
    key
}

fn id(b: &[u8]) -> String {
    blake3::hash(b).to_hex().to_string()
}

fn has(d: &Path, key: &str) -> bool {
    Store::open(d).unwrap().cache().get(key).is_some()
}

/// The entry file is there (`has` also needs its blob to be a valid one).
fn has_entry(d: &Path, key: &str) -> bool {
    Store::open(d).unwrap().cache().read_entry(key).is_some()
}

#[test]
fn trim_keeps_the_current_run_then_the_newest_within_the_budget() {
    let d = project("trim-order");
    commit(&d, "one");
    let current = run(&d, "current", &[&[1; 100], &[2; 100]], 9);
    let old = run(&d, "old", &[&[3; 100], &[2; 100]], 5); // shares a frame with the current run
    let newer = run(&d, "newer", &[&[4; 100]], 2);
    let t = trim_scene_runs(&d, std::slice::from_ref(&current), 300).unwrap().unwrap();
    assert_eq!((t.runs, t.blobs), (1, 2), "one frame and the manifest: {t:?}");
    assert!(has(&d, &current) && has(&d, &newer) && !has(&d, &old));
    assert!(!blob(&d, &id(&[3; 100])).exists(), "a frame only the dropped run had goes");
    assert!(blob(&d, &id(&[2; 100])).exists(), "a frame the current run shares stays");
    assert_eq!(trim_scene_runs(&d, &[current], 300).unwrap(), Some(Trimmed::default()), "idempotent");
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_never_removes_what_a_revision_a_window_or_a_newer_writer_needs() {
    let d = project("trim-refs");
    fs::write(d.join("scenes/still.png"), [7; 64]).unwrap();
    commit(&d, "a frame saved as an asset");
    let r = run(&d, "run", &[&[7; 64], &[8; 64], &[9; 64], &[10; 64]], 3);
    let window = entry(&d, "window", "window", &id(&[8; 64]));
    age(&blob(&d, &id(&[9; 64])), 0); // reused after the run was stored
    let t = trim_scene_runs(&d, std::slice::from_ref(&r), 0).unwrap().unwrap();
    assert_eq!((t.runs, t.blobs), (1, 2), "{t:?}");
    assert!(!has(&d, &r) && has(&d, &window));
    for (b, stays) in [(7, true), (8, true), (9, true), (10, false)] {
        assert_eq!(blob(&d, &id(&[b; 64])).exists(), stays, "frame {b}");
    }
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_waits_for_a_render_that_uses_the_frames() {
    let d = project("trim-busy");
    commit(&d, "one");
    let r = run(&d, "run", &[&[1; 100]], 3);
    let held = Store::open(&d).unwrap().cache().hold_frames().unwrap();
    assert_eq!(trim_scene_runs(&d, &[], 0).unwrap(), None);
    assert!(has(&d, &r), "nothing is removed under a running render");
    drop(held);
    assert_eq!(trim_scene_runs(&d, &[], 0).unwrap().unwrap().runs, 1);
    assert!(!has(&d, &r));
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_keeps_the_head_and_tail_frames_of_a_kept_run() {
    let d = project("trim-tail");
    commit(&d, "one");
    let old = run(&d, "old", &[&[5; 100], &[6; 100]], 5);
    // the kept run names frame 5 only in its tail, and stored it before the old run was written
    let kept = run_with_tail(&d, "kept", &[&[1; 100]], &[&[5; 100]], 9);
    let t = trim_scene_runs(&d, std::slice::from_ref(&kept), 200).unwrap().unwrap();
    assert_eq!(t.runs, 1, "{t:?}");
    assert!(has(&d, &kept) && !has(&d, &old));
    assert!(blob(&d, &id(&[5; 100])).exists(), "a tail frame of a kept run stays");
    assert!(!blob(&d, &id(&[6; 100])).exists());
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_does_not_wait_for_the_project_lock() {
    let d = project("trim-locked");
    commit(&d, "one");
    let r = run(&d, "run", &[&[1; 100]], 3);
    let held = crate::revision::lock(&d).unwrap();
    let t0 = std::time::Instant::now();
    assert_eq!(trim_scene_runs(&d, &[], 0).unwrap(), None);
    assert!(t0.elapsed() < std::time::Duration::from_secs(5), "returned at once");
    assert!(has(&d, &r));
    drop(held);
    assert_eq!(trim_scene_runs(&d, &[], 0).unwrap().unwrap().runs, 1);
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_deletes_nothing_when_a_run_cannot_be_read() {
    let d = project("trim-unreadable");
    commit(&d, "one");
    let old = run(&d, "old", &[&[1; 100], &[2; 100]], 5);
    // a run whose manifest is there but is not a frame list: the frames it needs are unknown
    let bad = Store::open(&d).unwrap().cache().put_bytes(b"[\"not a complete list").unwrap();
    let odd = entry(&d, "odd", "scene_frames", &bad);
    assert_eq!(trim_scene_runs(&d, &[], 0).unwrap(), None);
    assert!(has_entry(&d, &old) && has_entry(&d, &odd));
    assert!(blob(&d, &id(&[1; 100])).exists() && blob(&d, &id(&[2; 100])).exists());
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_deletes_nothing_when_a_run_manifest_looks_missing() {
    let d = project("trim-nomanifest");
    commit(&d, "one");
    let old = run(&d, "old", &[&[1; 100], &[2; 100]], 5);
    // a manifest the store cannot see (gone, or unreadable): what that run needs is unknown
    let gone = run(&d, "gone", &[&[3; 100]], 4);
    let manifest = Store::open(&d).unwrap().cache().read_entry(&gone).unwrap().blob;
    fs::remove_file(blob(&d, &manifest)).unwrap();
    assert_eq!(trim_scene_runs(&d, &[], 0).unwrap(), None);
    assert!(has_entry(&d, &old) && has_entry(&d, &gone));
    assert!(blob(&d, &id(&[1; 100])).exists() && blob(&d, &id(&[3; 100])).exists());
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_with_budget_zero_drops_a_run_whose_frames_are_used_elsewhere() {
    let d = project("trim-zero");
    commit(&d, "one");
    let r = run(&d, "run", &[&[1; 100]], 5);
    let window = entry(&d, "window", "window", &id(&[1; 100]));
    let t = trim_scene_runs(&d, std::slice::from_ref(&r), 0).unwrap().unwrap();
    assert_eq!((t.runs, t.blobs), (1, 1), "the entry and its manifest go: {t:?}");
    assert!(!has(&d, &r) && has(&d, &window));
    assert!(blob(&d, &id(&[1; 100])).exists(), "the frame a window names stays");
    fs::remove_dir_all(d).ok();
}

#[cfg(unix)]
#[test]
fn trim_deletes_nothing_when_the_revision_records_cannot_be_listed() {
    use std::os::unix::fs::PermissionsExt;
    let d = project("trim-revs");
    fs::write(d.join("scenes/still.png"), [7; 64]).unwrap();
    commit(&d, "a frame saved as an asset");
    let r = run(&d, "run", &[&[7; 64]], 3);
    let revs = d.join(".mosio/revs");
    fs::set_permissions(&revs, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&revs).is_ok() {
        // root reads it anyway: nothing to check here
        fs::set_permissions(&revs, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(d).ok();
        return;
    }
    let t = trim_scene_runs(&d, &[], 0);
    fs::set_permissions(&revs, fs::Permissions::from_mode(0o755)).unwrap();
    // refused (an error, so a warning after the render) or skipped: either way nothing is removed
    assert!(!matches!(t, Ok(Some(_))), "{t:?}");
    assert!(has(&d, &r) && blob(&d, &id(&[7; 64])).exists());
    fs::remove_dir_all(d).ok();
}

#[test]
fn trim_budget_is_read_in_megabytes() {
    assert_eq!(parse_budget(Some("250")), 250 << 20);
    assert_eq!(parse_budget(Some("0")), 0);
    assert_eq!(parse_budget(None), DEFAULT_FRAME_BUDGET);
    assert_eq!(parse_budget(Some("lots")), DEFAULT_FRAME_BUDGET);
}
