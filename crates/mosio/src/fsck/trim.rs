//! The budget of the hybrid scene runs. A hybrid render keeps every HTML frame as a lossless PNG blob (1 to 3 MB each
//! at 1080x1920), and every edit of a scene stores a whole new run, so without a limit a short video fills gigabytes.
//! After each render the runs are cut back to a byte budget: the runs of the current render are kept first, then the
//! newest. The encoded windows stay, so an unchanged video (or an undo) still renders from the cache; a scene whose run
//! was dropped is captured again when a window that shows it changes (or under `--fresh`).

use super::*;
use crate::store::BlobStore;

/// Bytes of scene-run frames a project keeps (`MOSIO_FRAME_CACHE_MB` overrides it).
pub const DEFAULT_FRAME_BUDGET: u64 = 1 << 30;

/// The largest scene-run manifest the trim reads: a run of 2,400,000 frames (the project limit) lists about 160 MB.
const MAX_RUN_MANIFEST: u64 = 256 << 20;

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Trimmed {
    /// scene runs dropped
    pub runs: usize,
    /// loose blobs removed, and their bytes
    pub blobs: u64,
    pub bytes: u64,
    /// blobs of dropped runs that stay for `mosio gc`: held in a pack, or not removable now
    pub left: u64,
}

struct Run {
    key: String,
    written: SystemTime,
    current: bool,
    manifest: String,
    frames: BTreeSet<String>,
}

/// The budget from `MOSIO_FRAME_CACHE_MB` (0 keeps no run), else the default.
pub fn frame_budget() -> u64 {
    parse_budget(std::env::var("MOSIO_FRAME_CACHE_MB").ok().as_deref())
}

pub(super) fn parse_budget(v: Option<&str>) -> u64 {
    v.and_then(|t| t.trim().parse::<u64>().ok()).map_or(DEFAULT_FRAME_BUDGET, |mb| mb.saturating_mul(1 << 20))
}

/// Drop the scene runs of `dir`'s own cache that do not fit in `budget`. `current` are the scene keys of the render that
/// just finished. Does nothing (`None`) while another process holds the project lock or another render uses the frames
/// (it never waits: the render is already done), or when the revision store has an error (what its records need is then
/// unknown), or when a run's manifest or the revision records cannot be read completely (what they name is then unknown).
/// A frame that a kept run, another entry or a revision names stays, and so does one written or reused after the run was
/// stored. A budget of 0 drops every run.
pub fn trim_scene_runs(dir: &Path, current: &[String], budget: u64) -> Result<Option<Trimmed>> {
    let st = Store::open(dir)?;
    let Some(_lock) = revision::try_lock(dir)? else { return Ok(None) };
    let cache = st.cache();
    let Some(_frames) = cache.claim_frames()? else { return Ok(None) };
    let store = cache.blobs();
    let mut runs = Vec::new();
    let mut keep: BTreeSet<String> = BTreeSet::new();
    for ef in cache.list_entries() {
        let Some(e) = cache.read_entry(&ef.key) else { continue };
        if e.inputs["unit"] == "scene_frames" {
            let Some(frames) = run_frames(store, &e) else { return Ok(None) };
            runs.push(Run { current: current.contains(&ef.key), key: ef.key, written: ef.modified, frames, manifest: e.blob });
        } else {
            keep.insert(e.blob);
            keep.extend(e.head);
            keep.extend(e.tail);
        }
    }
    runs.sort_by_key(|r| std::cmp::Reverse((r.current, r.written)));
    let mut held = 0u64;
    let mut dropped = Vec::new();
    for r in runs {
        let new: u64 = r.frames.iter().filter(|d| !keep.contains(*d)).map(|d| store.size(d).unwrap_or(0)).sum();
        if budget > 0 && held.saturating_add(new) <= budget {
            held += new;
            keep.extend(r.frames);
            keep.insert(r.manifest);
        } else {
            dropped.push(r);
        }
    }
    if dropped.is_empty() {
        return Ok(Some(Trimmed::default()));
    }
    // every record listed strictly first (the project lock keeps new ones out), then each of them must be among those
    // `revision_records` read: it skips a directory entry it cannot read, which must not let a blob that record names go
    let Some(listed) = listed_revisions(dir) else { return Ok(None) };
    let mut f = Findings::default();
    let (recs, _) = revision_records(&st, &mut f);
    if f.count(Sev::Error) > 0 || !listed.iter().all(|id| recs.contains_key(id)) {
        return Ok(None);
    }
    keep.extend(recs.into_values().flat_map(|r| r.blobs));

    let mut out = Trimmed::default();
    // digest -> when the newest dropped run that lists it was stored
    let mut free: BTreeMap<String, SystemTime> = BTreeMap::new();
    for r in dropped {
        // the entry first: a run is never listed without its frames
        cache.remove_entry(&r.key)?;
        out.runs += 1;
        for d in r.frames.into_iter().chain([r.manifest]).filter(|d| !keep.contains(d)) {
            let t = free.entry(d).or_insert(r.written);
            *t = (*t).max(r.written);
        }
    }
    for (d, written) in free {
        let Ok(m) = store.stat(&d) else { continue };
        if !m.loose {
            out.left += 1; // only in a pack (whose time may be newer): `mosio gc` drops it when it rewrites the pack
            continue;
        }
        if m.modified > written {
            continue; // written or reused after the run was stored
        }
        match store.delete(&d) {
            Ok(()) => {
                out.blobs += 1;
                out.bytes += m.size;
                out.left += u64::from(m.packed);
            }
            Err(e) => {
                out.left += 1;
                eprintln!("mosio: W_FRAME_CACHE: frame {d} of a dropped scene run was not removed ({e}); `mosio gc` frees it later");
            }
        }
    }
    Ok(Some(out))
}

/// The frames a scene run names: its manifest, head and tail. `None` when the manifest cannot be read completely (an
/// unreadable file can look missing to the store, so a missing one counts too): what the run needs is then unknown, so
/// nothing may be deleted. `mosio fsck` reports such a run.
fn run_frames(store: &dyn BlobStore, e: &Entry) -> Option<BTreeSet<String>> {
    let mut out: BTreeSet<String> = e.head.iter().chain(&e.tail).filter(|d| is_digest(d)).cloned().collect();
    if store.size(&e.blob).ok()? > MAX_RUN_MANIFEST {
        return None;
    }
    let list: Vec<String> = serde_json::from_slice(&store.get(&e.blob).ok()?).ok()?;
    out.extend(list.into_iter().filter(|d| is_digest(d)));
    Some(out)
}

/// The ids of every revision record (none when there is no `.mosio/revs` yet); `None` when the directory or one of its
/// entries cannot be read (`revision_records` reads that as fewer records, or an empty history).
fn listed_revisions(dir: &Path) -> Option<BTreeSet<String>> {
    let rd = match std::fs::read_dir(dir.join(".mosio/revs")) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(BTreeSet::new()),
        Err(_) => return None,
    };
    let mut ids = BTreeSet::new();
    for e in rd {
        let n = e.ok()?.file_name().to_string_lossy().into_owned();
        if let Some(id) = n.strip_suffix(".json").filter(|i| is_rev_id(i)) {
            ids.insert(id.to_string());
        }
    }
    Some(ids)
}
