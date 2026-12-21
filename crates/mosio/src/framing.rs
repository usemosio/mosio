//! `W_FRAME_EMPTY_BAND`: a vertical frame whose content sits in one small area and leaves a tall band of the safe
//! area with nothing in it (the common 9:16 weakness: a subject at a quarter of the height, the rest bare
//! background). Measured on the captured pixels, so it sees what the viewer sees whatever the markup is.
//!
//! The frame is cut into square blocks (1/80 of the height, 24 px at 1920). A block is busy when its luminance
//! range is above [`BUSY_RANGE`]: an edge, text, a drawing. Flat colour, a gradient and fine paper grain stay
//! below it. A block row with no busy block is empty; the band is the longest run of empty rows inside the safe
//! area (the top and bottom bands that feed UI covers are not judged).

use crate::project::Project;
use serde_json::{Value, json};
use std::path::PathBuf;

/// Luminance range (0..255) inside a block above which it holds content.
pub const BUSY_RANGE: u8 = 64;
/// Top and bottom fractions of a vertical frame that platform UI covers (not judged).
pub const SAFE_TOP: f64 = 0.115;
pub const SAFE_BOTTOM: f64 = 0.22;
/// A band at least this fraction of the frame height is reported.
pub const EMPTY_FRAC: f64 = 0.25;

/// The longest empty band of one frame: `(y0, y1)` in canvas px, or `None` when the frame is not vertical.
pub fn empty_band(rgba: &[u8], w: usize, h: usize) -> Option<(usize, usize)> {
    if w == 0 || h * 5 < w * 6 || rgba.len() < w * h * 4 {
        return None;
    }
    let bs = (h / 80).max(4);
    let lum = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        ((u32::from(rgba[i]) * 54 + u32::from(rgba[i + 1]) * 183 + u32::from(rgba[i + 2]) * 19) >> 8) as u8
    };
    let busy_row = |y0: usize| {
        (0..w / bs).any(|bx| {
            let (mut lo, mut hi) = (u8::MAX, 0u8);
            for y in y0..y0 + bs {
                for x in bx * bs..bx * bs + bs {
                    let l = lum(x, y);
                    lo = lo.min(l);
                    hi = hi.max(l);
                }
            }
            hi - lo > BUSY_RANGE
        })
    };
    let top = (h as f64 * SAFE_TOP).ceil() as usize;
    let bottom = (h as f64 * (1.0 - SAFE_BOTTOM)).floor() as usize;
    let (mut best, mut run_start) = ((0, 0), None);
    let mut y = top;
    while y + bs <= bottom {
        if busy_row(y) {
            run_start = None;
        } else {
            let s = *run_start.get_or_insert(y);
            if y + bs - s > best.1 - best.0 {
                best = (s, y + bs);
            }
        }
        y += bs;
    }
    Some(best)
}

/// Whether the HTML capture is the whole picture of the scene at `start..start+frames` (film frames): no video or
/// image clip is composited over any part of it.
pub fn judged(p: &Project, start: u64, frames: u32) -> bool {
    let end = start + u64::from(frames);
    !p.tracks
        .iter()
        .any(|t| t.kind != "audio" && t.clips.iter().any(|c| u64::from(c.start) < end && u64::from(c.start) + u64::from(c.frames) > start))
}

/// One sampled beat: its frame, band in px and evidence image.
pub struct Beat {
    pub frame: u32,
    pub band: (usize, usize),
    pub image: PathBuf,
}

/// The finding for a scene when at least half its sampled beats leave a band of [`EMPTY_FRAC`] or more.
pub fn finding(scene: &str, beats: &[Beat], h: usize, fps: f64) -> Option<Value> {
    let tall = |b: &&Beat| (b.band.1 - b.band.0) as f64 >= EMPTY_FRAC * h as f64;
    let n = beats.iter().filter(tall).count();
    if beats.is_empty() || n * 2 < beats.len() {
        return None;
    }
    let w = beats.iter().max_by_key(|b| b.band.1 - b.band.0)?;
    let pct = ((w.band.1 - w.band.0) as f64 / h as f64 * 100.0).round();
    Some(json!({ "code": "W_FRAME_EMPTY_BAND", "severity": "warning", "scene": scene, "frame": w.frame,
        "time_s": (f64::from(w.frame) / fps * 1000.0).round() / 1000.0, "evidence_image": w.image,
        "band": [w.band.0, w.band.1], "beats_flagged": n, "beats": beats.len(),
        "detail": format!("{n} of {} sampled beats leave an empty band inside the safe area; the tallest runs y {}..{} px ({pct}% of the height)",
            beats.len(), w.band.0, w.band.1),
        "fix": "fill the vertical frame: scale the hero to 45-65% of the height, split it into two zones, or move the caption or a supporting element into the band (mosio-engine layout.md, vertical rule)" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize, boxes: &[(usize, usize, usize, usize)]) -> Vec<u8> {
        let mut v = vec![240u8; w * h * 4];
        for &(x0, y0, x1, y1) in boxes {
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 4;
                    v[i..i + 3].copy_from_slice(&[20, 20, 20]);
                }
            }
        }
        v
    }

    #[test]
    fn a_small_subject_up_top_leaves_a_tall_band() {
        let (w, h) = (108, 192);
        let (y0, y1) = empty_band(&frame(w, h, &[(10, 25, 50, 60)]), w, h).unwrap();
        assert!((y1 - y0) as f64 >= 0.4 * h as f64, "{y0}..{y1}");
        assert!(y0 >= 56 && y1 <= 150);
    }

    #[test]
    fn a_frame_filled_top_to_bottom_has_no_band() {
        let (w, h) = (108, 192);
        let boxes: Vec<_> = (0..8).map(|i| (10, 20 + i * 20, 90, 30 + i * 20)).collect();
        let (y0, y1) = empty_band(&frame(w, h, &boxes), w, h).unwrap();
        assert!(((y1 - y0) as f64) < 0.1 * h as f64, "{y0}..{y1}");
    }

    #[test]
    fn landscape_is_not_judged_and_flat_grain_is_empty() {
        assert!(empty_band(&frame(192, 108, &[]), 192, 108).is_none());
        let (w, h) = (108, 192);
        let mut v = frame(w, h, &[]);
        for (i, px) in v.chunks_mut(4).enumerate() {
            px[0] = 230 + (i % 7 * 3) as u8; // grain well under the busy range
        }
        let (y0, y1) = empty_band(&v, w, h).unwrap();
        assert!((y1 - y0) as f64 > 0.6 * h as f64);
    }

    #[test]
    fn the_scene_is_flagged_when_half_its_beats_are_bare() {
        let b = |frame, band| Beat { frame, band, image: PathBuf::from(format!("s-{frame}.png")) };
        let h = 1920;
        assert!(finding("s", &[b(0, (300, 900)), b(30, (300, 400))], h, 30.0).is_some());
        let f = finding("s", &[b(0, (300, 900)), b(30, (300, 400)), b(60, (300, 350))], h, 30.0);
        assert!(f.is_none());
        let f = finding("s", &[b(0, (300, 900)), b(30, (220, 1400))], h, 30.0).unwrap();
        assert_eq!(f["frame"], 30);
        assert_eq!(f["band"], json!([220, 1400]));
    }
}
