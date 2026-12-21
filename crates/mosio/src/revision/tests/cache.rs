use super::*;

// ---- racy-clean against the disk clock ----

fn set_mtime(p: &Path, t: std::time::SystemTime) {
    std::fs::OpenOptions::new().write(true).open(p).unwrap().set_modified(t).unwrap();
}

/// Replace every cached digest with a forgery, so a result equal to the forgery proves the cache was trusted.
fn forge_digests(d: &Path) {
    let mut idx = read_index(d);
    for e in idx.entries.values_mut() {
        e.digest = "f".repeat(64);
    }
    std::fs::write(d.join(".mosio/index.json"), serde_json::to_vec(&idx).unwrap()).unwrap();
}

#[test]
fn a_file_a_second_older_than_the_disk_clock_is_trusted() {
    // the old fixed 2 s window re-hashed this one; the disk clock says its tick is over
    let d = project();
    std::fs::create_dir_all(d.join(".mosio")).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(1);
    for f in ["mosio.json", "scenes/a.html"] {
        set_mtime(&d.join(f), old);
    }
    // ctime is "now" after set_modified: wait for the disk clock to pass it
    std::thread::sleep(std::time::Duration::from_millis(30));
    tree_files(&d).unwrap();
    // the first scan flags a file whose ctime was in the clock's tick; the second one clears it
    tree_files(&d).unwrap();
    assert!(read_index(&d).entries.values().all(|e| !e.racy), "{:?}", read_index(&d));
    forge_digests(&d);
    let n = HASHED.with(|h| h.replace(0));
    let files = tree_files(&d).unwrap();
    assert_eq!(HASHED.with(|h| h.get()), 0, "{n} before");
    assert!(files.values().all(|v| v == &"f".repeat(64)), "the cache entry was used");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_future_dated_file_is_racy_and_always_re_hashed() {
    // camera clocks, network shares ahead of us: mtime is past the disk clock
    let d = project();
    std::fs::create_dir_all(d.join(".mosio")).unwrap();
    set_mtime(&d.join("scenes/a.html"), std::time::SystemTime::now() + std::time::Duration::from_secs(3600));
    std::thread::sleep(std::time::Duration::from_millis(30));
    tree_files(&d).unwrap();
    let idx = read_index(&d);
    assert!(idx.entries["scenes/a.html"].racy);
    assert!(!idx.entries["mosio.json"].racy);
    forge_digests(&d);
    let files = tree_files(&d).unwrap();
    assert_eq!(files["scenes/a.html"], crate::cache::hash_file(&d.join("scenes/a.html")).unwrap(), "racy entry re-read");
    assert_eq!(files["mosio.json"], "f".repeat(64), "the old entry is trusted");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn coarse_timestamps_equal_to_the_clock_tick_are_racy() {
    // FAT: every time is floored to 2 s, so a file written after the clock file shares its mtime
    let e = |m: i128, c: i128| IndexEntry { dev: 1, ino: 1, size: 1, mtime_ns: m, ctime_ns: c, digest: String::new(), racy: false };
    let clock = 10_000_000_000;
    assert!(is_racy(&e(clock, 0), Some(clock)), "same tick");
    assert!(is_racy(&e(0, clock), Some(clock)), "ctime counts too");
    assert!(is_racy(&e(clock + 2_000_000_000, 0), Some(clock)), "future");
    assert!(!is_racy(&e(clock - 2_000_000_000, clock - 2_000_000_000), Some(clock)), "an earlier tick is over");
    assert!(is_racy(&e(0, 0), None), "no clock, no trust");
}

#[test]
fn an_index_older_than_its_entries_is_not_trusted() {
    // a restored or copied index (or a network share whose clock went back): its own mtime bounds what it vouches for
    let d = project();
    std::fs::create_dir_all(d.join(".mosio")).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(30));
    tree_files(&d).unwrap();
    tree_files(&d).unwrap();
    forge_digests(&d);
    set_mtime(&d.join(".mosio/index.json"), std::time::UNIX_EPOCH + std::time::Duration::from_secs(1000));
    let files = tree_files(&d).unwrap();
    assert_eq!(files["mosio.json"], crate::cache::hash_file(&d.join("mosio.json")).unwrap());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn an_index_from_before_the_racy_flag_is_not_trusted() {
    let d = project();
    std::fs::create_dir_all(d.join(".mosio")).unwrap();
    std::fs::write(
        d.join(".mosio/index.json"),
        br#"{"written_ns":1,"entries":{"mosio.json":{"dev":1,"ino":1,"size":1,"mtime_ns":1,"ctime_ns":1,"digest":"ff"}}}"#,
    )
    .unwrap();
    let files = tree_files(&d).unwrap();
    assert_eq!(files["mosio.json"], crate::cache::hash_file(&d.join("mosio.json")).unwrap());
    std::fs::remove_dir_all(d).unwrap();
}

// ---- the cache is told what a rollback wrote ----

#[test]
fn rollback_remembers_what_it_restored() {
    let (d, st, a, _) = two_revs();
    // settle the cache: nothing is racy any more
    std::thread::sleep(std::time::Duration::from_millis(30));
    tree_files(&d).unwrap();
    HASHED.with(|h| h.set(0));
    let (r, _) = st.rollback(&a.id, &CommitMeta::default()).unwrap();
    assert_eq!(r.token, a.token);
    assert_eq!(HASHED.with(|h| h.get()), 0, "rollback re-read a restored file");
    let idx = read_index(&d);
    assert!(!idx.entries.contains_key("extra.txt"));
    for (f, digest) in &a.files {
        assert_eq!(&idx.entries[f].digest, digest, "{f}");
        assert!(!idx.entries[f].racy, "{f}");
    }
    // and the next status agrees with a full re-hash
    assert_eq!(tree_token(&d).unwrap(), a.token);
    assert_eq!(HASHED.with(|h| h.get()), 0);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn remembered_entries_do_not_hide_a_later_edit() {
    let (d, st, a, _) = two_revs();
    st.rollback(&a.id, &CommitMeta::default()).unwrap();
    // same size, new content, right after the rollback
    let s = std::fs::read_to_string(d.join("scenes/a.html")).unwrap().replace("Hello", "Jello");
    std::fs::write(d.join("scenes/a.html"), s).unwrap();
    assert_ne!(tree_token(&d).unwrap(), a.token);
    std::fs::remove_dir_all(d).unwrap();
}
