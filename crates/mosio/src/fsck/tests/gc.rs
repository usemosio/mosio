use super::*;

#[test]
fn gc_keeps_reachable_removes_old_unreachable_and_keeps_new_unreachable() {
    let d = project("gc");
    let r = commit(&d, "one");
    let reachable = r.files["scenes/a.html"].clone();
    age(&blob(&d, &reachable), 400); // old, but a revision needs it
    let old = orphan(&d, b"old and unreachable", 30);
    let young = orphan(&d, b"new and unreachable", 0);
    let v = gc(&d, &gc_opts(false)).unwrap();
    assert_eq!(v["ok"], true, "{v:#}");
    assert_eq!(v["freed"]["blobs"], 1, "{v:#}");
    assert_eq!(v["freed"]["bytes"], b"old and unreachable".len());
    assert!(!blob(&d, &old).exists(), "old unreachable blob goes");
    assert!(blob(&d, &young).exists(), "young unreachable blob stays");
    assert!(blob(&d, &reachable).exists(), "reachable blob stays however old");
    assert_eq!(v["kept_young"]["blobs"], 1);
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    // and a rollback still works
    revision::guarded(&d, &Base::default(), |st| st.rollback(&r.id, &Default::default())).unwrap();
    fs::remove_dir_all(d).ok();
}

#[test]
fn gc_dry_run_deletes_nothing_and_reports_the_bytes_the_real_run_frees() {
    let d = project("dry");
    commit(&d, "one");
    let a = orphan(&d, b"first orphan", 20);
    let b = orphan(&d, b"second, longer orphan", 15);
    let dry = gc(&d, &gc_opts(true)).unwrap();
    assert!(blob(&d, &a).exists() && blob(&d, &b).exists(), "dry run must not delete");
    assert_eq!(dry["dry_run"], true);
    let real = gc(&d, &gc_opts(false)).unwrap();
    assert_eq!(dry["would_free"], real["freed"], "dry-run bytes equal what the real run frees");
    assert_eq!(real["freed"]["blobs"], 2);
    assert!(!blob(&d, &a).exists() && !blob(&d, &b).exists());
    let again = gc(&d, &gc_opts(false)).unwrap();
    assert_eq!(again["freed"]["blobs"], 0, "idempotent");
    fs::remove_dir_all(d).ok();
}

#[test]
fn gc_expiry_is_configurable() {
    let d = project("expire");
    commit(&d, "one");
    let id = orphan(&d, b"three days old", 3);
    assert_eq!(gc(&d, &gc_opts(false)).unwrap()["freed"]["blobs"], 0, "inside the default 14 days");
    assert!(blob(&d, &id).exists());
    let v = gc(
        &d,
        &GcOpts {
            dry_run: false,
            expire: parse_expire("2d").unwrap(),
            prune_revisions: false,
            pack: false,
            reflog_expire: Duration::from_secs(90 * 86_400),
        },
    )
    .unwrap();
    assert_eq!(v["freed"]["blobs"], 1);
    assert_eq!(parse_expire("12h").unwrap(), Duration::from_secs(43_200));
    assert_eq!(parse_expire("0").unwrap(), Duration::ZERO);
    assert!(parse_expire("soon").is_err() && parse_expire("").is_err() && parse_expire("d").is_err());
    fs::remove_dir_all(d).ok();
}

#[test]
fn gc_refuses_on_a_damaged_store() {
    let d = project("damaged");
    let r = commit(&d, "one");
    let id = orphan(&d, b"would be swept", 30);
    fs::remove_file(blob(&d, &r.files["scenes/a.html"])).unwrap();
    let e = gc(&d, &gc_opts(false)).unwrap_err();
    assert!(format!("{e:#}").starts_with("E_GC_DAMAGED"), "{e:#}");
    assert!(blob(&d, &id).exists(), "nothing was swept");
    fs::remove_dir_all(d).ok();
}

#[test]
fn a_blob_staged_before_the_lock_survives_and_a_reused_one_is_refreshed() {
    let d = project("grace");
    commit(&d, "one");
    // a writer staged this blob a moment ago and has not committed it yet
    let st = Store::open(&d).unwrap();
    let staged = st.cache().put_bytes(b"staged by a writer that has not taken the lock").unwrap();
    assert_eq!(gc(&d, &gc_opts(false)).unwrap()["freed"]["blobs"], 0);
    assert!(blob(&d, &staged).exists());
    // an old unreachable blob that a writer then finds already present is refreshed, so it survives too
    let old = orphan(&d, b"old but about to be reused", 40);
    st.cache().put_bytes(b"old but about to be reused").unwrap();
    assert_eq!(gc(&d, &gc_opts(false)).unwrap()["freed"]["blobs"], 0);
    assert!(blob(&d, &old).exists());
    fs::remove_dir_all(d).ok();
}

fn entry(blob: &str, head: Vec<String>) -> Entry {
    Entry { schema: KEY_SCHEMA.into(), blob: blob.into(), frames: vec![], stateful: false, inputs: Value::Null, head, tail: vec![] }
}

#[test]
fn gc_keeps_what_the_current_render_uses_and_drops_expired_entries() {
    let d = project("cache");
    commit(&d, "one");
    let st = Store::open(&d).unwrap();
    let c = st.cache();
    // a scene run: the entry's blob is a manifest of frame blobs
    let f1 = c.put_bytes(b"frame 1").unwrap();
    let manifest = c.put_bytes(&serde_json::to_vec(&[&f1]).unwrap()).unwrap();
    let cur_key = blake3::hash(b"current").to_hex().to_string();
    c.put(&cur_key, &entry(&manifest, vec![])).unwrap();
    // an old entry that is not the current render, with its own blob
    let stale_blob = c.put_bytes(b"stale segment").unwrap();
    let stale_key = blake3::hash(b"stale").to_hex().to_string();
    c.put(&stale_key, &entry(&stale_blob, vec![])).unwrap();
    // an old entry the last render uses
    let used_blob = c.put_bytes(b"used segment").unwrap();
    let used_key = blake3::hash(b"used").to_hex().to_string();
    c.put(&used_key, &entry(&used_blob, vec![])).unwrap();
    fs::write(d.join(".mosio/last-render.json"), json!({ "segments": [{ "id": "x", "key": used_key }] }).to_string()).unwrap();
    for p in [&manifest, &f1, &stale_blob, &used_blob] {
        age(&blob(&d, p), 30);
    }
    for k in [&cur_key, &stale_key, &used_key] {
        age(&d.join(".mosio/cache/ac").join(&k[..2]).join(format!("{k}.json")), 30);
    }
    // the scene-run entry is old and not in last-render: it expires too, with the frames behind it
    let dry = gc(&d, &gc_opts(true)).unwrap();
    assert_eq!(dry["cache_entries"]["would_drop"], 2, "{dry:#}");
    let real = gc(&d, &gc_opts(false)).unwrap();
    assert_eq!(real["freed"]["blobs"], 3, "manifest, frame and stale blob: {real:#}");
    assert!(blob(&d, &used_blob).exists(), "the current render's blob stays");
    assert!(c.get(&used_key).is_some(), "and its entry still hits");
    assert!(c.get(&stale_key).is_none());
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);

    // now the frames of a *current* scene run are protected through the manifest
    let g1 = c.put_bytes(b"frame 2").unwrap();
    let m2 = c.put_bytes(&serde_json::to_vec(&[&g1]).unwrap()).unwrap();
    let k2 = blake3::hash(b"scene run").to_hex().to_string();
    c.put(&k2, &entry(&m2, vec![])).unwrap();
    for p in [&g1, &m2] {
        age(&blob(&d, p), 30);
    }
    // the entry is young (just written): in use
    let v = gc(&d, &gc_opts(false)).unwrap();
    assert_eq!(v["freed"]["blobs"], 0, "{v:#}");
    assert!(blob(&d, &g1).exists() && c.get(&k2).is_some());
    fs::remove_dir_all(d).ok();
}

#[test]
fn stale_temp_files_are_reported_and_swept() {
    let d = project("tmp");
    commit(&d, "one");
    let id = orphan(&d, b"x", 0);
    let tmp = d.join(".mosio/cache/cas").join(&id[..2]).join(".tmp-deadbeef");
    fs::write(&tmp, b"partial").unwrap();
    age(&tmp, 1);
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"I_FSCK_STALE_TMP".to_string()));
    assert_eq!(gc(&d, &gc_opts(true)).unwrap()["stale_tmp"]["files"], 1);
    assert!(tmp.exists());
    gc(&d, &gc_opts(false)).unwrap();
    assert!(!tmp.exists());
    fs::remove_dir_all(d).ok();
}

fn rnd(seed: &str, n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    blake3::Hasher::new_derive_key(seed).finalize_xof().fill(&mut v);
    v
}

fn cas(d: &Path) -> PathBuf {
    d.join(".mosio/cache/cas")
}

/// Every file of the blob store (loose blobs, chunks, packs) made `days` old.
fn age_store(d: &Path, days: u64) {
    fn walk(p: &Path, days: u64) {
        for e in fs::read_dir(p).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), days);
            } else {
                age(&e.path(), days);
            }
        }
    }
    walk(&cas(d), days);
}

fn files_below(p: &Path) -> usize {
    fs::read_dir(p).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { files_below(&e.path()) } else { 1 }).sum()
}

fn media_project(tag: &str) -> (PathBuf, Vec<u8>) {
    let d = project(tag);
    fs::create_dir_all(d.join("assets")).unwrap();
    let data = rnd("fsck media", 9 << 20);
    fs::write(d.join("assets/clip.bin"), &data).unwrap();
    (d, data)
}

fn full_opts(dry: bool, expire: &str, pack: bool) -> GcOpts {
    GcOpts {
        dry_run: dry,
        expire: parse_expire(expire).unwrap(),
        pack,
        prune_revisions: false,
        reflog_expire: Duration::from_secs(90 * 86_400),
    }
}

#[test]
fn fsck_names_missing_and_corrupt_chunks_and_gc_refuses_on_them() {
    let (d, data) = media_project("chunk-damage");
    let rev = commit(&d, "media");
    let digest = rev.files["assets/clip.bin"].clone();
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["summary"]["errors"], 0, "{v:#}");
    assert!(v["stats"]["chunks"].as_u64().unwrap() >= 6, "{v:#}");
    let g = gc(&d, &full_opts(false, "0", false)).unwrap();
    assert_eq!(g["chunks"]["freed"]["chunks"], 0, "the chunks of a tracked file are reachable: {g:#}");
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    // the file comes back byte for byte
    let out = std::env::temp_dir().join(format!("mosio-fsck-chunk-out-{}", std::process::id()));
    let _ = fs::remove_dir_all(&out);
    fs::create_dir_all(&out).unwrap();
    Store::open(&d).unwrap().export_revision(&rev.id, &out).unwrap();
    assert_eq!(fs::read(out.join("assets/clip.bin")).unwrap(), data);
    fs::remove_dir_all(&out).ok();

    let m = Store::open(&d).unwrap().cache().fs_blobs().manifest_of(&digest).unwrap();
    let cid = &m.chunks[1].0;
    let cp = cas(&d).join("chunks").join(&cid[..2]).join(cid);
    let good = fs::read(&cp).unwrap();
    let mut bad = good.clone();
    bad[7] ^= 0xff;
    fs::write(&cp, &bad).unwrap();
    assert_eq!(fsck(&d, true).unwrap()["summary"]["errors"], 0, "--quick does not re-hash");
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"E_FSCK_CHUNK_CORRUPT".to_string()), "{v:#}");
    assert!(!codes(&v).contains(&"E_FSCK_BLOB_CORRUPT".to_string()), "the chunk is named, not the blob: {v:#}");
    fs::remove_file(&cp).unwrap();
    for quick in [true, false] {
        let v = fsck(&d, quick).unwrap();
        assert!(codes(&v).contains(&"E_FSCK_CHUNK_MISSING".to_string()), "{v:#}");
    }
    let err = gc(&d, &full_opts(false, "0", false)).unwrap_err().to_string();
    assert!(err.starts_with("E_GC_DAMAGED"), "{err}");
    fs::write(&cp, &good).unwrap();
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    fs::remove_dir_all(d).ok();
}

#[test]
fn gc_frees_the_chunks_of_an_unreferenced_blob_exactly_as_the_dry_run_says() {
    let (d, _) = media_project("chunk-orphan");
    commit(&d, "media");
    let scratch = std::env::temp_dir().join(format!("mosio-fsck-scratch-{}.bin", std::process::id()));
    fs::write(&scratch, rnd("an unreferenced file", 7 << 20)).unwrap();
    let digest = crate::cache::hash_file(&scratch).unwrap();
    let st = Store::open(&d).unwrap();
    st.cache().put_file_known(&scratch, &digest).unwrap();
    fs::remove_file(&scratch).ok();
    let before = files_below(&cas(&d).join("chunks"));
    age_store(&d, 30);
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"W_FSCK_ORPHAN_BLOB".to_string()), "{v:#}");
    let dry = gc(&d, &full_opts(true, "14d", false)).unwrap();
    let real = gc(&d, &full_opts(false, "14d", false)).unwrap();
    assert!(real["chunks"]["freed"]["chunks"].as_u64().unwrap() >= 5, "{real:#}");
    assert_eq!(dry["chunks"]["would_free"], real["chunks"]["freed"]);
    assert_eq!(dry["would_free"], real["freed"]);
    assert_eq!(real["freed"]["blobs"], 1);
    assert_eq!(files_below(&cas(&d).join("chunks")), before - real["chunks"]["freed"]["chunks"].as_u64().unwrap() as usize);
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["summary"]["errors"], 0, "{v:#}");
    assert!(!codes(&v).iter().any(|c| c.starts_with("W_FSCK_ORPHAN")), "{v:#}");
    fs::remove_dir_all(d).ok();
}

#[test]
fn gc_pack_moves_objects_into_packs_and_rewrites_dead_packs() {
    let (d, data) = media_project("pack");
    let r1 = commit(&d, "one");
    let mut edited = data.clone();
    edited[4 << 20..(4 << 20) + 100_000].copy_from_slice(&rnd("patched", 100_000));
    fs::write(d.join("assets/clip.bin"), &edited).unwrap();
    fs::write(d.join("scenes/a.html"), "<p>two</p>".repeat(500)).unwrap();
    let r2 = commit(&d, "two");
    age_store(&d, 30);
    let dry = gc(&d, &full_opts(true, "14d", true)).unwrap();
    assert!(dry["packs"]["would_pack"]["objects"].as_u64().unwrap() > 8, "{dry:#}");
    assert_eq!(files_below(&cas(&d).join("packs")), 0, "a dry run changes nothing");
    let real = gc(&d, &full_opts(false, "14d", true)).unwrap();
    assert_eq!(real["ok"], true, "{real:#}");
    assert_eq!(dry["packs"]["would_pack"]["objects"], real["packs"]["packed"]["objects"]);
    assert!(real["packs"]["packed"]["packs"].as_u64().unwrap() >= 1);
    assert_eq!(files_below(&cas(&d).join("chunks")), 0, "chunks are packed, not loose");
    for full in [false, true] {
        let v = fsck(&d, !full).unwrap();
        assert_eq!(v["summary"]["errors"], 0, "{v:#}");
        assert!(v["stats"]["packs"].as_u64().unwrap() >= 1);
    }
    // both revisions read back identically from the packs
    for (r, want) in [(&r1, &data), (&r2, &edited)] {
        let out = std::env::temp_dir().join(format!("mosio-fsck-pack-out-{}-{}", std::process::id(), &r.id[..8]));
        let _ = fs::remove_dir_all(&out);
        fs::create_dir_all(&out).unwrap();
        Store::open(&d).unwrap().export_revision(&r.id, &out).unwrap();
        assert_eq!(&fs::read(out.join("assets/clip.bin")).unwrap(), want);
        fs::remove_dir_all(&out).ok();
    }
    let again = gc(&d, &full_opts(false, "14d", true)).unwrap();
    assert_eq!(again["packs"]["packed"]["objects"], 0, "{again:#}");
    // a rollback to the first revision restores the original file from the packs
    revision::guarded(&d, &Base::default(), |st| st.rollback(&r1.id, &Default::default()).map(drop)).unwrap();
    assert_eq!(fs::read(d.join("assets/clip.bin")).unwrap(), data);

    // objects that stop being referenced leave their pack when the pack is old and mostly dead
    let st = Store::open(&d).unwrap();
    let c = st.cache();
    let mut keys = Vec::new();
    for i in 0..6 {
        let b = c.put_bytes(format!("cached segment {i}").repeat(300).as_bytes()).unwrap();
        let k = blake3::hash(format!("key {i}").as_bytes()).to_hex().to_string();
        c.put(&k, &entry(&b, vec![])).unwrap();
        age(&blob(&d, &b), 30);
        keys.push(k);
    }
    let packed = gc(&d, &full_opts(false, "14d", true)).unwrap();
    assert_eq!(packed["packs"]["packed"]["objects"], 6, "{packed:#}");
    for k in &keys {
        age(&d.join(".mosio/cache/ac").join(&k[..2]).join(format!("{k}.json")), 30);
    }
    age_store(&d, 30);
    let dry = gc(&d, &full_opts(true, "14d", false)).unwrap();
    let real = gc(&d, &full_opts(false, "14d", false)).unwrap();
    assert_eq!(real["packs"]["rewritten"]["packs"], 1, "{real:#}");
    assert_eq!(real["packs"]["rewritten"]["records_dropped"], 6);
    assert_eq!(dry["packs"]["would_rewrite"]["freed_bytes"], real["packs"]["rewritten"]["freed_bytes"], "{dry:#} {real:#}");
    assert_eq!(real["cache_entries"]["dropped"], 6);
    let v = fsck(&d, false).unwrap();
    assert_eq!(v["summary"]["errors"], 0, "{v:#}");
    fs::remove_dir_all(d).ok();
}

#[test]
fn fsck_finds_damaged_and_orphan_packs() {
    let (d, _) = media_project("pack-damage");
    commit(&d, "media");
    age_store(&d, 30);
    gc(&d, &full_opts(false, "14d", true)).unwrap();
    let packs: Vec<PathBuf> = fs::read_dir(cas(&d).join("packs"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "pack"))
        .collect();
    assert!(!packs.is_empty());
    let p = &packs[0];
    let good = fs::read(p).unwrap();
    let mut bad = good.clone();
    bad[100] ^= 1;
    fs::write(p, &bad).unwrap();
    assert_eq!(fsck(&d, true).unwrap()["summary"]["errors"], 0, "--quick does not read the pack body");
    let v = fsck(&d, false).unwrap();
    assert!(codes(&v).contains(&"E_FSCK_PACK_CORRUPT".to_string()), "{v:#}");
    fs::write(p, &good[..good.len() - 5]).unwrap();
    let v = fsck(&d, true).unwrap();
    assert!(codes(&v).contains(&"E_FSCK_PACK_CORRUPT".to_string()), "a truncated pack is caught without reading it: {v:#}");
    assert!(gc(&d, &full_opts(false, "14d", false)).unwrap_err().to_string().starts_with("E_GC_DAMAGED"));
    let idx = p.with_extension("idx");
    let idx_bytes = fs::read(&idx).unwrap();
    fs::remove_file(p).unwrap();
    let v = fsck(&d, true).unwrap();
    assert!(codes(&v).contains(&"E_FSCK_PACK_MISSING".to_string()), "{v:#}");
    fs::write(p, &good).unwrap();
    fs::remove_file(&idx).unwrap();
    age(p, 30);
    let v = fsck(&d, true).unwrap();
    assert!(codes(&v).contains(&"W_FSCK_ORPHAN_PACK".to_string()), "{v:#}");
    fs::write(&idx, idx_bytes).unwrap();
    assert_eq!(fsck(&d, false).unwrap()["summary"]["errors"], 0);
    fs::remove_dir_all(d).ok();
}
