use super::*;

// ---- two-phase rollback ----

fn snapshot_tree(d: &Path) -> BTreeMap<String, Vec<u8>> {
    tracked_files(d).unwrap().into_iter().map(|f| (f.clone(), std::fs::read(d.join(&f)).unwrap())).collect()
}

#[test]
fn rollback_with_a_missing_blob_changes_nothing() {
    let (d, st, a, b) = two_revs();
    // `mosio.json` is unchanged between a and b; the scene differs: drop a's scene blob
    let scene = a.files["scenes/a.html"].clone();
    std::fs::remove_file(st.cache.blob_path(&scene)).unwrap();
    std::fs::write(d.join("mosio.json"), br#"{"mosio":0,"name":"dirty","width":64,"height":64,"fps":30,"scenes":[]}"#).unwrap();
    let (tree, head, log) = (snapshot_tree(&d), st.head(), st.log().len());
    let e = st.rollback(&a.id, &CommitMeta::default()).unwrap_err().to_string();
    assert!(e.starts_with("E_RESTORE_BLOB_MISSING"), "{e}");
    assert_eq!(snapshot_tree(&d), tree, "no file was written or removed");
    assert_eq!((st.head(), st.log().len()), (head, log), "no snapshot, no revision");
    assert_eq!(st.head().as_deref(), Some(b.id.as_str()));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn rollback_with_a_corrupt_blob_changes_nothing_even_for_files_that_sort_first() {
    let (d, st, a, _) = two_revs();
    // extra.txt (absent in a) would be removed and mosio.json restored; the corrupt blob is the scene, which sorts last
    std::fs::write(d.join("mosio.json"), br#"{"mosio":0,"name":"dirty","width":64,"height":64,"fps":30,"scenes":[]}"#).unwrap();
    let blob = st.cache.blob_path(&a.files["scenes/a.html"]);
    std::fs::write(&blob, b"bit rot").unwrap();
    let (tree, log) = (snapshot_tree(&d), st.log().len());
    let e = st.rollback(&a.id, &CommitMeta::default()).unwrap_err().to_string();
    assert!(e.starts_with("E_RESTORE_BLOB_CORRUPT"), "{e}");
    assert_eq!(snapshot_tree(&d), tree);
    assert_eq!(st.log().len(), log);
    assert!(d.join("extra.txt").exists());
    std::fs::remove_dir_all(d).unwrap();
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn rollback_refuses_to_write_through_a_symlinked_directory() {
    let (d, st, a, _) = two_revs();
    let outside = std::env::temp_dir().join(format!("mosio-rev-outside-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outside);
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::remove_dir_all(d.join("scenes")).unwrap();
    std::os::unix::fs::symlink(&outside, d.join("scenes")).unwrap();
    let log = st.log().len();
    let e = st.rollback(&a.id, &CommitMeta::default()).unwrap_err().to_string();
    assert!(e.starts_with("E_RESTORE_LINK"), "{e}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing was written outside the project");
    assert!(d.join("extra.txt").exists(), "nothing was removed");
    assert_eq!(st.log().len(), log);
    std::fs::remove_dir_all(&outside).unwrap();
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn rollback_refuses_a_hardlinked_target() {
    let (d, st, a, _) = two_revs();
    let other = std::env::temp_dir().join(format!("mosio-rev-hardlink-{}", std::process::id()));
    std::fs::write(&other, b"shared").unwrap();
    std::fs::remove_file(d.join("scenes/a.html")).unwrap();
    std::fs::hard_link(&other, d.join("scenes/a.html")).unwrap();
    let e = st.rollback(&a.id, &CommitMeta::default()).unwrap_err().to_string();
    assert!(e.starts_with("E_RESTORE_LINK"), "{e}");
    assert_eq!(std::fs::read(&other).unwrap(), b"shared");
    std::fs::remove_file(other).unwrap();
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn rollback_refuses_a_dotdot_escape_and_writes_nothing() {
    let (d, st, a, _) = two_revs();
    let name = format!("mosio-rev-escape-{}", std::process::id());
    let escaped = std::env::temp_dir().join(&name);
    let _ = std::fs::remove_file(&escaped);
    let blob = a.files["scenes/a.html"].clone();
    for bad in [format!("../{name}"), format!("scenes/../../{name}"), format!("/tmp/{name}")] {
        tamper_files(&d, &a.id, |files| {
            files.insert(bad.clone(), blob.clone().into());
        });
        let (tree, log) = (snapshot_tree(&d), st.log().len());
        let e = st.rollback(&a.id, &CommitMeta::default()).unwrap_err().to_string();
        assert!(e.starts_with("E_REVISION"), "{bad}: {e}");
        assert!(!escaped.exists(), "{bad} wrote outside the project");
        assert_eq!(snapshot_tree(&d), tree);
        assert_eq!(st.log().len(), log);
    }
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn export_verifies_every_blob_before_writing_any() {
    let (d, st, a, _) = two_revs();
    std::fs::write(st.cache.blob_path(&a.files["scenes/a.html"]), b"bit rot").unwrap();
    let dest = d.join("exported");
    std::fs::create_dir_all(&dest).unwrap();
    let e = st.export_revision(&a.id, &dest).unwrap_err().to_string();
    assert!(e.starts_with("E_RESTORE_BLOB_CORRUPT"), "{e}");
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_good_rollback_still_restores_and_removes() {
    let (d, st, a, _) = two_revs();
    let (r, snap) = st.rollback(&a.id, &CommitMeta::default()).unwrap();
    assert!(snap.is_none());
    assert_eq!(r.token, a.token);
    assert_eq!(h1(&d), "Hello");
    assert!(!d.join("extra.txt").exists());
    std::fs::remove_dir_all(d).unwrap();
}
