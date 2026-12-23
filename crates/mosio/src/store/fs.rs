//! The file-system blob store: its pack and partial types, paths, packs in memory and the forms a blob takes.

use super::*;

/// A pack that is on disk, with its index in memory.
#[derive(Debug)]
pub struct PackFile {
    pub name: String,
    pub idx: pack::Index,
    pub path: PathBuf,
    pub modified: SystemTime,
    pub size: u64,
}

#[derive(Default)]
pub(super) struct PackCache {
    pub(super) names: Vec<String>,
    pub(super) packs: Vec<Arc<PackFile>>,
}

/// One way a blob is stored.
pub(super) enum Form {
    Raw(PathBuf),
    Zst(PathBuf),
    Man(PathBuf),
    Packed(Arc<PackFile>, pack::Entry),
}

/// What `check_packs` found.
#[derive(Debug, Default)]
pub struct PackCheck {
    pub packs: usize,
    pub bytes: u64,
    /// `(pack name, problem)`
    pub corrupt: Vec<(String, String)>,
    /// an index whose pack file is not there
    pub missing: Vec<String>,
    /// `.pack` files with no index, and index-less leftovers: `(path, bytes, mtime)`
    pub orphans: Vec<(PathBuf, u64, SystemTime)>,
}

/// What `pack_loose` did.
#[derive(Debug, Default)]
pub struct PackOutcome {
    pub packs: Vec<String>,
    pub objects: usize,
    pub bytes: u64,
    pub skipped: usize,
}

/// What `rewrite_pack` did: bytes of the pack and index before and after, and how many records were dropped.
#[derive(Debug)]
pub struct PackRewrite {
    pub old_bytes: u64,
    pub new_bytes: u64,
    pub dropped: usize,
}

/// A partial copy of a blob being received (or uploaded): a locked file, written at its end, published by
/// [`FsBlobStore::finish_partial`] once it is whole and hashes to the blob's id. Bytes are hashed as they are written
/// (what an earlier writer left is hashed once, when the copy is opened), so publishing does not read the file again.
pub struct Partial {
    pub(super) file: std::fs::File,
    pub(super) id: String,
    /// the BLAKE3 of the first `hashed` bytes of the copy
    pub(super) hasher: blake3::Hasher,
    pub(super) hashed: u64,
}

impl Partial {
    /// Bytes held so far.
    pub fn held(&self) -> u64 {
        self.file.metadata().map_or(0, |m| m.len())
    }

    /// Bytes the running hash covers: all that is held unless a write failed half way.
    pub fn hashed(&self) -> u64 {
        self.hashed
    }

    /// Start over: drop what is held.
    pub fn restart(&mut self) -> Result<(), StoreError> {
        self.file.set_len(0).map_err(|e| io("truncating partial copy", e))?;
        std::io::Seek::seek(&mut self.file, std::io::SeekFrom::Start(0)).map_err(|e| io("seeking partial copy", e))?;
        self.hasher.reset();
        self.hashed = 0;
        Ok(())
    }
}

impl std::io::Write for Partial {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = std::io::Write::write(&mut self.file, buf)?;
        if let Some(written) = buf.get(..n) {
            self.hasher.update(written);
            self.hashed += n as u64;
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        std::io::Write::flush(&mut self.file)
    }
}

pub struct FsBlobStore {
    pub(super) root: Root,
    pub(super) dir: PathBuf,
    pub(super) packs: Mutex<Option<PackCache>>,
    /// where assembled copies of blobs go (`cache/mat`, beside the blob directory so the blob directory only holds blobs)
    pub(super) scratch: Option<(Root, PathBuf)>,
}

impl FsBlobStore {
    /// `root` is the blob directory as a descriptor (writes below it never follow a symlink), `dir` its path.
    pub fn new(root: Root, dir: PathBuf) -> FsBlobStore {
        FsBlobStore { root, dir, packs: Mutex::new(None), scratch: None }
    }

    /// Keep assembled copies of blobs in `dir` (reached through `root`) instead of `mat/` inside the blob directory.
    pub fn with_scratch(mut self, root: Root, dir: PathBuf) -> FsBlobStore {
        self.scratch = Some((root, dir));
        self
    }

    pub fn path_of(&self, id: &str) -> PathBuf {
        self.dir.join(&id[..2]).join(id)
    }

    pub(super) fn path_ext(&self, id: &str, ext: &str) -> PathBuf {
        self.dir.join(&id[..2]).join(format!("{id}.{ext}"))
    }

    pub(super) fn chunk_path(&self, id: &str) -> PathBuf {
        self.dir.join("chunks").join(&id[..2]).join(id)
    }

    pub(super) fn rel(id: &str) -> PathBuf {
        Path::new(&id[..2]).join(id)
    }

    pub(super) fn rel_ext(id: &str, ext: &str) -> PathBuf {
        Path::new(&id[..2]).join(format!("{id}.{ext}"))
    }

    pub(super) fn rel_chunk(id: &str) -> PathBuf {
        Path::new("chunks").join(&id[..2]).join(id)
    }

    pub(super) fn check(id: &str) -> Result<(), StoreError> {
        if is_digest(id) { Ok(()) } else { Err(StoreError::BadId(id.to_string())) }
    }

    /// Mark a blob as just used (best effort).
    pub(super) fn touch(p: &Path) {
        let _ = crate::platform::set_mtime(p, SystemTime::now());
    }

    pub(super) fn intact(&self, id: &str) -> bool {
        let p = self.path_of(id);
        p.is_file() && hash_file(&p).ok().as_deref() == Some(&id.to_ascii_lowercase())
    }

    // ---- packs

    pub(super) fn disk_pack_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .root
            .list(Path::new("packs"))
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.starts_with("pack-") && n.ends_with(".idx"))
            .map(|n| n[5..n.len() - 4].to_string())
            .collect();
        v.sort();
        v
    }

    pub(super) fn load_pack(&self, name: &str) -> Option<PackFile> {
        let idx_path = self.dir.join("packs").join(format!("pack-{name}.idx"));
        let idx = pack::Index::parse(&read_capped(&idx_path, MAX_IDX_BYTES).ok()?).ok()?;
        let path = self.dir.join("packs").join(format!("pack-{name}.pack"));
        let m = std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file())?;
        Some(PackFile { name: name.to_string(), idx, path, modified: m.modified().unwrap_or(SystemTime::UNIX_EPOCH), size: m.len() })
    }

    pub(super) fn reload_packs(&self, names: Vec<String>) -> Vec<Arc<PackFile>> {
        let packs: Vec<Arc<PackFile>> = names.iter().filter_map(|n| self.load_pack(n)).map(Arc::new).collect();
        let mut g = self.packs.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(PackCache { names, packs: packs.clone() });
        packs
    }

    /// The packs of this store (those whose index parses and whose `.pack` is there).
    pub fn packs(&self) -> Vec<Arc<PackFile>> {
        {
            let g = self.packs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = g.as_ref() {
                return c.packs.clone();
            }
        }
        self.reload_packs(self.disk_pack_names())
    }

    pub(super) fn forget_packs(&self) {
        *self.packs.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(super) fn find_in(packs: &[Arc<PackFile>], id: &str, kind: u8) -> Option<(Arc<PackFile>, pack::Entry)> {
        let key = pack::id_bytes(id)?;
        packs.iter().find_map(|p| p.idx.find(&key, kind).map(|e| (p.clone(), e.clone())))
    }

    /// Look a packed object up; on a miss, look once more if packs appeared since they were last read (another
    /// process's gc).
    pub(super) fn find_packed(&self, id: &str, kind: u8) -> Option<(Arc<PackFile>, pack::Entry)> {
        let id = id.to_ascii_lowercase();
        if let Some(r) = Self::find_in(&self.packs(), &id, kind) {
            return Some(r);
        }
        let names = self.disk_pack_names();
        let same = self.packs.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|c| c.names == names);
        if same { None } else { Self::find_in(&self.reload_packs(names), &id, kind) }
    }

    pub(super) fn read_packed(&self, pf: &PackFile, e: &pack::Entry) -> Result<Vec<u8>, StoreError> {
        let f = crate::safefs::open_nofollow(&pf.path).map_err(|x| io("opening pack", x))?;
        let mut stored = vec![0u8; e.stored as usize];
        crate::platform::read_exact_at(&f, &mut stored, e.offset).map_err(|x| io("reading pack", x))?;
        let raw = pack::decode(e, &stored).map_err(|x| io("pack", format!("{x:#}")))?;
        pack::check_record(e, &raw).map_err(|_| StoreError::Corrupt(pack::id_hex(&e.id)))?;
        Ok(raw)
    }

    /// The packs' mtimes carry the age of what they hold; reusing an object refreshes it.
    pub(super) fn touch_packed(&self, id: &str) {
        for kind in [KIND_BLOB, KIND_MANIFEST] {
            if let Some((pf, _)) = self.find_packed(id, kind) {
                Self::touch(&pf.path);
            }
        }
    }

    // ---- forms

    pub(super) fn forms(&self, id: &str) -> Vec<Form> {
        let mut v = Vec::new();
        let p = self.path_of(id);
        if p.is_file() {
            v.push(Form::Raw(p));
        }
        let m = self.path_ext(id, "m");
        if m.is_file() {
            v.push(Form::Man(m));
        }
        let z = self.path_ext(id, "z");
        if z.is_file() {
            v.push(Form::Zst(z));
        }
        for kind in [KIND_BLOB, KIND_MANIFEST] {
            if let Some((pf, e)) = self.find_packed(id, kind) {
                v.push(Form::Packed(pf, e));
            }
        }
        v
    }

    pub(super) fn manifest_of_form(&self, f: &Form, id: &str) -> Option<Manifest> {
        let bytes = match f {
            Form::Man(p) => read_capped(p, MAX_MANIFEST_BYTES).ok()?,
            Form::Packed(pf, e) if e.kind == KIND_MANIFEST => self.read_packed(pf, e).ok()?,
            _ => return None,
        };
        Manifest::parse(&bytes, id).ok()
    }

    /// The chunk list of a chunked blob (`None` for any other).
    pub fn manifest_of(&self, id: &str) -> Option<Manifest> {
        Self::check(id).ok()?;
        self.forms(id).iter().find_map(|f| self.manifest_of_form(f, id))
    }

    pub(super) fn read_chunk(&self, id: &str, len: u64) -> Result<Vec<u8>, StoreError> {
        let want = id.to_ascii_lowercase();
        let mut saw = false;
        if let Ok(b) = read_capped(&self.chunk_path(id), len.max(1)) {
            saw = true;
            if b.len() as u64 == len && blake3::hash(&b).to_hex().as_str() == want {
                return Ok(b);
            }
        }
        if let Some((pf, e)) = self.find_packed(id, KIND_CHUNK) {
            saw = true;
            if let Ok(b) = self.read_packed(&pf, &e)
                && b.len() as u64 == len
            {
                return Ok(b);
            }
        }
        Err(if saw { StoreError::Corrupt(id.to_string()) } else { StoreError::Missing(id.to_string()) })
    }

    pub(super) fn chunk_present(&self, id: &str, len: u64) -> bool {
        std::fs::metadata(self.chunk_path(id)).is_ok_and(|m| m.is_file() && m.len() == len)
            || self.find_packed(id, KIND_CHUNK).is_some_and(|(_, e)| e.raw == len)
    }

    pub(super) fn assemble(&self, m: &Manifest, id: &str) -> Result<Vec<u8>, StoreError> {
        let mut out = Vec::with_capacity(m.size.min(1 << 30) as usize);
        for (c, n) in &m.chunks {
            out.extend_from_slice(&self.read_chunk(c, *n)?);
        }
        if blake3::hash(&out).to_hex().as_str() != id.to_ascii_lowercase() {
            return Err(StoreError::Corrupt(id.to_string()));
        }
        Ok(out)
    }

    pub(super) fn form_bytes(&self, f: &Form, id: &str) -> Result<Vec<u8>, StoreError> {
        let want = id.to_ascii_lowercase();
        let bytes = match f {
            Form::Raw(p) => read_capped(p, u64::MAX)?,
            Form::Zst(p) => unzstd(&read_capped(p, MAX_ZSTD_RAW)?)?,
            Form::Man(_) => {
                let m = self.manifest_of_form(f, id).ok_or_else(|| StoreError::Corrupt(id.to_string()))?;
                return self.assemble(&m, id);
            }
            Form::Packed(pf, e) if e.kind == KIND_MANIFEST => {
                let m = self.manifest_of_form(f, id).ok_or_else(|| StoreError::Corrupt(pf.name.clone()))?;
                return self.assemble(&m, id);
            }
            Form::Packed(pf, e) => self.read_packed(pf, e)?,
        };
        if blake3::hash(&bytes).to_hex().as_str() != want {
            return Err(StoreError::Corrupt(id.to_string()));
        }
        Ok(bytes)
    }

    /// Verify one form completely without holding a chunked blob in memory.
    pub(super) fn form_ok(&self, f: &Form, id: &str) -> bool {
        let m = match f {
            Form::Man(_) => self.manifest_of_form(f, id),
            Form::Packed(_, e) if e.kind == KIND_MANIFEST => self.manifest_of_form(f, id),
            Form::Raw(p) => return hash_file(p).ok().as_deref() == Some(&id.to_ascii_lowercase()),
            _ => return self.form_bytes(f, id).is_ok(),
        };
        let Some(m) = m else { return false };
        let mut h = blake3::Hasher::new();
        for (c, n) in &m.chunks {
            match self.read_chunk(c, *n) {
                Ok(b) => {
                    h.update(&b);
                }
                Err(_) => return false,
            }
        }
        h.finalize().to_hex().as_str() == id.to_ascii_lowercase()
    }

    /// Chunks a chunked blob needs that are missing or (with `full`) do not hash to their id. Empty for a blob that is
    /// not chunked, and for a chunked one whose manifest cannot be read (`health` reports that as corrupt).
    pub fn chunk_defects(&self, id: &str, full: bool) -> Vec<ChunkDefect> {
        let Some(m) = self.manifest_of(id) else { return vec![] };
        let mut out = Vec::new();
        for (c, n) in &m.chunks {
            if full {
                match self.read_chunk(c, *n) {
                    Ok(_) => {}
                    Err(StoreError::Missing(_)) => out.push(ChunkDefect::Missing(c.clone())),
                    Err(_) => out.push(ChunkDefect::Corrupt(c.clone())),
                }
            } else if !self.chunk_present(c, *n) {
                out.push(ChunkDefect::Missing(c.clone()));
            }
        }
        out
    }

    /// The mtime of a loose chunk.
    pub fn chunk_modified(&self, id: &str) -> Option<SystemTime> {
        std::fs::symlink_metadata(self.chunk_path(id)).ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok())
    }

    pub fn delete_chunk(&self, id: &str) -> Result<(), StoreError> {
        Self::check(id)?;
        match self.root.remove_file(&Self::rel_chunk(id)) {
            Ok(()) => Ok(()),
            Err(_) if !self.chunk_path(id).exists() => Ok(()),
            Err(e) => Err(io("deleting chunk", e)),
        }
    }
}
