//! `mosio gc` under the project lock.

use super::*;

pub(super) fn gc_locked(st: &Store, opts: &GcOpts) -> Result<Value> {
    // structural checks without re-hashing: any error means the store is already damaged
    let sc = scan(st, true, Some(opts.expire), opts.prune_revisions.then_some(opts.reflog_expire))?;
    if sc.f.count(Sev::Error) > 0 {
        bail!(
            "E_GC_DAMAGED: the store has {} error(s), so nothing was swept: {}; run `mosio fsck` and repair it first",
            sc.f.count(Sev::Error),
            sc.f.first_errors(3).join("; ")
        );
    }
    let store = st.cache().blobs();
    let fsb = st.cache().fs_blobs();
    let now = SystemTime::now();
    let old = |m: SystemTime| now.duration_since(m).is_ok_and(|a| a >= opts.expire);
    let referenced = |id: &str| sc.rev_refs.contains(id) || sc.cache_refs.contains(id);
    let (mut keep_young, mut free) = ((0u64, 0u64), Vec::new());
    for b in sc.orphans() {
        if !old(b.modified) {
            keep_young = (keep_young.0 + 1, keep_young.1 + b.size);
        } else if b.loose {
            free.push(b);
        } // a blob that is only in a pack goes when its pack is rewritten
    }
    let reachable_bytes: u64 = sc.blobs.iter().filter(|b| referenced(&b.id)).map(|b| b.size).sum();
    let reachable_blobs = sc.blobs.iter().filter(|b| referenced(&b.id)).count();

    // chunks: live when a blob that stays has them in its manifest (a blob that is also packed stays)
    let removed: BTreeSet<&str> = free.iter().filter(|b| !b.packed).map(|b| b.id.as_str()).collect();
    let live_chunks: BTreeSet<&str> =
        sc.chunk_sets.iter().filter(|(id, _)| !removed.contains(id.as_str())).flat_map(|(_, c)| c.iter().map(String::as_str)).collect();
    let (mut chunk_free, mut chunk_young) = (Vec::new(), (0u64, 0u64));
    for c in sc.chunks.iter().filter(|c| !live_chunks.contains(c.id.as_str())) {
        if !old(c.modified) {
            chunk_young = (chunk_young.0 + 1, chunk_young.1 + c.size);
        } else if c.loose {
            chunk_free.push(c);
        }
    }
    let (chunk_live_n, chunk_live_bytes) =
        sc.chunks.iter().filter(|c| live_chunks.contains(c.id.as_str())).fold((0u64, 0u64), |a, c| (a.0 + 1, a.1 + c.size));

    // packs: an old pack with less than half of its bytes in use is rewritten without the rest
    let keep = |kind: u8, id: &str| if kind == KIND_CHUNK { live_chunks.contains(id) } else { referenced(id) };
    let mut rewrite = Vec::new();
    for pf in fsb.packs() {
        let (mut all, mut live) = (Vec::new(), Vec::new());
        for e in &pf.idx.entries {
            all.push(e.stored);
            if keep(e.kind, &pack::id_hex(&e.id)) {
                live.push(e.stored);
            }
        }
        let weight = |v: &[u64]| v.iter().map(|n| n + 50).sum::<u64>();
        if old(pf.modified) && live.len() < all.len() && weight(&live) * 2 < weight(&all) {
            let (np, ni) = if live.is_empty() { (0, 0) } else { pack::sizes(live.iter().copied()) };
            let idx_len = pack::sizes(all.iter().copied()).1;
            rewrite.push((pf.name.clone(), (pf.size + idx_len).saturating_sub(np + ni), all.len() - live.len()));
        }
    }

    // loose objects worth packing (`--pack`): in use, older than the expiry, small enough
    let mut to_pack: Vec<(u8, String)> = Vec::new();
    let mut pack_bytes = 0u64;
    if opts.pack {
        for b in sc.blobs.iter().filter(|b| b.loose && referenced(&b.id) && old(b.modified) && b.size <= pack::MAX_PACKED_OBJECT) {
            to_pack.push((KIND_BLOB, b.id.clone()));
            pack_bytes += b.size;
        }
        for c in sc
            .chunks
            .iter()
            .filter(|c| c.loose && live_chunks.contains(c.id.as_str()) && old(c.modified) && c.size <= pack::MAX_PACKED_OBJECT)
        {
            to_pack.push((KIND_CHUNK, c.id.clone()));
            pack_bytes += c.size;
        }
    }

    let tmp = store_tmp(st);
    let (mut freed, mut freed_bytes, mut failed) = (0u64, 0u64, Vec::<Value>::new());
    let (mut chunks_freed, mut chunks_freed_bytes) = (0u64, 0u64);
    let (mut dropped, mut dropped_bytes) = (0u64, 0u64);
    let (mut tmp_done, mut tmp_bytes) = (0u64, 0u64);
    let (mut rewritten, mut records_dropped, mut pack_freed) = (0u64, 0u64, 0u64);
    let (mut packed_objects, mut packed_packs, mut packed_bytes) = (0u64, 0u64, 0u64);
    let empty = Prune::default();
    let prune = sc.prune.as_ref().unwrap_or(&empty);
    let (mut recs_done, mut lines_done) = (0u64, 0u64);
    if opts.dry_run {
        recs_done = prune.records.len() as u64;
        lines_done = prune.reflogs.iter().map(|r| r.2 as u64).sum::<u64>() + prune.dropped_logs.len() as u64;
        freed = free.len() as u64;
        freed_bytes = free.iter().map(|b| b.size).sum();
        chunks_freed = chunk_free.len() as u64;
        chunks_freed_bytes = chunk_free.iter().map(|c| c.size).sum();
        dropped = sc.expired_entries.len() as u64;
        dropped_bytes = sc.expired_entries.iter().map(|e| e.size).sum();
        tmp_done = tmp.len() as u64;
        tmp_bytes = tmp.iter().map(|t| t.1).sum();
        rewritten = rewrite.len() as u64;
        records_dropped = rewrite.iter().map(|r| r.2 as u64).sum();
        pack_freed = rewrite.iter().map(|r| r.1).sum();
        packed_objects = to_pack.len() as u64;
        packed_bytes = pack_bytes;
    } else {
        // records and expired reflog lines first: they are what kept their blobs alive in the eyes of the next scan
        let root = crate::safefs::Root::open(st.dir())?;
        for id in &prune.records {
            match root.remove_file(Path::new(&format!(".mosio/revs/{id}.json"))) {
                Ok(()) => recs_done += 1,
                Err(err) => failed.push(json!({ "revision": id, "error": format!("{err:#}") })),
            }
        }
        for (rel, kept, dropped) in &prune.reflogs {
            let mut text = kept.join("\n");
            text.push('\n');
            match revision::atomic_write(st.dir(), &st.dir().join(rel), text.as_bytes()) {
                Ok(()) => lines_done += *dropped as u64,
                Err(err) => failed.push(json!({ "reflog": rel, "error": format!("{err:#}") })),
            }
        }
        for rel in &prune.dropped_logs {
            match root.remove_file(Path::new(rel)) {
                Ok(()) => lines_done += 1,
                Err(err) => failed.push(json!({ "reflog": rel, "error": format!("{err:#}") })),
            }
        }
        // entries first: they are what kept their blobs alive in the eyes of the next scan
        for e in &sc.expired_entries {
            match st.cache().remove_entry(&e.key) {
                Ok(()) => {
                    dropped += 1;
                    dropped_bytes += e.size;
                }
                Err(err) => failed.push(json!({ "entry": e.key, "error": format!("{err:#}") })),
            }
        }
        for b in &free {
            // a writer without the lock may have reused the blob since the scan: look at it again
            if !store.has(&b.id).unwrap_or(false) {
                continue; // already gone
            }
            if store.stat(&b.id).is_ok_and(|m| !old(m.modified)) {
                keep_young = (keep_young.0 + 1, keep_young.1 + b.size);
                continue;
            }
            match store.delete(&b.id) {
                Ok(()) => {
                    freed += 1;
                    freed_bytes += b.size;
                }
                Err(err) => failed.push(json!({ "blob": b.id, "error": err.to_string() })),
            }
        }
        // chunks after the blobs that listed them: a manifest is never left without its chunks
        for c in &chunk_free {
            match fsb.chunk_modified(&c.id) {
                None => continue,
                Some(m) if !old(m) => {
                    chunk_young = (chunk_young.0 + 1, chunk_young.1 + c.size);
                    continue;
                }
                Some(_) => {}
            }
            match fsb.delete_chunk(&c.id) {
                Ok(()) => {
                    chunks_freed += 1;
                    chunks_freed_bytes += c.size;
                }
                Err(err) => failed.push(json!({ "chunk": c.id, "error": err.to_string() })),
            }
        }
        for (p, n) in &tmp {
            if std::fs::remove_file(p).is_ok() {
                tmp_done += 1;
                tmp_bytes += n;
            }
        }
        for (name, _, _) in &rewrite {
            match fsb.rewrite_pack(name, &keep) {
                Ok(r) => {
                    rewritten += 1;
                    records_dropped += r.dropped as u64;
                    pack_freed += r.old_bytes.saturating_sub(r.new_bytes);
                }
                Err(err) => failed.push(json!({ "pack": name, "error": err.to_string() })),
            }
        }
        if !to_pack.is_empty() {
            match fsb.pack_loose(&to_pack) {
                Ok(o) => {
                    packed_objects = o.objects as u64;
                    packed_packs = o.packs.len() as u64;
                    packed_bytes = o.bytes;
                }
                Err(err) => failed.push(json!({ "pack": "new", "error": err.to_string() })),
            }
        }
    }
    let (free_key, drop_key) = if opts.dry_run { ("would_free", "would_drop") } else { ("freed", "dropped") };
    let mut out = json!({
        "ok": failed.is_empty(),
        "schema": "mosio.gc/1",
        "dry_run": opts.dry_run,
        "expire_secs": opts.expire.as_secs(),
        "reachable": { "blobs": reachable_blobs, "bytes": reachable_bytes },
        "kept_young": { "blobs": keep_young.0, "bytes": keep_young.1 },
        "stale_tmp": { "files": tmp_done, "bytes": tmp_bytes },
        "failed": failed,
        "next": if opts.dry_run { "mosio gc frees it" } else { "mosio fsck" },
    });
    out[free_key] = json!({ "blobs": freed, "bytes": freed_bytes });
    out["revisions"] = json!({ "kept": sc.revisions - prune.records.len() });
    out["revisions"][if opts.dry_run { "would_prune" } else { "pruned" }] = json!(recs_done);
    out["reflog"] = json!({});
    out["reflog"][if opts.dry_run { "would_drop" } else { "dropped" }] = json!(lines_done);
    out["cache_entries"] = json!({ "kept": sc.cache_entries - sc.expired_entries.len(), "dropped_bytes": dropped_bytes });
    out["cache_entries"][drop_key] = json!(dropped);
    out["chunks"] = json!({
        "reachable": { "chunks": chunk_live_n, "bytes": chunk_live_bytes },
        "kept_young": { "chunks": chunk_young.0, "bytes": chunk_young.1 },
    });
    out["chunks"][free_key] = json!({ "chunks": chunks_freed, "bytes": chunks_freed_bytes });
    let (rw_key, pk_key) = if opts.dry_run { ("would_rewrite", "would_pack") } else { ("rewritten", "packed") };
    out["packs"] = json!({ "count": sc.packs.packs, "bytes": sc.packs.bytes });
    out["packs"][rw_key] = json!({ "packs": rewritten, "records_dropped": records_dropped, "freed_bytes": pack_freed });
    out["packs"][pk_key] = json!({ "objects": packed_objects, "packs": packed_packs, "bytes": packed_bytes });
    Ok(out)
}
