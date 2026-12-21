//! The revision store: opening it, loading and resolving revisions, committing and moving HEAD.

use super::*;

pub struct Store {
    pub(super) dir: PathBuf,
    pub(super) cache: Cache,
}

#[cfg(test)]
thread_local! {
    /// Test hook: the point of a ref move at which `Store::crash_point` fails.
    pub(crate) static CRASH_AT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

impl Store {
    /// Open the store. A store from before C-04 v2 is migrated when the project lock is free; read-only commands
    /// never wait for it.
    pub fn open(project_dir: &Path) -> Result<Store> {
        let st = Store::open_locked(project_dir)?;
        if needs_migration(project_dir)
            && let Some(_l) = try_lock(project_dir)?
        {
            migrate_all(project_dir)?;
        }
        Ok(st)
    }

    /// Open without migrating (the caller holds the lock and has migrated).
    pub(super) fn open_locked(project_dir: &Path) -> Result<Store> {
        require_project(project_dir)?;
        let cache = Cache::open_project(project_dir)?;
        crate::safefs::Root::open(project_dir)?.mkdir_all(Path::new(".mosio/revs"))?;
        Ok(Store { dir: project_dir.to_path_buf(), cache })
    }

    /// Read a small file below the project without following links; `None` when missing or refused.
    pub(crate) fn read_state(&self, rel: &str, max: u64) -> Option<Vec<u8>> {
        read_small(&self.dir, rel, max)
    }

    pub(super) fn write_state(&self, rel: &str, bytes: &[u8]) -> Result<()> {
        atomic_write(&self.dir, &self.dir.join(rel), bytes)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn cache(&self) -> &Cache {
        &self.cache
    }

    /// The tip of the take HEAD names (or the detached id), when there is one. Anything else in `.mosio/HEAD` is
    /// ignored: it is project-owned state and is never used as a file name.
    pub fn head(&self) -> Option<String> {
        refs::head_tip(&self.dir)
    }

    /// What `.mosio/HEAD` holds: the current take, a detached id, or nothing yet.
    pub fn current_head(&self) -> Head {
        refs::read_head(&self.dir)
    }

    /// The name of the current take (`main` before the first revision).
    pub fn current_take(&self) -> String {
        match self.current_head() {
            Head::Branch(n) => n,
            _ => refs::DEFAULT_TAKE.to_string(),
        }
    }

    /// The tree token of HEAD (`tree == head_tree` means the working tree is clean).
    pub fn head_tree(&self) -> Option<String> {
        self.head().and_then(|h| self.load_record(&h).ok()).map(|r| r.token)
    }

    /// Old id -> new id (written by the migration). A malformed map is an error, never an empty one.
    pub(crate) fn id_map(&self) -> Result<BTreeMap<String, String>> {
        let Some(b) = self.read_state(ID_MAP, MAX_REVISION_BYTES) else { return Ok(BTreeMap::new()) };
        let m: BTreeMap<String, String> =
            serde_json::from_slice(&b).context("E_REVISION_IDMAP: .mosio/revs/id-map.json is not a JSON object of revision ids")?;
        ensure!(
            m.iter().all(|(k, v)| is_rev_id(k) && is_rev_id(v)),
            "E_REVISION_IDMAP: .mosio/revs/id-map.json holds something that is not a revision id"
        );
        Ok(m)
    }

    /// A revision with its files (`files` is read from the tree objects).
    pub fn load(&self, id: &str) -> Result<Revision> {
        let mut r = self.load_record(id)?;
        if r.schema == REVISION_SCHEMA {
            r.files = crate::tree::flatten(self.cache.blobs(), &r.tree)
                .map_err(|e| anyhow::anyhow!("E_REVISION: revision {} has an unreadable tree: {e:#}", r.id))?;
        }
        Ok(r)
    }

    /// Write the record of a revision that was built elsewhere (the git bridge's import): its tree objects and blobs are
    /// already in the blob store. The id must be the one [`revision_id`] gives for the tree and parents; a record that
    /// already exists is kept as it is. Returns whether a record was written. Call under the project lock; moving refs
    /// onto it is the caller's job.
    pub(crate) fn import_record(&self, rev: &Revision) -> Result<bool> {
        ensure!(rev.schema == REVISION_SCHEMA, "E_REVISION: only {REVISION_SCHEMA} records are imported");
        ensure!(rev.id == revision_id(&rev.tree, &rev.parents), "E_REVISION: revision {} does not match its tree and parents", rev.id);
        let rel = format!(".mosio/revs/{}.json", rev.id);
        if self.read_state(&rel, MAX_REVISION_BYTES).is_some() {
            return Ok(false);
        }
        self.write_state(&rel, &serde_json::to_vec_pretty(rev)?)?;
        if self.read_state(REVS_FORMAT, 64).is_none() {
            self.write_state(REVS_FORMAT, REVISION_SCHEMA.as_bytes())?;
        }
        Ok(true)
    }

    /// A revision's record without reading its tree (`files` is empty for `mosio.revision/2`).
    pub fn load_record(&self, id: &str) -> Result<Revision> {
        let full = if is_rev_id(id) && self.read_state(&format!(".mosio/revs/{id}.json"), 64).is_some() {
            id.to_string()
        } else {
            self.resolve(id)?
        };
        ensure!(is_rev_id(&full), "E_REVISION: {full:?} is not a revision id");
        let rel = format!(".mosio/revs/{full}.json");
        let b = self.read_state(&rel, MAX_REVISION_BYTES).with_context(|| format!("E_REVISION: cannot read {rel}"))?;
        let v: Value = serde_json::from_slice(&b).with_context(|| format!("E_REVISION: {rel} is not JSON"))?;
        match v.get("schema").and_then(Value::as_str) {
            None => {
                // a record from before C-04 v2, read before its store could be migrated: id = tree, one parent
                Ok(Revision {
                    schema: "legacy".into(),
                    id: full.clone(),
                    parents: v["parent"].as_str().map(String::from).into_iter().collect(),
                    tree: full.clone(),
                    token: full,
                    message: v["message"].as_str().unwrap_or("").to_string(),
                    created_unix: v["created_unix"].as_u64().unwrap_or(0),
                    files: serde_json::from_value(v["files"].clone()).unwrap_or_default(),
                    ..Default::default()
                })
            }
            Some(REVISION_SCHEMA_V1) => {
                let r: RevisionV1 = serde_json::from_value(v).with_context(|| format!("E_REVISION: {rel} is not a revision record"))?;
                Ok(Revision {
                    schema: r.schema,
                    id: r.id,
                    parents: r.parents,
                    token: r.tree.clone(),
                    tree: r.tree,
                    author: r.author,
                    message: r.message,
                    prompt: r.prompt,
                    model: r.model,
                    created_unix: r.created_unix,
                    ops: r.ops,
                    idempotency_key: r.idempotency_key,
                    files: r.files,
                    ..Default::default()
                })
            }
            Some(REVISION_SCHEMA) => {
                let r: Revision = serde_json::from_value(v).with_context(|| format!("E_REVISION: {rel} is not a revision record"))?;
                ensure!(r.id == full, "E_REVISION: {rel} holds revision {}", r.id);
                Ok(r)
            }
            Some(other) => {
                bail!("E_STORE_FORMAT: {rel} has schema {other:?}; this engine reads {REVISION_SCHEMA_V1} and {REVISION_SCHEMA}")
            }
        }
    }

    /// A full revision id from `HEAD`, `NAME@{N}` (the reflog of a take), a tag or take name, an id, a unique prefix
    /// of one, or an id from before a store migration.
    pub fn resolve(&self, prefix: &str) -> Result<String> {
        if prefix == "HEAD" {
            return self.head().context("no revisions yet");
        }
        if let Some((name, n)) = refs::parse_selector(prefix)? {
            return self.resolve_selector(&name, n);
        }
        if let Some(id) = refs::read_ref(&self.dir, "tags", prefix).or_else(|| refs::read_ref(&self.dir, "heads", prefix)) {
            return Ok(id);
        }
        let mut hits = Vec::new();
        for e in std::fs::read_dir(self.dir.join(".mosio/revs"))? {
            let n = e?.file_name().to_string_lossy().into_owned();
            if let Some(id) = n.strip_suffix(".json").filter(|n| is_rev_id(n))
                && id.starts_with(prefix)
            {
                hits.push(id.to_string());
            }
        }
        if hits.is_empty() {
            let map = self.id_map()?;
            hits = map.iter().filter(|(old, _)| old.starts_with(prefix)).map(|(_, new)| new.clone()).collect();
            hits.sort();
            hits.dedup();
        }
        match hits.len() {
            1 => Ok(hits.remove(0)),
            0 => bail!("E_REVISION: no revision {prefix}"),
            _ => bail!("E_REVISION: {prefix} is ambiguous"),
        }
    }

    /// `NAME@{N}`: where the take `NAME` (or the current one, for `HEAD`) was N moves ago; `@{0}` is its tip.
    pub(super) fn resolve_selector(&self, name: &str, n: usize) -> Result<String> {
        let (rel, tip) = if name == "HEAD" {
            (refs::log_rel(&self.current_head()), self.head())
        } else {
            (refs::branch_log_rel(name), refs::read_ref(&self.dir, "heads", name))
        };
        let entries = refs::effective(&refs::read_reflog(&self.dir, &rel), tip.as_deref());
        ensure!(
            n < entries.len(),
            "E_REFLOG_SELECTOR: {name}@{{{n}}}: the reflog of {name} has only {} entr{}",
            entries.len(),
            if entries.len() == 1 { "y" } else { "ies" }
        );
        Ok(entries[entries.len() - 1 - n].new.clone())
    }

    /// Fail with a `Conflict` unless the working tree and HEAD match `base`. Call under the project lock.
    pub fn check(&self, base: &Base) -> Result<()> {
        if let Some(want) = &base.tree {
            let now = tree_token(&self.dir)?;
            if *want != now {
                return Err(Conflict { kind: "tree", base: want.clone(), current: now }.into());
            }
        }
        if let Some(want) = &base.rev {
            let now = self.head().unwrap_or_else(|| "none".into());
            // an id from before the migration names the same revision
            let want_now = self.id_map()?.get(want).cloned().unwrap_or_else(|| want.clone());
            if want_now != now {
                return Err(Conflict { kind: "revision", base: want.clone(), current: now }.into());
            }
        }
        Ok(())
    }

    /// The revision a retry with `key` should get: the one this key made, if the request is the same and that
    /// revision is part of the history (HEAD or an ancestor of it). The same key with another request is refused. An
    /// entry whose revision never became part of the history (a crash before HEAD moved) counts as not done.
    pub(super) fn replay(&self, key: &str, fingerprint: &str) -> Result<Option<Revision>> {
        let idx: BTreeMap<String, Value> =
            self.read_state(IDEMPOTENCY, MAX_REVISION_BYTES).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let Some(e) = idx.get(key) else { return Ok(None) };
        let id = e["id"].as_str().unwrap_or("");
        if e["request"].as_str() != Some(fingerprint) {
            bail!("E_IDEMPOTENCY_CONFLICT: key '{key}' was used for another request (revision {id}); use a new key for a new change");
        }
        self.reachable(id).then(|| self.load_record(id)).transpose()
    }

    /// Whether `id` is HEAD or one of its ancestors.
    pub(super) fn reachable(&self, id: &str) -> bool {
        let mut stack: Vec<String> = self.head().into_iter().collect();
        let mut seen = std::collections::BTreeSet::new();
        while let Some(c) = stack.pop() {
            if c == id {
                return true;
            }
            if seen.len() > 100_000 || !seen.insert(c.clone()) {
                continue;
            }
            if let Ok(r) = self.load_record(&c) {
                stack.extend(r.parents);
            }
        }
        false
    }

    /// Snapshot the working tree. Returns (revision, created) — an unchanged tree returns HEAD.
    /// Callers that may race with other writers hold the project lock (`guarded`).
    pub fn commit(&self, message: &str) -> Result<(Revision, bool)> {
        self.record(message, "commit", &CommitMeta::default())
    }

    pub fn commit_with(&self, message: &str, meta: &CommitMeta) -> Result<(Revision, bool)> {
        self.record(message, "commit", meta)
    }

    /// Snapshot and move HEAD. An unchanged tree returns HEAD. Otherwise the revision is `revision_id(tree, [HEAD])`:
    /// a tree seen before (a rollback, a manual revert) gets a new revision with a new parent, so the history never
    /// contains a cycle. Edit ops noted since the last revision are recorded in it.
    pub(crate) fn record(&self, message: &str, event: &str, meta: &CommitMeta) -> Result<(Revision, bool)> {
        meta.check(message)?;
        // never add records to a store that still holds older ones (the caller holds the lock, see above)
        if needs_migration(&self.dir) {
            migrate_all(&self.dir)?;
        }
        // digests from the stat cache; blobs are copied only when the CAS does not have them yet
        let files = tree_files(&self.dir)?;
        let lazy = crate::sync::lazy_files(&self.dir);
        for (f, d) in &files {
            if lazy.get(f) == Some(d) && std::fs::symlink_metadata(self.dir.join(f)).is_err() {
                continue; // not downloaded (partial clone): its blob is not here and is not needed to record the tree
            }
            self.cache.put_file_known(&self.dir.join(f), d)?;
        }
        let token = tree_id(&files)?;
        let head = self.head();
        if let Some(h) = &head {
            let hr = self.load_record(h)?;
            if hr.token == token {
                return Ok((Revision { files, ..hr }, false));
            }
        }
        let tree = crate::tree::write(self.cache.blobs(), &files)?;
        let parents: Vec<String> = head.iter().cloned().collect();
        let id = revision_id(&tree, &parents);
        let now = refs::now_secs();
        let existing = self.read_state(&format!(".mosio/revs/{id}.json"), MAX_REVISION_BYTES).is_some();
        let ops: Vec<Value> = self
            .read_state(PENDING_OPS, MAX_REVISION_BYTES)
            .map(|b| String::from_utf8_lossy(&b).lines().filter_map(|l| serde_json::from_str(l).ok()).collect())
            .unwrap_or_default();
        let current = self.current_head();
        let mut rev = if existing {
            self.load_record(&id)?
        } else {
            let rev = Revision {
                schema: REVISION_SCHEMA.into(),
                id: id.clone(),
                parents,
                tree,
                token,
                author: meta.author.clone(),
                message: message.to_string(),
                prompt: meta.prompt.clone(),
                model: meta.model.clone(),
                created_unix: now,
                ops,
                idempotency_key: meta.idempotency_key.clone(),
                take: matches!(current, Head::Branch(_)).then(|| self.current_take()),
                merge: None,
                files: BTreeMap::new(),
            };
            self.write_state(&format!(".mosio/revs/{id}.json"), &serde_json::to_vec_pretty(&rev)?)?;
            if self.read_state(REVS_FORMAT, 64).is_none() {
                self.write_state(REVS_FORMAT, REVISION_SCHEMA.as_bytes())?;
            }
            rev
        };
        rev.files = files;
        // revision record, then the reflog line, then the ref: a crash after the log line leaves one extra line whose
        // `new` was never applied, never a ref without its log line
        self.move_head(head.as_deref(), &id, event, message, meta.author.as_ref())?;
        // the key is recorded only once its revision is the tip (order: revision, log, ref, then the index)
        if let Some(k) = &meta.idempotency_key {
            let mut idx: BTreeMap<String, Value> =
                self.read_state(IDEMPOTENCY, MAX_REVISION_BYTES).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            idx.insert(
                k.clone(),
                json!({ "id": id, "base": head.unwrap_or_else(|| "none".into()), "request": meta.request_fingerprint, "at": now }),
            );
            if idx.len() > MAX_IDEMPOTENCY_KEYS {
                let mut by_age: Vec<(u64, String)> = idx.iter().map(|(k, v)| (v["at"].as_u64().unwrap_or(0), k.clone())).collect();
                by_age.sort();
                for (_, k) in by_age.into_iter().take(idx.len() - MAX_IDEMPOTENCY_KEYS) {
                    idx.remove(&k);
                }
            }
            self.write_state(IDEMPOTENCY, &serde_json::to_vec_pretty(&idx)?)?;
        }
        let _ = crate::safefs::Root::open(&self.dir).and_then(|r| r.remove_file(Path::new(PENDING_OPS)));
        Ok((rev, !existing))
    }

    /// The revision for `files` (path -> digest; every blob already in the cache) with the given parents, written
    /// without touching the working tree or any ref. Merge revisions come from here: the caller then moves the take.
    pub(crate) fn write_merge_revision(
        &self,
        files: &BTreeMap<String, String>,
        parents: &[String],
        message: &str,
        meta: &CommitMeta,
        merge: Value,
    ) -> Result<Revision> {
        meta.check(message)?;
        let token = tree_id(files)?;
        let tree = crate::tree::write(self.cache.blobs(), files)?;
        let id = revision_id(&tree, parents);
        let mut rev = if self.read_state(&format!(".mosio/revs/{id}.json"), MAX_REVISION_BYTES).is_some() {
            self.load_record(&id)?
        } else {
            let rev = Revision {
                schema: REVISION_SCHEMA.into(),
                id: id.clone(),
                parents: parents.to_vec(),
                tree,
                token,
                author: meta.author.clone(),
                message: message.to_string(),
                prompt: meta.prompt.clone(),
                model: meta.model.clone(),
                created_unix: refs::now_secs(),
                ops: Vec::new(),
                idempotency_key: None,
                take: matches!(self.current_head(), Head::Branch(_)).then(|| self.current_take()),
                merge: Some(merge),
                files: BTreeMap::new(),
            };
            self.write_state(&format!(".mosio/revs/{id}.json"), &serde_json::to_vec_pretty(&rev)?)?;
            if self.read_state(REVS_FORMAT, 64).is_none() {
                self.write_state(REVS_FORMAT, REVISION_SCHEMA.as_bytes())?;
            }
            rev
        };
        rev.files = files.clone();
        Ok(rev)
    }

    /// Move what HEAD names from `old` to `new`: the reflog line first, then the ref (or HEAD itself when detached).
    /// A store with no HEAD yet starts on `main`.
    pub(crate) fn move_head(&self, old: Option<&str>, new: &str, event: &str, msg: &str, author: Option<&Author>) -> Result<()> {
        let mut head = self.current_head();
        if matches!(head, Head::Unset) {
            refs::write_head_branch(&self.dir, refs::DEFAULT_TAKE)?;
            head = Head::Branch(refs::DEFAULT_TAKE.to_string());
        }
        ensure!(
            !matches!(head, Head::Invalid(_)),
            "E_STORE_FORMAT: .mosio/HEAD is neither `ref: refs/heads/NAME` nor a revision id; fix it (mosio fsck) first"
        );
        self.crash_point("before-log")?;
        let entry = ReflogEntry {
            old: old.map(String::from),
            new: new.to_string(),
            event: event.to_string(),
            author: author.cloned(),
            at: refs::now_secs(),
            msg: msg.to_string(),
        };
        refs::append_reflog(&self.dir, &refs::log_rel(&head), &entry)?;
        self.crash_point("after-log")?;
        // everything the new tip needs (objects, revision file, reflog, working files) reaches the disk first, then the
        // ref moves with its own fsync: a durable ref never names a revision that is missing or partial (`durable`)
        crate::durable::flush()?;
        crate::durable::strict(|| match &head {
            Head::Branch(n) => refs::update_ref(&self.dir, "heads", n, old, new),
            _ => self.write_state(refs::HEAD_FILE, new.as_bytes()),
        })
    }

    /// Test hook: fail between the durable writes of a ref move, the way a kill would stop it.
    #[cfg(test)]
    pub(super) fn crash_point(&self, at: &str) -> Result<()> {
        if CRASH_AT.with(|c| c.borrow().as_deref() == Some(at)) {
            bail!("injected crash {at}");
        }
        Ok(())
    }

    #[cfg(not(test))]
    #[inline]
    pub(super) fn crash_point(&self, _at: &str) -> Result<()> {
        Ok(())
    }
}
