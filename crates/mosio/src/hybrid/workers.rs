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
