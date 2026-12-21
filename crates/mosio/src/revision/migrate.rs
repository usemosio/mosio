//! Migrating a store written before C-04 v2, and quarantining records that cannot be read.

use super::*;

/// Marks `.mosio/revs` as holding `mosio.revision/1` records (absent in a store written before C-04 v2).
pub(crate) const REVS_FORMAT: &str = ".mosio/revs/FORMAT";
pub(crate) const ID_MAP: &str = ".mosio/revs/id-map.json";
pub(crate) const IDEMPOTENCY: &str = ".mosio/idempotency.json";
pub const PENDING_OPS: &str = ".mosio/pending-ops.jsonl";

pub(crate) fn read_small(dir: &Path, rel: &str, max: u64) -> Option<Vec<u8>> {
    crate::safefs::Root::open(dir).ok()?.read(Path::new(rel), max).ok().flatten()
}

pub(super) const MIGRATING: &str = ".mosio/revs/MIGRATING";
use crate::migrate2::MIGRATING_V2;
pub(super) const LEGACY_LOG: &str = ".mosio/log.legacy.jsonl";
pub(super) const LEGACY_HEAD: &str = ".mosio/HEAD.legacy";

/// Whether the store still needs (or is in the middle of) the C-04 v2 migration.
pub(super) fn needs_migration(dir: &Path) -> bool {
    read_small(dir, REVS_FORMAT, 64).as_deref() != Some(REVISION_SCHEMA.as_bytes())
        || read_small(dir, MIGRATING, 64).is_some()
        || read_small(dir, MIGRATING_V2, 64).is_some()
}

/// One-time rewrite of a store written before C-04 v2 (revision id = tree token, single `parent`). Call under the
/// project lock. Crash-safe and resumable:
/// 1. the inputs are frozen first: copies of the old log and HEAD, then a `MIGRATING` marker;
/// 2. from then on only those copies are read, so every run replays the same events into the same records, the
///    same `.mosio/revs/id-map.json` (old id -> new id; old ids keep working for `--base-rev`, `rollback`, `diff`),
///    the same log and the same HEAD;
/// 3. `FORMAT` is written last of the new state; with `MIGRATING` still present a later open only finishes the
///    cleanup (old records, the frozen copies, then the marker).
///
/// Nothing is dropped: an unreadable record, a log line without a record, or a HEAD that names no record fails with
/// `E_MIGRATE` before anything is written.
pub fn migrate_legacy(dir: &Path) -> Result<()> {
    migrate_legacy_steps(dir, &mut |_| Ok(()))
}

/// Bring any older store to `mosio.revision/2`: the C-04 v2 migration (`/1`), then the object-model migration.
pub fn migrate_all(dir: &Path) -> Result<()> {
    migrate_legacy(dir)?;
    crate::migrate2::migrate(dir)
}

/// [`migrate_legacy`] with a hook called after every durable write (tests inject a crash there).
pub(super) fn migrate_legacy_steps(dir: &Path, step: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
    let revs = dir.join(".mosio/revs");
    let has_format = read_small(dir, REVS_FORMAT, 64).is_some();
    let migrating = read_small(dir, MIGRATING, 64).is_some();
    if has_format && !migrating {
        return Ok(());
    }
    let root = crate::safefs::Root::open(dir)?;
    if has_format {
        return finish_migration(dir, &root, step);
    }
    if !revs.is_dir() {
        return Ok(());
    }
    let mut legacy: BTreeMap<String, Value> = BTreeMap::new();
    let mut bad = Vec::new();
    for e in std::fs::read_dir(&revs)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(old) = name.strip_suffix(".json").filter(|n| is_rev_id(n)) else { continue };
        match read_small(dir, &format!(".mosio/revs/{name}"), MAX_REVISION_BYTES).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            Some(v) if v.get("schema").is_none() => {
                if v["files"].is_object() {
                    legacy.insert(old.to_string(), v);
                } else {
                    bad.push(name);
                }
            }
            Some(_) => {} // a record of this format (written by an interrupted earlier run)
            None => bad.push(name),
        }
    }
    bad.sort();
    if let Some(first) = bad.first() {
        let ids: Vec<&str> = bad.iter().map(|n| n.strip_suffix(".json").unwrap_or(n)).collect();
        let first = first.strip_suffix(".json").unwrap_or(first);
        anyhow::bail!(
            "E_MIGRATE_RECORD: revision record(s) {ids:?} in .mosio/revs cannot be read; nothing was changed. \
             Run `mosio migrate {} --quarantine {first}` to move a record aside to .mosio/quarantine (it is kept, not deleted; \
             that revision then drops out of the migrated history), then run the command again",
            dir.display()
        );
    }
    if legacy.is_empty() && !migrating {
        root.write_atomic(Path::new(REVS_FORMAT), REVISION_SCHEMA_V1.as_bytes(), false)?;
        return Ok(());
    }
    // the inputs: the frozen copies once the migration has started, the live log and HEAD before
    let (log_src, head_src) = if migrating { (LEGACY_LOG, LEGACY_HEAD) } else { (".mosio/log.jsonl", ".mosio/HEAD") };
    let log_bytes = read_small(dir, log_src, MAX_REVISION_BYTES).unwrap_or_default();
    let head_bytes = read_small(dir, head_src, 256).unwrap_or_default();
    let log: Vec<Value> = String::from_utf8_lossy(&log_bytes)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .with_context(|| format!("E_MIGRATE: {log_src} has a line that is not JSON; nothing was changed"))?;
    // events in history order: the log when there is one, else the records by time (then id) along their parents
    let mut events: Vec<(String, String, u64, String)> = Vec::new();
    for l in &log {
        let id = l["id"].as_str().unwrap_or_default();
        if !legacy.contains_key(id) && is_quarantined(dir, id) {
            continue; // moved aside by `mosio migrate --quarantine`; its record is kept in .mosio/quarantine
        }
        ensure!(legacy.contains_key(id), "E_MIGRATE: the log names revision {id:?}, which has no readable record; nothing was changed");
        events.push((
            id.to_string(),
            l["message"].as_str().unwrap_or("").to_string(),
            l["created_unix"].as_u64().unwrap_or(0),
            l["event"].as_str().unwrap_or("commit").to_string(),
        ));
    }
    if events.is_empty() {
        let mut by_time: Vec<(&String, &Value)> = legacy.iter().collect();
        by_time.sort_by_key(|(id, v)| (v["created_unix"].as_u64().unwrap_or(0), (*id).clone()));
        events = by_time
            .into_iter()
            .map(|(id, v)| {
                (id.clone(), v["message"].as_str().unwrap_or("").to_string(), v["created_unix"].as_u64().unwrap_or(0), "commit".into())
            })
            .collect();
    }
    let old_head = Some(String::from_utf8_lossy(&head_bytes).trim().to_string()).filter(|h| !h.is_empty());
    if let Some(h) = &old_head {
        let hint = if is_quarantined(dir, h) {
            " (it is quarantined: put it back from .mosio/quarantine, or point .mosio/HEAD at another revision)"
        } else {
            ""
        };
        ensure!(legacy.contains_key(h), "E_MIGRATE: HEAD names revision {h:?}, which has no readable record{hint}; nothing was changed");
    }
    if !migrating {
        // freeze the inputs: from here on only these copies are read, so every rerun replays the same events
        root.write_atomic(Path::new(LEGACY_LOG), &log_bytes, false)?;
        step("legacy log")?;
        root.write_atomic(Path::new(LEGACY_HEAD), &head_bytes, false)?;
        step("legacy head")?;
        root.write_atomic(Path::new(MIGRATING), b"C-04 v2 migration in progress\n", false)?;
        step("marker")?;
    }
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    let mut head: Option<String> = None;
    let mut new_log = String::new();
    let write_rev =
        |old: &str, parents: Vec<String>, message: &str, created: u64, step: &mut dyn FnMut(&str) -> Result<()>| -> Result<String> {
            let files: BTreeMap<String, String> = serde_json::from_value(legacy[old]["files"].clone())
                .with_context(|| format!("E_MIGRATE: record {old} has malformed files"))?;
            let id = revision_id_v1(old, &parents);
            let rev = RevisionV1 {
                schema: REVISION_SCHEMA_V1.into(),
                id: id.clone(),
                parents,
                tree: old.to_string(),
                author: None,
                message: message.to_string(),
                prompt: Vec::new(),
                model: None,
                created_unix: created,
                files,
                ops: Vec::new(),
                idempotency_key: None,
            };
            root.write_atomic(Path::new(&format!(".mosio/revs/{id}.json")), &serde_json::to_vec_pretty(&rev)?, false)?;
            step("record")?;
            Ok(id)
        };
    for (old, message, created, event) in &events {
        let parents: Vec<String> = head.iter().cloned().collect();
        let id = write_rev(old, parents.clone(), message, *created, step)?;
        // an old id is a tree, which can recur: it maps to its latest revision (a client's last-seen HEAD)
        map.insert(old.clone(), id.clone());
        new_log.push_str(&serde_json::to_string(&json!({
            "id": id, "parents": parents, "parent": parents.first(), "tree": old, "message": message, "created_unix": created,
            "event": event, "head_before": head, "migrated_from": old,
        }))?);
        new_log.push('\n');
        head = Some(id);
    }
    // records the log never mentions stay reachable by their old id, as roots
    for (old, v) in &legacy {
        if !map.contains_key(old) {
            let id = write_rev(old, Vec::new(), v["message"].as_str().unwrap_or(""), v["created_unix"].as_u64().unwrap_or(0), step)?;
            map.insert(old.clone(), id);
        }
    }
    ensure!(map.len() == legacy.len(), "E_MIGRATE: {} of {} records were mapped", map.len(), legacy.len());
    let new_head = match &old_head {
        Some(h) if events.last().is_some_and(|e| &e.0 == h) => head,
        Some(h) => map.get(h).cloned(),
        None => head,
    };
    root.write_atomic(Path::new(ID_MAP), &serde_json::to_vec_pretty(&map)?, false)?;
    step("id map")?;
    root.write_atomic(Path::new(".mosio/log.jsonl"), new_log.as_bytes(), false)?;
    step("log")?;
    if let Some(h) = &new_head {
        root.write_atomic(Path::new(".mosio/HEAD"), h.as_bytes(), false)?;
        step("head")?;
    }
    root.write_atomic(Path::new(REVS_FORMAT), REVISION_SCHEMA_V1.as_bytes(), false)?;
    step("format")?;
    finish_migration(dir, &root, step)
}

pub(crate) const QUARANTINE_DIR: &str = ".mosio/quarantine";

/// Whether record bytes are NOT a readable legacy record: unreadable, not JSON, or (without a `schema` key) without a
/// `files` object. Exactly the records the migration refuses with `E_MIGRATE_RECORD`; a record with a `schema` key is a
/// valid new-format record and never "bad".
pub(super) fn is_unreadable_legacy(bytes: Option<&[u8]>) -> bool {
    match bytes.and_then(|b| serde_json::from_slice::<Value>(b).ok()) {
        Some(v) if v.get("schema").is_none() => !v["files"].is_object(),
        Some(_) => false,
        None => true,
    }
}

/// Whether `.mosio/quarantine/<id>.json` is a record `mosio migrate --quarantine` moved aside: a regular file (found
/// without following links) that is itself unreadable as a legacy record. A stray or valid file there is not honoured,
/// so it cannot make the migration skip a good revision.
pub(super) fn is_quarantined(dir: &Path, id: &str) -> bool {
    is_rev_id(id) && std::fs::symlink_metadata(dir.join(QUARANTINE_DIR)).is_ok_and(|m| m.is_dir()) && {
        let bytes = read_small(dir, &format!("{QUARANTINE_DIR}/{id}.json"), MAX_REVISION_BYTES);
        bytes.is_some() && is_unreadable_legacy(bytes.as_deref())
    }
}

/// `mosio migrate --quarantine ID`: move one revision record of a not-yet-migrated store to `.mosio/quarantine/`
/// so the one-time migration can proceed. Allowed only for a record that really is unreadable as a legacy record
/// (the same test the migration uses), never for a valid one, and never while a migration is in progress (its frozen
/// inputs must replay identically). The record is kept, never deleted; the migration skips only the log lines that
/// name exactly this id. Refused once the store is migrated, and when the project lock is held elsewhere.
pub fn quarantine(dir: &Path, id: &str) -> Result<Value> {
    ensure!(is_rev_id(id), "E_QUARANTINE: {id:?} is not a revision id (16 hex digits)");
    let Some(_lock) = try_lock(dir)? else { anyhow::bail!("E_LOCKED: another mosio process holds the project lock; try again") };
    ensure!(
        read_small(dir, MIGRATING, 64).is_none(),
        "E_QUARANTINE: a migration is in progress (.mosio/revs/MIGRATING); run any mosio command to finish it first"
    );
    ensure!(
        read_small(dir, REVS_FORMAT, 64).is_none(),
        "E_QUARANTINE: the revision store is already migrated; quarantine applies only to a store that blocks migration"
    );
    let root = crate::safefs::Root::open(dir)?;
    let from = format!(".mosio/revs/{id}.json");
    let meta =
        std::fs::symlink_metadata(dir.join(&from)).map_err(|_| anyhow::anyhow!("E_QUARANTINE: .mosio/revs/{id}.json does not exist"))?;
    ensure!(meta.is_file(), "E_QUARANTINE: .mosio/revs/{id}.json is not a regular file; move it away by hand");
    ensure!(
        is_unreadable_legacy(read_small(dir, &from, MAX_REVISION_BYTES).as_deref()),
        "E_QUARANTINE: .mosio/revs/{id}.json is a readable revision record; only a record the migration cannot read may be quarantined"
    );
    let to = format!("{QUARANTINE_DIR}/{id}.json");
    root.mkdir_all(Path::new(QUARANTINE_DIR))?; // walked without following links
    ensure!(root.ident(Path::new(&to))?.is_none(), "E_QUARANTINE: {to} already exists; nothing was changed");
    root.rename(Path::new(&from), Path::new(&to))?;
    Ok(json!({ "ok": true, "quarantined": id, "moved_to": to, "next": "run any mosio command (or `mosio log`) to migrate the store" }))
}

/// The last phase of the migration (after `FORMAT`): remove the old records named in the id map, the frozen copies,
/// then the `MIGRATING` marker. Every part is idempotent.
pub(super) fn finish_migration(dir: &Path, root: &crate::safefs::Root, step: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
    let map: BTreeMap<String, String> = match read_small(dir, ID_MAP, MAX_REVISION_BYTES) {
        Some(b) => serde_json::from_slice(&b).context("E_REVISION_IDMAP: .mosio/revs/id-map.json is not a JSON object of ids")?,
        None => BTreeMap::new(),
    };
    for old in map.keys().filter(|o| is_rev_id(o) && !map.values().any(|n| n == *o)) {
        let rel = format!(".mosio/revs/{old}.json");
        // only an old record (no schema) is removed
        if read_small(dir, &rel, MAX_REVISION_BYTES)
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| v.get("schema").is_none())
        {
            root.remove_file(Path::new(&rel))?;
            step("cleanup record")?;
        }
    }
    for f in [LEGACY_LOG, LEGACY_HEAD] {
        if read_small(dir, f, MAX_REVISION_BYTES).is_some() {
            root.remove_file(Path::new(f))?;
            step("cleanup copy")?;
        }
    }
    if read_small(dir, MIGRATING, 64).is_some() {
        root.remove_file(Path::new(MIGRATING))?;
    }
    Ok(())
}
