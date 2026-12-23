//! Resuming an interrupted scene run. A scene run is cached as one unit when all of it is rendered; before that, each
//! piece of it (one closed GOP, encoded on its own: `slice_frames`) is stored in the cache as soon as its encoder has
//! finished, under a key derived from the run's key. A render that is killed or cancelled keeps those pieces, and the
//! next render of the same inputs takes them instead of capturing their frames again, so a render that cannot finish
//! in one process still moves forward each time it runs. The pieces are the same bytes an uninterrupted run encodes
//! (each piece has its own encoder), so the joined run is too. Once the run is cached as a whole, its piece entries are
//! removed (`mosio gc` collects their blobs).

use super::*;

/// An encoded piece of a scene run: its file in the work directory and the RGBA hash of each of its frames.
pub(super) struct PieceFile {
    pub(super) file: PathBuf,
    pub(super) hashes: Vec<String>,
}

/// The encoder state of one piece of a run.
pub(super) enum Piece {
    /// no frame captured yet
    Idle,
    /// started by the first page that captured one of its frames
    Open(PieceEnc),
    /// encoded: finished in this render, or taken from the cache (a resumed piece)
    Done(PieceFile),
}

impl Piece {
    /// Every frame of the piece reached its encoder (the encoder may still be flushing).
    fn complete(&self) -> bool {
        matches!(self, Piece::Open(e) if e.order.next == e.order.end)
    }
}

/// The cache key of piece `q` of the scene run whose key is `run`.
pub(crate) fn piece_key(run: &str, q: usize) -> String {
    h(&json!({ "v": VER, "schema": KEY_SCHEMA, "unit": "piece", "run": run, "piece": q }))
}

/// Body frames `[a, b)` of piece `q` of a run with body `start..end`.
fn piece_frames(start: u32, end: u32, len: u32, q: usize) -> (u32, u32) {
    let a = start + q as u32 * len;
    (a, (a + len).min(end))
}

fn piece_count(start: u32, end: u32, len: u32) -> usize {
    (end - start).div_ceil(len.max(1)) as usize
}

/// Piece `q` of run `seg` from the cache, copied into `work` (the run's join consumes its piece files): `None` when the
/// cache has no valid entry for it.
fn cached_piece(cache: &Cache, seg: &Segment, len: u32, q: usize, work: &Path, ext: &str) -> Option<PieceFile> {
    let SegKind::Body { start, end, .. } = seg.kind else { return None };
    let (a, b) = piece_frames(start, end, len, q);
    let (e, blob) = cache.get(&piece_key(&seg.key, q))?;
    if e.frames.len() as u32 != b - a {
        return None;
    }
    let file = work.join(format!("{}.{q}.resumed.{ext}", seg.key));
    std::fs::copy(&blob, &file).ok()?;
    Some(PieceFile { file, hashes: e.frames })
}

/// Frames of run `seg` the cache holds as pieces, and how many pieces that is (`mosio plan`).
pub(crate) fn cached_piece_frames(cache: &Cache, plan: &Plan, seg: &Segment) -> (u32, usize) {
    let SegKind::Body { start, end, .. } = seg.kind else { return (0, 0) };
    let len = plan.slice_frames.max(1);
    let n = piece_count(start, end, len);
    if n < 2 {
        return (0, 0);
    }
    (0..n)
        .filter(|&q| {
            let (a, b) = piece_frames(start, end, len, q);
            cache.get(&piece_key(&seg.key, q)).is_some_and(|(e, _)| e.frames.len() as u32 == b - a)
        })
        .fold((0, 0), |(f, c), q| {
            let (a, b) = piece_frames(start, end, len, q);
            (f + b - a, c + 1)
        })
}

/// The piece slots of body run `i` (cached pieces already `Done` unless `fresh`), with the slices that need no
/// capture marked taken and done: every slice that holds only body frames of a cached piece. A slice that also
/// renders transition edge frames is captured all the same (its body frames are dropped). At least one slice is
/// always left to capture: the worker that captures a run's last slice joins the run. Returns the slots, the
/// `(taken, outs)` of the slices, and the frames taken from the cache.
pub(super) fn resume_run(
    plan: &Plan,
    cache: &Cache,
    i: usize,
    slices: &[(u32, u32)],
    work: &Path,
    fresh: bool,
) -> (Vec<PieceSlot>, Vec<bool>, Vec<Option<SliceOut>>, u32) {
    let seg = &plan.segments[i];
    let SegKind::Body { start, end, .. } = seg.kind else { return (Vec::new(), vec![false; slices.len()], empty_outs(slices.len()), 0) };
    let len = plan.slice_frames.max(1);
    let n = piece_count(start, end, len);
    let ext = plan.preset.container();
    let done: Vec<Option<PieceFile>> =
        (0..n).map(|q| if fresh || n < 2 { None } else { cached_piece(cache, seg, len, q, work, ext) }).collect();
    let mut taken = vec![false; slices.len()];
    let mut outs = empty_outs(slices.len());
    for (k, &(from, to)) in slices.iter().enumerate() {
        let body_only = from >= start && to <= end && to > from;
        if body_only && done.get(((from - start) / len) as usize).is_some_and(Option::is_some) {
            taken[k] = true;
            outs[k] = Some(SliceOut {
                head: Vec::new(),
                tail: Vec::new(),
                stateful: false,
                replayed_first: None,
                next_first: None,
                canary: None,
            });
        }
    }
    if let Some(last) = taken.iter().rposition(|t| *t).filter(|_| taken.iter().all(|t| *t)) {
        taken[last] = false;
        outs[last] = None;
    }
    let resumed: u32 = done
        .iter()
        .enumerate()
        .filter(|(_, d)| d.is_some())
        .map(|(q, _)| {
            let (a, b) = piece_frames(start, end, len, q);
            b - a
        })
        .sum();
    let slots = done.into_iter().map(|d| Arc::new(Mutex::new(d.map_or(Piece::Idle, Piece::Done)))).collect();
    (slots, taken, outs, resumed)
}

fn empty_outs(n: usize) -> Vec<Option<SliceOut>> {
    (0..n).map(|_| None).collect()
}

/// Piece `p` of run `seg_idx` just received its last frame: finish and store every *other* piece of the run whose
/// frames are all in (their encoders had time to flush while this one filled; this one is stored by the next piece
/// that completes, or joined with the run). One slot is locked at a time.
pub(super) fn checkpoint_pieces(sh: &Shared, seg_idx: usize, p: usize, pieces: &[PieceSlot], local: &mut Profile) -> Result<()> {
    for (q, slot) in pieces.iter().enumerate().filter(|(q, _)| *q != p) {
        let mut s = slot.lock_or_recover();
        if !s.complete() {
            continue;
        }
        let Piece::Open(enc) = std::mem::replace(&mut *s, Piece::Idle) else { unreachable!("checked complete") };
        *s = Piece::Done(store_piece(sh, seg_idx, q, enc, local)?);
    }
    Ok(())
}

/// Finish piece `q`'s encoder and store the piece in the cache (blob and an entry under [`piece_key`]).
fn store_piece(sh: &Shared, seg_idx: usize, q: usize, enc: PieceEnc, local: &mut Profile) -> Result<PieceFile> {
    let seg = &sh.plan.segments[seg_idx];
    let d = finish_piece(enc, local)?;
    let t = Instant::now();
    let blob = sh.cache.put_file(&d.file)?;
    let inputs = json!({ "unit": "piece", "run": seg.key, "piece": q });
    let e = Entry { schema: KEY_SCHEMA.into(), blob, frames: d.hashes.clone(), stateful: false, inputs, head: vec![], tail: vec![] };
    sh.cache.put(&piece_key(&seg.key, q), &e)?;
    local.cache_store_ms += t.elapsed().as_secs_f64() * 1000.0;
    // test hooks: die right after the n-th stored piece (MOSIO_FAULT=kill@piece:n), or be cancelled there through the
    // real SIGTERM path (MOSIO_FAULT=cancel@piece:n)
    if crate::lifecycle::fault("kill", "piece") {
        #[cfg(unix)]
        // SAFETY: raise(2) on our own process.
        unsafe {
            libc::raise(libc::SIGKILL)
        };
        #[cfg(not(unix))]
        std::process::exit(137);
    }
    crate::lifecycle::checkpoint(&sh.job, "piece")?;
    Ok(PieceFile { file: d.file, hashes: d.hashes })
}

/// The run `seg` is cached as a whole: its piece entries are no longer needed.
pub(super) fn drop_pieces(cache: &Cache, seg: &Segment, n: usize) {
    for q in 0..n {
        let _ = cache.remove_entry(&piece_key(&seg.key, q));
    }
}
