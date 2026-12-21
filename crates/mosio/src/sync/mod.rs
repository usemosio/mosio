//! `mosio push`, `fetch`, `pull`, `clone` and `fsck --remote`, over any [`Remote`] (a bare store in a directory, or
//! the HTTP protocol).
//!
//! What travels: revision records, tree objects, file blobs and, for the large files the store keeps in pieces, their
//! chunk manifests and chunks. Everything is addressed by its BLAKE3 digest, so a transfer is "ask which ids the other
//! side lacks, send those": the second push of a project whose big video was edited near its end sends the few chunks
//! that changed, not the file. Order of a push: tree objects and small files, then manifests, then chunks, then the
//! revision records (parents first), and only then the ref moves (compare-and-swap). A revision record is the last
//! thing to arrive, so a remote never holds a revision whose content is missing, and an interrupted push is simply run
//! again: what already arrived is skipped. The objects go up through a bounded pool of worker threads (`--jobs`,
//! `MOSIO_SYNC_JOBS`, 4 by default); the revision records and the ref moves are sequential and come after the pool
//! is done, so parallelism changes how fast objects arrive and nothing about what a remote can ever see. A file that
//! is not chunked and is 8 MiB or more is streamed, never held whole in memory, and an interrupted transfer of one
//! resumes from the bytes already on the other side (an offset on upload, a byte range on download); the receiver
//! hashes the whole before it keeps it. Tags travel with takes: a push sends the local tags the remote lacks and
//! creates them (a tag is never moved on the remote unless `--force`), a fetch brings the remote's tags in (a local
//! tag of the same name but another revision is kept and reported).
//!
//! A partial clone (`clone --lazy-media`) fetches revisions and trees and every file except the large chunked ones. The
//! files it left out are listed in `.mosio/lazy.json` (path to digest); the working tree treats them as present
//! (`tree_files`), and anything that reads one downloads it first: `restore_files` and `export_revision` (checkout,
//! rollback, take switch, `--revision` previews) through the blob store, and the render, preview, stills and check
//! commands through [`hydrate`].

use crate::chunk::Manifest;
use crate::mergebase;
use crate::refs::{self, Head, ReflogEntry};
use crate::remote::{self, BATCH, Form, Kind, Limits, Remote, STREAM_BLOCK, SyncError, sync_err, sync_err_with};
use crate::revision::{self, Base, REVISION_SCHEMA, Revision, Store, revision_id};
use crate::store::{BlobStore, FsBlobStore, FsRefStore, RefError, RefStore, StoreError, is_digest};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

mod fetch;
mod fsck;
mod push;
#[cfg(test)]
mod tests;
mod text;
mod transfer;

pub use self::fetch::*;
pub use self::fsck::*;
pub use self::push::*;
pub use self::text::*;
use self::transfer::*;

// ----------------------------------------------------------------------------------------------- partial clones

const LAZY_FILE: &str = ".mosio/lazy.json";
const LAZY_SCHEMA: &str = "mosio.lazy/1";

fn lazy_doc(dir: &Path) -> Option<Value> {
    let b = revision::read_small(dir, LAZY_FILE, 64 << 20)?;
    serde_json::from_slice(&b).ok().filter(|v: &Value| v["schema"] == LAZY_SCHEMA)
}

/// The remote a partial clone fetches missing files from; `None` for an ordinary project.
pub fn lazy_marker(dir: &Path) -> Option<String> {
    lazy_doc(dir)?["remote"].as_str().map(String::from)
}

/// `path -> digest` of the files a partial clone has not downloaded.
pub fn lazy_files(dir: &Path) -> BTreeMap<String, String> {
    lazy_doc(dir)
        .and_then(|v| v["files"].as_object().map(|o| o.iter().filter_map(|(p, d)| Some((p.clone(), d.as_str()?.to_string()))).collect()))
        .unwrap_or_default()
}

fn write_lazy(dir: &Path, remote: &str, files: &BTreeMap<String, String>) -> Result<()> {
    let doc = json!({ "schema": LAZY_SCHEMA, "remote": remote, "files": files });
    revision::atomic_write(dir, &dir.join(LAZY_FILE), &serde_json::to_vec_pretty(&doc)?)
}

/// For a restore of `target` in a partial clone: the files of `target` whose blobs are not in the store (they stay
/// undownloaded). `None` for an ordinary project.
pub fn lazy_plan(dir: &Path, target: &BTreeMap<String, String>, blobs: &dyn BlobStore) -> Option<BTreeMap<String, String>> {
    lazy_marker(dir)?;
    Some(target.iter().filter(|(_, d)| !matches!(blobs.has(d), Ok(true))).map(|(p, d)| (p.clone(), d.clone())).collect())
}

pub fn lazy_store(dir: &Path, files: &BTreeMap<String, String>) -> Result<()> {
    match lazy_marker(dir) {
        Some(r) => write_lazy(dir, &r, files),
        None => Ok(()),
    }
}

/// Download blob `digest` from the remote a partial clone came from. Nothing to do for an ordinary project.
pub fn fetch_promised(dir: &Path, fs: &FsBlobStore, digest: &str) -> Result<()> {
    let Some(name) = lazy_marker(dir) else { return Ok(()) };
    let (_, url) = remote::resolve(dir, Some(&name))?;
    let rem = remote::open_project(&url, false)?;
    pull_blob(&*rem, fs, digest, None, &Limits::from_env()?, &mut Stats::default())
}

/// Download every file a partial clone has left out, into the working tree. Called before commands that read media.
pub fn hydrate(project: &Path) -> Result<usize> {
    if lazy_files(project).is_empty() {
        return Ok(0);
    }
    revision::guarded(project, &Base::default(), |st| st.hydrate_lazy())
}

/// Tips of every remote-tracking ref (`refs/remotes/<remote>/<take>`): gc keeps what they reach.
pub fn remote_tips(dir: &Path) -> Vec<String> {
    let Ok(root) = crate::safefs::Root::open(dir) else { return vec![] };
    let mut out = Vec::new();
    for r in root.list(Path::new(".mosio/refs/remotes")).unwrap_or_default() {
        if let Ok(s) = FsRefStore::new(&dir.join(".mosio"), &format!("remotes/{r}"))
            && let Ok(l) = s.list()
        {
            out.extend(l.into_iter().map(|(_, t)| t));
        }
    }
    out
}

fn tracking(project: &Path, remote: &str) -> Result<FsRefStore> {
    FsRefStore::new(&project.join(".mosio"), &format!("remotes/{remote}")).map_err(|e| anyhow::anyhow!("{e}"))
}

fn set_tracking(project: &Path, remote: &str, take: &str, tip: &str) -> Result<Option<String>> {
    let s = tracking(project, remote)?;
    for _ in 0..3 {
        let old = s.read(take).map_err(|e| anyhow::anyhow!("{e}"))?;
        match s.cas_update(take, old.as_deref(), tip) {
            Ok(()) => return Ok(old),
            Err(RefError::Conflict { .. }) => continue,
            Err(e) => bail!("{e}"),
        }
    }
    bail!("E_REMOTE_STORE: {remote}/{take} keeps changing")
}
