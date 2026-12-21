//! One-shot migration of a `mosio.revision/1` store to `mosio.revision/2`.
//!
//! Every v1 record (a flat `files` map) becomes a v2 record (the same files as `mosio.tree/1` objects, a new id from
//! the root tree and the migrated parents). Blob digests do not change, so the render cache and the SDK are
//! untouched. The old ids stay usable: `.mosio/revs/id-map.json` maps each of them (and every id from before the v1
//! migration, composed) to the final id. The v1 log becomes the reflog of `main`, and `.mosio/HEAD` becomes a symref to
//! it.
//!
//! Crash-safe and resumable, like the v1 migration: the inputs (log, HEAD) are frozen first, then a `MIGRATING2`
//! marker; from then on only the frozen copies are read, every write is deterministic and idempotent, `FORMAT` is
//! written last of the new state, and the old records go last. Run under the project lock. Nothing is dropped: a record
//! that cannot be read or a log line that names no record fails the migration before anything is written.

use crate::refs::{self, ReflogEntry};
use crate::revision::{
    Author, ID_MAP, IDEMPOTENCY, MAX_REVISION_BYTES, REVISION_SCHEMA, REVISION_SCHEMA_V1, REVS_FORMAT, Revision, RevisionV1, is_rev_id,
    read_small, revision_id, tree_id,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) const MIGRATING_V2: &str = ".mosio/revs/MIGRATING2";
pub(crate) const FROZEN_LOG: &str = ".mosio/log.v1.jsonl";
pub(crate) const FROZEN_HEAD: &str = ".mosio/HEAD.v1";
const LIVE_LOG: &str = ".mosio/log.jsonl";

pub fn migrate(dir: &Path) -> Result<()> {
    steps(dir, &mut |_| Ok(()))
}

/// [`migrate`] with a hook called after every durable write (tests inject a crash there).
pub(crate) fn steps(dir: &Path, step: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
    let fmt = read_small(dir, REVS_FORMAT, 64);
    let migrating = read_small(dir, MIGRATING_V2, 64).is_some();
    let root = crate::safefs::Root::open(dir)?;
    match fmt.as_deref() {
        None => return Ok(()), // no store yet, or the v1 migration has not run
        Some(b) if b == REVISION_SCHEMA.as_bytes() => return if migrating { finish(dir, &root, step) } else { Ok(()) },
        Some(b) if b == REVISION_SCHEMA_V1.as_bytes() => {}
        Some(other) => bail!(
            "E_STORE_FORMAT: .mosio/revs/FORMAT says {:?}; this engine reads {REVISION_SCHEMA_V1} and {REVISION_SCHEMA}",
            String::from_utf8_lossy(other).trim()
        ),
    }
    let blobs = crate::cache::Cache::open_project(dir)?;
    let blobs = blobs.blobs();

    let mut v1: BTreeMap<String, RevisionV1> = BTreeMap::new();
    let mut bad = Vec::new();
    for name in root.list(Path::new(".mosio/revs"))? {
        let Some(id) = name.strip_suffix(".json").filter(|n| is_rev_id(n)) else { continue };
        let bytes = read_small(dir, &format!(".mosio/revs/{name}"), MAX_REVISION_BYTES);
        let Some(v) = bytes.and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            bad.push(id.to_string());
            continue;
        };
        match v["schema"].as_str() {
            Some(REVISION_SCHEMA) => {} // written by an interrupted earlier run
            Some(REVISION_SCHEMA_V1) => match serde_json::from_value::<RevisionV1>(v) {
                Ok(r) => {
                    v1.insert(id.to_string(), r);
                }
                Err(_) => bad.push(id.to_string()),
            },
            _ => bad.push(id.to_string()),
        }
    }
    if !bad.is_empty() {
        bail!(
            "E_MIGRATE_RECORD: revision record(s) {bad:?} in .mosio/revs cannot be read; nothing was changed. Restore them from a backup, then run the command again"
        );
    }
    if v1.is_empty() && !migrating {
        root.write_atomic(Path::new(REVS_FORMAT), REVISION_SCHEMA.as_bytes(), false)?;
        return Ok(());
    }
    let (log_src, head_src) = if migrating { (FROZEN_LOG, FROZEN_HEAD) } else { (LIVE_LOG, ".mosio/HEAD") };
    let log_bytes = read_small(dir, log_src, MAX_REVISION_BYTES).unwrap_or_default();
    let head_bytes = read_small(dir, head_src, 256).unwrap_or_default();
    let log: Vec<Value> = String::from_utf8_lossy(&log_bytes)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .with_context(|| format!("E_MIGRATE: {log_src} has a line that is not JSON; nothing was changed"))?;
    for l in &log {
        let id = l["id"].as_str().unwrap_or_default();
        ensure!(v1.contains_key(id), "E_MIGRATE: the log names revision {id:?}, which has no readable record; nothing was changed");
    }
    let old_head = Some(String::from_utf8_lossy(&head_bytes).trim().to_string()).filter(|h| !h.is_empty());
    if let Some(h) = &old_head {
        ensure!(v1.contains_key(h), "E_MIGRATE: HEAD names revision {h:?}, which has no readable record; nothing was changed");
    }
    // parents before children; a parent without a record is an error, never dropped
    let mut order: Vec<String> = Vec::new();
    let mut done: std::collections::BTreeSet<String> = Default::default();
    for start in v1.keys() {
        let mut stack = vec![start.clone()];
        while let Some(c) = stack.last().cloned() {
            if done.contains(&c) {
                stack.pop();
                continue;
            }
            let rec = &v1[&c];
            let mut pending = Vec::new();
            for p in &rec.parents {
                ensure!(v1.contains_key(p), "E_MIGRATE: revision {c} has parent {p}, which has no record; nothing was changed");
                if !done.contains(p) {
                    pending.push(p.clone());
                }
            }
            if pending.is_empty() {
                done.insert(c.clone());
                order.push(c);
                stack.pop();
            } else {
                ensure!(stack.len() <= v1.len() + 1, "E_MIGRATE: the parents of revision {c} form a cycle");
                stack.extend(pending);
            }
        }
    }
    if !migrating {
        root.write_atomic(Path::new(FROZEN_LOG), &log_bytes, false)?;
        step("frozen log")?;
        root.write_atomic(Path::new(FROZEN_HEAD), &head_bytes, false)?;
        step("frozen head")?;
        root.write_atomic(Path::new(MIGRATING_V2), b"revision/2 migration in progress\n", false)?;
        step("marker")?;
    }

    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for old in &order {
        let rec = &v1[old];
        let tree = crate::tree::write(blobs, &rec.files)?;
        let token = tree_id(&rec.files)?;
        let parents: Vec<String> = rec.parents.iter().map(|p| map[p].clone()).collect();
        let id = revision_id(&tree, &parents);
        let new = Revision {
            schema: REVISION_SCHEMA.into(),
            id: id.clone(),
            parents,
            tree,
            token,
            author: rec.author.clone(),
            message: rec.message.clone(),
            prompt: rec.prompt.clone(),
            model: rec.model.clone(),
            created_unix: rec.created_unix,
            ops: rec.ops.clone(),
            idempotency_key: rec.idempotency_key.clone(),
            take: None,
            merge: None,
            files: BTreeMap::new(),
        };
        root.write_atomic(Path::new(&format!(".mosio/revs/{id}.json")), &serde_json::to_vec_pretty(&new)?, false)?;
        step("record")?;
        map.insert(old.clone(), id);
    }

    // old ids (from before the v1 migration too) -> the final id
    let mut idmap: BTreeMap<String, String> = match read_small(dir, ID_MAP, MAX_REVISION_BYTES) {
        Some(b) => serde_json::from_slice(&b).context("E_REVISION_IDMAP: .mosio/revs/id-map.json is not a JSON object of ids")?,
        None => BTreeMap::new(),
    };
    for v in idmap.values_mut() {
        if let Some(n) = map.get(v) {
            *v = n.clone();
        }
    }
    idmap.extend(map.clone());
    root.write_atomic(Path::new(ID_MAP), &serde_json::to_vec_pretty(&idmap)?, false)?;
    step("id map")?;

    // the v1 log is the reflog of main
    let mut text = String::new();
    let mut prev: Option<String> = None;
    for l in &log {
        let new = map[l["id"].as_str().unwrap_or_default()].clone();
        let e = ReflogEntry {
            old: prev.clone(),
            new: new.clone(),
            event: l["event"].as_str().unwrap_or("commit").to_string(),
            author: serde_json::from_value::<Option<Author>>(l["author"].clone()).ok().flatten(),
            at: l["created_unix"].as_u64().unwrap_or(0),
            msg: l["message"].as_str().unwrap_or("").to_string(),
        };
        text.push_str(&serde_json::to_string(&e)?);
        text.push('\n');
        prev = Some(new);
    }
    let tip = match &old_head {
        Some(h) => Some(map[h].clone()),
        None => prev.clone(),
    };
    // a tip the log never named still gets the line that explains it
    if let Some(t) = &tip
        && prev.as_ref() != Some(t)
    {
        let e = ReflogEntry {
            old: prev,
            new: t.clone(),
            event: "migrate".into(),
            author: None,
            at: v1[old_head.as_deref().unwrap_or_default()].created_unix,
            msg: "migrated".into(),
        };
        text.push_str(&serde_json::to_string(&e)?);
        text.push('\n');
    }
    if !text.is_empty() {
        root.write_atomic(Path::new(&refs::branch_log_rel(refs::DEFAULT_TAKE)), text.as_bytes(), false)?;
        step("reflog")?;
    }
    if let Some(t) = &tip {
        root.write_atomic(Path::new(&format!(".mosio/refs/heads/{}", refs::DEFAULT_TAKE)), format!("{t}\n").as_bytes(), false)?;
        step("ref")?;
        root.write_atomic(Path::new(refs::HEAD_FILE), format!("ref: refs/heads/{}\n", refs::DEFAULT_TAKE).as_bytes(), false)?;
        step("head")?;
    }
    // retried requests keep replaying: the keys stay, the revisions they made are renamed
    if let Some(b) = read_small(dir, IDEMPOTENCY, MAX_REVISION_BYTES)
        && let Ok(mut idx) = serde_json::from_slice::<BTreeMap<String, Value>>(&b)
    {
        for e in idx.values_mut() {
            for k in ["id", "base"] {
                if let Some(n) = e[k].as_str().and_then(|o| map.get(o)) {
                    e[k] = json!(n);
                }
            }
        }
        root.write_atomic(Path::new(IDEMPOTENCY), &serde_json::to_vec_pretty(&idx)?, false)?;
        step("idempotency")?;
    }
    root.write_atomic(Path::new(REVS_FORMAT), REVISION_SCHEMA.as_bytes(), false)?;
    step("format")?;
    finish(dir, &root, step)
}

/// After `FORMAT`: remove the v1 records, the old log, the frozen copies, then the marker. Every part is idempotent.
fn finish(dir: &Path, root: &crate::safefs::Root, step: &mut dyn FnMut(&str) -> Result<()>) -> Result<()> {
    for name in root.list(Path::new(".mosio/revs"))? {
        if !name.strip_suffix(".json").is_some_and(is_rev_id) {
            continue;
        }
        let rel = format!(".mosio/revs/{name}");
        let old = read_small(dir, &rel, MAX_REVISION_BYTES)
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| v["schema"] == REVISION_SCHEMA_V1);
        if old {
            root.remove_file(Path::new(&rel))?;
            step("cleanup record")?;
        }
    }
    for f in [LIVE_LOG, FROZEN_LOG, FROZEN_HEAD] {
        if read_small(dir, f, MAX_REVISION_BYTES).is_some() {
            root.remove_file(Path::new(f))?;
            step("cleanup copy")?;
        }
    }
    if read_small(dir, MIGRATING_V2, 64).is_some() {
        root.remove_file(Path::new(MIGRATING_V2))?;
    }
    Ok(())
}
