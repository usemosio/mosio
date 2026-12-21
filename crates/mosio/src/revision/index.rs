//! The stat cache (`.mosio/index.json`) and the working-tree digests it speeds up.

use super::*;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct IndexEntry {
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime_ns: i128,
    pub ctime_ns: i128,
    pub digest: String,
    /// the file's mtime or ctime was not older than the disk clock when it was stat'd: it may still change inside the
    /// same timestamp tick, so the entry is never trusted (an index from before this field counts as racy)
    #[serde(default = "yes")]
    pub racy: bool,
}

pub(super) fn yes() -> bool {
    true
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Index {
    pub entries: BTreeMap<String, IndexEntry>,
}

pub(crate) fn stat_entry(path: &Path) -> Result<IndexEntry> {
    let m = crate::platform::stamp(&std::fs::symlink_metadata(path)?);
    Ok(IndexEntry { dev: m.dev, ino: m.ino, size: m.size, mtime_ns: m.mtime_ns, ctime_ns: m.ctime_ns, digest: String::new(), racy: true })
}

/// The project disk's own clock: the mtime the filesystem gives a file created in `.mosio/` right now. `None` when
/// that is not possible (no `.mosio/`, read-only): then nothing is trusted and no index is written.
pub(super) fn disk_clock(dir: &Path) -> Option<i128> {
    pub(super) static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if !dir.join(".mosio").is_dir() {
        return None;
    }
    // a `.tmp*` name: a crash between create and remove leaves a file the next lock holder sweeps
    let rel = PathBuf::from(format!(".mosio/.tmp-clock-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let root = crate::safefs::Root::open(dir).ok()?;
    let f = root.create_excl(&rel, 0o600).ok()?;
    let m = f.metadata();
    drop(f);
    let _ = root.remove_file(&rel);
    m.ok().map(|m| crate::platform::stamp(&m).mtime_ns)
}

/// Whether a file stat'd with these times may still change without the times changing, given the disk clock.
pub(super) fn is_racy(e: &IndexEntry, clock: Option<i128>) -> bool {
    clock.is_none_or(|c| e.mtime_ns >= c || e.ctime_ns >= c)
}

pub(super) fn read_index(dir: &Path) -> Index {
    std::fs::read(dir.join(".mosio/index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The index file's own mtime, as its filesystem wrote it.
pub(super) fn index_mtime_ns(dir: &Path) -> Option<i128> {
    let m = std::fs::metadata(dir.join(".mosio/index.json")).ok()?;
    Some(crate::platform::stamp(&m).mtime_ns)
}

/// Best effort: a read-only project still works, only slower; the index is never a project file.
pub(super) fn write_index(dir: &Path, idx: &Index) {
    if dir.join(".mosio").is_dir()
        && let Ok(b) = serde_json::to_vec(idx)
        && let Ok(root) = crate::safefs::Root::open(dir)
    {
        let _ = root.write_atomic_volatile(Path::new(".mosio/index.json"), &b);
    }
}

#[cfg(test)]
thread_local! {
    /// files `tree_files` had to hash on this thread (tests assert the cache was used)
    pub(super) static HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// path → BLAKE3 of every tracked file (the same digests a commit stores), using and refreshing the stat cache.
pub fn tree_files(dir: &Path) -> Result<BTreeMap<String, String>> {
    let old = read_index(dir);
    let bound = index_mtime_ns(dir);
    // taken before any file is stat'd: a file whose times are older than it cannot change unseen afterwards
    let clock = disk_clock(dir);
    let mut new = Index::default();
    let mut files = BTreeMap::new();
    let mut rehashed = false;
    for f in tracked_files(dir)? {
        let p = dir.join(&f);
        let mut e = stat_entry(&p)?;
        let cached = old.entries.get(&f).filter(|o| {
            !o.racy
                && o.dev == e.dev
                && o.ino == e.ino
                && o.size == e.size
                && o.mtime_ns == e.mtime_ns
                && o.ctime_ns == e.ctime_ns
                && bound.is_some_and(|b| e.mtime_ns <= b && e.ctime_ns <= b)
        });
        e.digest = match cached {
            Some(o) => o.digest.clone(),
            None => {
                rehashed = true;
                #[cfg(test)]
                HASHED.with(|h| h.set(h.get() + 1));
                crate::cache::hash_file(&p)?
            }
        };
        e.racy = is_racy(&e, clock);
        files.insert(f.clone(), e.digest.clone());
        new.entries.insert(f, e);
    }
    if clock.is_some() && (rehashed || new.entries.len() != old.entries.len()) {
        write_index(dir, &new);
    }
    // a partial clone's files that are not downloaded yet stand for themselves (so the tree is not seen as changed)
    for (p, d) in crate::sync::lazy_files(dir) {
        if !files.contains_key(&p) && std::fs::symlink_metadata(dir.join(&p)).is_err() {
            files.insert(p, d);
        }
    }
    Ok(files)
}

/// Tell the stat cache what was just written: `placed` is (path, digest) of files this process wrote from a verified
/// blob, so their digest is known and the next `tree_files` need not read them again. Waits (bounded) for the disk
/// clock to pass the files' times, since an entry is trusted only when it is older than the clock; on a coarse clock
/// (FAT) the entries stay racy and are simply re-hashed once. Best effort.
pub(super) fn remember(dir: &Path, placed: &[(String, String)]) {
    let mut idx = read_index(dir);
    let mut stats = Vec::new();
    let mut floor = 0;
    for (path, digest) in placed {
        let Ok(mut e) = stat_entry(&dir.join(path)) else { continue };
        e.digest = digest.clone();
        floor = floor.max(e.mtime_ns).max(e.ctime_ns);
        stats.push((path, e));
    }
    let mut clock = disk_clock(dir);
    for _ in 0..50 {
        if clock.is_none_or(|c| c > floor) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
        clock = disk_clock(dir);
    }
    if clock.is_none() {
        return;
    }
    for (path, mut e) in stats {
        e.racy = is_racy(&e, clock);
        idx.entries.insert(path.clone(), e);
    }
    write_index(dir, &idx);
}

pub(crate) fn tree_id(files: &BTreeMap<String, String>) -> Result<String> {
    Ok(blake3::hash(serde_json::to_string(files)?.as_bytes()).to_hex()[..16].to_string())
}

/// The working-tree token: the revision id a commit of the current tree would get.
pub fn tree_token(dir: &Path) -> Result<String> {
    tree_id(&tree_files(dir)?)
}
