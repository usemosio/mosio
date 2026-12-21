//! Store temp files, the stat index check, and the JSON and text reports of fsck and gc.

use super::*;

pub(super) fn store_tmp(st: &Store) -> Vec<(std::path::PathBuf, u64)> {
    st.cache().fs_blobs().stale_tmp(STALE_TMP)
}

/// The frames a scene-run entry lists: its blob is a JSON array of digests (other entries' blobs are media files).
pub(super) fn scene_manifest(st: &Store, e: &Entry) -> Vec<String> {
    let store = st.cache().blobs();
    if !is_digest(&e.blob) || store.size(&e.blob).map_or(true, |n| n > MAX_MANIFEST) {
        return vec![];
    }
    let Ok(bytes) = store.get(&e.blob) else { return vec![] };
    if bytes.first() != Some(&b'[') {
        return vec![];
    }
    serde_json::from_slice::<Vec<String>>(&bytes).map(|v| v.into_iter().filter(|d| is_digest(d)).collect()).unwrap_or_default()
}

/// The stat cache is only an accelerator, so problems here are warnings: it is rebuilt by deleting it.
pub(super) fn check_index(st: &Store, quick: bool, f: &mut Findings) {
    use revision::{Index, stat_entry};
    let dir = st.dir();
    let Some(bytes) = revision::read_small(dir, ".mosio/index.json", MAX_REVISION_BYTES) else { return };
    let fix = "delete .mosio/index.json; the next command rebuilds it";
    let Ok(ix) = serde_json::from_slice::<Index>(&bytes) else {
        f.add(Sev::Warning, "W_FSCK_INDEX", None, ".mosio/index.json is not a valid stat cache".into(), fix);
        return;
    };
    let mut stale = 0usize;
    for (path, e) in &ix.entries {
        if !is_digest(&e.digest) || check_revision_path(path).is_err() {
            f.add(Sev::Warning, "W_FSCK_INDEX", Some(path), format!("stat cache entry for {path:?} is malformed"), fix);
            continue;
        }
        let Ok(now) = stat_entry(&dir.join(path)) else {
            stale += 1;
            continue;
        };
        // an entry the next commit would trust must still give the file's real digest (re-hashes the file)
        let trusted = now.dev == e.dev
            && now.ino == e.ino
            && now.size == e.size
            && now.mtime_ns == e.mtime_ns
            && now.ctime_ns == e.ctime_ns
            && !e.racy;
        if !quick && trusted && crate::cache::hash_file(&dir.join(path)).ok().as_deref() != Some(e.digest.as_str()) {
            f.add(
                Sev::Warning,
                "W_FSCK_INDEX",
                Some(path),
                format!("stat cache says {path:?} hashes to {}, but its bytes differ although size and times match", e.digest),
                fix,
            );
        }
    }
    if stale > 0 {
        f.add(
            Sev::Info,
            "I_FSCK_INDEX_STALE",
            None,
            format!("stat cache has {stale} entr{} for files that no longer exist", if stale == 1 { "y" } else { "ies" }),
            "harmless; the next command drops them",
        );
    }
}

pub(super) fn report(sc: &Scan) -> Value {
    let (ob, ou) = sc.orphans().fold((0u64, 0u64), |a, b| (a.0 + 1, a.1 + b.size));
    let findings: Vec<Value> = {
        let mut l: Vec<&Finding> = sc.f.list.iter().collect();
        l.sort_by_key(|f| f.sev);
        l.iter()
            .map(|f| json!({ "severity": f.sev.name(), "code": f.code, "object": f.object, "message": f.message, "fix": f.fix }))
            .collect()
    };
    let totals: BTreeMap<&str, Value> =
        sc.f.totals
            .iter()
            .map(|(c, (s, n))| (*c, json!({ "severity": s.name(), "count": n, "listed": (*n).min(PER_CODE_LIMIT) })))
            .collect();
    let errors = sc.f.count(Sev::Error);
    json!({
        "ok": errors == 0,
        "schema": SCHEMA,
        "summary": { "errors": errors, "warnings": sc.f.count(Sev::Warning), "info": sc.f.count(Sev::Info) },
        "findings": findings,
        "totals": totals,
        "stats": {
            "revisions": sc.revisions, "head": sc.head, "takes": sc.takes, "tags": sc.tags,
            "blobs": sc.blobs.len(), "blob_bytes": sc.blobs.iter().map(|b| b.size).sum::<u64>(),
            "chunks": sc.chunks.len(), "chunk_bytes": sc.chunks.iter().map(|b| b.size).sum::<u64>(),
            "packs": sc.packs.packs, "pack_bytes": sc.packs.bytes,
            "referenced_by_revisions": sc.rev_refs.len(), "orphan_blobs": ob, "orphan_bytes": ou,
            "cache_entries": sc.cache_entries,
            "blobs_hashed": sc.hashed,
        },
    })
}

/// The text a person reads (`--json` prints the document instead).
pub fn fsck_text(v: &Value) -> String {
    let mut out = String::new();
    for f in v["findings"].as_array().into_iter().flatten() {
        out.push_str(&format!(
            "{:7} {}: {}\n        fix: {}\n",
            f["severity"].as_str().unwrap_or(""),
            f["code"].as_str().unwrap_or(""),
            f["message"].as_str().unwrap_or(""),
            f["fix"].as_str().unwrap_or("")
        ));
    }
    for (c, t) in v["totals"].as_object().into_iter().flatten() {
        let (n, l) = (t["count"].as_u64().unwrap_or(0), t["listed"].as_u64().unwrap_or(0));
        if n > l {
            out.push_str(&format!("        ({} more {c} finding(s) not listed; use --json for counts)\n", n - l));
        }
    }
    let sm = &v["summary"];
    let st = &v["stats"];
    out.push_str(&format!(
        "{}: {} error(s), {} warning(s), {} info; {} revision(s), {} blob(s), {} orphan blob(s) ({} bytes)\n",
        if v["ok"].as_bool() == Some(true) { "fsck ok" } else { "fsck FAILED" },
        sm["errors"],
        sm["warnings"],
        sm["info"],
        st["revisions"],
        st["blobs"],
        st["orphan_blobs"],
        st["orphan_bytes"]
    ));
    out
}

pub fn gc_text(v: &Value) -> String {
    let dry = v["dry_run"] == true;
    let (free_key, drop_key) = if dry { ("would_free", "would_drop") } else { ("freed", "dropped") };
    format!(
        "{}: {} blob(s), {} bytes {}; {} unreachable blob(s) kept as younger than {}s; {} cache entr(ies) {}; {} leftover temp file(s) {}\nreachable: {} blob(s), {} bytes\n",
        if dry { "gc dry run" } else { "gc" },
        v[free_key]["blobs"],
        v[free_key]["bytes"],
        if dry { "would be freed" } else { "freed" },
        v["kept_young"]["blobs"],
        v["expire_secs"],
        v["cache_entries"][drop_key],
        if dry { "would be dropped" } else { "dropped" },
        v["stale_tmp"]["files"],
        if dry { "would be removed" } else { "removed" },
        v["reachable"]["blobs"],
        v["reachable"]["bytes"],
    ) + &extra_text(v)
}

/// The chunk and pack lines of the gc report (only when there is something to say).
pub(super) fn extra_text(v: &Value) -> String {
    let dry = v["dry_run"] == true;
    let (free_key, rw_key, pk_key) = if dry { ("would_free", "would_rewrite", "would_pack") } else { ("freed", "rewritten", "packed") };
    let mut out = String::new();
    let c = &v["chunks"];
    if c[free_key]["chunks"].as_u64().unwrap_or(0) > 0 || c["reachable"]["chunks"].as_u64().unwrap_or(0) > 0 {
        out.push_str(&format!(
            "chunks: {} {} ({} bytes {}); {} in use ({} bytes)\n",
            c[free_key]["chunks"],
            if dry { "would be freed" } else { "freed" },
            c[free_key]["bytes"],
            if dry { "would be reclaimed" } else { "reclaimed" },
            c["reachable"]["chunks"],
            c["reachable"]["bytes"]
        ));
    }
    let p = &v["packs"];
    if p["count"].as_u64().unwrap_or(0) > 0 || p[pk_key]["objects"].as_u64().unwrap_or(0) > 0 {
        out.push_str(&format!(
            "packs: {} on disk ({} bytes); {} {} rewritten dropping {} record(s) ({} bytes); {} object(s) {} packed ({} bytes)\n",
            p["count"],
            p["bytes"],
            p[rw_key]["packs"],
            if dry { "would be" } else { "" },
            p[rw_key]["records_dropped"],
            p[rw_key]["freed_bytes"],
            p[pk_key]["objects"],
            if dry { "would be" } else { "" },
            p[pk_key]["bytes"]
        ));
    }
    out
}
