//! Revisions: a revision is a content-addressed snapshot of the project tree. Since `mosio.revision/2` the tree is a
//! set of `mosio.tree/1` objects (one per directory) in the blob store, whose files are blobs keyed by the BLAKE3 of
//! their bytes (`.mosio/cache/cas`, the same digests the render cache uses). A revision's id is the hash of its root
//! tree and its parents, so identical trees on the same parent share an id and rollback is a checkout: every segment key
//! is computed from file contents, so a rolled-back tree hits the cache everywhere without any revision logic in the
//! cache. HEAD names a take (a branch); the tip of each take is a file in `.mosio/refs/heads/` and every move of it is
//! a line in that take's reflog (see `refs.rs`).
//!
//! Concurrency: the *working-tree token* is the id a commit of the current tree would get (computed without
//! committing), so `tree == HEAD` means a clean tree. Every mutation (edit, commit, rollback, render) runs under an
//! exclusive project lock (`.mosio/lock`, flock) and may carry preconditions (`Base`): the expected tree token and/or
//! HEAD. They are checked under the lock, so check-and-write is atomic across processes; a mismatch is
//! `E_REVISION_CONFLICT` with `{base, current}`. External edits change the tree token, so they are caught too.
//! All files are written as temp + rename in the same directory (mode preserved, file and directory fsynced): a
//! process crash never leaves a truncated scene.
//!
//! Token cost: a stat cache (`.mosio/index.json`, path → dev/inode/size/mtime/ctime → BLAKE3) avoids re-hashing
//! unchanged files. An entry is trusted only if its file's mtime and ctime were strictly older than the project
//! disk's own clock when the file was stat'd (git's racy-clean rule, with the clock read from the filesystem: a
//! scratch file is created in `.mosio/`, its mtime is the disk's "now", then it is removed). That is right on FAT's
//! 2 s steps, network shares (server clock) and future-dated files, which a host-clock window is not. Each entry
//! records the verdict (`racy`); a racy entry is re-hashed and un-flagged once the clock has moved past it. The
//! index file's own mtime, as the filesystem wrote it, is a second bound: no entry newer than it is trusted.
//! ctime cannot be set back by an unprivileged writer, so a content change that keeps size, mtime, ctime and inode
//! would need a clock change or root. That is the residual risk.
//!
//! Non-CLI writers that already hold the lock can hand it to a mosio child: open `.mosio/lock`, `flock(LOCK_EX)`,
//! clear FD_CLOEXEC, and run mosio with `MOSIO_LOCK_FD=<fd>`.

use crate::cache::Cache;
use crate::refs::{self, Head, ReflogEntry};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod checkout;
mod diff;
mod edit;
mod index;
mod migrate;
mod model;
mod store;
#[cfg(test)]
mod tests;

pub use self::diff::*;
pub use self::edit::*;
pub use self::index::*;
pub use self::migrate::*;
pub use self::model::*;
pub use self::store::*;

/// A failed precondition. Displays as `E_REVISION_CONFLICT: …`; the CLI adds `details` from the fields.
#[derive(Debug, Clone, Serialize)]
pub struct Conflict {
    /// "tree" (working-tree token) or "revision" (HEAD)
    pub kind: &'static str,
    pub base: String,
    pub current: String,
}

impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "E_REVISION_CONFLICT: base {} {} is not the current {} {}", self.kind, self.base, self.kind, self.current)
    }
}

impl std::error::Error for Conflict {}

/// Preconditions of a mutation, checked under the project lock.
#[derive(Debug, Clone, Default)]
pub struct Base {
    /// expected working-tree token
    pub tree: Option<String>,
    /// expected HEAD revision id ("none" = no revision yet)
    pub rev: Option<String>,
}

/// Exclusive project lock (`.mosio/lock`, flock). Released on drop, also when the process dies. An inherited lock
/// (`MOSIO_LOCK_FD`) stays with the parent that owns it.
pub struct ProjectLock {
    _file: Option<std::fs::File>,
}

/// Revision-concurrency capabilities reported by `mosio status`.
pub const FEATURES: &[&str] = &[
    "base_tree",
    "base_rev",
    "lock_fd_handoff",
    "stat_cache",
    "rollback_snapshot",
    "revision_v1",
    "head_tree",
    "idempotency_key",
    "author",
    "revision_v2",
    "takes",
    "tags",
    "reflog",
    "undo",
    "merge",
];

/// How long a mutation waits for another one to finish before failing with `E_PROJECT_LOCKED`.
pub const LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// A lock handed over by the parent process (`MOSIO_LOCK_FD=<fd>`): the fd must refer to this project's
/// `.mosio/lock`, and its open file description must hold (or be able to take) the exclusive lock.
/// Windows: the value is an inherited handle; see `mosio_winfs::check_inherited_lock`.
#[cfg(windows)]
fn inherited_lock(dir: &Path) -> Result<Option<ProjectLock>> {
    let Ok(v) = std::env::var("MOSIO_LOCK_FD") else { return Ok(None) };
    mosio_winfs::check_inherited_lock(dir, &v)
        .map_err(|e| anyhow::anyhow!("E_PROJECT_LOCKED: MOSIO_LOCK_FD={v} is not {}: {e}", dir.join(".mosio/lock").display()))?;
    Ok(Some(ProjectLock { _file: None }))
}

#[cfg(unix)]
fn inherited_lock(dir: &Path) -> Result<Option<ProjectLock>> {
    use std::os::unix::fs::MetadataExt;
    let Ok(v) = std::env::var("MOSIO_LOCK_FD") else { return Ok(None) };
    let fd: i32 = v.parse().map_err(|_| anyhow::anyhow!("E_PROJECT_LOCKED: MOSIO_LOCK_FD={v} is not a descriptor"))?;
    let want = std::fs::metadata(dir.join(".mosio/lock"))
        .map_err(|_| anyhow::anyhow!("E_PROJECT_LOCKED: MOSIO_LOCK_FD given but {} does not exist", dir.join(".mosio/lock").display()))?;
    // SAFETY: an all-zero libc::stat is a valid value of this plain C struct.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: fstat writes into a struct we own; a bad fd only returns an error.
    let rc = unsafe { libc::fstat(fd, &mut st) };
    let (dev, ino) = crate::unixfd::dev_ino(&st);
    if rc != 0 || dev != want.dev() || ino != want.ino() {
        bail!("E_PROJECT_LOCKED: MOSIO_LOCK_FD={fd} is not {}", dir.join(".mosio/lock").display());
    }
    // re-locking an open file description that already holds the lock succeeds at once; one that does not either
    // takes it now or fails (someone else holds it)
    // SAFETY: flock on a valid descriptor (checked above); we never close it.
    if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        bail!("E_PROJECT_LOCKED: MOSIO_LOCK_FD={fd} does not hold the project lock and another process does");
    }
    Ok(Some(ProjectLock { _file: None }))
}

/// A directory without `mosio.json` is not a project: refuse before anything (`.mosio/`, a lock, a revision) is
/// created in it, so `mosio commit` on the wrong directory leaves it untouched. An empty directory (nothing but
/// `.mosio`) is allowed, and so is a directory that already has a revision store (`.mosio/`; the agent host's
/// shadow trees for semantic diffs): it is how a new project starts, for example an agent creating one, whose first commit
/// brings `mosio.json` in.
fn require_project(dir: &Path) -> Result<()> {
    if dir.join("mosio.json").is_file() || dir.join(".mosio").is_dir() {
        return Ok(());
    }
    let others = std::fs::read_dir(dir).map(|d| d.filter_map(Result::ok).filter(|e| e.file_name() != ".mosio").count()).unwrap_or(1);
    anyhow::ensure!(others == 0, "E_NOT_A_PROJECT: {} has no mosio.json (mosio init creates a project)", dir.display());
    Ok(())
}

pub fn lock(dir: &Path) -> Result<ProjectLock> {
    require_project(dir)?;
    let root = crate::safefs::Root::open(dir)?;
    root.mkdir_all(Path::new(".mosio"))?;
    if let Some(l) = inherited_lock(dir)? {
        return Ok(l);
    }
    let f = root.open_lock(Path::new(".mosio/lock"))?;
    let deadline = std::time::Instant::now() + LOCK_WAIT;
    loop {
        if crate::platform::try_lock_exclusive(&f) {
            return Ok(ProjectLock { _file: Some(f) });
        }
        crate::lifecycle::global().check("waiting for the project lock")?;
        if std::time::Instant::now() > deadline {
            bail!("E_PROJECT_LOCKED: another mosio process has held {} for {LOCK_WAIT:?}", dir.join(".mosio/lock").display());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The project lock if it is free right now (no waiting); `None` when another process holds it.
pub(crate) fn try_lock(dir: &Path) -> Result<Option<ProjectLock>> {
    if std::env::var("MOSIO_LOCK_FD").is_ok() {
        return inherited_lock(dir).map(|l| l.or(Some(ProjectLock { _file: None })));
    }
    let root = crate::safefs::Root::open(dir)?;
    root.mkdir_all(Path::new(".mosio"))?;
    let f = root.open_lock(Path::new(".mosio/lock"))?;
    Ok(crate::platform::try_lock_exclusive(&f).then_some(ProjectLock { _file: Some(f) }))
}

/// Write `bytes` to `dst` (a path below the project `root`) atomically: a random temp file in the same directory
/// with `dst`'s mode, fsynced, renamed, then the directory fsynced. No symlink below `root` is followed.
pub fn atomic_write(root: &Path, dst: &Path, bytes: &[u8]) -> Result<()> {
    crate::safefs::Root::open(root)?.write_atomic(under(root, dst)?, bytes, true)
}

/// `dst` relative to `root`, which it must stay below.
fn under<'a>(root: &Path, dst: &'a Path) -> Result<&'a Path> {
    dst.strip_prefix(root).with_context(|| format!("E_PATH: {} is not below {}", dst.display(), root.display()))
}

/// Copy `src` over `dst` (below the project `root`) atomically (mode of `dst` kept, data and directory fsynced). On a
/// filesystem that can share extents (reflink) the copy shares the blob's data blocks.
fn atomic_copy(root: &Path, src: &Path, dst: &Path) -> Result<()> {
    let mut f = std::fs::File::open(src).with_context(|| format!("opening {}", src.display()))?;
    crate::safefs::Root::open(root)?.write_atomic_clone(under(root, dst)?, &mut f).map(drop)
}

/// A `.tmp*` file older than this is a leftover of a writer that died between write and rename. Younger ones may
/// belong to a writer staging a large copy before it takes the lock, so they are left alone.
const STALE_TMP: std::time::Duration = std::time::Duration::from_secs(600);

/// Remove stale `.tmp*` files left in the project tree. Called under the project lock.
fn sweep_tmp(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            // `.mosio/` is swept too (revision, log, HEAD and index writes use the same temp + rename), except the CAS,
            // which manages its own temp names
            if (d == dir && name == "out") || (d == dir.join(".mosio") && name == "cache") {
                continue;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t)
                    if t.is_file()
                        && name.starts_with(".tmp")
                        && e.metadata()
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|m| m.elapsed().ok())
                            .is_some_and(|a| a > STALE_TMP) =>
                {
                    let _ = std::fs::remove_file(e.path());
                }
                _ => {}
            }
        }
    }
}

/// Run a mutation under the project lock after checking `base`.
pub fn guarded<T>(dir: &Path, base: &Base, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
    match guarded_with(dir, base, None, f)? {
        Guarded::Ran(t) => Ok(t),
        Guarded::Replayed(r) => bail!("E_REVISION: unexpected replay of {}", r.id),
    }
}

/// The outcome of [`guarded_with`].
pub enum Guarded<T> {
    Ran(T),
    /// the idempotency key was already used from this base: the original revision, nothing was run
    Replayed(Box<Revision>),
}

/// [`guarded`] with an optional idempotency key. A retry with a key that already produced a revision, while HEAD is
/// still that revision or the retry names the same base, returns that revision without running `f` (checked before
/// the base check, since the first attempt moved HEAD). Reusing a key for a different change is refused.
pub fn guarded_with<T>(dir: &Path, base: &Base, key: Option<(&str, &str)>, f: impl FnOnce(&Store) -> Result<T>) -> Result<Guarded<T>> {
    let _lock = lock(dir)?;
    // the writes below sync once, before HEAD moves and again before the lock is released (`durable`)
    crate::durable::batch(|| {
        sweep_tmp(dir);
        migrate_all(dir)?;
        let st = Store::open_locked(dir)?;
        if let Some((k, fingerprint)) = key {
            check_idempotency_key(k)?;
            if let Some(r) = st.replay(k, fingerprint)? {
                return Ok(Guarded::Replayed(Box::new(r)));
            }
        }
        st.check(base)?;
        f(&st).map(Guarded::Ran)
    })
}
