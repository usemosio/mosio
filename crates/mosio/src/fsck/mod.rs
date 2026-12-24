//! `mosio fsck` and `mosio gc`: integrity of the revision store and the blob store, and collection of what nothing
//! refers to any more.
//!
//! Both run under the project lock (the one commits and edits take), so they never see a half-written revision.
//! `fsck` only reads. `gc` first runs the same structural checks and refuses (`E_GC_DAMAGED`) when any of them is an
//! error, so a store that is already missing objects is never swept.
//!
//! Reachability. A blob is kept when
//!   1. any revision record names it, directly (a file) or through its tree objects. Every record in `.mosio/revs/` is a
//!      root, not only the ones reachable from a take: a record left by a crash is still history. With
//!      `gc --prune-revisions` only the records that a take, a tag, HEAD or a reflog line younger than the reflog
//!      expiry reaches (and records younger than the expiry) are roots, and the others are deleted, or
//!   2. an action-cache entry that is *in use* names it: the entry's own blob, its edge frames and, for a scene run,
//!      the frames its manifest lists. An entry is in use when its key is in a `last-render.json` (the current render
//!      of each video) or it was written less than the expiry ago. Entries that are neither are deleted by `gc`
//!      (they are a cache: the next render recomputes them), which is what lets their blobs go, or
//!   3. it is younger than the expiry (mtime). A writer stages blobs before it takes the lock, and reusing a blob
//!      refreshes its mtime, so a blob a live writer is about to reference is never collected.
//!
//! Severity classes follow the usual split: `error` (the store cannot be trusted: exit code 1), `warning` (wasted
//! space or a cache that will miss) and `info`. Every finding has a stable code and a fix hint.

use crate::cache::{Entry, EntryFile, KEY_SCHEMA};
use crate::pack::{self, KIND_BLOB, KIND_CHUNK};
use crate::refs::{self, Head, ReflogEntry};
use crate::revision::{
    self, MAX_REVISION_BYTES, REVISION_SCHEMA, REVISION_SCHEMA_V1, Store, check_revision_path, is_rev_id, revision_id, tree_id,
};
use crate::store::{BlobKind, BlobMeta, ChunkDefect, Health, PackCheck, is_digest};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, SystemTime};

mod gc;
mod records;
mod report;
mod scan;
#[cfg(test)]
mod tests;
mod trim;

use self::gc::*;
use self::records::*;
pub use self::report::*;
use self::scan::*;
pub use self::trim::*;

/// Unreachable blobs younger than this are kept (and so are cache entries): 14 days, the ADR's grace period.
pub const DEFAULT_EXPIRE_TEXT: &str = "14d";
/// A `.tmp-*` file in the blob store older than this belongs to a writer that died.
const STALE_TMP: Duration = Duration::from_secs(600);
/// Findings listed per code; the rest are only counted (`totals`).
const PER_CODE_LIMIT: usize = 50;
/// A scene-run manifest (a JSON array of frame digests) is read when its blob is at most this big.
const MAX_MANIFEST: u64 = 8 << 20;
const SCHEMA: &str = "mosio.fsck/1";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Sev {
    Error,
    Warning,
    Info,
}

impl Sev {
    fn name(self) -> &'static str {
        match self {
            Sev::Error => "error",
            Sev::Warning => "warning",
            Sev::Info => "info",
        }
    }
}

struct Finding {
    sev: Sev,
    code: &'static str,
    object: Option<String>,
    message: String,
    fix: String,
}

#[derive(Default)]
struct Findings {
    list: Vec<Finding>,
    totals: BTreeMap<&'static str, (Sev, usize)>,
}

impl Findings {
    fn add(&mut self, sev: Sev, code: &'static str, object: Option<&str>, message: String, fix: &str) {
        let t = self.totals.entry(code).or_insert((sev, 0));
        t.1 += 1;
        if t.1 <= PER_CODE_LIMIT {
            self.list.push(Finding { sev, code, object: object.map(String::from), message, fix: fix.to_string() });
        }
    }

    fn count(&self, sev: Sev) -> usize {
        self.totals.values().filter(|(s, _)| *s == sev).map(|(_, n)| n).sum()
    }

    fn first_errors(&self, n: usize) -> Vec<String> {
        self.list.iter().filter(|f| f.sev == Sev::Error).take(n).map(|f| format!("{}: {}", f.code, f.message)).collect()
    }
}

/// What a scan learned, shared by `fsck` and `gc`.
struct Scan {
    f: Findings,
    revisions: usize,
    head: Option<String>,
    blobs: Vec<BlobMeta>,
    /// every chunk of a chunked blob, loose or packed
    chunks: Vec<BlobMeta>,
    /// chunked blob -> the ids of its chunks
    chunk_sets: BTreeMap<String, Vec<String>>,
    packs: PackCheck,
    /// digests named by a revision record
    rev_refs: BTreeSet<String>,
    /// digests named by an entry in use
    cache_refs: BTreeSet<String>,
    cache_entries: usize,
    takes: usize,
    tags: usize,
    prune: Option<Prune>,
    /// entries that are not in use (gc only): neither in a last-render state nor younger than the expiry
    expired_entries: Vec<EntryFile>,
    hashed: bool,
}

impl Scan {
    fn orphans(&self) -> impl Iterator<Item = &BlobMeta> {
        self.blobs.iter().filter(|b| !self.rev_refs.contains(&b.id) && !self.cache_refs.contains(&b.id))
    }
}

struct Rec {
    parents: Vec<String>,
    /// tree objects and file blobs the record needs
    blobs: BTreeSet<String>,
}

/// What `gc --prune-revisions` decided (the scan computes it so a dry run and the real run agree).
#[derive(Default)]
struct Prune {
    /// records nothing reaches any more
    records: Vec<String>,
    /// `(reflog file, lines to keep, lines dropped)` for every reflog that loses lines
    reflogs: Vec<(String, Vec<String>, usize)>,
    /// dropped-take reflogs that are wholly expired
    dropped_logs: Vec<String>,
}

fn s(v: &Value) -> Option<&str> {
    v.as_str()
}

/// Cache keys named by the current render of each video (`last-render.json`, and `videos/<id>/last-render.json`).
fn current_render_keys(dir: &Path) -> BTreeSet<String> {
    let mut files = vec![".mosio/last-render.json".to_string()];
    if let Ok(rd) = std::fs::read_dir(dir.join(".mosio/videos")) {
        files.extend(rd.flatten().map(|e| format!(".mosio/videos/{}/last-render.json", e.file_name().to_string_lossy())));
    }
    let mut keys = BTreeSet::new();
    for f in files {
        let Some(v) = revision::read_small(dir, &f, MAX_REVISION_BYTES).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else {
            continue;
        };
        for list in ["segments", "windows"] {
            for item in v[list].as_array().into_iter().flatten() {
                if let Some(k) = item["key"].as_str().filter(|k| is_digest(k)) {
                    keys.insert(k.to_string());
                }
            }
        }
    }
    keys
}

fn blob_health(st: &Store, blobs: &[BlobMeta]) -> BTreeMap<String, Health> {
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8);
    let chunk = blobs.len().div_ceil(threads).max(1);
    let store = st.cache().blobs();
    let mut out = BTreeMap::new();
    std::thread::scope(|sc| {
        let hs: Vec<_> = blobs
            .chunks(chunk)
            .map(|part| {
                sc.spawn(|| part.iter().map(|b| (b.id.clone(), store.health(&b.id).unwrap_or(Health::Corrupt))).collect::<Vec<_>>())
            })
            .collect();
        for h in hs {
            if let Ok(v) = h.join() {
                out.extend(v);
            }
        }
    });
    out
}

/// `mosio fsck`: check the project's stores. `quick` skips re-hashing blobs (existence only).
pub fn fsck(dir: &Path, quick: bool) -> Result<Value> {
    let st = Store::open(dir)?;
    let _lock = revision::lock(dir)?;
    Ok(report(&scan(&st, quick, None, None)?))
}

/// A lowercase `30s`, `15m`, `12h`, `14d` or `0` / `now` (no grace at all: only safe when nothing else writes).
pub fn parse_expire(t: &str) -> Result<Duration> {
    let t = t.trim();
    if t == "0" || t.eq_ignore_ascii_case("now") {
        return Ok(Duration::ZERO);
    }
    let (n, unit) = t.split_at(t.len().saturating_sub(1));
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => bail!("E_ARGS: --expire {t:?} is not a duration (use 30s, 15m, 12h, 14d, or 0)"),
    };
    let n: u64 = n.parse().map_err(|_| anyhow::anyhow!("E_ARGS: --expire {t:?} is not a duration (use 30s, 15m, 12h, 14d, or 0)"))?;
    Ok(Duration::from_secs(n.saturating_mul(mult)))
}

pub struct GcOpts {
    pub dry_run: bool,
    pub expire: Duration,
    /// also move loose objects that are in use and older than the expiry into pack files
    pub pack: bool,
    /// also delete revision records no take, tag, HEAD or recent reflog line reaches, and expired reflog lines
    pub prune_revisions: bool,
    /// how long a reflog line pins its revisions (with `prune_revisions`)
    pub reflog_expire: Duration,
}

/// `mosio gc`: delete what nothing refers to and that is older than `opts.expire`. With `dry_run`, only report it.
pub fn gc(dir: &Path, opts: &GcOpts) -> Result<Value> {
    let st = Store::open(dir)?;
    let _lock = revision::lock(dir)?;
    gc_locked(&st, opts)
}
