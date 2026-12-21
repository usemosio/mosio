use super::*;
use crate::migrate2::MIGRATING_V2;

/// A store as Cores before C-04 v2 wrote it: three commits (the third revisits the first tree), id = tree token,
/// a single parent, log events, HEAD. Returns the old ids in commit order.
fn legacy_store(d: &Path) -> Vec<String> {
    let cache = Cache::open_project(d).unwrap();
    let mut legacy = Vec::new();
    let mut parent: Option<String> = None;
    for (i, text) in ["One", "Two", "One"].iter().enumerate() {
        edit_text(d, "a/title", text).unwrap();
        let files = tree_files(d).unwrap();
        for (f, dg) in &files {
            cache.put_file_known(&d.join(f), dg).unwrap();
        }
        let id = tree_id(&files).unwrap();
        let rel = d.join(format!(".mosio/revs/{id}.json"));
        std::fs::create_dir_all(rel.parent().unwrap()).unwrap();
        if !rel.exists() {
            let rec = json!({ "id": id, "parent": parent, "message": format!("m{i}"), "created_unix": i, "files": files });
            std::fs::write(&rel, serde_json::to_vec(&rec).unwrap()).unwrap();
        }
        let event = if i == 2 { "revisit" } else { "commit" };
        legacy.push(
            json!({ "id": id, "parent": parent, "message": format!("m{i}"), "created_unix": i, "event": event, "head_before": parent }),
        );
        parent = Some(id);
    }
    let log: String = legacy.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(d.join(".mosio/log.jsonl"), log).unwrap();
    std::fs::write(d.join(".mosio/HEAD"), parent.as_ref().unwrap()).unwrap();
    legacy.iter().map(|l| l["id"].as_str().unwrap().to_string()).collect()
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap().flatten() {
        let to = dst.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}

/// Everything the migration writes, for comparing two runs: the state files and the record names.
fn store_state(d: &Path) -> (Vec<String>, Vec<String>) {
    let read = |f: &str| std::fs::read_to_string(d.join(f)).unwrap_or_default();
    let mut revs: Vec<String> =
        std::fs::read_dir(d.join(".mosio/revs")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    revs.sort();
    let state = [".mosio/HEAD", ".mosio/refs/heads/main", ".mosio/logs/refs/heads/main.jsonl", ID_MAP, REVS_FORMAT, IDEMPOTENCY]
        .iter()
        .map(|f| read(f))
        .collect();
    (state, revs)
}

#[test]
fn the_migration_resumes_after_a_crash_at_any_step() {
    let d = project();
    let olds = legacy_store(&d);
    let base = d.with_extension("legacy");
    let _ = std::fs::remove_dir_all(&base);
    copy_dir(&d, &base);
    migrate_all(&d).unwrap();
    let want = store_state(&d);
    assert!(!want.1.iter().any(|f| olds.iter().any(|o| f == &format!("{o}.json"))), "old records left: {:?}", want.1);
    assert!(!want.1.contains(&"MIGRATING".to_string()) && !want.1.contains(&"MIGRATING2".to_string()));
    assert!(!d.join(LEGACY_LOG).exists() && !d.join(LEGACY_HEAD).exists() && !d.join(".mosio/log.jsonl").exists());
    assert_eq!(std::fs::read_to_string(d.join(".mosio/HEAD")).unwrap(), "ref: refs/heads/main\n");
    // the first migration's records are the input of the second: crash points of each
    let mid = d.with_extension("mid");
    let _ = std::fs::remove_dir_all(&mid);
    copy_dir(&base, &mid);
    migrate_legacy(&mid).unwrap();
    for (phase, input) in [("legacy", &base), ("objects", &mid)] {
        // stop after the n-th durable write, then let a normal open finish: always the same store
        let mut n = 1;
        loop {
            let t = d.with_extension(format!("crash-{phase}-{n}"));
            let _ = std::fs::remove_dir_all(&t);
            copy_dir(input, &t);
            let mut k = 0;
            let mut hook = |what: &str| {
                k += 1;
                if k == n { Err(anyhow::anyhow!("injected crash after {what}")) } else { Ok(()) }
            };
            let r = if phase == "legacy" { migrate_legacy_steps(&t, &mut hook) } else { crate::migrate2::steps(&t, &mut hook) };
            if r.is_ok() {
                std::fs::remove_dir_all(&t).unwrap();
                break; // n is past the last write
            }
            let st = Store::open(&t).unwrap(); // resumes under the (free) lock
            assert_eq!(store_state(&t), want, "{phase}: after a crash at write {n}");
            assert_eq!(st.status().unwrap()["dirty"], false, "{phase}: after a crash at write {n}");
            assert!(!t.join(MIGRATING).exists() && !t.join(MIGRATING_V2).exists());
            std::fs::remove_dir_all(&t).unwrap();
            n += 1;
        }
        assert!(n > 5, "{phase}: only {n} write points were exercised");
    }
    std::fs::remove_dir_all(&mid).unwrap();
    std::fs::remove_dir_all(&base).unwrap();
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_migration_never_drops_history_silently() {
    let d = project();
    let olds = legacy_store(&d);
    // an unreadable record: nothing changes, a typed error
    std::fs::write(d.join(format!(".mosio/revs/{}.json", "f".repeat(16))), b"{ not json").unwrap();
    let before = store_state(&d);
    let e = migrate_legacy(&d).unwrap_err().to_string();
    assert!(e.starts_with("E_MIGRATE") && e.contains("ffffffffffffffff"), "{e}");
    assert_eq!(store_state(&d), before);
    std::fs::remove_file(d.join(format!(".mosio/revs/{}.json", "f".repeat(16)))).unwrap();
    // a log line whose record is missing
    std::fs::rename(d.join(format!(".mosio/revs/{}.json", olds[1])), d.with_extension("held")).unwrap();
    assert!(migrate_legacy(&d).unwrap_err().to_string().starts_with("E_MIGRATE"));
    assert!(!d.join(MIGRATING).exists() && !d.join(LEGACY_LOG).exists(), "a refused migration writes nothing");
    std::fs::rename(d.with_extension("held"), d.join(format!(".mosio/revs/{}.json", olds[1]))).unwrap();
    migrate_all(&d).unwrap();
    // a malformed id map is an error, not an empty map
    std::fs::write(d.join(ID_MAP), b"[1,2]").unwrap();
    assert!(Store::open(&d).unwrap().load(&olds[0]).unwrap_err().to_string().starts_with("E_REVISION_IDMAP"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// `quarantine`, retried while the project lock is busy. A `try_lock` that follows a lock released a moment ago can
/// fail for a few milliseconds: a process another test thread is spawning (fork, then exec) holds a copy of the
/// lock's descriptor until its exec, and the `flock` lives as long as that copy does.
fn quarantine_settled(dir: &Path, id: &str) -> Result<Value> {
    for _ in 0..500 {
        match quarantine(dir, id) {
            Err(e) if e.to_string().starts_with("E_LOCKED") => std::thread::sleep(std::time::Duration::from_millis(10)),
            r => return r,
        }
    }
    quarantine(dir, id)
}

/// Open a store after migrating it explicitly. `Store::open` migrates only when the lock is free right now (it
/// skips the migration silently otherwise), which a test cannot count on for the reason given above.
fn open_migrated(dir: &Path) -> Store {
    migrate_all(dir).unwrap();
    Store::open(dir).unwrap()
}

#[test]
fn a_bad_record_is_quarantined_not_dropped() {
    let d = project();
    let olds = legacy_store(&d);
    let bad = "f".repeat(16);
    std::fs::write(d.join(format!(".mosio/revs/{bad}.json")), b"{ not json").unwrap();
    let e = migrate_legacy(&d).unwrap_err().to_string();
    assert!(e.starts_with("E_MIGRATE_RECORD") && e.contains(&format!("--quarantine {bad}")), "{e}");
    assert!(quarantine_settled(&d, "nothex").unwrap_err().to_string().starts_with("E_QUARANTINE"));
    assert!(quarantine_settled(&d, &"e".repeat(16)).unwrap_err().to_string().starts_with("E_QUARANTINE"), "missing record");
    let q = quarantine_settled(&d, &bad).unwrap();
    assert_eq!(q["quarantined"], bad.as_str());
    // kept, byte for byte, and out of the store
    assert_eq!(std::fs::read(d.join(format!(".mosio/quarantine/{bad}.json"))).unwrap(), b"{ not json");
    assert!(!d.join(format!(".mosio/revs/{bad}.json")).exists());
    // a log line naming the quarantined id is skipped; the rest migrates
    let mut log = std::fs::read_to_string(d.join(".mosio/log.jsonl")).unwrap();
    log.push_str(&format!("{}\n", json!({ "id": bad, "message": "lost", "created_unix": 9 })));
    std::fs::write(d.join(".mosio/log.jsonl"), log).unwrap();
    let st = open_migrated(&d);
    assert_eq!(st.log().len(), 3);
    assert!(st.load(&olds[0]).is_ok());
    assert!(d.join(format!(".mosio/quarantine/{bad}.json")).exists());
    // a migrated store refuses it
    assert!(quarantine_settled(&d, &bad).unwrap_err().to_string().starts_with("E_QUARANTINE"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn quarantine_refuses_a_valid_record_and_a_migration_in_progress() {
    let d = project();
    let olds = legacy_store(&d);
    // a valid legacy record, and a new-format record, are never moved
    let e = quarantine_settled(&d, &olds[0]).unwrap_err().to_string();
    assert!(e.starts_with("E_QUARANTINE") && e.contains("readable"), "{e}");
    let newfmt = "e".repeat(16);
    std::fs::write(d.join(format!(".mosio/revs/{newfmt}.json")), br#"{"schema":"mosio.revision/1","id":"x"}"#).unwrap();
    assert!(quarantine_settled(&d, &newfmt).unwrap_err().to_string().contains("readable"));
    std::fs::remove_file(d.join(format!(".mosio/revs/{newfmt}.json"))).unwrap();
    // a directory or link in place of a record is not moved either
    let dirid = "d".repeat(16);
    std::fs::create_dir(d.join(format!(".mosio/revs/{dirid}.json"))).unwrap();
    assert!(quarantine_settled(&d, &dirid).unwrap_err().to_string().contains("not a regular file"));
    std::fs::remove_dir(d.join(format!(".mosio/revs/{dirid}.json"))).unwrap();
    assert!(olds.iter().all(|o| d.join(format!(".mosio/revs/{o}.json")).exists()), "nothing was moved");
    // a stray valid file in .mosio/quarantine does not make the migration skip that revision
    std::fs::create_dir_all(d.join(".mosio/quarantine")).unwrap();
    std::fs::copy(d.join(format!(".mosio/revs/{}.json", olds[1])), d.join(format!(".mosio/quarantine/{}.json", olds[1]))).unwrap();
    assert!(!is_quarantined(&d, &olds[1]));
    let st = open_migrated(&d);
    assert_eq!(st.log().len(), 3);
    assert!(st.log().iter().any(|l| l["tree"] == olds[1].as_str()), "the log line of a valid record is kept");
    std::fs::remove_dir_all(&d).unwrap();
    // during a migration (marker present) quarantine is refused
    let d = project();
    let _ = legacy_store(&d);
    let bad = "f".repeat(16);
    std::fs::write(d.join(format!(".mosio/revs/{bad}.json")), b"{ not json").unwrap();
    std::fs::write(d.join(MIGRATING), b"x").unwrap();
    let e = quarantine_settled(&d, &bad).unwrap_err().to_string();
    assert!(e.starts_with("E_QUARANTINE") && e.contains("in progress"), "{e}");
    assert!(d.join(format!(".mosio/revs/{bad}.json")).exists());
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_store_from_before_c04_v2_is_migrated_once() {
    let d = project();
    let olds = legacy_store(&d);
    let (old_one, old_two) = (olds[0].clone(), olds[1].clone());
    // the next open migrates: three nodes in a chain, the revisit is a new node with the first tree
    let st = Store::open(&d).unwrap();
    let log = st.log();
    assert_eq!(log.len(), 3);
    let head = st.load("HEAD").unwrap();
    assert_eq!(head.token, old_one);
    assert_eq!(head.parents.len(), 1);
    assert_eq!(st.load(&head.parents[0]).unwrap().token, old_two);
    assert_eq!(st.status().unwrap()["dirty"], false);
    // old ids still resolve (rollback, diff, --base-rev)
    assert_eq!(st.load(&old_two).unwrap().token, old_two);
    // a client that last saw the old HEAD id still matches (--base-rev)
    st.check(&Base { tree: None, rev: Some(old_one) }).unwrap();
    assert!(st.check(&Base { tree: None, rev: Some(old_two.clone()) }).is_err());
    let (r, _) = guarded(&d, &Base::default(), |st| st.rollback(&old_two, &CommitMeta::default())).unwrap();
    assert_eq!(r.token, old_two);
    // idempotent: nothing left to migrate, the legacy files are gone
    assert!(d.join(".mosio/revs/FORMAT").is_file() && !d.join(format!(".mosio/revs/{old_two}.json")).exists());
    migrate_legacy(&d).unwrap();
    assert_eq!(Store::open(&d).unwrap().log().len(), 4);
    std::fs::remove_dir_all(d).unwrap();
}
