//! The budget of the hybrid scene runs. A hybrid render keeps every HTML frame as a lossless PNG blob (1 to 3 MB each
//! at 1080x1920), and every edit of a scene stores a whole new run, so without a limit a short video fills gigabytes.
//! After each render the runs are cut back to a byte budget: the runs of the current render are kept first, then the
//! newest. The encoded windows stay, so an unchanged video (or an undo) still renders from the cache; a scene whose run
//! was dropped is captured again only when a window that shows it changes.

use super::*;

/// Bytes of scene-run frames a project keeps (`MOSIO_FRAME_CACHE_MB` overrides it).
pub const DEFAULT_FRAME_BUDGET: u64 = 1 << 30;

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Trimmed {
    /// scene runs dropped
    pub runs: usize,
    pub blobs: u64,
    pub bytes: u64,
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
/// unknown). A frame that a kept run, another entry or a revision names stays, and so does one written or reused after the
/// run was stored.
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
            runs.push(Run {
                current: current.contains(&ef.key),
                key: ef.key,
                written: ef.modified,
                frames: scene_manifest(&st, &e).into_iter().chain(e.head).chain(e.tail).collect(),
                manifest: e.blob,
            });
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
        if held.saturating_add(new) <= budget {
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
    let mut f = Findings::default();
    let (recs, _) = revision_records(&st, &mut f);
    if f.count(Sev::Error) > 0 {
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
        if m.modified <= written && store.delete(&d).is_ok() {
            out.blobs += 1;
            out.bytes += m.size;
        }
    }
    Ok(Some(out))
}
