//! How many window workers fit in memory, and merging their profiles.

use super::*;

pub(super) fn clip_overlaps(c: &RClip, start: u64, end: u64) -> bool {
    let s = c.clip.start as u64;
    s < end && start < s + c.clip.frames as u64
}

/// Memory one window worker holds (bytes, estimate): the segment encoder (x264 lookahead + reference frames in
/// yuv420 plus the rgba input pipe), the compositor (premultiplied f32 canvas, rgba output, layer scratch), the libass
/// caption renderer, and one FFmpeg decoder (process + decoded frame queue) per video clip that can be on screen at
/// once, each at its decode size. Checked against a 1080×1920 hybrid render (docs/media/NATIVE-MEDIA-ARCHITECTURE.md, phase 2).
pub fn window_worker_bytes(width: u32, height: u32, decoders: &[(u32, u32)]) -> u64 {
    const MB: u64 = 1 << 20;
    let px = width as u64 * height as u64;
    let encoder = 64 * MB + px * 96;
    let compositor = px * 40;
    let captions = 32 * MB + px * 8;
    let decode: u64 = decoders.iter().map(|(w, h)| 48 * MB + *w as u64 * *h as u64 * 48).sum();
    // measured peaks run above the sum of the parts (allocator slack, pipe buffers, transient copies)
    (encoder + compositor + captions + decode) * 3 / 2
}

/// Video decoders a window worker may hold at once: per window, the video clips that overlap it (an upper bound of
/// what is on screen together), at their decode sizes; the largest window decides.
pub(super) fn window_decoders(tl: &Timeline, windows: &[usize], plan_windows: &[Window]) -> Vec<(u32, u32)> {
    windows
        .iter()
        .map(|&wi| {
            let w = &plan_windows[wi];
            tl.clips
                .iter()
                .filter(|c| matches!(c.source, Source::Video { .. }) && clip_overlaps(c, w.start, w.end))
                .map(|c| c.dec_size)
                .collect::<Vec<_>>()
        })
        .max_by_key(|d| d.iter().map(|(w, h)| *w as u64 * *h as u64).sum::<u64>())
        .unwrap_or_default()
}

/// Window workers to run: the CPU rule (half the cores, 1..=4) capped by memory, like scene workers
/// (`export::choose_workers`): what fits in 70 % of MemAvailable after a fixed reserve for the process, the shared
/// frame cache and the audio mix. An explicit `--workers` wins. Pure, so it is testable without /proc.
pub fn choose_window_workers(
    requested: Option<usize>,
    windows: usize,
    cpus: usize,
    mem_available: Option<u64>,
    per_worker: u64,
) -> (usize, String) {
    const RESERVE: u64 = 768 << 20;
    let by_cpu = (cpus / 2).clamp(1, 4);
    let by_mem = mem_available.map(|a| ((a as f64 * 0.7) as u64).saturating_sub(RESERVE) / per_worker.max(1)).map(|n| (n as usize).max(1));
    let auto = by_mem.map_or(by_cpu, |m| by_cpu.min(m));
    let n = requested.unwrap_or(auto).max(1).min(windows.max(1));
    let why = format!(
        "cpus={cpus} by_cpu={by_cpu} mem_available_mb={} per_worker_mb={} by_mem={} requested={requested:?} windows={windows} -> {n}",
        mem_available.map_or("?".into(), |a| (a >> 20).to_string()),
        per_worker >> 20,
        by_mem.map_or("?".into(), |m| m.to_string())
    );
    (n, why)
}

/// The run of consecutive missed windows worker `wk` of `workers` takes first, as inclusive window indexes. Windows
/// handed out one by one would give each worker every `workers`-th window, and its decoder would decode, convert
/// and drop the frames of the windows in between (a clip with a long GOP is read forward, not reopened).
pub(super) fn window_run(misses: &[usize], wk: usize, workers: usize) -> Option<(usize, usize)> {
    let (a, b) = (wk * misses.len() / workers.max(1), (wk + 1) * misses.len() / workers.max(1));
    (a < b).then(|| (misses[a], misses[b - 1]))
}

/// The next window for a worker: the earliest queued one of its own run, or, when its run is done, the last queued
/// window of all (taken from the far end, so the worker it belongs to keeps reading forward).
pub(super) fn take_window(queue: &mut VecDeque<usize>, run: Option<(usize, usize)>) -> Option<usize> {
    match run.and_then(|(lo, hi)| queue.iter().position(|&w| w >= lo && w <= hi)) {
        Some(k) => queue.remove(k),
        None => queue.pop_back(),
    }
}

/// Scene runs in the order the window workers need them: the first scene of every worker's run, then the second of
/// each, and so on, so a worker that starts in the middle of the timeline does not wait for the scenes before it.
/// `first_use` is the position (among the missed windows) of the first window that shows a scene.
pub(super) fn scene_order(
    scenes: impl Iterator<Item = usize>,
    first_use: &HashMap<usize, usize>,
    misses: usize,
    workers: usize,
) -> VecDeque<usize> {
    let workers = workers.max(1);
    let mut runs: Vec<Vec<usize>> = vec![Vec::new(); workers];
    let mut scenes: Vec<usize> = scenes.collect();
    scenes.sort_by_key(|s| (first_use.get(s).copied().unwrap_or(0), *s));
    for s in scenes {
        let at = first_use.get(&s).copied().unwrap_or(0);
        // the run that holds missed window `at` (the inverse of `window_run`'s split)
        let wk = (0..workers).find(|&k| at < (k + 1) * misses / workers).unwrap_or(workers - 1);
        runs[wk].push(s);
    }
    let longest = runs.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest).flat_map(|i| runs.iter().filter_map(move |r| r.get(i).copied())).collect()
}

pub(super) fn mem_available() -> Option<u64> {
    crate::export::available_mb().map(|mb| (mb * 1024.0 * 1024.0) as u64)
}

pub(super) fn merge(a: &mut HProfile, b: &HProfile) {
    a.decode_ms += b.decode_ms;
    a.composite_ms += b.composite_ms;
    a.layers_occluded += b.layers_occluded;
    a.html_png_decode_ms += b.html_png_decode_ms;
    a.captions_ms += b.captions_ms;
    a.encode_ms += b.encode_ms;
    a.stream_copy_ms += b.stream_copy_ms;
    a.decoder_seeks += b.decoder_seeks;
    a.frames_decoded += b.frames_decoded;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workers_take_consecutive_windows() {
        let misses: Vec<usize> = (0..10).collect();
        assert_eq!(window_run(&misses, 0, 2), Some((0, 4)));
        assert_eq!(window_run(&misses, 1, 2), Some((5, 9)));
        // more workers than windows: the spare ones have no run and only help
        assert_eq!(window_run(&[3], 0, 2), None);
        assert_eq!(window_run(&[3], 1, 2), Some((3, 3)));
        let mut q: VecDeque<usize> = misses.iter().copied().collect();
        let (a, b) = (window_run(&misses, 0, 2), window_run(&misses, 1, 2));
        assert_eq!([take_window(&mut q, a), take_window(&mut q, b), take_window(&mut q, a)], [Some(0), Some(5), Some(1)]);
        // a worker whose run is done takes from the far end of what is left
        let mut q: VecDeque<usize> = [2, 3, 4].into();
        assert_eq!(take_window(&mut q, b), Some(4));
        assert_eq!(take_window(&mut q, None), Some(3));
        assert_eq!(take_window(&mut q, a), Some(2));
        assert_eq!(take_window(&mut q, a), None);
    }

    #[test]
    fn scenes_are_rendered_in_the_order_the_runs_need_them() {
        // four scenes over ten missed windows, two workers: each worker's first scene comes first
        let first: HashMap<usize, usize> = [(0, 0), (1, 2), (2, 5), (3, 7)].into();
        assert_eq!(scene_order(0..4, &first, 10, 2), VecDeque::from([0, 2, 1, 3]));
        assert_eq!(scene_order(0..4, &first, 10, 1), VecDeque::from([0, 1, 2, 3]));
        // every scene is queued once, whatever the split
        let mut all: Vec<usize> = scene_order(0..4, &first, 10, 3).into_iter().collect();
        all.sort();
        assert_eq!(all, [0, 1, 2, 3]);
        assert!(scene_order(0..0, &first, 0, 2).is_empty());
    }
}
