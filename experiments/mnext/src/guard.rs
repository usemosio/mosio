//! The second net under the checks: frames of this render next to the same frames from Chromium.
//! The caller renders a few frames with Chromium into a directory (`mosio frames --png-dir`); every frame that has a
//! picture there is compared as it is drawn, and a frame that is not like its picture stops the render.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Guard { refs: HashMap<u32, PathBuf>, pub min: f64, pub min_part: f64, pub seen: Vec<serde_json::Value> }

/// SSIM of the luma of two BGRA pictures: 8x8 windows every 4 pixels, as FFmpeg's `ssim`. Returns the mean over the frame and the
/// lowest mean over a 64x64 part of it, with where that part is. A small wrong area hardly moves the first and sinks
/// the second.
pub fn ssim(a: &[u8], b: &[u8], w: usize, h: usize) -> (f64, f64, (usize, usize)) {
    let luma = |p: &[u8]| -> Vec<f32> { p.chunks_exact(4).map(|c| 0.0722 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.2126 * c[2] as f32).collect() };
    let (ya, yb) = (luma(a), luma(b));
    let (c1, c2) = ((0.01f64 * 255.0).powi(2), (0.03f64 * 255.0).powi(2));
    let (tw, th) = (w.div_ceil(64), h.div_ceil(64));
    let mut part = vec![(0.0f64, 0u32); tw * th];
    let (mut sum, mut n) = (0.0, 0u64);
    let mut y = 0;
    while y + 8 <= h {
        let mut x = 0;
        while x + 8 <= w {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
            for j in 0..8 { let r = (y + j) * w + x; for i in 0..8 { let (p, q) = (ya[r + i] as f64, yb[r + i] as f64); sa += p; sb += q; saa += p * p; sbb += q * q; sab += p * q; } }
            let (ma, mb) = (sa / 64.0, sb / 64.0);
            let (va, vb, cov) = (saa / 64.0 - ma * ma, sbb / 64.0 - mb * mb, sab / 64.0 - ma * mb);
            let s = ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            sum += s; n += 1;
            let t = &mut part[(y + 4) / 64 * tw + (x + 4) / 64]; t.0 += s; t.1 += 1;
            x += 4;
        }
        y += 4;
    }
    let (mut worst, mut at) = (1.0, (0, 0));
    for (i, (s, k)) in part.iter().enumerate() { if *k > 0 && s / (*k as f64) < worst { worst = s / *k as f64; at = (i % tw * 64, i / tw * 64); } }
    (if n > 0 { sum / n as f64 } else { 1.0 }, worst, at)
}

impl Guard {
    /// The pictures of `dir`: a PNG whose name ends in the number of its frame (`s-00012.png`).
    pub fn open(dir: &Path, min: f64, min_part: f64) -> Result<Self, String> {
        let mut refs = HashMap::new();
        for e in std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("png") { continue; }
            let stem = p.file_stem().unwrap().to_string_lossy().to_string();
            let digits: String = stem.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<Vec<_>>().into_iter().rev().collect();
            if let Ok(f) = digits.parse() { refs.insert(f, p); }
        }
        if refs.is_empty() { return Err(format!("{} has no picture named by its frame", dir.display())); }
        Ok(Guard { refs, min, min_part, seen: vec![] })
    }
    pub fn frames(&self) -> Vec<u32> { let mut f: Vec<u32> = self.refs.keys().copied().collect(); f.sort(); f }
    /// Compares frame `f` (BGRA, as it is drawn) with its picture, when it has one. Err is what to tell the user.
    pub fn frame(&mut self, f: u32, bgra: &[u8], w: u32, h: u32) -> Result<(), String> {
        let Some(p) = self.refs.get(&f) else { return Ok(()) };
        let mut img = image::open(p).map_err(|e| format!("guard: {} cannot be read: {e}", p.display()))?.into_rgba8();
        if (img.width(), img.height()) != (w, h) { return Err(format!("guard: {} is {}x{}, the render is {w}x{h}", p.display(), img.width(), img.height())); }
        img.chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
        let (all, part, at) = ssim(bgra, img.as_raw(), w as usize, h as usize);
        self.seen.push(serde_json::json!({ "frame": f, "ssim": (all * 1e4).round() / 1e4, "worst_part": (part * 1e4).round() / 1e4, "at": [at.0, at.1] }));
        if all < self.min || part < self.min_part {
            return Err(format!("guard: frame {f} is not like Chromium's: SSIM {all:.4} (at least {}), its worst 64x64 part {part:.4} at {},{} (at least {})", self.min, at.0, at.1, self.min_part));
        }
        Ok(())
    }
}
