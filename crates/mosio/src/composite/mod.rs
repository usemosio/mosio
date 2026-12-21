//! Native CPU compositor (NM3). Layers are RGBA8 images (straight or premultiplied alpha) placed with an affine
//! transform (fit, crop, scale, rotation, offset), sampled bilinearly and combined with the Porter-Duff "over"
//! operator on a premultiplied f32 canvas.
//!
//! Colour: every input is display-referred SDR BT.709/sRGB RGB (decoders convert YUV with the stream's own matrix
//! and range). Blending happens on those non-linear values, which is what Chromium and CSS do, so a footage layer
//! under a transparent HTML overlay looks the same in the browser preview and in the export.
//! Determinism: the per-pixel arithmetic does not depend on thread count (rows are independent).
//!
//! Performance, all **bit-identical** to `reference::over_rows`, the
//! original scalar kernel kept as the oracle (randomized differential test below):
//! 1. each layer is clipped to a conservative destination bounding box (pixels outside it are skipped by the
//!    reference too), and `occluded_below` lets the caller skip, and not even decode, layers under a covering opaque one;
//! 2. axis-aligned layers precompute the per-column (u) and per-row (v) sampling once per layer instead of per pixel
//!    (the same IEEE expressions), and u8 → f32 goes through an exact 256-entry table;
//! 3. the canvas allocation is reused across frames (`reset`) and compositor threads are sized to the cores left per
//!    window worker (`set_threads`), so window workers do not oversubscribe the CPU;
//! 4. the kernel is written lane-wise with separate multiplies and adds; Rust never contracts to FMA, so the compiler's
//!    vectorised code computes the same IEEE results;
//! 5. a frame is composed in one pass (`compose`): band by band (16 rows), every layer is blended into a band that
//!    stays in cache and the band is converted to RGBA8 right away, instead of streaming a 33 MB f32 canvas once per
//!    layer; integer and axis-aligned placements run kernels specialised per alpha mode (source rows converted once and
//!    reused), and the RGBA8 conversion uses SSE2 on x86_64 with the same IEEE operations.

use crate::project::{Crop, Transform};

mod fast;
pub use fast::compose;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alpha {
    Straight,
    Premultiplied,
    /// treat as opaque (alpha forced to 1)
    Ignore,
}

/// Inverse affine map: destination pixel centre -> source coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// u = a*x + b*y + c ; v = d*x + e*y + f   (x, y = destination coordinates, pixel centres at +0.5)
    pub m: [f64; 6],
    /// source rectangle that may be sampled (crop), half-open, in source pixels
    pub rect: [u32; 4],
    /// identity-like integer translation: (dx, dy) when the source maps 1:1 onto the canvas
    pub integer_offset: Option<(i64, i64)>,
}

/// Where a `src_w x src_h` source lands on a `cw x ch` canvas.
pub fn place(cw: u32, ch: u32, src_w: u32, src_h: u32, crop: Option<&Crop>, fit: &str, t: Option<&Transform>) -> Placement {
    let c = crop.cloned().unwrap_or_default();
    let x0 = c.left.min(src_w.saturating_sub(1));
    let y0 = c.top.min(src_h.saturating_sub(1));
    let x1 = src_w.saturating_sub(c.right).max(x0 + 1);
    let y1 = src_h.saturating_sub(c.bottom).max(y0 + 1);
    let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);
    let (cwf, chf) = (cw as f64, ch as f64);
    let (mut sx, mut sy) = match fit {
        "cover" => {
            let s = (cwf / w).max(chf / h);
            (s, s)
        }
        "fill" => (cwf / w, chf / h),
        "none" => (1.0, 1.0),
        _ => {
            let s = (cwf / w).min(chf / h);
            (s, s)
        }
    };
    let t = t.cloned().unwrap_or(Transform { x: 0.0, y: 0.0, scale: 1.0, rotation: 0.0 });
    sx *= t.scale;
    sy *= t.scale;
    let th = t.rotation.to_radians();
    let (sn, cs) = if t.rotation.rem_euclid(360.0) == 0.0 { (0.0, 1.0) } else { th.sin_cos() };
    // forward: q = R * S * (p - src_centre) + canvas_centre + offset ; inverse below
    let (ox, oy) = (cwf / 2.0 + t.x, chf / 2.0 + t.y);
    // inverse rotation R^-1 = [[cs, sn], [-sn, cs]], then divide by scale, then add source centre (+crop offset)
    let a = cs / sx;
    let b = sn / sx;
    let d = -sn / sy;
    let e = cs / sy;
    let c0 = -(a * ox + b * oy) + w / 2.0 + x0 as f64;
    let f0 = -(d * ox + e * oy) + h / 2.0 + y0 as f64;
    let m = [a, b, c0, d, e, f0];
    let integer_offset =
        (a == 1.0 && b == 0.0 && d == 0.0 && e == 1.0 && c0.fract() == 0.0 && f0.fract() == 0.0).then_some((-(c0 as i64), -(f0 as i64)));
    Placement { m, rect: [x0, y0, x1, y1], integer_offset }
}

impl Placement {
    /// Scale factor from source to output (for choosing a decode size before compositing).
    pub fn output_scale(&self) -> f64 {
        let det = (self.m[0] * self.m[4] - self.m[1] * self.m[3]).abs();
        if det == 0.0 { 1.0 } else { 1.0 / det.sqrt() }
    }
    /// The same placement for a source pre-scaled by `k` (decoded at k x size).
    pub fn prescaled(&self, k: f64) -> Placement {
        let mut p = *self;
        for v in &mut p.m {
            *v *= k;
        }
        p.rect = [
            (self.rect[0] as f64 * k).floor() as u32,
            (self.rect[1] as f64 * k).floor() as u32,
            (self.rect[2] as f64 * k).ceil() as u32,
            (self.rect[3] as f64 * k).ceil() as u32,
        ];
        p.integer_offset = None;
        p
    }
}

pub struct Layer<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub alpha: Alpha,
    pub placement: Placement,
    pub opacity: f32,
    /// wipe-left reveal: destination columns >= this x are visible (None = everything)
    pub reveal_from_x: Option<f64>,
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    /// premultiplied RGBA, 0..1
    pub px: Vec<f32>,
}

static THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Compositor threads per `over` call (0 = all cores, at most 8). The hybrid export sets cores ÷ window workers.
pub fn set_threads(n: usize) {
    THREADS.store(n, std::sync::atomic::Ordering::Relaxed);
}

fn threads() -> usize {
    match THREADS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).clamp(1, 8),
        n => n.clamp(1, 8),
    }
}

/// `MOSIO_COMPOSITE=reference` forces the original kernel and disables occlusion (evidence runs compare both).
pub static REFERENCE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| std::env::var("MOSIO_COMPOSITE").is_ok_and(|v| v == "reference"));

/// u8 → f32 exactly as `v as f32 * (1.0 / 255.0)`.
static N8: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| std::array::from_fn(|v| v as f32 * (1.0 / 255.0)));

impl Canvas {
    pub fn new(width: u32, height: u32, bg: [u8; 4]) -> Canvas {
        let mut c = Canvas { width: 0, height: 0, px: Vec::new() };
        c.reset(width, height, bg);
        c
    }

    /// Refill with the background, reusing the allocation.
    pub fn reset(&mut self, width: u32, height: u32, bg: [u8; 4]) {
        let a = bg[3] as f32 / 255.0;
        let p = [bg[0] as f32 / 255.0 * a, bg[1] as f32 / 255.0 * a, bg[2] as f32 / 255.0 * a, a];
        (self.width, self.height) = (width, height);
        self.px.resize(width as usize * height as usize * 4, 0.0);
        for c in self.px.as_chunks_mut::<4>().0 {
            c.copy_from_slice(&p);
        }
    }

    /// Composite one layer "over" the canvas (layer by layer; frames go through the fused `compose`).
    #[cfg(test)]
    pub fn over(&mut self, l: &Layer) {
        if *REFERENCE {
            return self.over_reference(l);
        }
        if l.opacity <= 0.0 {
            return;
        }
        let w = self.width as usize;
        let Some(bb) = bbox(l, self.width, self.height) else { return };
        let rows_per = (self.height as usize).div_ceil(threads());
        let prep = fast::Prepared::new(l, bb);
        let prep = &prep;
        std::thread::scope(|s| {
            for (ci, chunk) in self.px.chunks_mut(rows_per * w * 4).enumerate() {
                let y0 = ci * rows_per;
                if y0 + rows_per <= bb.2 || y0 >= bb.3 {
                    continue;
                }
                s.spawn(move || fast::over_rows_fast(chunk, y0, w, l, prep));
            }
        });
    }

    /// The original kernel (the oracle for tests and benchmarks).
    pub fn over_reference(&mut self, l: &Layer) {
        if l.opacity <= 0.0 {
            return;
        }
        let w = self.width as usize;
        let rows_per = (self.height as usize).div_ceil(threads());
        std::thread::scope(|s| {
            for (ci, chunk) in self.px.chunks_mut(rows_per * w * 4).enumerate() {
                let y0 = ci * rows_per;
                s.spawn(move || reference::over_rows(chunk, y0, w, l));
            }
        });
    }

    /// Straight RGBA8 (the encoder input). Opaque canvases keep alpha 255.
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.px.len()];
        for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.px.as_chunks::<4>().0) {
            let a = p[3];
            if a <= 0.0 {
                continue;
            }
            let inv = if a >= 1.0 { 1.0 } else { 1.0 / a };
            for k in 0..3 {
                o[k] = ((p[k] * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
            o[3] = (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
        out
    }
}

/// The original scalar kernel, unchanged: the oracle the fast path must equal bit for bit.
pub mod reference {
    use super::*;

    #[inline]
    pub fn texel(l: &Layer, x: i64, y: i64) -> [f32; 4] {
        let r = l.placement.rect;
        if x < r[0] as i64 || y < r[1] as i64 || x >= r[2] as i64 || y >= r[3] as i64 || x >= l.width as i64 || y >= l.height as i64 {
            return [0.0; 4];
        }
        let i = (y as usize * l.width as usize + x as usize) * 4;
        let p = &l.rgba[i..i + 4];
        let n = |v: u8| v as f32 * (1.0 / 255.0);
        match l.alpha {
            Alpha::Ignore => [n(p[0]), n(p[1]), n(p[2]), 1.0],
            Alpha::Premultiplied => [n(p[0]), n(p[1]), n(p[2]), n(p[3])],
            Alpha::Straight => {
                let a = n(p[3]);
                [n(p[0]) * a, n(p[1]) * a, n(p[2]) * a, a]
            }
        }
    }

    pub fn over_rows(chunk: &mut [f32], y0: usize, w: usize, l: &Layer) {
        let m = l.placement.m;
        let op = l.opacity.min(1.0);
        for (ry, row) in chunk.chunks_mut(w * 4).enumerate() {
            let y = (y0 + ry) as f64 + 0.5;
            for x in 0..w {
                let xf = x as f64 + 0.5;
                if let Some(rx) = l.reveal_from_x
                    && xf < rx
                {
                    continue;
                }
                let s = if let Some((dx, dy)) = l.placement.integer_offset {
                    texel(l, x as i64 - dx, (y0 + ry) as i64 - dy)
                } else {
                    // coverage is decided by the sample point; inside, neighbours clamp to the source rect
                    // (clamp-to-edge), so cover/fill layers reach the canvas edge without a half-transparent seam
                    let (uc, vc) = (m[0] * xf + m[1] * y + m[2], m[3] * xf + m[4] * y + m[5]);
                    let r = l.placement.rect;
                    let (x1, y1) = (r[2].min(l.width), r[3].min(l.height));
                    if uc < r[0] as f64 || vc < r[1] as f64 || uc >= x1 as f64 || vc >= y1 as f64 {
                        continue;
                    }
                    let (u, v) = (uc - 0.5, vc - 0.5);
                    let (fu, fv) = (u.floor(), v.floor());
                    let (tx, ty) = ((u - fu) as f32, (v - fv) as f32);
                    let cx = |i: i64| i.clamp(r[0] as i64, x1 as i64 - 1);
                    let cy = |i: i64| i.clamp(r[1] as i64, y1 as i64 - 1);
                    let (iu, iv) = (fu as i64, fv as i64);
                    let (p00, p10, p01, p11) = (
                        texel(l, cx(iu), cy(iv)),
                        texel(l, cx(iu + 1), cy(iv)),
                        texel(l, cx(iu), cy(iv + 1)),
                        texel(l, cx(iu + 1), cy(iv + 1)),
                    );
                    let mut o = [0f32; 4];
                    for k in 0..4 {
                        let top = p00[k] + (p10[k] - p00[k]) * tx;
                        let bot = p01[k] + (p11[k] - p01[k]) * tx;
                        o[k] = top + (bot - top) * ty;
                    }
                    o
                };
                let sa = s[3] * op;
                if sa <= 0.0 {
                    continue;
                }
                let d = &mut row[x * 4..x * 4 + 4];
                let k = 1.0 - sa;
                d[0] = s[0] * op + d[0] * k;
                d[1] = s[1] * op + d[1] * k;
                d[2] = s[2] * op + d[2] * k;
                d[3] = sa + d[3] * k;
            }
        }
    }
}

/// Destination bounding box `(x0, x1, y0, y1)` (half-open, canvas pixels) that contains every pixel the reference
/// kernel could change for this layer; `None` when it changes none. Conservative: 2 px margin.
fn bbox(l: &Layer, cw: u32, ch: u32) -> Option<(usize, usize, usize, usize)> {
    let r = l.placement.rect;
    let (sx1, sy1) = (r[2].min(l.width) as f64, r[3].min(l.height) as f64);
    if sx1 <= r[0] as f64 || sy1 <= r[1] as f64 {
        return None;
    }
    let (mut x0, mut x1, mut y0, mut y1);
    if let Some((dx, dy)) = l.placement.integer_offset {
        (x0, x1, y0, y1) = (r[0] as f64 + dx as f64, sx1 + dx as f64, r[1] as f64 + dy as f64, sy1 + dy as f64);
    } else {
        let m = l.placement.m;
        let det = m[0] * m[4] - m[1] * m[3];
        if det == 0.0 || !det.is_finite() {
            return Some((0, cw as usize, 0, ch as usize));
        }
        // forward map of the source rect's corners: p = M^-1 (q - t)
        let fwd = |u: f64, v: f64| {
            let (du, dv) = (u - m[2], v - m[5]);
            ((m[4] * du - m[1] * dv) / det, (-m[3] * du + m[0] * dv) / det)
        };
        let cs = [fwd(r[0] as f64, r[1] as f64), fwd(sx1, r[1] as f64), fwd(r[0] as f64, sy1), fwd(sx1, sy1)];
        x0 = cs.iter().map(|c| c.0).fold(f64::INFINITY, f64::min);
        x1 = cs.iter().map(|c| c.0).fold(f64::NEG_INFINITY, f64::max);
        y0 = cs.iter().map(|c| c.1).fold(f64::INFINITY, f64::min);
        y1 = cs.iter().map(|c| c.1).fold(f64::NEG_INFINITY, f64::max);
        if !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
            return Some((0, cw as usize, 0, ch as usize));
        }
    }
    (x0, x1, y0, y1) = (x0 - 2.0, x1 + 2.0, y0 - 2.0, y1 + 2.0);
    if let Some(rx) = l.reveal_from_x {
        x0 = x0.max(rx - 2.0);
    }
    let clampu = |v: f64, hi: u32| v.clamp(0.0, hi as f64) as usize;
    let b = (clampu(x0.floor(), cw), clampu(x1.ceil(), cw), clampu(y0.floor(), ch), clampu(y1.ceil(), ch));
    (b.0 < b.1 && b.2 < b.3).then_some(b)
}

/// True when `l` alone determines every canvas pixel exactly, so the layers below it cannot change the result:
/// alpha ignored (every sample has alpha 1), opacity 1, no wipe, and the sampling region covers every pixel centre with
/// a margin. Then the reference computes `d = s·1 + d·0 = s` everywhere (occlusion).
pub fn covers_canvas(l: &Layer, cw: u32, ch: u32) -> bool {
    if l.alpha != Alpha::Ignore || l.opacity < 1.0 || l.reveal_from_x.is_some() {
        return false;
    }
    let r = l.placement.rect;
    let (sx1, sy1) = (r[2].min(l.width) as i64, r[3].min(l.height) as i64);
    if let Some((dx, dy)) = l.placement.integer_offset {
        return dx + r[0] as i64 <= 0 && dx + sx1 >= cw as i64 && dy + r[1] as i64 <= 0 && dy + sy1 >= ch as i64;
    }
    let m = l.placement.m;
    let eps = 1e-3;
    [(0.5, 0.5), (cw as f64 - 0.5, 0.5), (0.5, ch as f64 - 0.5), (cw as f64 - 0.5, ch as f64 - 0.5)].iter().all(|&(xf, y)| {
        let (uc, vc) = (m[0] * xf + m[1] * y + m[2], m[3] * xf + m[4] * y + m[5]);
        uc >= r[0] as f64 + eps && vc >= r[1] as f64 + eps && uc < sx1 as f64 - eps && vc < sy1 as f64 - eps
    })
}

/// Parse "#RRGGBB", "#RRGGBBAA" or "transparent".
pub fn parse_color(s: &str) -> Option<[u8; 4]> {
    if s == "transparent" {
        return Some([0, 0, 0, 0]);
    }
    let h = s.strip_prefix('#')?;
    let b = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    match h.len() {
        6 => Some([b(0)?, b(2)?, b(4)?, 255]),
        8 => Some([b(0)?, b(2)?, b(4)?, b(6)?]),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
