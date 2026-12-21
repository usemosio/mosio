//! The store's read side and checkouts: the log, rollback, restoring and exporting trees, show and status.

use super::*;

impl Store {
    /// The history of the current take, oldest first: its tip and the first-parent chain behind it. Each entry is the
    /// revision record as a log line (`event` and `head_before` as the log has always shown them).
    pub fn log(&self) -> Vec<Value> {
        self.log_from(self.head())
    }

    /// [`Store::log`] for the take whose tip is `tip` (`mosio log --take`): read only, the working take does not change.
    pub fn log_of_take(&self, name: &str) -> Result<Vec<Value>> {
        refs::check_ref_name(name)?;
        let tip = refs::read_ref(&self.dir, "heads", name)
            .with_context(|| format!("E_TAKE_NOT_FOUND: there is no take {name:?} (mosio take list)"))?;
        Ok(self.log_from(Some(tip)))
    }

    fn log_from(&self, start: Option<String>) -> Vec<Value> {
        let mut events: BTreeMap<String, String> = BTreeMap::new();
        let mut logs: Vec<String> = refs::list_refs(&self.dir, "heads").into_iter().map(|(n, _)| refs::branch_log_rel(&n)).collect();
        logs.push(refs::log_rel(&Head::Unset));
        for rel in logs {
            for e in refs::read_reflog(&self.dir, &rel) {
                if refs::creates_revision(&e.event) {
                    events.entry(e.new).or_insert(e.event);
                }
            }
        }
        let mut chain = Vec::new();
        let mut cur = start;
        while let Some(id) = cur {
            if chain.len() > 100_000 {
                break;
            }
            let Ok(r) = self.load_record(&id) else { break };
            cur = r.parents.first().cloned();
            chain.push(r);
        }
        chain.reverse();
        chain.into_iter().map(|r| log_line(&r, events.get(&r.id).map_or("commit", String::as_str))).collect()
    }

    /// The log line of one revision of the current history, without reading the rest of it (what a host that has just
    /// written a revision needs). The `event` is `commit`: the reflog that names the others is not read.
    pub fn log_entry(&self, id: &str) -> Option<Value> {
        let mut cur = self.head();
        while let Some(c) = cur {
            let r = self.load_record(&c).ok()?;
            if r.id == id {
                return Some(log_line(&r, "commit"));
            }
            cur = r.parents.first().cloned();
        }
        None
    }

    /// Restore the working tree to `id` (tracked files only), then record it as a new revision whose parent is the
    /// current HEAD. Uncommitted work is never lost: a dirty tree is first committed as a "pre-rollback snapshot"
    /// (returned), so it can be rolled back to later.
    pub fn rollback(&self, id: &str, meta: &CommitMeta) -> Result<(Revision, Option<String>)> {
        let rev = self.load(id)?;
        let snapshot = self.restore_files(&rev.files, Some((&format!("pre-rollback snapshot (before rollback to {})", rev.id), meta)))?;
        let (new, _) = self.record(&format!("rollback to {}", rev.id), "rollback", meta)?;
        Ok((new, snapshot))
    }

    /// Make the working tree's tracked files exactly `target`. Phase 1 changes nothing: every path is validated, every
    /// blob the target needs is present and hashes to its name, and every place a file will land is a plain path. With
    /// `snapshot`, a dirty tree is then committed first (its id is returned) so uncommitted work is never lost. Phase 2
    /// writes each file atomically. Used by rollback, `undo` and `take switch`.
    /// Review notes and their captures (`notes::kept_on_restore`) stay as they are in the working tree: they are never
    /// overwritten, removed or added from the target.
    pub(crate) fn restore_files(&self, target: &BTreeMap<String, String>, snapshot: Option<(&str, &CommitMeta)>) -> Result<Option<String>> {
        let target: &BTreeMap<String, String> =
            &target.iter().filter(|(k, _)| !crate::notes::kept_on_restore(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        // every path comes from a project-owned file: validate all of them before anything is written
        for path in target.keys() {
            check_revision_path(path)?;
        }
        let current = tree_files(&self.dir)?;
        // a partial clone keeps files whose blobs are not here as not downloaded instead of fetching them now
        let lazy = crate::sync::lazy_plan(&self.dir, target, self.cache.blobs());
        // phase 1, no change to the working tree and no new revision: every blob the target needs exists and still
        // hashes to its name, and every place a file will land is a plain path (no link, no hardlink, no escape)
        let mut staged: Vec<(&String, &String, PathBuf)> = Vec::new();
        for (path, digest) in target {
            if lazy.as_ref().is_some_and(|l| l.contains_key(path)) {
                continue;
            }
            if current.get(path) != Some(digest) {
                staged.push((path, digest, self.stage_blob(path, digest)?));
            }
        }
        for (path, ..) in &staged {
            check_target(&self.dir, path)?;
        }
        let snapshot_id = match snapshot {
            Some((msg, meta)) if self.head_tree().as_deref() != Some(tree_id(&current)?.as_str()) => {
                Some(self.record(msg, "snapshot", meta)?.0.id)
            }
            _ => None,
        };
        // phase 2: each file atomically (temp + rename; a link at the target is replaced, never written through)
        let mut placed = Vec::new();
        for (path, digest, src) in &staged {
            atomic_copy(&self.dir, src, &self.dir.join(path))?;
            placed.push((path.to_string(), digest.to_string()));
        }
        for f in current.keys() {
            if !target.contains_key(f) && !crate::notes::kept_on_restore(f) {
                match std::fs::remove_file(self.dir.join(f)) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {} // a file that was never downloaded
                    r => r?,
                }
            }
        }
        if let Some(l) = &lazy {
            for (path, digest) in l {
                // an older version of a file that is now not downloaded must not stay in the tree
                if current.get(path) != Some(digest) {
                    match std::fs::remove_file(self.dir.join(path)) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        r => r?,
                    }
                }
            }
            crate::sync::lazy_store(&self.dir, l)?;
        }
        // we know what we wrote: the next status must not read every restored file again
        remember(&self.dir, &placed);
        Ok(snapshot_id)
    }

    /// Download the files a partial clone has not fetched yet and put them in the working tree. Returns how many.
    /// Call under the project lock.
    pub(crate) fn hydrate_lazy(&self) -> Result<usize> {
        let lazy = crate::sync::lazy_files(&self.dir);
        let mut placed = Vec::new();
        for (path, digest) in &lazy {
            check_revision_path(path)?;
            if std::fs::symlink_metadata(self.dir.join(path)).is_ok() {
                continue;
            }
            let src = self.stage_blob(path, digest)?;
            check_target(&self.dir, path)?;
            atomic_copy(&self.dir, &src, &self.dir.join(path))?;
            placed.push((path.clone(), digest.clone()));
        }
        if !lazy.is_empty() {
            crate::sync::lazy_store(&self.dir, &BTreeMap::new())?;
        }
        remember(&self.dir, &placed);
        Ok(placed.len())
    }

    /// A blob of this revision's tree, verified: present in the cache and hashing to its name.
    pub(super) fn stage_blob(&self, path: &str, digest: &str) -> Result<PathBuf> {
        if !crate::cache::is_digest(digest) {
            bail!("E_RESTORE_BLOB_CORRUPT: the revision lists {digest:?} for {path}, which is not a digest; nothing was written");
        }
        if !matches!(self.cache.blobs().has(digest), Ok(true)) {
            // a partial clone fetches the blob from the remote it came from
            crate::sync::fetch_promised(&self.dir, self.cache.fs_blobs(), digest)?;
        }
        if !matches!(self.cache.blobs().has(digest), Ok(true)) {
            bail!("E_RESTORE_BLOB_MISSING: blob {digest} for {path} is not in .mosio/cache; nothing was written");
        }
        self.cache
            .verified_blob(digest)
            .with_context(|| format!("E_RESTORE_BLOB_CORRUPT: blob {digest} for {path} no longer hashes to its name; nothing was written"))
    }

    /// Write a revision's tracked files into the empty directory `dest` (a copy; this project's working tree, HEAD and
    /// index are not touched). Every path is validated and every blob verified before it is written.
    pub fn export_revision(&self, id: &str, dest: &Path) -> Result<Revision> {
        let rev = self.load(id)?;
        for path in rev.files.keys() {
            check_revision_path(path)?;
        }
        let mut staged = Vec::new();
        for (path, digest) in &rev.files {
            staged.push((path, self.stage_blob(path, digest)?));
        }
        for (path, src) in staged {
            let to = dest.join(path);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            atomic_copy(dest, &src, &to)?;
        }
        Ok(rev)
    }

    /// A revision without restoring it: its record and its `mosio.json` as written then (read-only).
    pub fn show(&self, id: &str) -> Result<Value> {
        let rev = self.load(id)?;
        let manifest = rev
            .files
            .get("mosio.json")
            .and_then(|d| self.blob_text(d))
            .with_context(|| format!("E_REVISION: revision {} has no readable mosio.json", rev.id))?;
        let manifest: Value = serde_json::from_str(&manifest).context("E_REVISION: mosio.json of that revision is not JSON")?;
        // a project with a `videos` block has several programs and pool scenes: a view of one revision would have to resolve
        // per video, which this read does not do, so it refuses instead of describing the wrong program
        ensure!(
            manifest.get("videos").is_none(),
            "E_VIDEO_UNSUPPORTED: revision {} belongs to a project with a videos block; a read-only view of an older revision does not support several videos yet",
            rev.id
        );
        Ok(json!({ "ok": true, "revision": { "id": rev.id, "parent": rev.parent(), "tree": rev.token, "message": rev.message,
            "prompt": rev.prompt, "model": rev.model,
            "created_unix": rev.created_unix, "files": rev.files.len(), "head": self.head().as_deref() == Some(rev.id.as_str()) },
            "manifest": manifest }))
    }

    /// Working-tree status relative to HEAD, without committing anything.
    pub fn status(&self) -> Result<Value> {
        let files = tree_files(&self.dir)?;
        let tree = tree_id(&files)?;
        let head = self.head();
        let head_rev = match &head {
            Some(h) => Some(self.load(h)?),
            None => None,
        };
        let base = head_rev.as_ref().map(|r| r.files.clone()).unwrap_or_default();
        let head_tree = head_rev.as_ref().map(|r| r.token.clone());
        let mut changed = Vec::new();
        for (f, d) in &files {
            match base.get(f) {
                None => changed.push(json!({ "file": f, "kind": "added" })),
                Some(b) if b != d => changed.push(json!({ "file": f, "kind": "modified" })),
                _ => {}
            }
        }
        for f in base.keys().filter(|f| !files.contains_key(*f)) {
            changed.push(json!({ "file": f, "kind": "removed" }));
        }
        Ok(json!({ "ok": true, "head": head, "head_tree": head_tree, "tree": tree,
                   "dirty": head_tree.as_deref() != Some(tree.as_str()), "changed": changed,
                   // capability flags for out-of-process writers: detect support instead of guessing by version
                   "features": FEATURES }))
    }

    pub fn blob_text(&self, digest: &str) -> Option<String> {
        String::from_utf8(self.cache.blobs().get(digest).ok()?).ok()
    }
}

/// A revision record as a log line.
fn log_line(r: &Revision, event: &str) -> Value {
    let mut o = json!({
        "id": r.id, "parents": r.parents, "parent": r.parents.first(), "tree": r.token, "message": r.message,
        "created_unix": r.created_unix, "event": event,
        "head_before": r.parents.first(), "author": r.author,
    });
    if let Some(m) = o.as_object_mut() {
        if !r.prompt.is_empty() {
            m.insert("prompt".into(), json!(r.prompt));
        }
        if let Some(x) = &r.model {
            m.insert("model".into(), json!(x));
        }
        if let Some(x) = &r.take {
            m.insert("take".into(), json!(x));
        }
    }
    o
}
