//! The fused band compositor and its kernels: specialised per alpha mode, SSE2 RGBA8 conversion on x86_64 with a
//! scalar fallback elsewhere. Bit-identical to `super::reference` (see the module docs of `composite`).

use super::*;

/// Premultiplied f32 background pixel, exactly as `Canvas::reset` computes it.
pub(super) fn bg_premul(bg: [u8; 4]) -> [f32; 4] {
    let a = bg[3] as f32 / 255.0;
    [bg[0] as f32 / 255.0 * a, bg[1] as f32 / 255.0 * a, bg[2] as f32 / 255.0 * a, a]
}

/// Premultiplied f32 pixels → straight RGBA8, exactly as `Canvas::to_rgba8` (pixels with alpha ≤ 0 stay 0).
/// Four pixels at a time with no early exits, so it vectorises:
/// - `1.0 / a` is computed for every pixel and selected only where `a < 1` (as the reference);
/// - `clamp(0, 1)` is written `max(0).min(1)`: equal for every non-NaN value, and a NaN (0 · ∞ from a subnormal alpha)
///   ends as byte 0 either way;
/// - `(c * 255 + 0.5) as u8` goes through `i32`: c is in [0, 1], so the value is in [0.5, 255.5], where truncation
///   gives the same byte as the saturating u8 cast.
pub(super) fn unpremul_into(out: &mut [u8], px: &[f32]) {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: SSE2 is part of the x86_64 baseline, so these intrinsics are always available there
        let done = unsafe { unpremul_sse2(out, px) };
        unpremul_scalar(&mut out[done * 4..], &px[done * 4..]);
    }
    #[cfg(not(target_arch = "x86_64"))]
    unpremul_scalar(out, px);
}

#[inline(always)]
pub(super) fn q8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as i32 as u8
}

pub(super) fn unpremul_scalar(out: &mut [u8], px: &[f32]) {
    for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(px.as_chunks::<4>().0) {
        let a = p[3];
        if a <= 0.0 {
            *o = [0; 4];
            continue;
        }
        let inv = if a >= 1.0 { 1.0 } else { 1.0 / a };
        *o = [q8(p[0] * inv), q8(p[1] * inv), q8(p[2] * inv), q8(a)];
    }
}

/// `unpremul_scalar` four pixels at a time with SSE2; returns how many pixels it converted (a multiple of 4).
/// Lane for lane the same IEEE operations: `1 / a` (`divps` is correctly rounded) selected where `a < 1`, `p · inv`,
/// `max(0)` then `min(1)` (a NaN becomes 0 here and ends as byte 0 in the scalar path too), `· 255`, `+ 0.5` (separate,
/// no FMA), truncation to i32, then saturating packs, which are exact because every value is in [0, 255].
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sse2")]
pub(super) unsafe fn unpremul_sse2(out: &mut [u8], px: &[f32]) -> usize {
    // SAFETY: SSE2 is enabled for this function; every load and store is within `px` and `out` (i + 4 ≤ n pixels)
    unsafe {
        use std::arch::x86_64::*;
        let n = (px.len() / 4).min(out.len() / 4) / 4 * 4;
        let (zero, one) = (_mm_setzero_ps(), _mm_set1_ps(1.0));
        let (k255, half) = (_mm_set1_ps(255.0), _mm_set1_ps(0.5));
        // lanes 0..2 take p·inv, lane 3 keeps a
        let alpha_lane = _mm_castsi128_ps(_mm_set_epi32(-1, 0, 0, 0));
        let conv = |p: __m128| -> (__m128i, __m128i) {
            let a = _mm_shuffle_ps::<0xFF>(p, p);
            let ge1 = _mm_cmpge_ps(a, one);
            let inv = _mm_or_ps(_mm_and_ps(ge1, one), _mm_andnot_ps(ge1, _mm_div_ps(one, a)));
            let v = _mm_mul_ps(p, inv);
            let v = _mm_or_ps(_mm_and_ps(alpha_lane, p), _mm_andnot_ps(alpha_lane, v));
            let c = _mm_min_ps(_mm_max_ps(v, zero), one);
            let i = _mm_cvttps_epi32(_mm_add_ps(_mm_mul_ps(c, k255), half));
            let keep = _mm_castps_si128(_mm_cmpgt_ps(a, zero));
            (i, keep)
        };
        let mut i = 0;
        while i < n {
            let base = px.as_ptr().add(i * 4);
            let (i0, m0) = conv(_mm_loadu_ps(base));
            let (i1, m1) = conv(_mm_loadu_ps(base.add(4)));
            let (i2, m2) = conv(_mm_loadu_ps(base.add(8)));
            let (i3, m3) = conv(_mm_loadu_ps(base.add(12)));
            let bytes = _mm_packus_epi16(_mm_packs_epi32(i0, i1), _mm_packs_epi32(i2, i3));
            let mask = _mm_packs_epi16(_mm_packs_epi32(m0, m1), _mm_packs_epi32(m2, m3));
            _mm_storeu_si128(out.as_mut_ptr().add(i * 4) as *mut __m128i, _mm_and_si128(bytes, mask));
            i += 4;
        }
        n
    }
}

/// Rows per band of the fused compositor: a band of premultiplied f32 pixels (16 rows of 1080 = 276 KB) stays in the
/// core's cache while every layer is blended into it, instead of streaming a 33 MB canvas once per layer.
pub(super) const BAND_ROWS: usize = 16;

/// One frame in one pass: fill with `bg`, composite `layers` bottom to top, return straight RGBA8. Bit-identical to
/// `Canvas::reset` + `Canvas::over` per layer + `Canvas::to_rgba8` (the per-pixel operations and their order are the
/// same; only the loop nest changes: band by band instead of layer by layer). `MOSIO_COMPOSITE=reference` takes the
/// original layer-by-layer path with the reference kernel.
pub fn compose(width: u32, height: u32, bg: [u8; 4], layers: &[Layer]) -> Vec<u8> {
    if *REFERENCE {
        let mut c = Canvas::new(width, height, bg);
        for l in layers {
            c.over_reference(l);
        }
        return c.to_rgba8();
    }
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0u8; w * h * 4];
    if w == 0 || h == 0 {
        return out;
    }
    let preps: Vec<Option<Prepared>> =
        layers.iter().map(|l| if l.opacity <= 0.0 { None } else { bbox(l, width, height).map(|bb| Prepared::new(l, bb)) }).collect();
    let bgp = bg_premul(bg);
    let bands: Vec<(usize, &mut [u8])> = out.chunks_mut(BAND_ROWS * w * 4).enumerate().collect();
    let nt = threads().min(bands.len()).max(1);
    // bands are dealt round-robin, so busy regions (a lower third, captions) spread over the threads
    let mut per: Vec<Vec<(usize, &mut [u8])>> = (0..nt).map(|_| Vec::new()).collect();
    for (i, b) in bands {
        per[i % nt].push((i, b));
    }
    let (preps, bgp) = (&preps, &bgp);
    let work = move |mine: Vec<(usize, &mut [u8])>| {
        let mut buf: Vec<f32> = Vec::with_capacity(BAND_ROWS * w * 4);
        for (bi, o) in mine {
            let y0 = bi * BAND_ROWS;
            let rows = o.len() / (w * 4);
            buf.clear();
            buf.resize(rows * w * 4, 0.0);
            for c in buf.as_chunks_mut::<4>().0 {
                *c = *bgp;
            }
            for (l, pr) in layers.iter().zip(preps) {
                let Some(pr) = pr else { continue };
                if y0 + rows <= pr.bb.2 || y0 >= pr.bb.3 {
                    continue;
                }
                over_rows_fast(&mut buf, y0, w, l, pr);
            }
            unpremul_into(o, &buf);
        }
    };
    if nt == 1 {
        work(per.pop().unwrap());
    } else {
        std::thread::scope(|s| {
            for mine in per {
                s.spawn(move || work(mine));
            }
        });
    }
    out
}

/// Per-layer precomputation: for axis-aligned placements the u sampling per column and the v sampling per
/// row, computed with the reference's own expressions.
pub(super) struct Prepared {
    bb: (usize, usize, usize, usize),
    /// per column: (covered, tx, ix0, ix1)
    cols: Vec<(bool, f32, i64, i64)>,
    /// per row: (covered, ty, iy0, iy1)
    rows: Vec<(bool, f32, i64, i64)>,
    axis: bool,
}

impl Prepared {
    pub(super) fn new(l: &Layer, bb: (usize, usize, usize, usize)) -> Prepared {
        let m = l.placement.m;
        let axis = l.placement.integer_offset.is_none() && m[1] == 0.0 && m[3] == 0.0;
        let (mut cols, mut rows) = (Vec::new(), Vec::new());
        if axis {
            let r = l.placement.rect;
            let (x1, y1) = (r[2].min(l.width), r[3].min(l.height));
            // m[1]·y is ±0 for any y > 0 and m[3]·x is ±0 for any x > 0, with the sign of m[1] (m[3]): using 0.5 keeps
            // the exact IEEE value of the reference's `m0·x + m1·y + m2` (and `m3·x + m4·y + m5`)
            for x in bb.0..bb.1 {
                let xf = x as f64 + 0.5;
                let uc = m[0] * xf + m[1] * 0.5 + m[2];
                let ok = !(uc < r[0] as f64 || uc >= x1 as f64);
                let u = uc - 0.5;
                let fu = u.floor();
                let iu = fu as i64;
                let cx = |i: i64| i.clamp(r[0] as i64, x1 as i64 - 1);
                cols.push((ok, (u - fu) as f32, cx(iu), cx(iu + 1)));
            }
            for y in bb.2..bb.3 {
                let yf = y as f64 + 0.5;
                let vc = m[3] * 0.5 + m[4] * yf + m[5];
                let ok = !(vc < r[1] as f64 || vc >= y1 as f64);
                let v = vc - 0.5;
                let fv = v.floor();
                let iv = fv as i64;
                let cy = |i: i64| i.clamp(r[1] as i64, y1 as i64 - 1);
                rows.push((ok, (v - fv) as f32, cy(iv), cy(iv + 1)));
            }
        }
        Prepared { bb, cols, rows, axis }
    }
}

/// `reference::texel` with the exact u8 → f32 table.
#[inline(always)]
pub(super) fn texel_fast(l: &Layer, x: i64, y: i64) -> [f32; 4] {
    let r = l.placement.rect;
    if x < r[0] as i64 || y < r[1] as i64 || x >= r[2] as i64 || y >= r[3] as i64 || x >= l.width as i64 || y >= l.height as i64 {
        return [0.0; 4];
    }
    let i = (y as usize * l.width as usize + x as usize) * 4;
    let p = &l.rgba[i..i + 4];
    let n = &*N8;
    match l.alpha {
        Alpha::Ignore => [n[p[0] as usize], n[p[1] as usize], n[p[2] as usize], 1.0],
        Alpha::Premultiplied => [n[p[0] as usize], n[p[1] as usize], n[p[2] as usize], n[p[3] as usize]],
        Alpha::Straight => {
            let a = n[p[3] as usize];
            [n[p[0] as usize] * a, n[p[1] as usize] * a, n[p[2] as usize] * a, a]
        }
    }
}

/// Bilinear blend, lane-wise, same operation order as the reference (separate mul and add, no FMA).
#[inline(always)]
pub(super) fn bilerp(p00: [f32; 4], p10: [f32; 4], p01: [f32; 4], p11: [f32; 4], tx: f32, ty: f32) -> [f32; 4] {
    let mut o = [0f32; 4];
    for k in 0..4 {
        let top = p00[k] + (p10[k] - p00[k]) * tx;
        let bot = p01[k] + (p11[k] - p01[k]) * tx;
        o[k] = top + (bot - top) * ty;
    }
    o
}

#[inline(always)]
pub(super) fn blend(d: &mut [f32], s: [f32; 4], op: f32) {
    let sa = s[3] * op;
    if sa <= 0.0 {
        return;
    }
    let k = 1.0 - sa;
    d[0] = s[0] * op + d[0] * k;
    d[1] = s[1] * op + d[1] * k;
    d[2] = s[2] * op + d[2] * k;
    d[3] = sa + d[3] * k;
}

/// Alpha modes as const generic parameters of the specialised kernels.
pub(super) const STRAIGHT: u8 = 0;
pub(super) const PREMUL: u8 = 1;
pub(super) const IGNORE: u8 = 2;

/// `reference::texel` for an in-range texel: the same `v as f32 * (1.0 / 255.0)` per channel (computed, not looked up,
/// so the loop vectorises) and the same alpha handling.
#[inline(always)]
pub(super) fn tex<const M: u8>(p: [u8; 4]) -> [f32; 4] {
    let n = |v: u8| v as f32 * (1.0 / 255.0);
    match M {
        STRAIGHT => {
            let a = n(p[3]);
            [n(p[0]) * a, n(p[1]) * a, n(p[2]) * a, a]
        }
        PREMUL => [n(p[0]), n(p[1]), n(p[2]), n(p[3])],
        _ => [n(p[0]), n(p[1]), n(p[2]), 1.0],
    }
}

/// Blend one sample. For an opaque layer at full opacity (alpha ignored, opacity 1) the reference computes
/// `d = s·1 + d·0 = s` and `a = 1 + a·0 = 1` (canvas values are finite and ≥ 0), so the sample is stored directly.
#[inline(always)]
pub(super) fn put<const M: u8>(d: &mut [f32], s: [f32; 4], op: f32) {
    if M == IGNORE && op == 1.0 {
        d[0] = s[0];
        d[1] = s[1];
        d[2] = s[2];
        d[3] = 1.0;
    } else {
        blend(d, s, op);
    }
}

pub(super) fn over_rows_fast(chunk: &mut [f32], y0: usize, w: usize, l: &Layer, pr: &Prepared) {
    match l.alpha {
        Alpha::Straight => over_rows_spec::<STRAIGHT>(chunk, y0, w, l, pr),
        Alpha::Premultiplied => over_rows_spec::<PREMUL>(chunk, y0, w, l, pr),
        Alpha::Ignore => over_rows_spec::<IGNORE>(chunk, y0, w, l, pr),
    }
}

/// Integer placements and axis-aligned scales (footage, HTML pages, captions, lower thirds: nearly every layer) with
/// the per-row and per-column work hoisted and the alpha mode fixed at compile time; anything else goes to
/// `over_rows_general`. Same samples, same arithmetic, same order as the reference.
pub(super) fn over_rows_spec<const M: u8>(chunk: &mut [f32], y0: usize, w: usize, l: &Layer, pr: &Prepared) {
    let op = l.opacity.min(1.0);
    let r = l.placement.rect;
    let (x1, y1) = (r[2].min(l.width) as i64, r[3].min(l.height) as i64);
    let (bx0, bx1, by0, by1) = pr.bb;
    let src: &[[u8; 4]] = l.rgba.as_chunks::<4>().0;
    let sw = l.width as usize;
    let reveal = l.reveal_from_x;
    if let Some((dx, dy)) = l.placement.integer_offset {
        // texel(x - dx, y - dy) is in range for x - dx in [r0, x1) and y - dy in [r1, y1); outside it is transparent
        let xa = (r[0] as i64 + dx).max(bx0 as i64);
        let xb = (x1 + dx).min(bx1 as i64);
        if xa >= xb {
            return;
        }
        let (xa, xb) = (xa as usize, xb as usize);
        for (ry, row) in chunk.as_chunks_mut::<4>().0.chunks_mut(w).enumerate() {
            let yi = y0 + ry;
            if yi < by0 || yi >= by1 {
                continue;
            }
            let sy = yi as i64 - dy;
            if sy < r[1] as i64 || sy >= y1 {
                continue;
            }
            let base = sy as usize * sw;
            let sxa = (xa as i64 - dx) as usize;
            let srow = &src[base + sxa..base + sxa + (xb - xa)];
            let drow = &mut row[xa..xb];
            match reveal {
                None => {
                    for (d, &p) in drow.iter_mut().zip(srow) {
                        put::<M>(d, tex::<M>(p), op);
                    }
                }
                Some(rx) => {
                    for (i, (d, &p)) in drow.iter_mut().zip(srow).enumerate() {
                        if ((xa + i) as f64 + 0.5) < rx {
                            continue;
                        }
                        put::<M>(d, tex::<M>(p), op);
                    }
                }
            }
        }
        return;
    }
    if !pr.axis {
        return over_rows_general(chunk, y0, w, l, pr);
    }
    let mut conv: [(usize, Vec<[f32; 4]>); 2] = [(usize::MAX, Vec::new()), (usize::MAX, Vec::new())];
    for (ry, row) in chunk.as_chunks_mut::<4>().0.chunks_mut(w).enumerate() {
        let yi = y0 + ry;
        if yi < by0 || yi >= by1 {
            continue;
        }
        let (ok, ty, iy0, iy1) = pr.rows[yi - by0];
        if !ok {
            continue;
        }
        // rows are clamped into the source rect by Prepared, so these texels are always in range. Each source row is
        // converted to f32 texels once and reused by the next destination rows (upscaling repeats rows); the
        // conversion is the same per texel either way
        let (iy0, iy1) = (iy0 as usize, iy1 as usize);
        for (slot, iy) in [(0, iy0), (1, iy1)] {
            if conv[slot].0 != iy {
                // moving down: the old second row is often the new first one
                if slot == 0 && conv[1].0 == iy {
                    conv.swap(0, 1);
                    continue;
                }
                let c = &mut conv[slot];
                c.0 = iy;
                c.1.clear();
                c.1.extend(src[iy * sw..iy * sw + sw].iter().map(|&p| tex::<M>(p)));
            }
        }
        let (t0, t1) = (&conv[0].1, &conv[1].1);
        for x in bx0..bx1 {
            if let Some(rx) = reveal
                && (x as f64 + 0.5) < rx
            {
                continue;
            }
            let (ok, tx, ix0, ix1) = pr.cols[x - bx0];
            if !ok {
                continue;
            }
            let (ix0, ix1) = (ix0 as usize, ix1 as usize);
            let s = bilerp(t0[ix0], t0[ix1], t1[ix0], t1[ix1], tx, ty);
            put::<M>(&mut row[x], s, op);
        }
    }
}

/// The per-pixel kernel for any placement (rotations and other non-axis transforms).
pub(super) fn over_rows_general(chunk: &mut [f32], y0: usize, w: usize, l: &Layer, pr: &Prepared) {
    let m = l.placement.m;
    let op = l.opacity.min(1.0);
    let r = l.placement.rect;
    let (x1, y1) = (r[2].min(l.width), r[3].min(l.height));
    let (bx0, bx1, by0, by1) = pr.bb;
    for (ry, row) in chunk.chunks_mut(w * 4).enumerate() {
        let yi = y0 + ry;
        if yi < by0 || yi >= by1 {
            continue;
        }
        let y = yi as f64 + 0.5;
        let rowp = if pr.axis { Some(pr.rows[yi - by0]) } else { None };
        if let Some((false, ..)) = rowp {
            continue;
        }
        for x in bx0..bx1 {
            let xf = x as f64 + 0.5;
            if let Some(rx) = l.reveal_from_x
                && xf < rx
            {
                continue;
            }
            let s = if let Some((dx, dy)) = l.placement.integer_offset {
                texel_fast(l, x as i64 - dx, yi as i64 - dy)
            } else if let Some((_, ty, iy0, iy1)) = rowp {
                let (ok, tx, ix0, ix1) = pr.cols[x - bx0];
                if !ok {
                    continue;
                }
                bilerp(texel_fast(l, ix0, iy0), texel_fast(l, ix1, iy0), texel_fast(l, ix0, iy1), texel_fast(l, ix1, iy1), tx, ty)
            } else {
                let (uc, vc) = (m[0] * xf + m[1] * y + m[2], m[3] * xf + m[4] * y + m[5]);
                if uc < r[0] as f64 || vc < r[1] as f64 || uc >= x1 as f64 || vc >= y1 as f64 {
                    continue;
                }
                let (u, v) = (uc - 0.5, vc - 0.5);
                let (fu, fv) = (u.floor(), v.floor());
                let (tx, ty) = ((u - fu) as f32, (v - fv) as f32);
                let cx = |i: i64| i.clamp(r[0] as i64, x1 as i64 - 1);
                let cy = |i: i64| i.clamp(r[1] as i64, y1 as i64 - 1);
                let (iu, iv) = (fu as i64, fv as i64);
                bilerp(
                    texel_fast(l, cx(iu), cy(iv)),
                    texel_fast(l, cx(iu + 1), cy(iv)),
                    texel_fast(l, cx(iu), cy(iv + 1)),
                    texel_fast(l, cx(iu + 1), cy(iv + 1)),
                    tx,
                    ty,
                )
            };
            blend(&mut row[x * 4..x * 4 + 4], s, op);
        }
    }
}
