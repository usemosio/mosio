//! The blob store behind a trait. A blob is addressed by the BLAKE3-256 hex digest of its whole bytes (the id the render
//! cache keys and the SDK already use), whatever form it is stored in; callers go through [`BlobStore`], so another
//! backend (a remote store) can replace the directory without touching the revision store or the render cache.
//!
//! `FsBlobStore` keeps a blob in one of these forms (a blob may briefly have more than one; loose forms win over packs):
//!
//! | form    | where                          | what                                                              |
//! |---------|--------------------------------|-------------------------------------------------------------------|
//! | raw     | `<2 hex>/<id>`                 | the bytes (what `.mosio/cache/cas` has always held)               |
//! | zstd    | `<2 hex>/<id>.z`               | a zstd frame; text files of a revision (1 KiB to 64 MiB)          |
//! | chunked | `<2 hex>/<id>.m` + `chunks/`   | a `mosio.chunks/1` manifest; large non-text files of a revision   |
//! | packed  | `packs/pack-<name>.{pack,idx}` | any of the above inside a pack (`mosio gc --pack`)                |
//!
//! A chunk is `chunks/<2 hex>/<chunk id>` (raw bytes, BLAKE3 of the chunk). The whole-file digest is never changed by
//! how a blob is stored, so render cache keys stay what they were. Only files that a revision tracks are compressed or
//! chunked (`put_tracked`); render-cache blobs stay raw.
//!
//! Behaviour kept from the cache this was lifted out of: a blob is re-hashed whenever it is trusted, a missing,
//! truncated or corrupt blob is a miss (never served), and an existing blob is reused instead of rewritten. Reusing a
//! blob refreshes its modification time (a pack's, for a packed one), so `mosio gc` (which spares anything newer than
//! its expiry) never collects a blob a writer has just found already present and is about to reference.
//!
//! Range reads verify what they return only when the blob is chunked (each chunk is re-hashed); a range of a raw blob
//! is read as is, because verifying it would mean reading the whole file. `mosio fsck` is the check for those.

use crate::chunk::{Chunker, Manifest, Params};
use crate::pack::{self, KIND_BLOB, KIND_CHUNK, KIND_MANIFEST};
use crate::safefs::Root;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

mod blob_store;
mod fs;
mod packing;
#[cfg(test)]
mod tests;
mod transfer;

pub use self::fs::*;

/// The largest text blob that is compressed in memory, and the largest compressed blob that is decompressed.
pub const MAX_ZSTD_RAW: u64 = 256 << 20;
const TEXT_ZSTD_MAX: u64 = 64 << 20;
const TEXT_ZSTD_MIN: u64 = 1024;
/// A tracked file at least this big (and not text) is stored as chunks.
pub const CHUNK_MIN_SIZE: u64 = 4 << 20;
const ZSTD_LEVEL: i32 = 3;
const MAX_MANIFEST_BYTES: u64 = 64 << 20;
const MAX_IDX_BYTES: u64 = 1 << 30;

/// What went wrong in a store operation. Displays with its `E_` code.
#[derive(Debug)]
pub enum StoreError {
    /// the id is not a 64-digit hex BLAKE3 digest
    BadId(String),
    Missing(String),
    /// the stored bytes do not hash to their name
    Corrupt(String),
    /// the bytes given to `put` do not hash to the id
    Mismatch {
        id: String,
        actual: String,
    },
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::BadId(d) => write!(f, "E_CACHE: bad digest {d}"),
            StoreError::Missing(d) => write!(f, "E_CACHE: blob {d} is missing"),
            StoreError::Corrupt(d) => write!(f, "E_CACHE: blob {d} does not hash to its name"),
            StoreError::Mismatch { id, actual } => write!(f, "E_CACHE: bytes for blob {id} hash to {actual}"),
            StoreError::Io(m) => write!(f, "E_CACHE: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

fn io(what: &str, e: impl std::fmt::Display) -> StoreError {
    StoreError::Io(format!("{what}: {e}"))
}

/// How a blob is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlobKind {
    Raw,
    Zstd,
    Chunked,
}

/// A stored blob as `list` and `stat` describe it. `size` is what the blob occupies as its own object (the manifest of
/// a chunked blob; its chunks are listed by `FsBlobStore::list_chunks`); `modified` is the newest loose copy's mtime,
/// or the pack's for a blob that is only packed.
#[derive(Debug, Clone)]
pub struct BlobMeta {
    pub id: String,
    pub size: u64,
    pub modified: SystemTime,
    pub kind: BlobKind,
    /// a loose file holds it
    pub loose: bool,
    /// a pack holds it
    pub packed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutOutcome {
    Stored,
    /// an intact blob of that id was already there
    Exists,
}

/// The state of one blob, from its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ok,
    Missing,
    Corrupt,
}

/// A chunk a chunked blob needs that is not usable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunkDefect {
    Missing(String),
    Corrupt(String),
}

pub trait BlobStore: Send + Sync {
    fn has(&self, id: &str) -> Result<bool, StoreError>;
    /// The bytes of a blob, re-hashed before they are returned.
    fn get(&self, id: &str) -> Result<Vec<u8>, StoreError>;
    /// Store `bytes` under `id`, which must be their BLAKE3 digest. Idempotent.
    fn put(&self, id: &str, bytes: &[u8]) -> Result<PutOutcome, StoreError>;
    /// Stream a file in. With `known`, the digest the caller already has (the stat cache): an existing blob of the same
    /// size is reused without hashing anything. Returns the digest.
    fn put_path(&self, src: &Path, known: Option<&str>) -> Result<String, StoreError>;
    /// Like `put_path` for a file a revision tracks: the store may compress or chunk it. The digest is the whole file's.
    fn put_tracked(&self, src: &Path, known: Option<&str>) -> Result<String, StoreError> {
        self.put_path(src, known)
    }
    /// A local file holding the verified bytes of `id`, `None` when the blob is missing or corrupt. A blob that is not
    /// stored as one raw file is assembled into a scratch file first.
    fn verified_path(&self, id: &str) -> Option<PathBuf>;
    /// The bytes of a blob as a stream. The digest is checked at the end: a mismatch is the last read's error, so a
    /// writer that fails on it never publishes the file.
    fn open_reader(&self, id: &str) -> Result<Box<dyn Read + '_>, StoreError>;
    /// `len` bytes from `off` (fewer at the end of the blob, none past it).
    #[cfg_attr(not(test), expect(dead_code, reason = "a remote store reads ranges of large chunks; nothing in the CLI does yet"))]
    fn read_range(&self, id: &str, off: u64, len: u64) -> Result<Vec<u8>, StoreError>;
    /// Every blob. Order is unspecified.
    fn list(&self) -> Result<Vec<BlobMeta>, StoreError>;
    fn stat(&self, id: &str) -> Result<BlobMeta, StoreError>;
    fn size(&self, id: &str) -> Result<u64, StoreError> {
        self.stat(id).map(|m| m.size)
    }
    /// Re-hash a blob. Only `mosio fsck` and `mosio gc` look at blobs this way.
    fn health(&self, id: &str) -> Result<Health, StoreError>;
    /// Remove a blob. Only `mosio gc` calls this, under the project lock.
    fn delete(&self, id: &str) -> Result<(), StoreError>;
}

/// What went wrong in a ref operation.
#[derive(Debug)]
pub enum RefError {
    /// the ref is not at the value the caller expected; `current` is where it is (`None` = it does not exist)
    Conflict {
        current: Option<String>,
    },
    /// not a valid ref name or revision id
    Bad(String),
    Io(String),
}

impl std::fmt::Display for RefError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RefError::Conflict { current } => {
                write!(f, "E_SYNC_DIVERGED: the ref is at {}, not where the update expected", current.as_deref().unwrap_or("nothing"))
            }
            RefError::Bad(m) => write!(f, "{m}"),
            RefError::Io(m) => write!(f, "E_REMOTE_STORE: {m}"),
        }
    }
}

impl std::error::Error for RefError {}

/// Named pointers to revisions, with compare-and-swap. Refs sit behind their own small trait, not in the blob store,
/// because a remote needs a conditional write for them and has no use for one on blobs.
pub trait RefStore: Send + Sync {
    /// The revision `name` points at; `None` when the ref does not exist.
    fn read(&self, name: &str) -> Result<Option<String>, RefError>;
    /// Point `name` at `new` if it is at `old` now (`None` = it must not exist yet); otherwise `RefError::Conflict`
    /// with where it is.
    fn cas_update(&self, name: &str, old: Option<&str>, new: &str) -> Result<(), RefError>;
    /// `(name, tip)` of every valid ref, by name.
    fn list(&self) -> Result<Vec<(String, String)>, RefError>;
}

/// [`RefStore`] over `<base>/refs/<kind>/<name>` files: a project's `.mosio` (kind `heads`, or `remotes/<name>` for
/// remote-tracking refs) or a bare remote store. The compare-and-swap runs under an exclusive lock on `<base>/refs.lock`
/// and the write is temp + rename, so two processes racing on one ref get exactly one winner.
pub struct FsRefStore {
    root: Root,
    kind: String,
}

const MAX_REF_BYTES: u64 = 256;

impl FsRefStore {
    pub fn new(base: &Path, kind: &str) -> Result<FsRefStore, RefError> {
        let root = Root::open(base).map_err(|e| RefError::Io(format!("{e:#}")))?;
        Ok(FsRefStore { root, kind: kind.to_string() })
    }

    fn rel(&self, name: &str) -> PathBuf {
        Path::new("refs").join(&self.kind).join(name)
    }

    fn check(name: &str) -> Result<(), RefError> {
        crate::refs::check_ref_name(name).map_err(|e| RefError::Bad(format!("{e:#}")))
    }

    fn read_unlocked(&self, name: &str) -> Result<Option<String>, RefError> {
        let b = self.root.read(&self.rel(name), MAX_REF_BYTES).map_err(|e| RefError::Io(format!("{e:#}")))?;
        Ok(b.map(|b| String::from_utf8_lossy(&b).trim().to_string()).filter(|s| crate::revision::is_rev_id(s)))
    }
}

impl RefStore for FsRefStore {
    fn read(&self, name: &str) -> Result<Option<String>, RefError> {
        Self::check(name)?;
        self.read_unlocked(name)
    }

    fn cas_update(&self, name: &str, old: Option<&str>, new: &str) -> Result<(), RefError> {
        Self::check(name)?;
        if !crate::revision::is_rev_id(new) {
            return Err(RefError::Bad(format!("E_REVISION: {new:?} is not a revision id")));
        }
        let lock = self.root.open_lock(Path::new("refs.lock")).map_err(|e| RefError::Io(format!("{e:#}")))?;
        // released when `lock` is dropped
        crate::platform::lock_exclusive(&lock).map_err(|e| RefError::Io(format!("locking the refs: {e}")))?;
        let cur = self.read_unlocked(name)?;
        if cur.as_deref() != old {
            return Err(RefError::Conflict { current: cur });
        }
        self.root.write_atomic(&self.rel(name), format!("{new}\n").as_bytes(), false).map_err(|e| RefError::Io(format!("{e:#}")))
    }

    fn list(&self) -> Result<Vec<(String, String)>, RefError> {
        let names = self.root.list(&Path::new("refs").join(&self.kind)).map_err(|e| RefError::Io(format!("{e:#}")))?;
        let mut out = Vec::new();
        for n in names {
            if n.starts_with(".tmp") || Self::check(&n).is_err() {
                continue;
            }
            if let Some(t) = self.read_unlocked(&n)? {
                out.push((n, t));
            }
        }
        out.sort();
        Ok(out)
    }
}

/// A BLAKE3 hex digest as the store writes it (also checked wherever one is read from JSON, since it becomes a path).
pub fn is_digest(d: &str) -> bool {
    d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn hash_file(p: &Path) -> anyhow::Result<String> {
    use anyhow::Context;
    let mut h = blake3::Hasher::new();
    // memory-mapped for large files (blake3 falls back to reads for small ones)
    h.update_mmap(p).with_context(|| format!("hashing {}", p.display()))?;
    Ok(h.finalize().to_hex().to_string())
}

fn looks_text(head: &[u8]) -> bool {
    !head.contains(&0) && std::str::from_utf8(head).map_or_else(|e| e.error_len().is_none(), |_| true)
}

fn read_capped(p: &Path, cap: u64) -> Result<Vec<u8>, StoreError> {
    let mut f = crate::safefs::open_nofollow(p).map_err(|e| io("opening", e))?;
    let n = f.metadata().map_err(|e| io("stat", e))?.len();
    if n > cap {
        return Err(StoreError::Io(format!("{} is {n} bytes, over the {cap} byte limit", p.display())));
    }
    let mut buf = Vec::with_capacity(n as usize);
    f.read_to_end(&mut buf).map_err(|e| io("reading", e))?;
    Ok(buf)
}

fn unzstd(data: &[u8]) -> Result<Vec<u8>, StoreError> {
    let mut out = Vec::new();
    let dec = zstd::stream::read::Decoder::new(data).map_err(|e| io("zstd", e))?;
    dec.take(MAX_ZSTD_RAW + 1).read_to_end(&mut out).map_err(|e| io("zstd", e))?;
    if out.len() as u64 > MAX_ZSTD_RAW {
        return Err(StoreError::Io("zstd blob is larger than the limit".into()));
    }
    Ok(out)
}
