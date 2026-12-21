//! The fsck scan: every store checked, in order, into one `Scan`.

use super::*;

pub(super) fn scan(st: &Store, quick: bool, expire: Option<Duration>, prune: Option<Duration>) -> Result<Scan> {
    let dir = st.dir();
    let store = st.cache().blobs();
    let mut f = Findings::default();

    if revision::read_small(dir, ".mosio/revs/MIGRATING", 64).is_some() {
        f.add(
            Sev::Error,
            "E_FSCK_MIGRATION",
            None,
            "a revision-store migration was interrupted (.mosio/revs/MIGRATING exists)".into(),
            "run any mosio command that writes (for example `mosio commit`) to finish the migration, then run fsck again",
        );
    }

    let (recs, uses) = revision_records(st, &mut f);

    // ---- refs: HEAD, takes, tags
    let head_state = st.current_head();
    let head = st.head();
    match &head_state {
        Head::Invalid(t) => f.add(
            Sev::Error,
            "E_FSCK_HEAD",
            None,
            format!(".mosio/HEAD holds {t:?}, which is neither `ref: refs/heads/NAME` nor a revision id"),
            "write `ref: refs/heads/main` into .mosio/HEAD (`mosio take list` shows the takes)",
        ),
        Head::Detached(h) if !recs.contains_key(h) => f.add(
            Sev::Error,
            "E_FSCK_HEAD",
            Some(h),
            format!("HEAD names revision {h}, which has no record"),
            "restore the record, or point .mosio/HEAD at an existing take",
        ),
        Head::Branch(_) | Head::Unset | Head::Detached(_) if head.is_none() && !recs.is_empty() => f.add(
            Sev::Warning,
            "W_FSCK_NO_HEAD",
            None,
            format!("{} revision record(s) exist but HEAD names no revision", recs.len()),
            "the next `mosio commit` starts a new history; write a revision id into the take's ref (.mosio/refs/heads/NAME) to keep the old one",
        ),
        _ => {}
    }
    let mut ref_tips: BTreeMap<String, String> = BTreeMap::new(); // "heads/x" -> tip
    for kind in ["heads", "tags"] {
        for name in refs::raw_ref_names(dir, kind) {
            let object = format!("{kind}/{name}");
            if name.starts_with(".tmp") {
                continue; // a writer killed between its temp file and the rename; the next locked write sweeps it
            }
            if refs::check_ref_name(&name).is_err() {
                f.add(
                    Sev::Error,
                    "E_FSCK_REF",
                    Some(&object),
                    format!(".mosio/refs/{object} is not a valid take or tag name"),
                    "rename or remove the file",
                );
                continue;
            }
            let Some(tip) = refs::read_ref(dir, kind, &name) else {
                f.add(
                    Sev::Error,
                    "E_FSCK_REF",
                    Some(&object),
                    format!(".mosio/refs/{object} does not hold a revision id"),
                    "write the id of an existing revision into it, or remove the file",
                );
                continue;
            };
            if !recs.contains_key(&tip) {
                f.add(
                    Sev::Error,
                    "E_FSCK_REF",
                    Some(&object),
                    format!(".mosio/refs/{object} names revision {tip}, which has no record"),
                    "restore the record, or point the ref at an existing revision",
                );
            }
            ref_tips.insert(object, tip);
        }
    }
    let tags = ref_tips.keys().filter(|k| k.starts_with("tags/")).count();
    // reachability from the takes, tags and HEAD
    let mut roots: Vec<String> = ref_tips.values().cloned().collect();
    roots.extend(head.clone());
    roots.extend(crate::sync::remote_tips(dir));
    let mut seen = BTreeSet::new();
    let mut stack = roots.clone();
    while let Some(c) = stack.pop() {
        if seen.insert(c.clone())
            && let Some(r) = recs.get(&c)
        {
            stack.extend(r.parents.iter().cloned());
        }
    }
    if !roots.is_empty() {
        for id in recs.keys().filter(|i| !seen.contains(*i)) {
            f.add(
                Sev::Warning,
                "W_FSCK_DANGLING_REVISION",
                Some(id),
                format!("revision {id} is not reached by any take, tag or HEAD (left by an interrupted commit or a dropped take); its blobs are kept"),
                "harmless; `mosio rollback` can still restore it, and `mosio gc --prune-revisions` removes it once it is old",
            );
        }
    }
    // the reflogs: every line parses and names a revision that has a record; every take's tip has a line
    let mut logged = BTreeSet::new();
    let mut live_logs: Vec<(String, Vec<ReflogEntry>)> = Vec::new();
    for (object, tip) in ref_tips.iter().filter(|(o, _)| o.starts_with("heads/")) {
        let name = &object["heads/".len()..];
        let rel = refs::branch_log_rel(name);
        let text = revision::read_small(dir, &rel, MAX_REVISION_BYTES).map(|b| String::from_utf8_lossy(&b).into_owned());
        let mut entries = Vec::new();
        for (n, line) in text.as_deref().unwrap_or("").lines().enumerate() {
            match serde_json::from_str::<ReflogEntry>(line) {
                Ok(e) => entries.push(e),
                Err(_) => f.add(
                    Sev::Error,
                    "E_FSCK_LOG",
                    None,
                    format!("{rel} line {} is not a reflog entry", n + 1),
                    "remove the damaged line; the revision records are the history, the reflog is its journal",
                ),
            }
        }
        for e in &entries {
            logged.insert(e.new.clone());
            if !recs.contains_key(&e.new) {
                f.add(
                    Sev::Error,
                    "E_FSCK_LOG",
                    Some(&e.new),
                    format!("{rel} names revision {}, which has no record", e.new),
                    "restore the record from a backup, or remove the line",
                );
            }
        }
        if !entries.iter().any(|e| &e.new == tip) {
            f.add(
                Sev::Error,
                "E_FSCK_LOG",
                Some(tip),
                format!("the tip {tip} of take {name} has no line in {rel}"),
                "append the revision's reflog line, or point the take at a logged revision",
            );
        }
        live_logs.push((rel, entries));
    }
    if let Some(h) = &head
        && matches!(head_state, Head::Detached(_))
    {
        for e in refs::read_reflog(dir, &refs::log_rel(&head_state)) {
            logged.insert(e.new);
        }
        if !logged.contains(h) {
            f.add(
                Sev::Error,
                "E_FSCK_LOG",
                Some(h),
                format!("HEAD {h} has no line in any reflog"),
                "append the revision's reflog line, or point HEAD at a take",
            );
        }
    }
    // take records
    let mut takes = 0usize;
    for n in crate::safefs::Root::open(dir).and_then(|r| r.list(Path::new(".mosio/takes"))).unwrap_or_default() {
        let Some(name) = n.strip_suffix(".json") else { continue };
        takes += 1;
        match refs::read_take(dir, name) {
            None => f.add(
                Sev::Warning,
                "W_FSCK_TAKE",
                Some(name),
                format!(".mosio/takes/{n} is not a readable take record"),
                "harmless (the ref is the truth); delete the file or restore it from a backup",
            ),
            Some(m) if m.state == "open" && !ref_tips.contains_key(&format!("heads/{name}")) => f.add(
                Sev::Warning,
                "W_FSCK_TAKE",
                Some(name),
                format!("take {name} is open but has no ref"),
                "harmless; delete .mosio/takes/NAME.json or recreate the take",
            ),
            Some(_) => {}
        }
    }
    // old ids still resolve
    for (old, new) in st.id_map().unwrap_or_default() {
        if !recs.contains_key(&new) {
            f.add(
                Sev::Warning,
                "W_FSCK_IDMAP",
                Some(&old),
                format!(".mosio/revs/id-map.json maps {old} to {new}, which has no record"),
                "harmless unless something still names the old id",
            );
        }
    }

    // ---- what `gc --prune-revisions` would remove
    let mut pruned: Option<Prune> = None;
    let mut keep: BTreeSet<String> = recs.keys().cloned().collect();
    if let Some(reflog_expire) = prune {
        let now = SystemTime::now();
        let cutoff = refs::now_secs().saturating_sub(reflog_expire.as_secs());
        let grace = expire.unwrap_or(Duration::ZERO);
        let mut roots: BTreeSet<String> = ref_tips.values().cloned().collect();
        roots.extend(head.clone());
        roots.extend(crate::sync::remote_tips(dir));
        let mut p = Prune::default();
        let mut logs = live_logs.clone();
        let dropped_dir: Vec<String> =
            crate::safefs::Root::open(dir).and_then(|r| r.list(Path::new(".mosio/logs/dropped"))).unwrap_or_default();
        for n in dropped_dir.iter().filter(|n| n.ends_with(".jsonl")) {
            let rel = format!(".mosio/logs/dropped/{n}");
            let entries = refs::read_reflog(dir, &rel);
            if entries.iter().all(|e| e.at < cutoff) {
                p.dropped_logs.push(rel);
            } else {
                logs.push((rel, entries));
            }
        }
        for (_, entries) in &logs {
            for e in entries.iter().filter(|e| e.at >= cutoff) {
                roots.extend(e.old.iter().cloned());
                roots.insert(e.new.clone());
            }
        }
        for id in recs.keys() {
            let young = std::fs::metadata(dir.join(format!(".mosio/revs/{id}.json")))
                .and_then(|m| m.modified())
                .is_ok_and(|m| now.duration_since(m).map_or(true, |a| a < grace));
            if young {
                roots.insert(id.clone());
            }
        }
        // no root at all means a store we do not understand: prune nothing
        if !roots.is_empty() && !matches!(head_state, Head::Invalid(_)) {
            keep.clear();
            let mut stack: Vec<String> = roots.into_iter().collect();
            while let Some(c) = stack.pop() {
                if let Some(r) = recs.get(&c)
                    && keep.insert(c.clone())
                {
                    stack.extend(r.parents.iter().cloned());
                }
            }
            p.records = recs.keys().filter(|i| !keep.contains(*i)).cloned().collect();
            // reflog lines past the expiry go, except the line that explains each take's tip
            for (rel, entries) in &logs {
                if !rel.starts_with(".mosio/logs/refs/heads/") {
                    continue;
                }
                let name = rel.trim_start_matches(".mosio/logs/refs/heads/").trim_end_matches(".jsonl");
                let tip = ref_tips.get(&format!("heads/{name}"));
                let tip_line = tip.and_then(|t| entries.iter().rposition(|e| &e.new == t));
                let kept: Vec<String> = entries
                    .iter()
                    .enumerate()
                    .filter(|(i, e)| e.at >= cutoff || Some(*i) == tip_line)
                    .filter_map(|(_, e)| serde_json::to_string(e).ok())
                    .collect();
                if kept.len() < entries.len() {
                    let dropped = entries.len() - kept.len();
                    p.reflogs.push((rel.clone(), kept, dropped));
                }
            }
            pruned = Some(p);
        } else {
            pruned = Some(p);
        }
    }
    let kept_blobs: BTreeSet<String> = recs.iter().filter(|(i, _)| keep.contains(*i)).flat_map(|(_, r)| r.blobs.iter().cloned()).collect();

    // ---- blobs
    let blobs = store.list()?;
    let fsb = st.cache().fs_blobs();
    let chunks = fsb.list_chunks()?;
    let mut chunk_sets: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for b in blobs.iter().filter(|b| b.kind == BlobKind::Chunked) {
        if let Some(m) = fsb.manifest_of(&b.id) {
            chunk_sets.insert(b.id.clone(), m.chunks.into_iter().map(|c| c.0).collect());
        }
    }
    let present: BTreeSet<&str> = blobs.iter().map(|b| b.id.as_str()).collect();
    let health = if quick { BTreeMap::new() } else { blob_health(st, &blobs) };
    let rev_refs: BTreeSet<String> = kept_blobs;
    let lazy = crate::sync::lazy_marker(dir).is_some();
    for (d, (rev, path, n)) in &uses {
        let defects = if present.contains(d.as_str()) && chunk_sets.contains_key(d) && (quick || health.get(d) == Some(&Health::Corrupt)) {
            fsb.chunk_defects(d, !quick)
        } else {
            vec![]
        };
        if !present.contains(d.as_str()) && lazy {
            f.add(
                Sev::Info,
                "I_FSCK_BLOB_LAZY",
                Some(d),
                format!("blob {d} (revision {rev}, {path}) is not downloaded: this project was cloned with --lazy-media"),
                "it is fetched when a render, checkout or export reads it; `mosio fetch` never needs it",
            );
        } else if !present.contains(d.as_str()) {
            f.add(
                Sev::Error,
                "E_FSCK_BLOB_MISSING",
                Some(d),
                format!("blob {d} is missing; revision {rev} needs it for {path} (and {} other use(s))", n - 1),
                "restore .mosio/cache/cas from a backup; if the file still exists in the working tree, `mosio commit` stores it again",
            );
        } else if !defects.is_empty() {
            for (code, what, word) in [("E_FSCK_CHUNK_MISSING", true, "missing"), ("E_FSCK_CHUNK_CORRUPT", false, "corrupt")] {
                let ids: Vec<&str> = defects
                    .iter()
                    .filter_map(|x| match x {
                        ChunkDefect::Missing(c) if what => Some(c.as_str()),
                        ChunkDefect::Corrupt(c) if !what => Some(c.as_str()),
                        _ => None,
                    })
                    .collect();
                if !ids.is_empty() {
                    f.add(
                        Sev::Error,
                        code,
                        Some(d),
                        format!(
                            "blob {d} is chunked and {} of its chunk(s) are {word} ({}); revision {rev} needs it for {path} (and {} other use(s))",
                            ids.len(),
                            ids.iter().take(3).map(|c| &c[..12]).collect::<Vec<_>>().join(", "),
                            n - 1
                        ),
                        "restore .mosio/cache/cas from a backup; if the file still exists in the working tree, `mosio commit` stores it again",
                    );
                }
            }
        } else if quick && blobs.iter().any(|b| &b.id == d && b.kind == BlobKind::Chunked) && !chunk_sets.contains_key(d) {
            f.add(
                Sev::Error,
                "E_FSCK_BLOB_CORRUPT",
                Some(d),
                format!("blob {d} is chunked but its chunk manifest is unreadable; revision {rev} needs it for {path}"),
                "restore .mosio/cache/cas from a backup; if the file still exists in the working tree, `mosio commit` stores it again",
            );
        } else if health.get(d) == Some(&Health::Corrupt) {
            f.add(
                Sev::Error,
                "E_FSCK_BLOB_CORRUPT",
                Some(d),
                format!("blob {d} does not hash to its name; revision {rev} needs it for {path} (and {} other use(s))", n - 1),
                "delete the blob file, then restore it from a backup; if the file still exists in the working tree, `mosio commit` stores it again",
            );
        }
    }

    // ---- action cache
    let cache = st.cache();
    let current = if expire.is_some() { current_render_keys(dir) } else { BTreeSet::new() };
    let now = SystemTime::now();
    let mut cache_refs = BTreeSet::new();
    let mut expired_entries = Vec::new();
    let entries = cache.list_entries();
    for ef in &entries {
        let Some(e) = cache.read_entry(&ef.key) else {
            f.add(
                Sev::Warning,
                "W_FSCK_CACHE_ENTRY",
                Some(&ef.key),
                format!("cache entry {} is not readable", ef.key),
                "harmless (it is a miss); delete .mosio/cache/ac/ to drop the cache",
            );
            continue;
        };
        if e.schema != KEY_SCHEMA {
            continue; // written by another engine generation: never served, so it keeps nothing alive
        }
        if let Some(x) = expire {
            let young = now.duration_since(ef.modified).map_or(true, |a| a < x);
            if !young && !current.contains(&ef.key) {
                expired_entries.push(EntryFile { key: ef.key.clone(), modified: ef.modified, size: ef.size });
                continue;
            }
        }
        let mut named: Vec<&String> = std::iter::once(&e.blob).chain(&e.head).chain(&e.tail).collect();
        let nested = scene_manifest(st, &e);
        named.extend(nested.iter());
        let mut bad = Vec::new();
        for d in named {
            if !is_digest(d) {
                continue;
            }
            cache_refs.insert(d.clone());
            if !present.contains(d.as_str()) {
                bad.push(format!("{d} missing"));
            } else if health.get(d) == Some(&Health::Corrupt) {
                bad.push(format!("{d} corrupt"));
            }
        }
        if !bad.is_empty() {
            bad.truncate(3);
            f.add(
                Sev::Warning,
                "W_FSCK_CACHE_BLOB",
                Some(&ef.key),
                format!(
                    "cache entry {} refers to blob(s) that are unusable ({}); it is a miss and will be re-rendered",
                    ef.key,
                    bad.join(", ")
                ),
                "harmless; `mosio render` recomputes it. Nothing to repair",
            );
        }
    }

    // ---- orphans and leftovers
    let packs = fsb.check_packs(!quick);
    let mut sc = Scan {
        f,
        revisions: recs.len(),
        head,
        blobs,
        chunks,
        chunk_sets,
        packs,
        rev_refs,
        cache_refs,
        cache_entries: entries.len(),
        takes,
        tags,
        prune: pruned,
        expired_entries,
        hashed: !quick,
    };
    let orphans: Vec<(String, u64, bool)> =
        sc.orphans().map(|b| (b.id.clone(), b.size, health.get(&b.id) == Some(&Health::Corrupt))).collect();
    for (id, size, corrupt) in orphans {
        if corrupt {
            sc.f.add(
                Sev::Warning,
                "W_FSCK_ORPHAN_CORRUPT",
                Some(&id),
                format!("blob {id} ({size} bytes) is corrupt and nothing refers to it"),
                "`mosio gc` removes it once it is older than the expiry",
            );
        } else {
            sc.f.add(
                Sev::Warning,
                "W_FSCK_ORPHAN_BLOB",
                Some(&id),
                format!("blob {id} ({size} bytes) is not used by any revision or cache entry"),
                "`mosio gc --dry-run` shows what would be freed; `mosio gc` frees it",
            );
        }
    }
    for (name, why) in std::mem::take(&mut sc.packs.corrupt) {
        sc.f.add(
            Sev::Error,
            "E_FSCK_PACK_CORRUPT",
            Some(&name),
            format!("pack {name} does not verify: {why}"),
            "delete the pack's .pack and .idx files and restore the objects from a backup; objects still loose or in the working tree are stored again by `mosio commit`",
        );
    }
    for name in std::mem::take(&mut sc.packs.missing) {
        sc.f.add(
            Sev::Error,
            "E_FSCK_PACK_MISSING",
            Some(&name),
            format!("pack index pack-{name}.idx has no pack file"),
            "restore the .pack file from a backup, or delete the .idx and restore the objects it listed",
        );
    }
    for (p, n, _) in &sc.packs.orphans {
        sc.f.add(
            Sev::Warning,
            "W_FSCK_ORPHAN_PACK",
            Some(&p.display().to_string()),
            format!("{} ({n} bytes) is a pack file without an index (an interrupted `gc --pack`)", p.display()),
            "`mosio gc` removes it once it is older than the expiry",
        );
    }
    let used_chunks: BTreeSet<&String> = sc.chunk_sets.values().flatten().collect();
    let orphan_chunks: Vec<(String, u64)> =
        sc.chunks.iter().filter(|c| !used_chunks.contains(&c.id)).map(|c| (c.id.clone(), c.size)).collect();
    for (id, size) in orphan_chunks {
        sc.f.add(
            Sev::Warning,
            "W_FSCK_ORPHAN_CHUNK",
            Some(&id),
            format!("chunk {id} ({size} bytes) belongs to no stored blob"),
            "`mosio gc` removes it once it is older than the expiry",
        );
    }
    let tmp = store_tmp(st);
    if !tmp.is_empty() {
        sc.f.add(
            Sev::Info,
            "I_FSCK_STALE_TMP",
            None,
            format!(
                "{} leftover temp file(s) ({} bytes) from writers that died, in .mosio/cache/cas",
                tmp.len(),
                tmp.iter().map(|t| t.1).sum::<u64>()
            ),
            "`mosio gc` removes them",
        );
    }

    // ---- the stat index (`.mosio/index.json`)
    check_index(st, quick, &mut sc.f);
    Ok(sc)
}
