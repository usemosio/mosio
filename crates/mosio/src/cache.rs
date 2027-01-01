//! Two stores (Bazel-style): an action cache `ac/` (key -> entry JSON) and a
//! content-addressed blob store `cas/` (BLAKE3 -> bytes) behind the [`BlobStore`] trait (`store.rs`). Writes are temp +
//! rename. A blob is re-hashed on every read; a missing, truncated or corrupt blob is a miss, never served (A15).

use crate::store::{BlobStore, FsBlobStore};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use crate::store::{hash_file, is_digest};

/// The cache key schema (format 1 `key_schema` 1): a closed list of key components (docs/ARCHITECTURE.md). Adding,
/// removing or changing a component is a schema bump, which invalidates every entry by construction.
pub const KEY_SCHEMA: &str = "mosio-key/1";
/// The engine that wrote an entry (informational header next to `schema`).
pub const ENGINE_VERSION: &str = mosio_telemetry::release_version!();

/// Renders hold this file shared, the scene-run trim exclusively.
const FRAMES_LOCK: &str = "frames.lock";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub schema: String,
    pub blob: String,
    /// raw pre-encode RGBA BLAKE3 per frame (the oracle's input for cache hits)
    pub frames: Vec<String>,
    pub stateful: bool,
    pub inputs: serde_json::Value,
    /// scene runs only: PNG blobs of the frames before the body (transition in) and after it (transition out); of an
    /// mnext scene one blob for all of them (`cli/engine_cache.rs`)
    #[serde(default)]
    pub head: Vec<String>,
    #[serde(default)]
    pub tail: Vec<String>,
}

/// One action-cache entry file as `list_entries` finds it.
pub struct EntryFile {
    pub key: String,
    pub modified: std::time::SystemTime,
    pub size: u64,
}

pub struct Cache {
    pub root: PathBuf,
    /// the cache directory as a descriptor: writes below it never follow a symlink
    base: crate::safefs::Root,
    blobs: FsBlobStore,
}

impl Cache {
    /// Open the cache of a project: `.mosio/cache` below `project`, reached without following any link (a project
    /// can plant `.mosio` or `.mosio/cache` as a symlink to somewhere else).
    pub fn open_project(project: &Path) -> Result<Cache> {
        let root = crate::safefs::Root::open(project)?;
        let base = root.sub(Path::new(".mosio/cache"), true)?;
        base.mkdir_all(Path::new("ac"))?;
        let blobs = FsBlobStore::new(base.sub(Path::new("cas"), true)?, project.join(".mosio/cache/cas"))
            .with_scratch(base.sub(Path::new("mat"), true)?, project.join(".mosio/cache/mat"));
        Ok(Cache { root: project.join(".mosio/cache"), base, blobs })
    }

    /// `explicit` (an operator-chosen cache directory) or the project's own cache.
    pub fn open_for(project: &Path, explicit: Option<&Path>) -> Result<Cache> {
        match explicit {
            Some(d) => Cache::open(d),
            None => Cache::open_project(project),
        }
    }

    /// Open a cache in a directory the caller chose or created itself (temp dirs, `--cache-dir`).
    pub fn open(root: &Path) -> Result<Cache> {
        std::fs::create_dir_all(root.join("ac"))?;
        std::fs::create_dir_all(root.join("cas"))?;
        let base = crate::safefs::Root::open(root)?;
        let blobs = FsBlobStore::new(base.sub(Path::new("cas"), true)?, root.join("cas"))
            .with_scratch(base.sub(Path::new("mat"), true)?, root.join("mat"));
        Ok(Cache { root: root.to_path_buf(), base, blobs })
    }

    /// Write a small side file below the cache directory (atomic, no link followed).
    pub fn write_aux(&self, rel: &Path, bytes: &[u8]) -> Result<()> {
        self.base.write_atomic(rel, bytes, false)
    }

    /// Hold the scene-run frames of this cache while a render reads and writes them (shared, best effort: a file system
    /// without locks refuses `claim_frames` too). Released on drop.
    pub fn hold_frames(&self) -> Option<std::fs::File> {
        let f = self.base.open_lock(Path::new(FRAMES_LOCK)).ok()?;
        f.lock_shared().ok()?;
        Some(f)
    }

    /// Claim the scene-run frames to delete some; `None` while a render holds them.
    pub fn claim_frames(&self) -> Result<Option<std::fs::File>> {
        let f = self.base.open_lock(Path::new(FRAMES_LOCK))?;
        match f.try_lock() {
            Ok(()) => Ok(Some(f)),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// The blob store (`cas/`).
    pub fn blobs(&self) -> &dyn BlobStore {
        &self.blobs
    }

    pub fn fs_blobs(&self) -> &FsBlobStore {
        &self.blobs
    }

    #[cfg(test)]
    pub fn blob_path(&self, digest: &str) -> PathBuf {
        self.blobs.path_of(digest)
    }

    /// Store a file's bytes; returns its digest. Identical content is stored once; an existing blob is reused only
    /// if it still hashes to its name (a corrupt one is replaced).
    pub fn put_file(&self, src: &Path) -> Result<String> {
        Ok(self.blobs.put_path(src, None)?)
    }

    /// Store a file a revision tracks, whose digest the caller already knows (from the stat cache). The blob is written
    /// only if the CAS has none of that name and size; text is compressed and large media is chunked (the digest stays
    /// the whole file's). A corrupt one is caught by `verified_blob` on read.
    pub fn put_file_known(&self, src: &Path, digest: &str) -> Result<()> {
        self.blobs.put_tracked(src, Some(digest))?;
        Ok(())
    }

    pub fn put_bytes(&self, bytes: &[u8]) -> Result<String> {
        let d = blake3::hash(bytes).to_hex().to_string();
        self.blobs.put(&d, bytes)?;
        Ok(d)
    }

    /// A blob that exists and still hashes to its name.
    pub fn verified_blob(&self, digest: &str) -> Option<PathBuf> {
        self.blobs.verified_path(digest)
    }

    fn entry_path(&self, key: &str) -> PathBuf {
        self.root.join("ac").join(&key[..2]).join(format!("{key}.json"))
    }

    pub fn get(&self, key: &str) -> Option<(Entry, PathBuf)> {
        if !is_digest(key) {
            return None;
        }
        let e: Entry = serde_json::from_slice(&std::fs::read(self.entry_path(key)).ok()?).ok()?;
        if e.schema != KEY_SCHEMA {
            return None;
        }
        let blob = self.verified_blob(&e.blob)?;
        Some((e, blob))
    }

    pub fn put(&self, key: &str, e: &Entry) -> Result<()> {
        // header: `schema` (the key schema) and the engine that wrote the entry
        let mut v = serde_json::to_value(e)?;
        v["engine_version"] = ENGINE_VERSION.into();
        self.base.write_atomic(&Path::new("ac").join(&key[..2]).join(format!("{key}.json")), &serde_json::to_vec_pretty(&v)?, false)
    }

    /// Every action-cache entry file (`ac/<2 hex>/<key>.json`), without reading any of them.
    pub fn list_entries(&self) -> Vec<EntryFile> {
        let mut out = Vec::new();
        for p in 0..=255u8 {
            let sub = format!("{p:02x}");
            let Ok(names) = self.base.list(&Path::new("ac").join(&sub)) else { continue };
            for n in names {
                let Some(key) = n.strip_suffix(".json").filter(|k| is_digest(k)) else { continue };
                if let Ok(m) = std::fs::symlink_metadata(self.root.join("ac").join(&sub).join(&n))
                    && m.is_file()
                {
                    out.push(EntryFile { key: key.to_string(), modified: m.modified().unwrap_or(std::time::UNIX_EPOCH), size: m.len() });
                }
            }
        }
        out
    }

    /// An entry as written, without checking its schema or that its blobs exist (`get` does both).
    pub fn read_entry(&self, key: &str) -> Option<Entry> {
        if !is_digest(key) {
            return None;
        }
        serde_json::from_slice(&std::fs::read(self.entry_path(key)).ok()?).ok()
    }

    /// Delete one entry file (only `mosio gc` does, under the project lock). A missing entry is fine.
    pub fn remove_entry(&self, key: &str) -> Result<()> {
        anyhow::ensure!(is_digest(key), "E_CACHE: bad digest {key}");
        match self.base.remove_file(&Path::new("ac").join(&key[..2]).join(format!("{key}.json"))) {
            Err(_) if !self.entry_path(key).exists() => Ok(()),
            r => r,
        }
    }

    pub fn size_bytes(&self) -> u64 {
        fn walk(p: &Path) -> u64 {
            std::fs::read_dir(p)
                .map(|rd| {
                    rd.flatten().map(|e| if e.path().is_dir() { walk(&e.path()) } else { e.metadata().map(|m| m.len()).unwrap_or(0) }).sum()
                })
                .unwrap_or(0)
        }
        walk(&self.root)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_blob_is_a_miss_and_is_replaced_on_store() {
        let root = std::env::temp_dir().join(format!("mosio-cache-test-{}", std::process::id()));
        let c = Cache::open(&root).unwrap();
        let d = c.put_bytes(b"segment bytes").unwrap();
        let e = Entry {
            schema: KEY_SCHEMA.into(),
            blob: d.clone(),
            frames: vec![],
            stateful: false,
            inputs: serde_json::Value::Null,
            head: vec![],
            tail: vec![],
        };
        let key = blake3::hash(b"unit key").to_hex().to_string();
        c.put(&key, &e).unwrap();
        assert!(c.get(&key).is_some());
        std::fs::write(c.blob_path(&d), b"trunc").unwrap(); // corrupt in place
        assert!(c.verified_blob("not-a-digest").is_none(), "a malformed digest is a miss, never a panic");
        assert!(c.get(&key).is_none(), "corrupt blob must be a miss");
        assert_eq!(c.put_bytes(b"segment bytes").unwrap(), d);
        assert!(c.get(&key).is_some(), "re-storing the same content must repair the blob");
        std::fs::remove_dir_all(&root).ok();
    }
}
