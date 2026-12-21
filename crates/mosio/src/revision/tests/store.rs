use super::*;

#[test]
fn tree_token_is_the_tree_of_the_next_revision() {
    let d = project();
    let t = tree_token(&d).unwrap();
    let st = Store::open(&d).unwrap();
    assert_eq!(st.status().unwrap()["dirty"], true);
    let (rev, _) = st.commit("c").unwrap();
    // C-04 v2: the token is the revision's tree; the id also covers the parents
    assert_eq!(rev.token, t);
    assert_eq!(rev.id, revision_id(&rev.tree, &[]));
    assert_eq!(rev.schema, REVISION_SCHEMA);
    let status = st.status().unwrap();
    assert_eq!((status["dirty"].as_bool(), status["head_tree"].as_str()), (Some(false), Some(t.as_str())));
    edit_text(&d, "a/title", "Bye").unwrap();
    assert_ne!(tree_token(&d).unwrap(), t);
    assert_eq!(st.status().unwrap()["changed"][0]["file"], "scenes/a.html");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn stale_tree_or_head_is_a_conflict() {
    let d = project();
    let t0 = tree_token(&d).unwrap();
    guarded(&d, &Base { tree: Some(t0.clone()), rev: Some("none".into()) }, |_| edit_text(&d, "a/title", "A")).unwrap();
    // a second writer that saw the same tree loses (lost-update protection, edit vs edit)
    let e = guarded(&d, &Base { tree: Some(t0.clone()), rev: None }, |_| edit_text(&d, "a/title", "B")).unwrap_err();
    let c = e.downcast_ref::<Conflict>().expect("typed conflict");
    assert_eq!((c.kind, c.base.as_str()), ("tree", t0.as_str()));
    assert!(e.to_string().starts_with("E_REVISION_CONFLICT"));
    assert!(std::fs::read_to_string(d.join("scenes/a.html")).unwrap().contains(">A<"));
    // an external modification also changes the token
    let t1 = tree_token(&d).unwrap();
    std::fs::write(d.join("scenes/a.html"), r#"<html><body><h1 data-mosio-id="a/title">ext</h1></body></html>"#).unwrap();
    assert!(guarded(&d, &Base { tree: Some(t1), rev: None }, |_| edit_text(&d, "a/title", "C")).is_err());
    // stale HEAD
    let (r1, _) = guarded(&d, &Base::default(), |st| st.commit("one")).unwrap();
    edit_text(&d, "a/title", "D").unwrap();
    guarded(&d, &Base::default(), |st| st.commit("two")).unwrap();
    let e = guarded(&d, &Base { tree: None, rev: Some(r1.id) }, |st| st.commit("three")).unwrap_err();
    assert_eq!(e.downcast_ref::<Conflict>().unwrap().kind, "revision");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn top_level_exclusions_and_media_edit_token_parity() {
    let d = project();
    let t0 = tree_token(&d).unwrap();
    // `.mosio/`, `out/`, `expect.json` are excluded at the top level only ...
    std::fs::create_dir_all(d.join("out")).unwrap();
    std::fs::write(d.join("out/x.mp4"), b"x").unwrap();
    std::fs::write(d.join("expect.json"), b"{}").unwrap();
    assert_eq!(tree_token(&d).unwrap(), t0);
    // ... and are ordinary project files below it
    let nested = ["scenes/out/x.html", "scenes/expect.json", "scenes/.mosio/y"];
    for f in nested {
        std::fs::create_dir_all(d.join(f).parent().unwrap()).unwrap();
        std::fs::write(d.join(f), b"x").unwrap();
    }
    let files = tracked_files(&d).unwrap();
    for f in nested {
        assert!(files.iter().any(|t| t == f), "{f} must be tracked");
    }
    assert_ne!(tree_token(&d).unwrap(), t0);
    // NM's media edit computes the same token, so `--base-tree` from one is valid for the other
    assert_eq!(tree_token(&d).unwrap(), crate::media_edit::tree_token(&d).unwrap());
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn ignored_files_modes_and_the_stat_cache() {
    use std::os::unix::fs::PermissionsExt;
    let d = project();
    let t0 = tree_token(&d).unwrap();
    std::fs::create_dir_all(d.join(".git/objects")).unwrap();
    std::fs::create_dir_all(d.join("scenes/node_modules")).unwrap();
    for f in [".git/HEAD", "scenes/node_modules/a.js", "scenes/.a.html.swp", "scenes/a.html~", "4913", ".DS_Store", "._a"] {
        std::fs::write(d.join(f), b"x").unwrap();
    }
    assert_eq!(tree_token(&d).unwrap(), t0, "ignored names must not change the token");
    // modes survive an atomic rewrite
    std::fs::set_permissions(d.join("scenes/a.html"), std::fs::Permissions::from_mode(0o640)).unwrap();
    edit_text(&d, "a/title", "M").unwrap();
    assert_eq!(std::fs::metadata(d.join("scenes/a.html")).unwrap().permissions().mode() & 0o777, 0o640);
    // the stat cache is written and a content change is always seen (new inode/ctime), even right after indexing
    Store::open(&d).unwrap();
    let t1 = tree_token(&d).unwrap();
    assert!(d.join(".mosio/index.json").is_file());
    edit_text(&d, "a/title", "N").unwrap();
    assert_ne!(tree_token(&d).unwrap(), t1);
    // an index entry with a forged digest is not trusted while it is flagged racy
    let mut idx: Index = serde_json::from_slice(&std::fs::read(d.join(".mosio/index.json")).unwrap()).unwrap();
    for e in idx.entries.values_mut() {
        e.digest = "0".repeat(64);
        e.racy = true;
    }
    std::fs::write(d.join(".mosio/index.json"), serde_json::to_vec(&idx).unwrap()).unwrap();
    assert_eq!(
        tree_token(&d).unwrap(),
        tree_id(
            &tracked_files(&d)
                .unwrap()
                .into_iter()
                .map(|f| {
                    let h = crate::cache::hash_file(&d.join(&f)).unwrap();
                    (f, h)
                })
                .collect()
        )
        .unwrap()
    );
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn rollback_never_creates_a_parent_cycle() {
    let d = project();
    let st = Store::open(&d).unwrap();
    let (a, _) = st.commit("a").unwrap();
    edit_text(&d, "a/title", "B").unwrap();
    let (b, _) = st.commit("b").unwrap();
    let (r, _) = st.rollback(&a.id, &CommitMeta::default()).unwrap();
    // the rollback is a new revision: a's tree, b as its parent
    assert_eq!((r.tree.as_str(), r.parents.as_slice()), (a.tree.as_str(), [b.id.clone()].as_slice()));
    assert_ne!(r.id, a.id);
    assert_eq!(st.head().as_deref(), Some(r.id.as_str()));
    let log = st.log();
    let last = log.last().unwrap();
    assert_eq!((last["event"].as_str(), last["head_before"].as_str()), (Some("rollback"), Some(b.id.as_str())));
    // parent edges from the log must form a DAG: follow parents from every entry
    let parent: BTreeMap<String, Option<String>> =
        log.iter().map(|e| (e["id"].as_str().unwrap().to_string(), e["parent"].as_str().map(String::from))).collect();
    for start in parent.keys() {
        let (mut cur, mut steps) = (Some(start.clone()), 0);
        while let Some(c) = cur {
            steps += 1;
            assert!(steps <= parent.len(), "cycle through {c}");
            cur = parent.get(&c).cloned().flatten();
        }
    }
    assert_eq!(st.load(&a.id).unwrap().parent(), None, "a revision's identity never changes");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn idempotency_author_and_ops() {
    let d = project();
    let key = "edit-price-01";
    let author = Author::parse("agent:agent-runtime/1").unwrap();
    let fp = request_fingerprint("c", Some(&author), &Base::default());
    let meta = CommitMeta {
        author: Some(author.clone()),
        idempotency_key: Some(key.into()),
        request_fingerprint: Some(fp.clone()),
        ..Default::default()
    };
    edit_text(&d, "a/title", "Hello").unwrap();
    note_op(&d, json!({ "op": "text", "id": "a/title", "to": "Hello" })).unwrap();
    let first = match guarded_with(&d, &Base::default(), Some((key, &fp)), |st| st.commit_with("c", &meta)).unwrap() {
        Guarded::Ran((r, true)) => r,
        _ => panic!("first attempt must commit"),
    };
    assert_eq!(first.author.as_ref().unwrap().id, "agent-runtime/1");
    assert_eq!(first.ops, vec![json!({ "op": "text", "id": "a/title", "to": "Hello" })]);
    // the same request again: the original revision, nothing run
    let retry = guarded_with(&d, &Base::default(), Some((key, &fp)), |_| -> Result<()> { panic!("must not run") }).unwrap();
    assert!(matches!(retry, Guarded::Replayed(ref r) if r.id == first.id));
    // still the original once more work landed on top of it (it stays in the history)
    edit_text(&d, "a/title", "Other").unwrap();
    guarded(&d, &Base::default(), |st| st.commit("other")).unwrap();
    let again = guarded_with(&d, &Base::default(), Some((key, &fp)), |_| -> Result<()> { panic!("must not run") }).unwrap();
    assert!(matches!(again, Guarded::Replayed(ref r) if r.id == first.id));
    // the same key with another request is refused
    let other = request_fingerprint("a different message", Some(&author), &Base::default());
    let e = guarded_with(&d, &Base::default(), Some((key, &other)), |st| st.commit("x")).err().unwrap();
    assert!(e.to_string().starts_with("E_IDEMPOTENCY_CONFLICT"), "{e}");
    // an entry whose revision never reached the history (a crash before HEAD moved) is not done
    let mut idx: BTreeMap<String, Value> = serde_json::from_slice(&std::fs::read(d.join(IDEMPOTENCY)).unwrap()).unwrap();
    idx.insert("crashed-key".into(), json!({ "id": "0123456789abcdef", "base": "none", "request": fp }));
    std::fs::write(d.join(IDEMPOTENCY), serde_json::to_vec(&idx).unwrap()).unwrap();
    edit_text(&d, "a/title", "Third").unwrap();
    assert!(matches!(guarded_with(&d, &Base::default(), Some(("crashed-key", &fp)), |st| st.commit("third")).unwrap(), Guarded::Ran(_)));
    assert!(
        guarded_with(&d, &Base::default(), Some(("short", &fp)), |st| st.commit("c"))
            .err()
            .unwrap()
            .to_string()
            .starts_with("E_IDEMPOTENCY_KEY")
    );
    assert!(Author::parse("robot:x").is_err() && Author::parse("human:").is_err());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn concurrent_writers_from_the_same_base_exactly_one_wins() {
    let d = project();
    let t0 = tree_token(&d).unwrap();
    let wins: Vec<bool> = std::thread::scope(|s| {
        #[expect(clippy::needless_collect, reason = "start every writer before joining any, so they actually race")]
        let hs: Vec<_> = (0..8)
            .map(|i| {
                let (d, t0) = (&d, t0.clone());
                s.spawn(move || guarded(d, &Base { tree: Some(t0), rev: None }, |_| edit_text(d, "a/title", &format!("w{i}"))).is_ok())
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(wins.iter().filter(|w| **w).count(), 1, "{wins:?}");
    std::fs::remove_dir_all(d).unwrap();
}

// ---- control directories, matched the way case-insensitive and NTFS/HFS+ filesystems match them ----

#[test]
fn control_names_match_case_insensitively_and_ntfs_lookalikes() {
    for n in [
        ".git",
        ".GIT",
        ".Git",
        ".gIt",
        ".git.",
        ".git ",
        ".git. .",
        "GIT~1",
        "git~1",
        ".git::$INDEX_ALLOCATION",
        ".git:stream",
        ".g\u{200c}it",
        ".\u{feff}git",
        ".HG",
        ".Svn",
    ] {
        assert!(crate::safefs::vcs_name(n), "{n:?} must be a vcs name");
        assert!(ignored(n), "{n:?} must be ignored");
    }
    for n in [".MOSIO", ".Mosio", ".mosio.", ".mosio "] {
        assert!(crate::safefs::control_name(n), "{n:?}");
    }
    for n in ["git", ".gitignore", ".github", "digit", ".gi", "mosio", "a.git", ".mosio-x"] {
        assert!(!crate::safefs::vcs_name(n), "{n:?} is an ordinary name");
    }
}

#[test]
fn case_variants_of_git_do_not_enter_the_tree_or_a_rollback() {
    let d = project();
    let t0 = tree_token(&d).unwrap();
    for dir in [".GIT", ".Git", ".git.", "scenes/.GIT"] {
        std::fs::create_dir_all(d.join(dir)).unwrap();
        std::fs::write(d.join(dir).join("config"), b"x").unwrap();
    }
    assert_eq!(tree_token(&d).unwrap(), t0, "a case variant of .git must not change the token");
    assert!(tracked_files(&d).unwrap().iter().all(|f| !f.to_ascii_lowercase().contains(".git")));
    // a revision file that names one is refused before anything is written
    for bad in
        [".GIT/hooks/pre-commit", "scenes/.Git/x", ".git./x", ".MOSIO/index.json", ".Mosio/x", "GIT~1/x", ".git::$INDEX_ALLOCATION/x"]
    {
        let e = check_revision_path(bad).unwrap_err().to_string();
        assert!(e.starts_with("E_REVISION"), "{bad}: {e}");
    }
    assert!(check_revision_path("scenes/a.html").is_ok());
    assert!(check_revision_path("scenes/.mosio-notes.txt").is_ok());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn rollback_refuses_a_revision_that_plants_a_case_variant_git() {
    let d = project();
    let st = Store::open(&d).unwrap();
    let (a, _) = st.commit("a").unwrap();
    tamper_files(&d, &a.id, |files| {
        files.insert(".GIT/hooks/post-checkout".into(), "0".repeat(64).into());
    });
    edit_text(&d, "a/title", "B").unwrap();
    let before = std::fs::read(d.join("scenes/a.html")).unwrap();
    let e = st.rollback(&a.id, &CommitMeta::default()).unwrap_err().to_string();
    assert!(e.starts_with("E_REVISION"), "{e}");
    assert_eq!(std::fs::read(d.join("scenes/a.html")).unwrap(), before, "the tree is untouched");
    assert!(!d.join(".GIT").exists());
    std::fs::remove_dir_all(d).unwrap();
}

/// Crash safety of the batched sync: every object and the revision file are written (deferred) and flushed before the
/// ref is replaced, and the ref is the last durable write. A crash before the ref moves leaves the old tip.
#[cfg(unix)]
#[test]
fn the_ref_moves_last_after_one_flush_of_everything_it_needs() {
    let d = title("one");
    guarded(&d, &Base::default(), |st| st.commit("first")).unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">two</h1>").unwrap();
    crate::durable::take_events();
    let (rev, _) = guarded(&d, &Base::default(), |st| st.commit("second")).unwrap();
    let ev = crate::durable::take_events();
    let at = |pred: &dyn Fn(&str) -> bool| ev.iter().position(|e| pred(e));
    let rev_file = format!(".mosio/revs/{}.json", rev.id);
    let rev_at = at(&|e| e.starts_with("deferred") && e.ends_with(&rev_file)).expect("the revision file is written deferred");
    let blob_at = at(&|e| e.starts_with("deferred") && e.contains(".mosio/cache")).expect("a blob is written deferred");
    let ref_at = at(&|e| e.starts_with("synced") && e.ends_with(".mosio/refs/heads/main")).expect("the ref is synced on its own");
    let flush_at = ev.iter().position(|e| e == "flush").expect("a flush");
    assert!(blob_at < flush_at && rev_at < flush_at && flush_at < ref_at, "objects, then one flush, then the ref: {ev:#?}");
    // nothing that the ref depends on is written after it
    assert!(ev[ref_at + 1..].iter().all(|e| !e.starts_with("deferred") || !e.contains(".mosio/revs/")), "{ev:#?}");
    assert_eq!(ev.iter().filter(|e| e.starts_with("synced")).count(), 1, "only the ref is fsynced one by one: {ev:#?}");

    // a kill after the reflog line and before the ref: the tip is still the old one, and the store is whole
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">three</h1>").unwrap();
    crate::revision::store::CRASH_AT.with(|c| *c.borrow_mut() = Some("after-log".into()));
    assert!(guarded(&d, &Base::default(), |st| st.commit("third")).is_err());
    crate::revision::store::CRASH_AT.with(|c| *c.borrow_mut() = None);
    let st = Store::open(&d).unwrap();
    assert_eq!(st.head().as_deref(), Some(rev.id.as_str()));
    assert!(st.load(&rev.id).is_ok() && st.log().len() == 2);
}

/// The one-line log entry a host takes after a write is the line `mosio log` shows for that revision.
#[test]
fn log_entry_is_the_line_the_full_log_has() {
    let d = title("one");
    guarded(&d, &Base::default(), |st| st.commit("first")).unwrap();
    std::fs::write(d.join("scenes/a.html"), "<h1 data-mosio-id=\"a/title\">two</h1>").unwrap();
    let (rev, _) = guarded(&d, &Base::default(), |st| st.commit("second")).unwrap();
    let st = Store::open(&d).unwrap();
    let full = st.log().into_iter().find(|e| e["id"] == json!(rev.id)).unwrap();
    assert_eq!(st.log_entry(&rev.id), Some(full));
    assert!(st.log_entry("0000000000000000").is_none());
}
