//! Integer image maths behind `mosio media cutout`.
//!
//! Determinism is made at the u8 alpha. The network output is quantised onto a fixed grid and every later step (resize,
//! window mean, levels clamp, feather) is fixed-point integer code, so float noise in the network can change a pixel by
//! at most one step of the grid and nothing downstream of the grid ever depends on the platform.

use crate::cutout_lut::SIGMOID_LUT;

/// How a model's output is turned onto the alpha grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutKind {
    /// the graph ends in a sigmoid: the output is a probability, quantised to 1/4096
    Prob,
    /// the graph outputs a logit: quantised to 1/64 and mapped through the integer sigmoid table
    Logit,
}

/// Network input size policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputPolicy {
    /// short side = N, long side rounded to a multiple of 32 (portrait models)
    ShortSide(u32),
    /// the model takes exactly this size
    Fixed(u32, u32),
}

impl InputPolicy {
    pub fn parse(s: &str) -> Option<InputPolicy> {
        if let Some(n) = s.strip_prefix("short-side:") {
            let n: u32 = n.parse().ok()?;
            return ((32..=2048).contains(&n) && n.is_multiple_of(32)).then_some(InputPolicy::ShortSide(n));
        }
        let (w, h) = s.strip_prefix("fixed:")?.split_once('x')?;
        let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        ((32..=4096).contains(&w) && (32..=4096).contains(&h)).then_some(InputPolicy::Fixed(w, h))
    }

    /// Network input size for a source of `w` x `h`.
    pub fn dims(self, w: u32, h: u32) -> (u32, u32) {
        match self {
            InputPolicy::Fixed(a, b) => (a, b),
            InputPolicy::ShortSide(r) => {
                let (w, h, r) = (w.max(1) as u64, h.max(1) as u64, r as u64);
                let round32 = |long: u64, short: u64| ((((long * r + short / 2) / short) + 16) / 32 * 32).max(32) as u32;
                if h <= w { (round32(w, h), r as u32) } else { (r as u32, round32(h, w)) }
            }
        }
    }
}

/// `prob` output to the alpha grid (round half up; NaN and out-of-range values clamp).
pub fn quant_prob(v: f32) -> u16 {
    let q = (v * 4096.0 + 0.5).floor();
    if q.is_nan() { 0 } else { q.clamp(0.0, 4096.0) as u16 }
}

/// `logit` output to the alpha grid through the integer sigmoid table.
pub fn quant_logit(v: f32) -> u16 {
    let q = (v * 64.0 + 0.5).floor();
    let q = if q.is_nan() { 0.0 } else { q.clamp(-768.0, 768.0) };
    SIGMOID_LUT[(q as i32 + 768) as usize]
}

/// Alpha grid value (0..=4096) to u8, round half up.
pub fn grid_to_u8(q: u16) -> u8 {
    ((q as u32 * 255 + 2048) >> 12).min(255) as u8
}

/// A sample type of the integer resizer.
pub trait Sample: Copy {
    fn get(self) -> i64;
    fn make(v: i64) -> Self;
}
impl Sample for u8 {
    fn get(self) -> i64 {
        self as i64
    }
    fn make(v: i64) -> u8 {
        v.clamp(0, 255) as u8
    }
}
impl Sample for u16 {
    fn get(self) -> i64 {
        self as i64
    }
    fn make(v: i64) -> u16 {
        v.clamp(0, 65535) as u16
    }
}

/// Source coordinates of one destination index: (low index, high index, high weight in 1/65536), half-pixel centres.
fn taps(dst: usize, d: usize, s: usize) -> (usize, usize, i64) {
    let f = (((2 * d as i64 + 1) * s as i64 * 65536) / (2 * dst as i64) - 32768).max(0);
    let i0 = ((f >> 16) as usize).min(s - 1);
    (i0, (i0 + 1).min(s - 1), f & 0xffff)
}

/// Integer bilinear resize with 16.16 weights. `sc` is the channel stride of the source, `oc` the number of leading
/// channels kept (packed in the output).
pub fn resize<T: Sample>(src: &[T], sw: usize, sh: usize, sc: usize, dw: usize, dh: usize, oc: usize) -> Vec<T> {
    debug_assert!(src.len() >= sw * sh * sc && oc <= sc && sw > 0 && sh > 0 && dw > 0 && dh > 0);
    let xs: Vec<(usize, usize, i64)> = (0..dw).map(|x| taps(dw, x, sw)).collect();
    let mut out = Vec::with_capacity(dw * dh * oc);
    for y in 0..dh {
        let (y0, y1, wy) = taps(dh, y, sh);
        let (r0, r1) = (&src[y0 * sw * sc..], &src[y1 * sw * sc..]);
        for &(x0, x1, wx) in &xs {
            for c in 0..oc {
                let (a, b) = (r0[x0 * sc + c].get(), r0[x1 * sc + c].get());
                let (d, e) = (r1[x0 * sc + c].get(), r1[x1 * sc + c].get());
                let top = a * (65536 - wx) + b * wx;
                let bot = d * (65536 - wx) + e * wx;
                out.push(T::make((top * (65536 - wy) + bot * wy + (1i64 << 31)) >> 32));
            }
        }
    }
    out
}

/// Levels clamp: values at or below `lo` become 0, at or above `hi` become 255, the rest are stretched linearly.
/// Removes the faint ghost a soft matte leaves inside the body and in the background.
pub fn levels_lut(lo: u8, hi: u8) -> [u8; 256] {
    let (lo, hi) = (lo as u32, hi.max(lo.saturating_add(1)) as u32);
    let mut t = [0u8; 256];
    for (a, o) in t.iter_mut().enumerate() {
        let a = a as u32;
        *o = if a <= lo {
            0
        } else if a >= hi {
            255
        } else {
            (((a - lo) * 255 + (hi - lo) / 2) / (hi - lo)).min(255) as u8
        };
    }
    t
}

/// Box blur of radius `r` (window 2r+1, edges replicated) in two separable integer passes. `r == 0` is the identity.
pub fn feather(a: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    if r == 0 || w == 0 || h == 0 {
        return a.to_vec();
    }
    let n = (2 * r + 1) as u32;
    let mut tmp = vec![0u8; w * h];
    let mut line = vec![0u32; w + 2 * r + 1];
    for y in 0..h {
        let row = &a[y * w..(y + 1) * w];
        prefix(&mut line, (0..w + 2 * r).map(|i| row[i.saturating_sub(r).min(w - 1)] as u32));
        for x in 0..w {
            tmp[y * w + x] = ((line[x + 2 * r + 1] - line[x] + n / 2) / n) as u8;
        }
    }
    let mut out = vec![0u8; w * h];
    let mut col = vec![0u32; h + 2 * r + 1];
    for x in 0..w {
        prefix(&mut col, (0..h + 2 * r).map(|i| tmp[i.saturating_sub(r).min(h - 1) * w + x] as u32));
        for y in 0..h {
            out[y * w + x] = ((col[y + 2 * r + 1] - col[y] + n / 2) / n) as u8;
        }
    }
    out
}

fn prefix(dst: &mut [u32], vals: impl Iterator<Item = u32>) {
    dst[0] = 0;
    for (i, v) in vals.enumerate() {
        dst[i + 1] = dst[i] + v;
    }
}

/// Mean of the alpha planes of a window of frames, rounded half up. A pure function of the window.
pub fn window_mean(planes: &[&[u8]]) -> Vec<u8> {
    let n = planes.len() as u32;
    if n == 1 {
        return planes[0].to_vec();
    }
    (0..planes[0].len()).map(|i| ((planes.iter().map(|p| p[i] as u32).sum::<u32>() + n / 2) / n) as u8).collect()
}

// ---------------------------------------------------------------- subject clean-up

/// Connected components (8-neighbourhood) of a binary mask. Index 0 is unused; component ids start at 1.
pub struct Labels {
    pub label: Vec<u32>,
    pub area: Vec<u32>,
    pub sx: Vec<u64>,
    pub sy: Vec<u64>,
    pub border: Vec<bool>,
}

fn find(p: &mut [u32], mut i: u32) -> u32 {
    while p[i as usize] != i {
        p[i as usize] = p[p[i as usize] as usize];
        i = p[i as usize];
    }
    i
}

pub fn label_components(mask: &[bool], w: usize, h: usize) -> Labels {
    let mut parent: Vec<u32> = vec![0];
    let mut label = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            if !mask[y * w + x] {
                continue;
            }
            let mut near = [0u32; 4];
            if x > 0 {
                near[0] = label[y * w + x - 1];
            }
            if y > 0 {
                if x > 0 {
                    near[1] = label[(y - 1) * w + x - 1];
                }
                near[2] = label[(y - 1) * w + x];
                if x + 1 < w {
                    near[3] = label[(y - 1) * w + x + 1];
                }
            }
            let mut best = 0u32;
            for &n in near.iter().filter(|&&n| n != 0) {
                let r = find(&mut parent, n);
                if best == 0 {
                    best = r;
                } else if r != best {
                    let (lo, hi) = (best.min(r), best.max(r));
                    parent[hi as usize] = lo;
                    best = lo;
                }
            }
            if best == 0 {
                best = parent.len() as u32;
                parent.push(best);
            }
            label[y * w + x] = best;
        }
    }
    // compact ids by first appearance (row-major), so the numbering is a pure function of the mask
    let mut remap = vec![0u32; parent.len()];
    let mut n = 0u32;
    let (mut area, mut sx, mut sy, mut border) = (vec![0u32], vec![0u64], vec![0u64], vec![false]);
    for y in 0..h {
        for x in 0..w {
            let l = label[y * w + x];
            if l == 0 {
                continue;
            }
            let r = find(&mut parent, l) as usize;
            if remap[r] == 0 {
                n += 1;
                remap[r] = n;
                area.push(0);
                sx.push(0);
                sy.push(0);
                border.push(false);
            }
            let id = remap[r] as usize;
            label[y * w + x] = id as u32;
            area[id] += 1;
            sx[id] += x as u64;
            sy[id] += y as u64;
            border[id] |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
        }
    }
    Labels { label, area, sx, sy, border }
}

/// Which components are the subject: area times a centre weight (256 in the middle, 128 at the edge of the frame);
/// the best one and every other whose score is at least 35 % of it are kept, anything below `min_area` pixels is not.
pub fn select_subject(l: &Labels, w: usize, h: usize, min_area: u32) -> Vec<bool> {
    let mut score = vec![0u64; l.area.len()];
    for i in 1..l.area.len() {
        if l.area[i] < min_area.max(1) {
            continue;
        }
        let (cx, cy) = (l.sx[i] / l.area[i] as u64, l.sy[i] / l.area[i] as u64);
        let dx = (cx as i64 * 2 - w as i64).unsigned_abs() * 256 / w as u64;
        let dy = (cy as i64 * 2 - h as i64).unsigned_abs() * 256 / h as u64;
        let d = dx.max(dy).min(256);
        score[i] = l.area[i] as u64 * (256 - d / 2);
    }
    let best = score.iter().copied().max().unwrap_or(0);
    score.iter().map(|&s| s > 0 && s * 100 >= best * 35).collect()
}

/// Separable binary dilation by `r` pixels (square window).
pub fn dilate(mask: &[bool], w: usize, h: usize, r: usize) -> Vec<bool> {
    if r == 0 {
        return mask.to_vec();
    }
    let mut tmp = vec![false; w * h];
    let mut pre = vec![0u32; w.max(h) + 1];
    for y in 0..h {
        prefix(&mut pre[..w + 1], (0..w).map(|x| mask[y * w + x] as u32));
        for x in 0..w {
            tmp[y * w + x] = pre[(x + r + 1).min(w)] - pre[x.saturating_sub(r)] > 0;
        }
    }
    let mut out = vec![false; w * h];
    for x in 0..w {
        prefix(&mut pre[..h + 1], (0..h).map(|y| tmp[y * w + x] as u32));
        for y in 0..h {
            out[y * w + x] = pre[(y + r + 1).min(h)] - pre[y.saturating_sub(r)] > 0;
        }
    }
    out
}

/// Alpha erosion (separable minimum over a square window of radius `r`): pulls the matte in from the edge, where the
/// source background still bleeds into the colour.
pub fn erode(a: &[u8], w: usize, h: usize, r: usize) -> Vec<u8> {
    if r == 0 {
        return a.to_vec();
    }
    let mut tmp = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            tmp[y * w + x] = (x.saturating_sub(r)..(x + r + 1).min(w)).map(|i| a[y * w + i]).min().unwrap_or(0);
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            out[y * w + x] = (y.saturating_sub(r)..(y + r + 1).min(h)).map(|j| tmp[j * w + x]).min().unwrap_or(0);
        }
    }
    out
}

/// Subject clean-up of a levelled alpha plane: binarise at 128, keep the subject component(s) and the soft band
/// around them (`band` pixels), drop everything else, then fill transparent holes that do not touch the frame
/// border and are smaller than `max_hole` pixels. Returns the number of subject components kept.
pub fn keep_subject(alpha: &mut [u8], w: usize, h: usize, min_area: u32, band: usize, max_hole: u32) -> usize {
    let bin: Vec<bool> = alpha.iter().map(|&a| a >= 128).collect();
    let l = label_components(&bin, w, h);
    let keep = select_subject(&l, w, h, min_area);
    let kept: Vec<bool> = (0..w * h).map(|i| bin[i] && keep[l.label[i] as usize]).collect();
    let n = keep.iter().filter(|&&k| k).count();
    let zone = dilate(&kept, w, h, band);
    for (a, z) in alpha.iter_mut().zip(&zone) {
        if !z {
            *a = 0;
        }
    }
    let holes = label_components(&kept.iter().map(|k| !k).collect::<Vec<_>>(), w, h);
    for i in 0..w * h {
        let id = holes.label[i] as usize;
        if id != 0 && !holes.border[id] && holes.area[id] <= max_hole {
            alpha[i] = 255;
        }
    }
    n
}

/// Colour decontamination: a pixel that is only partly opaque keeps no trace of the old background; its colour becomes
/// the mean of the opaque (alpha >= 250) pixels within `r`. Pixels with no opaque neighbour are left alone.
pub fn decontaminate(rgba: &mut [u8], alpha: &[u8], w: usize, h: usize, r: usize) {
    if r == 0 {
        return;
    }
    let opaque: Vec<u32> = alpha.iter().map(|&a| (a >= 250) as u32).collect();
    let chan = |c: usize| -> Vec<u32> { (0..w * h).map(|i| rgba[i * 4 + c] as u32 * opaque[i]).collect() };
    let (cnt, rs, gs, bs) = (box_sum(&opaque, w, h, r), box_sum(&chan(0), w, h, r), box_sum(&chan(1), w, h, r), box_sum(&chan(2), w, h, r));
    for i in 0..w * h {
        if alpha[i] == 0 || alpha[i] >= 250 || cnt[i] == 0 {
            continue;
        }
        let n = cnt[i];
        rgba[i * 4] = ((rs[i] + n / 2) / n) as u8;
        rgba[i * 4 + 1] = ((gs[i] + n / 2) / n) as u8;
        rgba[i * 4 + 2] = ((bs[i] + n / 2) / n) as u8;
    }
}

/// Window sums (square, radius `r`, clipped at the edges, no replication).
fn box_sum(v: &[u32], w: usize, h: usize, r: usize) -> Vec<u32> {
    let mut tmp = vec![0u32; w * h];
    let mut pre = vec![0u32; w.max(h) + 1];
    for y in 0..h {
        prefix(&mut pre[..w + 1], (0..w).map(|x| v[y * w + x]));
        for x in 0..w {
            tmp[y * w + x] = pre[(x + r + 1).min(w)] - pre[x.saturating_sub(r)];
        }
    }
    let mut out = vec![0u32; w * h];
    for x in 0..w {
        prefix(&mut pre[..h + 1], (0..h).map(|y| tmp[y * w + x]));
        for y in 0..h {
            out[y * w + x] = pre[(y + r + 1).min(h)] - pre[y.saturating_sub(r)];
        }
    }
    out
}

/// Share of the frame covered by alpha, in parts per 10 000.
pub fn coverage_bp(alpha: &[u8]) -> u32 {
    if alpha.is_empty() {
        return 0;
    }
    (alpha.iter().map(|&a| a as u64).sum::<u64>() * 10_000 / (255 * alpha.len() as u64)) as u32
}

// ---------------------------------------------------------------- garbage matte boxes

/// A box in pixels: x, y, width, height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

/// One number of a box: whole pixels (`120`) or a percent of the frame dimension (`12.5%`, up to two decimals).
/// Returns pixels, rounded half up, computed in integers.
fn box_value(tok: &str, dim: usize) -> Option<usize> {
    let tok = tok.trim();
    if let Some(p) = tok.strip_suffix('%') {
        let (whole, frac) = p.split_once('.').unwrap_or((p, ""));
        if whole.is_empty() && frac.is_empty() || frac.len() > 2 || !whole.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let hundredths = whole.parse::<u64>().unwrap_or(0).checked_mul(100)? + format!("{frac:0<2}").parse::<u64>().ok()?;
        if hundredths > 10_000 {
            return None;
        }
        Some(((dim as u64 * hundredths + 5_000) / 10_000) as usize)
    } else {
        tok.parse::<usize>().ok().filter(|_| tok.bytes().all(|b| b.is_ascii_digit()))
    }
}

/// Parse `x,y,w,h` (each in pixels or percent) for a frame of `fw` x `fh`. The box is clipped to the frame; an empty or
/// outside box is an error, so a typo cannot silently do nothing.
pub fn parse_box(spec: &str, fw: usize, fh: usize) -> Result<Rect, String> {
    let parts: Vec<&str> = spec.split(',').collect();
    let bad = || format!("a box is x,y,w,h in pixels or percent (e.g. 10%,0,50%,100%), got {spec:?}");
    if parts.len() != 4 {
        return Err(bad());
    }
    let (x, y) = (box_value(parts[0], fw).ok_or_else(bad)?, box_value(parts[1], fh).ok_or_else(bad)?);
    let (w, h) = (box_value(parts[2], fw).ok_or_else(bad)?, box_value(parts[3], fh).ok_or_else(bad)?);
    if w == 0 || h == 0 || x >= fw || y >= fh {
        return Err(format!("the box {spec:?} is empty or outside the {fw}x{fh} frame"));
    }
    Ok(Rect { x, y, w: w.min(fw - x), h: h.min(fh - y) })
}

/// Static garbage matte: alpha outside every `keep` box (when there are any) and inside every `drop` box becomes 0.
pub fn apply_boxes(alpha: &mut [u8], w: usize, h: usize, keep: &[Rect], drop: &[Rect]) {
    if !keep.is_empty() {
        for y in 0..h {
            for x in 0..w {
                if !keep.iter().any(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h) {
                    alpha[y * w + x] = 0;
                }
            }
        }
    }
    for r in drop {
        for y in r.y..r.y + r.h {
            alpha[y * w + r.x..y * w + r.x + r.w].fill(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prob_quantiser_rounds_half_up_and_clamps() {
        assert_eq!(quant_prob(0.0), 0);
        assert_eq!(quant_prob(1.0), 4096);
        assert_eq!(quant_prob(0.5), 2048);
        assert_eq!(quant_prob(-3.0), 0);
        assert_eq!(quant_prob(7.0), 4096);
        assert_eq!(quant_prob(f32::NAN), 0);
        // exactly half a step above 1/4096 rounds up, just below rounds down
        assert_eq!(quant_prob(1.5 / 4096.0), 2);
        assert_eq!(quant_prob(1.49 / 4096.0), 1);
    }

    #[test]
    fn logit_table_matches_the_formula_and_is_monotonic() {
        let mut prev = 0;
        for q in -768i32..=768 {
            let want = (4096.0 / (1.0 + (-(q as f64) / 64.0).exp()) + 0.5).floor() as u16;
            let got = SIGMOID_LUT[(q + 768) as usize];
            assert_eq!(got, want, "entry for logit {}/64", q);
            assert!(got >= prev);
            prev = got;
        }
        assert_eq!(SIGMOID_LUT[768], 2048);
        assert_eq!(SIGMOID_LUT[0], 0);
        assert_eq!(SIGMOID_LUT[1536], 4096);
        // symmetric around the centre, within one step
        for q in 0..=768usize {
            let s = SIGMOID_LUT[768 + q] as i32 + SIGMOID_LUT[768 - q] as i32;
            assert!((s - 4096).abs() <= 1);
        }
    }

    #[test]
    fn logit_quantiser_uses_the_table_and_clamps() {
        assert_eq!(quant_logit(0.0), 2048);
        assert_eq!(quant_logit(100.0), 4096);
        assert_eq!(quant_logit(-100.0), 0);
        assert_eq!(quant_logit(f32::NAN), 2048);
        // 1/64 grid: two logits inside the same cell map to the same alpha
        assert_eq!(quant_logit(1.0 / 64.0 + 0.001), quant_logit(1.0 / 64.0 - 0.001));
    }

    #[test]
    fn grid_maps_to_the_full_u8_range() {
        assert_eq!(grid_to_u8(0), 0);
        assert_eq!(grid_to_u8(4096), 255);
        assert_eq!(grid_to_u8(2048), 128);
        let mut prev = 0;
        for q in 0..=4096u16 {
            let v = grid_to_u8(q);
            assert!(v >= prev);
            prev = v;
        }
    }

    #[test]
    fn input_policy_parses_and_sizes_like_the_models_expect() {
        assert_eq!(InputPolicy::parse("short-side:512"), Some(InputPolicy::ShortSide(512)));
        assert_eq!(InputPolicy::parse("fixed:1024x1024"), Some(InputPolicy::Fixed(1024, 1024)));
        for bad in ["short-side:0", "short-side:500", "fixed:10x10", "fixed:axb", "square", "short-side:"] {
            assert_eq!(InputPolicy::parse(bad), None, "{bad}");
        }
        assert_eq!(InputPolicy::ShortSide(512).dims(1920, 1080), (896, 512));
        assert_eq!(InputPolicy::ShortSide(512).dims(1080, 1920), (512, 896));
        assert_eq!(InputPolicy::ShortSide(512).dims(640, 640), (512, 512));
        assert_eq!(InputPolicy::Fixed(1024, 1024).dims(1920, 1080), (1024, 1024));
        let (w, h) = InputPolicy::ShortSide(512).dims(4, 4000);
        assert!(w >= 32 && h >= 32 && w % 32 == 0 || w == 512);
    }

    #[test]
    fn resize_is_exact_on_constants_and_identity() {
        let c = vec![77u8; 5 * 3 * 4];
        assert!(resize(&c, 5, 3, 4, 9, 7, 3).iter().all(|&v| v == 77));
        let g: Vec<u16> = (0..12).map(|i| i * 300).collect();
        assert_eq!(resize(&g, 4, 3, 1, 4, 3, 1), g, "same size is the identity");
        // drops the extra channel
        let rgba: Vec<u8> = (0..4).flat_map(|_| [10u8, 20, 30, 255]).collect();
        assert_eq!(resize(&rgba, 2, 2, 4, 2, 2, 3), vec![10, 20, 30, 10, 20, 30, 10, 20, 30, 10, 20, 30]);
    }

    #[test]
    fn resize_interpolates_between_neighbours() {
        let up = resize(&[0u8, 255], 2, 1, 1, 4, 1, 1);
        assert_eq!(up.len(), 4);
        assert!(up.windows(2).all(|p| p[0] <= p[1]) && up[0] == 0 && up[3] == 255);
        // pinned: a regression here changes every cutout
        assert_eq!(up, vec![0, 64, 191, 255]);
    }

    #[test]
    fn levels_clamp_kills_ghosts_and_keeps_the_ends() {
        let t = levels_lut(12, 243);
        assert_eq!((t[0], t[12], t[13]), (0, 0, 1));
        assert_eq!((t[243], t[255], t[242]), (255, 255, 254));
        assert!(t.windows(2).all(|p| p[0] <= p[1]));
        assert_eq!(levels_lut(0, 255), std::array::from_fn(|i| i as u8), "0,255 is the identity");
        let degenerate = levels_lut(200, 200); // hi is raised to lo + 1
        assert_eq!((degenerate[200], degenerate[201]), (0, 255));
    }

    #[test]
    fn feather_is_identity_at_zero_and_preserves_flat_areas() {
        let a: Vec<u8> = (0..30).map(|i| (i * 8) as u8).collect();
        assert_eq!(feather(&a, 6, 5, 0), a);
        assert_eq!(feather(&[200u8; 49], 7, 7, 3), vec![200u8; 49]);
        // one bright pixel spreads over the window and keeps roughly its mass
        let mut p = vec![0u8; 81];
        p[40] = 255;
        let f = feather(&p, 9, 9, 1);
        assert_eq!(f[40], 28); // 255 / 9 rounded after two passes (255/3 = 85, 85/3 = 28)
        assert!(f[0] == 0 && f[39] == 28 && f[31] == 28 && f[20] == 0);
        // thin images (smaller than the radius) do not panic
        assert_eq!(feather(&[255u8, 0], 2, 1, 5).len(), 2);
    }

    #[test]
    fn window_mean_rounds_half_up() {
        assert_eq!(window_mean(&[&[10, 255], &[11, 0]]), vec![11, 128]);
        assert_eq!(window_mean(&[&[9, 9, 9]]), vec![9, 9, 9]);
        assert_eq!(window_mean(&[&[0], &[0], &[255]]), vec![85]);
    }

    #[test]
    fn components_are_labelled_with_areas_and_border_flags() {
        // 7x5: a 2x2 block in the corner, and a diagonal trio in the middle
        let mut m = vec![false; 7 * 5];
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1), (4, 1), (5, 2), (4, 3)] {
            m[y * 7 + x] = true;
        }
        let l = label_components(&m, 7, 5);
        assert_eq!(l.area, vec![0, 4, 3]);
        assert_eq!(l.border, vec![false, true, false]);
    }

    #[test]
    fn subject_selection_prefers_the_big_central_blob_and_drops_specks() {
        let (w, h) = (20, 20);
        let mut m = vec![false; w * h];
        for y in 5..15 {
            for x in 6..14 {
                m[y * w + x] = true; // 80 px, centred
            }
        }
        for y in 0..3 {
            for x in 0..3 {
                m[y * w + x] = true; // 9 px corner blob
            }
        }
        let l = label_components(&m, w, h);
        let keep = select_subject(&l, w, h, 4);
        assert_eq!(keep.iter().filter(|&&k| k).count(), 1);
        assert!(keep[l.label[10 * w + 10] as usize]);
        // a second blob of comparable size is kept (two people)
        for y in 6..15 {
            for x in 15..20 {
                m[y * w + x] = true; // 45 px, off to the side, not touching the first
            }
        }
        let l = label_components(&m, w, h);
        assert_eq!(select_subject(&l, w, h, 4).iter().filter(|&&k| k).count(), 2);
        // nothing above the area threshold: nothing kept
        assert!(select_subject(&l, w, h, 1000).iter().all(|&k| !k));
    }

    #[test]
    fn keep_subject_drops_blobs_and_fills_small_holes() {
        let (w, h) = (40, 40);
        let mut a = vec![0u8; w * h];
        for y in 10..30 {
            for x in 12..28 {
                a[y * w + x] = 255;
            }
        }
        a[20 * w + 20] = 0; // pinhole inside the subject
        for y in 1..4 {
            for x in 33..37 {
                a[y * w + x] = 255; // a plant in the corner
            }
        }
        let n = keep_subject(&mut a, w, h, 20, 3, 8);
        assert_eq!(n, 1);
        assert_eq!(a[20 * w + 20], 255, "hole filled");
        assert_eq!(a[2 * w + 34], 0, "blob removed");
        assert_eq!(a[15 * w + 15], 255);
    }

    #[test]
    fn dilate_and_erode_move_the_edge_by_the_radius() {
        let mut m = vec![false; 81];
        m[40] = true;
        let d = dilate(&m, 9, 9, 2);
        assert_eq!(d.iter().filter(|&&v| v).count(), 25);
        let mut a = vec![255u8; 81];
        a[40] = 0;
        let e = erode(&a, 9, 9, 1);
        assert_eq!(e.iter().filter(|&&v| v == 0).count(), 9);
        assert_eq!(erode(&a, 9, 9, 0), a);
    }

    #[test]
    fn decontamination_replaces_edge_colour_with_the_interior_colour() {
        // 5x1: dark halo pixel (alpha 100) next to two opaque red pixels
        let mut rgba = vec![200, 0, 0, 255, 200, 0, 0, 255, 20, 20, 20, 255, 9, 9, 9, 255, 9, 9, 9, 255];
        let alpha = [255, 255, 100, 0, 0];
        decontaminate(&mut rgba, &alpha, 5, 1, 2);
        assert_eq!(&rgba[8..11], &[200, 0, 0]);
        assert_eq!(&rgba[12..15], &[9, 9, 9], "fully transparent pixels are left alone");
        // a pixel with no opaque neighbour inside the radius is kept
        let mut one = vec![50, 60, 70, 255];
        decontaminate(&mut one, &[128], 1, 1, 3);
        assert_eq!(one, vec![50, 60, 70, 255]);
    }

    #[test]
    fn coverage_is_measured_in_basis_points() {
        assert_eq!(coverage_bp(&[0; 10]), 0);
        assert_eq!(coverage_bp(&[255; 10]), 10_000);
        assert_eq!(coverage_bp(&[255, 0, 0, 0]), 2_500);
    }

    #[test]
    fn boxes_parse_in_pixels_and_percent_and_clip_to_the_frame() {
        assert_eq!(parse_box("10,20,30,40", 100, 100), Ok(Rect { x: 10, y: 20, w: 30, h: 40 }));
        assert_eq!(parse_box("25%,0,50%,100%", 200, 80), Ok(Rect { x: 50, y: 0, w: 100, h: 80 }));
        assert_eq!(parse_box("12.5%,0,1%,10%", 1920, 1080), Ok(Rect { x: 240, y: 0, w: 19, h: 108 }));
        assert_eq!(parse_box("90,0,50,10", 100, 100), Ok(Rect { x: 90, y: 0, w: 10, h: 10 }), "clipped");
        for bad in
            ["1,2,3", "1,2,3,4,5", "a,b,c,d", "-1,0,5,5", "0,0,0,5", "100,0,5,5", "101%,0,5,5", "1.234%,0,5,5", "%,0,5,5", "1e2,0,5,5"]
        {
            assert!(parse_box(bad, 100, 100).is_err(), "{bad}");
        }
    }

    #[test]
    fn keep_and_drop_boxes_force_alpha_to_zero() {
        let mut a = vec![255u8; 100];
        apply_boxes(&mut a, 10, 10, &[Rect { x: 2, y: 2, w: 4, h: 4 }], &[]);
        assert_eq!(a.iter().filter(|&&v| v == 255).count(), 16);
        let mut a = vec![255u8; 100];
        apply_boxes(&mut a, 10, 10, &[], &[Rect { x: 0, y: 0, w: 5, h: 10 }, Rect { x: 8, y: 8, w: 2, h: 2 }]);
        assert_eq!(a.iter().filter(|&&v| v == 0).count(), 54);
        let mut a = vec![255u8; 100];
        apply_boxes(&mut a, 10, 10, &[Rect { x: 0, y: 0, w: 10, h: 10 }], &[Rect { x: 4, y: 4, w: 2, h: 2 }]);
        assert_eq!(a.iter().filter(|&&v| v == 0).count(), 4, "drop wins inside keep");
        let mut a = vec![7u8; 100];
        apply_boxes(&mut a, 10, 10, &[], &[]);
        assert!(a.iter().all(|&v| v == 7));
    }
}
