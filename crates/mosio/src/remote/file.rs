use super::*;

// ------------------------------------------------------------------------------------------------ file remote

/// A bare store in a directory.
pub struct FileRemote {
    pub(super) dir: PathBuf,
    pub(super) root: Root,
    pub(super) blobs: FsBlobStore,
    pub(super) heads: FsRefStore,
    pub(super) tags: FsRefStore,
    pub(super) limits: Limits,
}

impl FileRemote {
    pub fn open(path: &Path, create: bool) -> Result<FileRemote> {
        let shown = path.display();
        if !path.exists() {
            if !create {
                return Err(sync_err("E_REMOTE_UNREACHABLE", format!("{shown} does not exist")));
            }
            std::fs::create_dir_all(path).map_err(|e| sync_err("E_REMOTE_UNREACHABLE", format!("cannot create {shown}: {e}")))?;
        }
        if !path.is_dir() {
            return Err(sync_err("E_REMOTE_STORE", format!("{shown} is not a directory")));
        }
        let marker = path.join(MARKER);
        match std::fs::read(&marker) {
            Ok(b) if b.starts_with(b"mosio.remote/") => {}
            Ok(_) => return Err(sync_err("E_REMOTE_STORE", format!("{shown}/{MARKER} is not a Mosio remote marker"))),
            Err(_) => {
                let empty = std::fs::read_dir(path)?.next().is_none();
                if !(empty && create) {
                    return Err(sync_err(
                        "E_REMOTE_STORE",
                        format!("{shown} is not a Mosio remote store (no {MARKER}); push creates one in an empty directory"),
                    ));
                }
                std::fs::write(&marker, MARKER_TEXT)?;
            }
        }
        let root = Root::open(path)?;
        for d in ["revs", "refs/heads", "refs/tags", "logs/refs/heads", "logs/refs/tags"] {
            root.mkdir_all(Path::new(d))?;
        }
        let blobs = FsBlobStore::new(root.sub(Path::new("objects"), true)?, path.join("objects"));
        let heads = FsRefStore::new(path, "heads").map_err(|e| ref_err(e, "heads"))?;
        let tags = FsRefStore::new(path, "tags").map_err(|e| ref_err(e, "tags"))?;
        Ok(FileRemote { dir: path.to_path_buf(), root, blobs, heads, tags, limits: Limits::default() })
    }

    /// The size limits this store enforces (the server reads them from the environment).
    pub fn with_limits(mut self, limits: Limits) -> FileRemote {
        self.limits = limits;
        self
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// A revision record of this store with its files (path -> digest) read from its tree; `None` when it is not here.
    /// Read only.
    pub(crate) fn read_revision(&self, id: &str) -> Option<Revision> {
        if !is_rev_id(id) {
            return None;
        }
        let mut r: Revision = serde_json::from_slice(&self.rev_bytes(id).ok().flatten()?).ok()?;
        r.files = crate::tree::flatten(&self.blobs, &r.tree).unwrap_or_default();
        Some(r)
    }

    /// The text of a blob (`None` when missing or not UTF-8) and the size of a blob, for readers of the store.
    pub(crate) fn blob_text(&self, digest: &str) -> Option<String> {
        String::from_utf8(self.blobs.get(digest).ok()?).ok()
    }

    pub(crate) fn blob_size(&self, digest: &str) -> Option<u64> {
        self.blobs.form_of(digest).map(|(_, size)| size)
    }

    /// How many revision records the store holds.
    pub(crate) fn revision_count(&self) -> usize {
        std::fs::read_dir(self.dir.join("revs"))
            .map(|rd| rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".json")).count())
            .unwrap_or(0)
    }

    pub(super) fn rev_rel(id: &str) -> PathBuf {
        Path::new("revs").join(format!("{id}.json"))
    }

    pub(super) fn rev_exists(&self, id: &str) -> bool {
        is_rev_id(id) && self.root.ident(&Self::rev_rel(id)).ok().flatten().is_some()
    }

    pub(super) fn rev_bytes(&self, id: &str) -> Result<Option<Vec<u8>>> {
        self.root.read(&Self::rev_rel(id), MAX_REV_RECORD).map_err(|e| sync_err("E_REMOTE_STORE", format!("{e:#}")))
    }

    pub(super) fn parents(&self, id: &str) -> Vec<String> {
        self.rev_bytes(id).ok().flatten().and_then(|b| serde_json::from_slice::<Revision>(&b).ok()).map(|r| r.parents).unwrap_or_default()
    }

    /// `true` when `anc` is `of` or one of its ancestors.
    pub(super) fn is_ancestor(&self, anc: &str, of: &str) -> bool {
        let mut seen = BTreeSet::new();
        let mut stack = vec![of.to_string()];
        while let Some(c) = stack.pop() {
            if c == anc {
                return true;
            }
            if seen.len() > MAX_WALK || !seen.insert(c.clone()) {
                continue;
            }
            stack.extend(self.parents(&c));
        }
        false
    }

    pub(super) fn lock(&self) -> Result<std::fs::File> {
        let f = self.root.open_lock(Path::new("remote.lock"))?;
        // released when the file is dropped
        crate::platform::lock_exclusive(&f).map_err(|e| sync_err("E_REMOTE_STORE", format!("locking the store: {e}")))?;
        Ok(f)
    }

    /// Everything a revision record needs is here: its parents' records, its trees, and every file its trees name.
    pub(super) fn check_closure(&self, r: &Revision) -> Result<()> {
        for p in &r.parents {
            if !is_rev_id(p) {
                return Err(sync_err("E_SYNC_PROTOCOL", format!("revision {} lists {p:?} as a parent", r.id)));
            }
            if !self.rev_exists(p) {
                return Err(sync_err("E_SYNC_MISSING", format!("revision {} needs its parent {p}, which the remote does not have", r.id)));
            }
        }
        let (mut trees, mut files) = (Vec::new(), BTreeMap::new());
        crate::tree::walk(&self.blobs, &r.tree, &mut trees, &mut files)
            .map_err(|e| sync_err("E_SYNC_MISSING", format!("revision {} needs a tree object the remote does not have: {e:#}", r.id)))?;
        if revision::tree_id(&files)? != r.token {
            return Err(sync_err("E_SYNC_HASH", format!("revision {}: its tree token does not match the files of its tree", r.id)));
        }
        for (path, d) in &files {
            if !self.blobs.has(d).unwrap_or(false) || !self.blobs.chunk_defects(d, false).is_empty() {
                return Err(sync_err(
                    "E_SYNC_MISSING",
                    format!("revision {} needs {path} ({d}), which the remote does not have in full", r.id),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn put_rev(&self, id: &str, bytes: &[u8]) -> Result<bool> {
        let r: Revision = serde_json::from_slice(bytes).map_err(|e| sync_err("E_SYNC_PROTOCOL", format!("not a revision record: {e}")))?;
        if r.schema != REVISION_SCHEMA {
            return Err(sync_err(
                "E_SYNC_PROTOCOL",
                format!("revision {id} has schema {:?}; this remote takes {REVISION_SCHEMA}", r.schema),
            ));
        }
        if r.id != id || !is_digest(&r.tree) || revision_id(&r.tree, &r.parents) != id {
            return Err(sync_err(
                "E_SYNC_HASH",
                format!("the record sent as revision {id} is not that revision (its id is not the hash of its tree and parents)"),
            ));
        }
        if self.rev_exists(id) {
            return Ok(false);
        }
        self.check_closure(&r)?;
        self.root.write_atomic(&Self::rev_rel(id), bytes, false).map_err(|e| sync_err("E_REMOTE_STORE", format!("{e:#}")))?;
        Ok(true)
    }

    /// Move a head or a tag by compare-and-swap, under the store lock. Heads move forward only (unless `force`); a tag is
    /// made once and moved only with `force`; neither shares a name with the other kind.
    pub(super) fn cas_named(&self, is_tag: bool, name: &str, old: Option<&str>, new: &str, force: bool, who: &str) -> Result<()> {
        refs::check_ref_name(name)?;
        if !is_rev_id(new) || old.is_some_and(|o| !is_rev_id(o)) {
            return Err(sync_err("E_SYNC_PROTOCOL", "a ref update names revision ids"));
        }
        if !self.rev_exists(new) {
            return Err(sync_err(
                "E_SYNC_MISSING",
                format!("revision {new} has not been uploaded; the remote will not point {name} at it"),
            ));
        }
        let _lock = self.lock()?;
        let (store, other, dir) = if is_tag { (&self.tags, &self.heads, "tags") } else { (&self.heads, &self.tags, "heads") };
        if let Some(t) = other.read(name).map_err(|e| ref_err(e, name))? {
            return Err(tag_exists(name, Some(&t), if is_tag { "take-exists" } else { "tag-exists" }));
        }
        let cur = store.read(name).map_err(|e| ref_err(e, name))?;
        if is_tag {
            if cur.as_deref() != old {
                return Err(tag_exists(name, cur.as_deref(), "moved"));
            }
            if cur.as_deref() == Some(new) {
                return Ok(());
            }
            if cur.is_some() && !force {
                return Err(tag_exists(name, cur.as_deref(), "exists"));
            }
        } else {
            if cur.as_deref() != old {
                return Err(diverged(name, cur.as_deref(), "moved"));
            }
            if let Some(o) = old
                && o != new
                && !force
                && !self.is_ancestor(o, new)
            {
                return Err(diverged(name, Some(o), "not-fast-forward"));
            }
        }
        if old != Some(new) {
            let by: String = who.chars().filter(|c| !c.is_control()).take(100).collect();
            let entry = ReflogEntry {
                old: old.map(String::from),
                new: new.to_string(),
                event: if force { "push-force" } else { "push" }.into(),
                author: None,
                at: refs::now_secs(),
                msg: match (is_tag, force) {
                    (false, false) => format!("push by {by}"),
                    (false, true) => format!("forced update by {by}"),
                    (true, false) => format!("tag push by {by}"),
                    (true, true) => format!("forced tag update by {by}"),
                },
            };
            refs::append_reflog(&self.dir, &format!("logs/refs/{dir}/{name}.jsonl"), &entry)?;
        }
        store.cas_update(name, old, new).map_err(|e| ref_err(e, name))
    }

    /// Remove the heads whose name starts with `prefix` and whose last move is at least `max_age_secs` old (a Hub's
    /// throwaway `ci-*` takes). Each removal is a reflog line (`expire`); the revisions stay until a garbage collection.
    pub fn expire_heads(&self, prefix: &str, max_age_secs: u64) -> Result<Vec<String>> {
        let _lock = self.lock()?;
        let now = refs::now_secs();
        let mut gone = Vec::new();
        for (name, tip) in self.heads.list().map_err(|e| ref_err(e, prefix))? {
            if !name.starts_with(prefix) {
                continue;
            }
            let rel = format!("logs/refs/heads/{name}.jsonl");
            let last = refs::read_reflog(&self.dir, &rel).iter().map(|e| e.at).max().unwrap_or(0);
            if now.saturating_sub(last) < max_age_secs {
                continue;
            }
            self.root.remove_file(Path::new(&format!("refs/heads/{name}")))?;
            let entry = ReflogEntry {
                old: Some(tip.clone()),
                new: tip,
                event: "expire".into(),
                author: None,
                at: now,
                msg: format!("expired after {} days without a push", max_age_secs / 86_400),
            };
            refs::append_reflog(&self.dir, &rel, &entry)?;
            gone.push(name);
        }
        Ok(gone)
    }

    pub(super) fn check_ids(kind: Kind, ids: &[String]) -> Result<()> {
        match ids.iter().find(|i| !kind.valid_id(i)) {
            Some(bad) => Err(sync_err("E_SYNC_PROTOCOL", format!("{bad:?} is not a valid {} id", kind.name()))),
            None => Ok(()),
        }
    }
}
