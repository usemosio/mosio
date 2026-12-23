mod gc;
mod trim;

use super::*;
use crate::revision::{Base, CommitMeta};
use std::fs;
use std::path::PathBuf;

fn project(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-fsck-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(d.join("scenes")).unwrap();
    fs::write(d.join("mosio.json"), "{\"mosio\":1}").unwrap();
    fs::write(d.join("scenes/a.html"), "<p>one</p>").unwrap();
    d
}

fn commit(d: &Path, msg: &str) -> Revision {
    revision::guarded(d, &Base::default(), |st| Ok(st.commit(msg)?.0)).unwrap()
}

use crate::revision::Revision;

fn codes(v: &Value) -> Vec<String> {
    v["findings"].as_array().unwrap().iter().map(|f| f["code"].as_str().unwrap().to_string()).collect()
}

fn age(p: &Path, days: u64) {
    let t = SystemTime::now() - Duration::from_secs(days * 86_400);
    fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
}

fn blob(d: &Path, id: &str) -> PathBuf {
    d.join(".mosio/cache/cas").join(&id[..2]).join(id)
}

/// A blob nothing refers to, written `days` ago.
fn orphan(d: &Path, bytes: &[u8], days: u64) -> String {
    let st = Store::open(d).unwrap();
    let id = st.cache().put_bytes(bytes).unwrap();
    age(&blob(d, &id), days);
    id
}

#[test]
fn a_clean_project_is_clean() {
    let d = project("clean");
    commit(&d, "one");
    fs::write(d.join("scenes/a.html"), "<p>two</p>").unwrap();
    commit(&d, "two");
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["ok"], true, "{v:#}");
    assert_eq!(v["summary"]["errors"], 0);
    assert_eq!(v["summary"]["warnings"], 0, "{v:#}");
    assert_eq!(v["stats"]["revisions"], 2);
    fs::remove_dir_all(d).ok();
}

#[test]
fn deleted_truncated_and_bit_flipped_blobs_are_found_with_the_right_code() {
    let d = project("blobs");
    let r = commit(&d, "one");
    let id = r.files["scenes/a.html"].clone();
    let p = blob(&d, &id);
    let good = fs::read(&p).unwrap();

    fs::remove_file(&p).unwrap();
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["ok"], false);
    assert!(codes(&v).contains(&"E_FSCK_BLOB_MISSING".to_string()), "{v:#}");
    let missing = v["findings"].as_array().unwrap().iter().find(|f| f["code"] == "E_FSCK_BLOB_MISSING").unwrap();
    assert_eq!(missing["object"], id.as_str());
    assert!(missing["fix"].as_str().unwrap().len() > 10);
    assert_eq!(fsck(&d, true).unwrap()["ok"], false, "a missing blob is found without hashing too");

    fs::write(&p, &good[..good.len() / 2]).unwrap();
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"E_FSCK_BLOB_CORRUPT".to_string()), "truncated: {v:#}");

    let mut flipped = good.clone();
    flipped[0] ^= 1;
    fs::write(&p, &flipped).unwrap();
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"E_FSCK_BLOB_CORRUPT".to_string()), "bit flip, same size: {v:#}");
    assert_eq!(fsck(&d, true).unwrap()["ok"], true, "--quick does not hash, so it does not see a bit flip");

    fs::write(&p, &good).unwrap();
    assert_eq!(fsck(&d, false).unwrap()["ok"], true);
    fs::remove_dir_all(d).ok();
}

#[test]
fn missing_parent_head_and_log_problems_are_errors() {
    let d = project("history");
    let r1 = commit(&d, "one");
    fs::write(d.join("scenes/a.html"), "<p>two</p>").unwrap();
    let r2 = commit(&d, "two");
    fs::remove_file(d.join(format!(".mosio/revs/{}.json", r1.id))).unwrap();
    let v = fsck(&d, false).unwrap();
    let c = codes(&v);
    assert!(c.contains(&"E_FSCK_PARENT_MISSING".to_string()), "{v:#}");
    assert!(c.contains(&"E_FSCK_LOG".to_string()), "the log still names the deleted revision: {v:#}");
    assert_eq!(v["ok"], false);

    fs::write(d.join(".mosio/HEAD"), "0123456789abcdef").unwrap();
    assert!(codes(&fsck(&d, false).unwrap()).contains(&"E_FSCK_HEAD".to_string()));
    fs::write(d.join(".mosio/HEAD"), &r2.id).unwrap();

    // an edited record: the id no longer matches tree and parents
    let rp = d.join(format!(".mosio/revs/{}.json", r2.id));
    let mut rec: Value = serde_json::from_slice(&fs::read(&rp).unwrap()).unwrap();
    rec["tree"] = json!("0000000000000000");
    fs::write(&rp, serde_json::to_vec(&rec).unwrap()).unwrap();
    let c = codes(&fsck(&d, false).unwrap());
    assert!(c.contains(&"E_FSCK_REV_ID".to_string()) && c.contains(&"E_FSCK_TREE".to_string()), "{c:?}");
    fs::remove_dir_all(d).ok();
}

#[test]
fn an_orphan_blob_is_a_warning_not_an_error() {
    let d = project("orphan");
    commit(&d, "one");
    let id = orphan(&d, b"nothing refers to this", 30);
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["ok"], true, "orphans do not fail fsck: {v:#}");
    let f = v["findings"].as_array().unwrap().iter().find(|f| f["code"] == "W_FSCK_ORPHAN_BLOB").expect("orphan reported");
    assert_eq!(f["severity"], "warning");
    assert_eq!(f["object"], id.as_str());
    assert_eq!(v["stats"]["orphan_blobs"], 1);
    fs::remove_dir_all(d).ok();
}

#[test]
fn a_dangling_revision_and_a_bad_index_are_reported_and_harmless_ones_are_not_errors() {
    let d = project("misc");
    let r1 = commit(&d, "one");
    fs::write(d.join("scenes/a.html"), "<p>two</p>").unwrap();
    commit(&d, "two");
    fs::write(d.join(".mosio/refs/heads/main"), &r1.id).unwrap(); // the take behind the newest record
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"W_FSCK_DANGLING_REVISION".to_string()), "{v:#}");
    fs::write(d.join(".mosio/index.json"), "not json").unwrap();
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"W_FSCK_INDEX".to_string()));
    fs::remove_dir_all(d).ok();
}

fn guarded<T>(d: &Path, f: impl FnOnce(&Store) -> Result<T>) -> T {
    revision::guarded(d, &Base::default(), f).unwrap()
}

#[test]
fn tree_objects_refs_and_reflogs_are_checked() {
    let d = project("trees");
    let r = commit(&d, "one");
    fs::create_dir_all(d.join("assets")).unwrap();
    fs::write(d.join("assets/b.txt"), "b").unwrap();
    let r2 = commit(&d, "two");
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["ok"], true, "{v:#}");
    assert_eq!(v["summary"]["warnings"], 0, "tree objects are referenced, not orphans: {v:#}");
    assert_eq!(v["stats"]["takes"], 0);

    // a tree object that is gone
    let st = Store::open(&d).unwrap();
    let sub = crate::tree::read(st.cache().blobs(), &r2.tree).unwrap().entries.into_iter().find(|e| e.kind == "tree").unwrap();
    let p = blob(&d, &sub.id);
    let good = fs::read(&p).unwrap();
    fs::remove_file(&p).unwrap();
    let c = codes(&fsck(&d, true).unwrap());
    assert!(c.contains(&"E_FSCK_TREE".to_string()), "{c:?}");
    fs::write(&p, &good).unwrap();
    // a tree object with other bytes under its name
    fs::write(&p, b"{}").unwrap();
    assert!(codes(&fsck(&d, true).unwrap()).contains(&"E_FSCK_TREE".to_string()));
    fs::write(&p, &good).unwrap();
    assert_eq!(fsck(&d, false).unwrap()["ok"], true);

    // a ref that names nothing, a bad ref name, a take whose tip has no reflog line
    fs::write(d.join(".mosio/refs/heads/ghost"), "0123456789abcdef").unwrap();
    fs::write(d.join(".mosio/refs/heads/Bad Name"), &r.id).unwrap();
    let c = codes(&fsck(&d, false).unwrap());
    assert_eq!(c.iter().filter(|c| *c == "E_FSCK_REF").count(), 2, "{c:?}");
    fs::remove_file(d.join(".mosio/refs/heads/ghost")).unwrap();
    fs::remove_file(d.join(".mosio/refs/heads/Bad Name")).unwrap();
    fs::write(d.join(".mosio/refs/heads/nolog"), &r.id).unwrap();
    let v = fsck(&d, false).unwrap();
    assert!(
        v["findings"].as_array().unwrap().iter().any(|f| f["code"] == "E_FSCK_LOG" && f["message"].as_str().unwrap().contains("nolog")),
        "{v:#}"
    );
    fs::remove_file(d.join(".mosio/refs/heads/nolog")).unwrap();
    // the temp file of a writer that was killed mid-write is not a ref
    fs::write(d.join(".mosio/refs/heads/.tmp-0123456789abcdef"), "partial").unwrap();
    assert_eq!(fsck(&d, false).unwrap()["ok"], true);
    fs::remove_file(d.join(".mosio/refs/heads/.tmp-0123456789abcdef")).unwrap();
    // HEAD that is neither a symref nor an id
    fs::write(d.join(".mosio/HEAD"), "garbage").unwrap();
    assert!(codes(&fsck(&d, false).unwrap()).contains(&"E_FSCK_HEAD".to_string()));
    fs::write(d.join(".mosio/HEAD"), "ref: refs/heads/main\n").unwrap();
    assert_eq!(fsck(&d, false).unwrap()["ok"], true);
    fs::remove_dir_all(d).ok();
}

#[test]
fn a_crash_between_the_log_line_and_the_ref_leaves_a_clean_store() {
    let d = project("crash");
    let r1 = commit(&d, "one");
    fs::write(d.join("scenes/a.html"), "<p>two</p>").unwrap();
    revision::CRASH_AT.with(|c| *c.borrow_mut() = Some("after-log".into()));
    let e = revision::guarded(&d, &Base::default(), |st| st.commit("two")).unwrap_err();
    revision::CRASH_AT.with(|c| *c.borrow_mut() = None);
    assert!(format!("{e:#}").contains("injected crash"));
    let st = Store::open(&d).unwrap();
    assert_eq!(st.head().as_deref(), Some(r1.id.as_str()), "the ref never moved");
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["ok"], true, "{v:#}");
    assert!(codes(&v).contains(&"W_FSCK_DANGLING_REVISION".to_string()), "the record is noted, not an error: {v:#}");
    // the extra log line does not count as a move
    assert_eq!(st.log().len(), 1);
    let rl = crate::takes::reflog(&st, None, None).unwrap();
    assert_eq!((rl["entries"].as_array().unwrap().len(), rl["unapplied"].as_u64()), (1, Some(1)));
    // the next commit works and ends clean
    let r2 = commit(&d, "two again");
    assert_eq!(r2.parents, vec![r1.id]);
    assert_eq!(fsck(&d, false).unwrap()["ok"], true);
    // a crash before the log line leaves nothing but the record
    fs::write(d.join("scenes/a.html"), "<p>three</p>").unwrap();
    revision::CRASH_AT.with(|c| *c.borrow_mut() = Some("before-log".into()));
    assert!(revision::guarded(&d, &Base::default(), |st| st.commit("three")).is_err());
    revision::CRASH_AT.with(|c| *c.borrow_mut() = None);
    assert_eq!(fsck(&d, false).unwrap()["ok"], true);
    fs::remove_dir_all(d).ok();
}

#[test]
fn gc_prune_revisions_keeps_what_a_tag_or_a_recent_reflog_line_reaches() {
    let d = project("prune");
    let a = commit(&d, "one");
    let cm = CommitMeta::default();
    guarded(&d, |st| crate::takes::take_new(st, "t", None, Some("try"), None, true, &cm));
    fs::write(d.join("scenes/a.html"), "<p>on the take</p>").unwrap();
    let c = commit(&d, "take work");
    guarded(&d, |st| crate::takes::take_switch(st, "main", crate::takes::Dirty::Refuse, &cm));
    guarded(&d, |st| crate::takes::tag_add(st, "keepme", Some(&c.id)));
    guarded(&d, |st| crate::takes::take_drop(st, "t"));
    let opts = |dry| GcOpts {
        dry_run: dry,
        expire: parse_expire("14d").unwrap(),
        prune_revisions: true,
        reflog_expire: parse_expire("90d").unwrap(),
        pack: false,
    };
    // the tag keeps it
    let v = gc(&d, &opts(false)).unwrap();
    assert_eq!(v["revisions"]["pruned"], 0, "{v:#}");
    guarded(&d, |st| crate::takes::tag_delete(st, "keepme"));
    // the dropped take's reflog still pins it: it is young
    assert_eq!(gc(&d, &opts(false)).unwrap()["revisions"]["pruned"], 0);
    // age the dropped log and the record past both expiries
    let dropped: Vec<_> = fs::read_dir(d.join(".mosio/logs/dropped")).unwrap().flatten().collect();
    assert_eq!(dropped.len(), 1);
    let aged: String = fs::read_to_string(dropped[0].path())
        .unwrap()
        .lines()
        .map(|l| {
            let mut e: ReflogEntry = serde_json::from_str(l).unwrap();
            e.at = 1000;
            format!("{}\n", serde_json::to_string(&e).unwrap())
        })
        .collect();
    fs::write(dropped[0].path(), aged).unwrap();
    age(&d.join(format!(".mosio/revs/{}.json", c.id)), 30);
    let tree_blob = blob(&d, &c.tree);
    age(&tree_blob, 30);
    age(&blob(&d, &c.files["scenes/a.html"]), 30);
    let dry = gc(&d, &opts(true)).unwrap();
    assert_eq!(dry["revisions"]["would_prune"], 1, "{dry:#}");
    assert!(d.join(format!(".mosio/revs/{}.json", c.id)).exists(), "a dry run changes nothing");
    let real = gc(&d, &opts(false)).unwrap();
    assert_eq!(real["revisions"]["pruned"], 1, "{real:#}");
    assert_eq!(dry["would_free"], real["freed"], "the dry run reports what the real one frees");
    assert!(!d.join(format!(".mosio/revs/{}.json", c.id)).exists());
    assert!(!tree_blob.exists(), "its tree object went with it");
    assert!(d.join(format!(".mosio/revs/{}.json", a.id)).exists(), "the take's base is still main's history");
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    // without the flag nothing is pruned, however old
    assert_eq!(gc(&d, &gc_opts(false)).unwrap()["revisions"]["pruned"], 0);
    fs::remove_dir_all(d).ok();
}

fn gc_opts(dry: bool) -> GcOpts {
    GcOpts {
        dry_run: dry,
        expire: parse_expire(DEFAULT_EXPIRE_TEXT).unwrap(),
        prune_revisions: false,
        pack: false,
        reflog_expire: Duration::from_secs(90 * 86_400),
    }
}
