//! BGRA frames to the yuv420p that the encoder takes, so FFmpeg does not have to convert them. It gives what
//! FFmpeg's `scale=out_color_matrix=bt709:out_range=tv,format=yuv420p` gave (to within one step of a sample):
//! BT.709, studio range; chroma is the mean of two pixels across and FFmpeg's bicubic (eight rows) down.

/// What FFmpeg is told about the frames it is piped, up to and with `-i -`. Frames drawn at the size of the video
/// are converted here and arrive as yuv420p; those of a draft, drawn smaller, arrive as BGRA for FFmpeg to scale.
pub fn input_args((rw, rh): (u64, u64), (w, h): (u64, u64), fps: u32) -> Vec<String> {
    let (size, fps) = (format!("{rw}x{rh}"), fps.to_string());
    let pix: &[&str] = if (rw, rh) == (w, h) { &["yuv420p", "-color_range", "tv", "-colorspace", "bt709"] } else { &["bgra"] };
    let mut a: Vec<&str> = vec!["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt"];
    a.extend_from_slice(pix);
    a.extend_from_slice(&["-s", &size, "-framerate", &fps, "-i", "-"]);
    let vf = format!("scale={w}:{h}:flags=bilinear:out_color_matrix=bt709:out_range=tv,format=yuv420p");
    if (rw, rh) != (w, h) { a.extend_from_slice(&["-vf", &vf]); }
    a.into_iter().map(String::from).collect()
}

/// BT.709 studio range in 1/32768: Y = 16 + 219/255 (0.2126 R + 0.7152 G + 0.0722 B), and U, V about 128,
/// each in the order of the bytes: blue, green, red.
const Y: [i32; 3] = [2032, 20127, 5983];
const U: [i32; 3] = [14392, -11094, -3298];
const V: [i32; 3] = [-1319, -13073, 14392];
const Y0: i32 = (16 << 15) + (1 << 14);
/// The same for U and V of a single pixel.
const C1: i32 = (128 << 15) + (1 << 14);
/// What goes into the sum down the eight rows (1/2^18), for U and for V. FFmpeg's U sits a tenth of a step under
/// the exact value (26214) and its V does not: so do these, or its greys would flicker between 127 and 128 here
/// and not there.
const C0: [i32; 2] = [(128 << 18) + (1 << 17) - 26214, (128 << 18) + (1 << 17)];

/// The three planes of a w by h frame (both even), one after the other, into `out`.
pub fn from_bgra(bgra: &[u8], w: usize, h: usize, out: &mut Vec<u8>) {
    out.resize(w * h * 3 / 2, 0);
    part(bgra, w, h, (0, w), (0, h), out);
}

/// Brings `out`, the planes of an earlier frame, up to `bgra`, which differs from that frame inside `rects` only. The
/// samples are those of a whole conversion: the columns are cut where its blocks of 32 pixels are, and the chroma
/// rows that reach into a rectangle from above and below it are made again too.
pub fn update(bgra: &[u8], w: usize, h: usize, rects: &[kurbo::Rect], out: &mut Vec<u8>) {
    if out.len() != w * h * 3 / 2 || rects.iter().map(|r| r.area()).sum::<f64>() > 0.8 * (w * h) as f64 { return from_bgra(bgra, w, h, out); }
    for r in rects {
        let (x0, x1) = (r.x0.max(0.0) as usize / 32 * 32, (r.x1.ceil() as usize).next_multiple_of(32).min(w));
        let (y0, y1) = (r.y0.max(0.0) as usize, (r.y1.ceil() as usize).min(h));
        if x0 < x1 && y0 < y1 { part(bgra, w, h, (x0, x1), (y0, y1), out); }
    }
}

/// The samples that the pixels of columns x0..x1 (x0 a multiple of 32, x1 too or the width) and rows y0..y1 go into.
fn part(bgra: &[u8], w: usize, h: usize, (x0, x1): (usize, usize), (y0, y1): (usize, usize), out: &mut [u8]) {
    assert!(bgra.len() == w * h * 4 && out.len() == w * h * 3 / 2 && w % 2 == 0 && h % 2 == 0 && x0 % 32 == 0 && x1 % 2 == 0);
    let (luma, chroma) = out.split_at_mut(w * h);
    let (u, v) = chroma.split_at_mut(w * h / 4);
    #[cfg(target_arch = "x86_64")]
    let wide = std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let wide = false;
    // Chroma across first, six fraction bits kept, the last eight rows in a ring; then down.
    let cw = (x1 - x0) / 2;
    let mut ring = vec![0i16; cw * 8 * 2];
    let (ur, vr) = ring.split_at_mut(cw * 8);
    // the chroma rows that take from y0..y1: row j takes from 2j-3 ..= 2j+4
    let (j0, j1) = (y0.saturating_sub(3) / 2, ((y1 + 2) / 2 + 1).min(h / 2));
    let mut made = (2 * j0).saturating_sub(3); // rows of the frame that are done, or in the ring
    for j in j0..j1 {
        // rows 2j-3 ..= 2j+4, the first and last row of the frame standing for those outside it
        while made < h.min(2 * j + 5) {
            let at = (made % 8) * cw;
            let row = &bgra[(made * w + x0) * 4..(made * w + x1) * 4];
            let (y, u, v) = (&mut luma[made * w + x0..made * w + x1], &mut ur[at..at + cw], &mut vr[at..at + cw]);
            #[cfg(target_arch = "x86_64")]
            let done = if wide { unsafe { avx2::row(row, y, u, v) } } else { 0 };
            #[cfg(not(target_arch = "x86_64"))]
            let done = 0;
            self::row(&row[done * 4..], &mut y[done..], &mut u[done / 2..], &mut v[done / 2..]);
            made += 1;
        }
        let taps: [usize; 8] = std::array::from_fn(|i| (2 * j + i).saturating_sub(3).min(h - 1) % 8 * cw);
        for (ring, out, c0) in [(&*ur, &mut u[(j * w + x0) / 2..(j * w + x1) / 2], C0[0]), (&*vr, &mut v[(j * w + x0) / 2..(j * w + x1) / 2], C0[1])] {
            let rows: [&[i16]; 8] = std::array::from_fn(|i| &ring[taps[i]..][..cw]);
            #[cfg(target_arch = "x86_64")]
            let done = if wide { unsafe { avx2::down(&rows, out, c0) } } else { 0 };
            #[cfg(not(target_arch = "x86_64"))]
            let done = 0;
            down(&rows, out, done, c0);
        }
    }
}

/// The planes of frames twice as wide and high as they were drawn, for a draft that is encoded here (src/h264.rs). Luma is
/// scaled as FFmpeg's `scale` with `flags=bilinear` does; of chroma a frame has as many samples as pixels were drawn.
pub struct Double { /* the luma as drawn */ small: Vec<u8> }
impl Double {
    pub fn new() -> Double { Double { small: vec![] } }

    /// Brings `out`, the planes of the last frame, up to `bgra`, a frame of w by h drawn pixels (both even), which differs
    /// from that one inside `rects` only (`None`: anywhere).
    pub fn take(&mut self, bgra: &[u8], w: usize, h: usize, rects: Option<&[kurbo::Rect]>, out: &mut Vec<u8>) {
        assert!(bgra.len() == w * h * 4 && w % 2 == 0 && h % 2 == 0);
        let known = self.small.len() == w * h && out.len() == w * h * 6;
        self.small.resize(w * h, 0);
        out.resize(w * h * 6, 0);
        // whole rows: making them is quicker than writing a frame down a pipe
        let mut rows = vec![false; h];
        match rects.filter(|_| known) {
            None => rows.fill(true),
            Some(rects) => for r in rects {
                let (y0, y1) = ((r.y0.max(0.0) as usize).min(h), (r.y1.ceil().max(0.0) as usize).min(h));
                if y0 < y1 && r.x0 < r.x1 { rows[y0..y1].fill(true); }
            },
        }
        #[cfg(target_arch = "x86_64")]
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: the processor has AVX2
            return unsafe { self.rows_avx2(bgra, w, h, &rows, out) };
        }
        self.rows(bgra, w, h, &rows, out)
    }

    /// The same code, compiled for AVX2.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn rows_avx2(&mut self, bgra: &[u8], w: usize, h: usize, rows: &[bool], out: &mut [u8]) { self.rows(bgra, w, h, rows, out) }

    #[inline(always)]
    fn rows(&mut self, bgra: &[u8], w: usize, h: usize, rows: &[bool], out: &mut [u8]) {
        let (luma, chroma) = out.split_at_mut(w * h * 4);
        let (us, vs) = chroma.split_at_mut(w * h);
        let dot = |k: [i32; 3], p: &[u8]| k[0] * p[0] as i32 + k[1] * p[1] as i32 + k[2] * p[2] as i32;
        for y in (0..h).filter(|y| rows[*y]) {
            let at = y * w..(y + 1) * w;
            let (p, l, u, v) = (&bgra[y * w * 4..][..w * 4], &mut self.small[at.clone()], &mut us[at.clone()], &mut vs[at]);
            for (p, l) in p.chunks_exact(4).zip(l) { *l = ((dot(Y, p) + Y0) >> 15) as u8; }
            for (p, u) in p.chunks_exact(4).zip(u) { *u = ((dot(U, p) + C1) >> 15) as u8; }
            for (p, v) in p.chunks_exact(4).zip(v) { *v = ((dot(V, p) + C1) >> 15) as u8; }
        }
        // a row stands for two, each three parts of it and one of the row above or below
        let mut sum = vec![0u16; w + 2];
        for (j, to) in luma.chunks_exact_mut(w * 2).enumerate() {
            let near = j / 2;
            let far = if j % 2 == 0 { near.saturating_sub(1) } else { (near + 1).min(h - 1) };
            if !rows[near] && !rows[far] { continue; }
            for ((s, a), b) in sum[1..].iter_mut().zip(&self.small[near * w..][..w]).zip(&self.small[far * w..][..w]) { *s = 3 * *a as u16 + *b as u16; }
            (sum[0], sum[w + 1]) = (sum[1], sum[w]);
            let (before, here, after) = (&sum[..w], &sum[1..w + 1], &sum[2..]);
            for (((to, a), b), c) in to.chunks_exact_mut(2).zip(before).zip(here).zip(after) {
                to[0] = ((3 * b + a + 8) >> 4) as u8;
                to[1] = ((3 * b + c + 8) >> 4) as u8;
            }
        }
    }
}

/// One row: its luma, and its chroma across.
fn row(bgra: &[u8], y: &mut [u8], u: &mut [i16], v: &mut [i16]) {
    let dot = |k: [i32; 3], p: [i32; 3]| k[0] * p[0] + k[1] * p[1] + k[2] * p[2];
    for (((p, y), u), v) in bgra.chunks_exact(8).zip(y.chunks_exact_mut(2)).zip(u).zip(v) {
        let (a, b): ([i32; 3], [i32; 3]) = (std::array::from_fn(|i| p[i] as i32), std::array::from_fn(|i| p[4 + i] as i32));
        y[0] = ((dot(Y, a) + Y0) >> 15) as u8;
        y[1] = ((dot(Y, b) + Y0) >> 15) as u8;
        let sum = [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        *u = ((dot(U, sum) + (1 << 9)) >> 10) as i16;
        *v = ((dot(V, sum) + (1 << 9)) >> 10) as i16;
    }
}

/// One chroma row out of the eight around it, from sample `from` on: [-9 -27 77 279 279 77 -27 -9]/640, here in 1/4096.
fn down(rows: &[&[i16]; 8], out: &mut [u8], from: usize, c0: i32) {
    for i in from..out.len() {
        let two = |a: usize, b: usize| rows[a][i] as i32 + rows[b][i] as i32;
        let sum = 1786 * two(3, 4) + 493 * two(2, 5) - 173 * two(1, 6) - 58 * two(0, 7);
        out[i] = ((sum + c0) >> 18).clamp(0, 255) as u8;
    }
}

/// The same two, thirty-two pixels at a time. Both return how many they did.
#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::{U, V, Y, Y0};
    use std::arch::x86_64::*;

    /// Two 16-bit factors side by side, as `madd` takes them.
    #[target_feature(enable = "avx2")]
    unsafe fn pair(a: i32, b: i32) -> __m256i { _mm256_set1_epi32((a & 0xffff) | (b << 16)) }

    #[target_feature(enable = "avx2")]
    pub unsafe fn row(bgra: &[u8], y: &mut [u8], u: &mut [i16], v: &mut [i16]) -> usize {
        let n = y.len() & !31;
        assert!(bgra.len() >= n * 4 && u.len() >= n / 2 && v.len() >= n / 2);
        let low = _mm256_set1_epi32(0x00ff00ff);
        let (yrb, yg, y0) = (pair(Y[0], Y[2]), pair(Y[1], 0), _mm256_set1_epi32(Y0));
        let (urb, ug, vrb, vg) = (pair(U[0], U[2]), pair(U[1], 0), pair(V[0], V[2]), pair(V[1], 0));
        let half = _mm256_set1_epi32(1 << 9);
        for x in (0..n).step_by(32) {
            let mut lum = [_mm256_setzero_si256(); 4];
            let (mut cu, mut cv) = (lum, lum);
            for k in 0..4 {
                let p = _mm256_loadu_si256(bgra.as_ptr().add((x + k * 8) * 4) as *const __m256i);
                // eight pixels as (b, r) and (g, a) in 16 bits
                let (rb, ga) = (_mm256_and_si256(p, low), _mm256_and_si256(_mm256_srli_epi16(p, 8), low));
                lum[k] = _mm256_srai_epi32(_mm256_add_epi32(_mm256_add_epi32(_mm256_madd_epi16(rb, yrb), _mm256_madd_epi16(ga, yg)), y0), 15);
                // each pixel added to its neighbour: the sum is in the even places
                let (rb, ga) = (_mm256_add_epi16(rb, _mm256_srli_epi64(rb, 32)), _mm256_add_epi16(ga, _mm256_srli_epi64(ga, 32)));
                cu[k] = _mm256_srai_epi32(_mm256_add_epi32(_mm256_add_epi32(_mm256_madd_epi16(rb, urb), _mm256_madd_epi16(ga, ug)), half), 10);
                cv[k] = _mm256_srai_epi32(_mm256_add_epi32(_mm256_add_epi32(_mm256_madd_epi16(rb, vrb), _mm256_madd_epi16(ga, vg)), half), 10);
            }
            // the packs work in two halves of 128 bits each: the permutes put them back in order
            let bytes = _mm256_packus_epi16(_mm256_packs_epi32(lum[0], lum[1]), _mm256_packs_epi32(lum[2], lum[3]));
            _mm256_storeu_si256(y.as_mut_ptr().add(x) as *mut __m256i, _mm256_permutevar8x32_epi32(bytes, _mm256_setr_epi32(0, 4, 1, 5, 2, 6, 3, 7)));
            for (c, to) in [(cu, &mut *u), (cv, &mut *v)] {
                // the even places of two registers, four values each
                let even = |a: __m256i, b: __m256i| _mm256_permute4x64_epi64(_mm256_castps_si256(_mm256_shuffle_ps(_mm256_castsi256_ps(a), _mm256_castsi256_ps(b), 0x88)), 0xd8);
                let s = _mm256_permute4x64_epi64(_mm256_packs_epi32(even(c[0], c[1]), even(c[2], c[3])), 0xd8);
                _mm256_storeu_si256(to.as_mut_ptr().add(x / 2) as *mut __m256i, s);
            }
        }
        n
    }

    #[target_feature(enable = "avx2")]
    pub unsafe fn down(rows: &[&[i16]; 8], out: &mut [u8], c0: i32) -> usize {
        let n = out.len() & !15;
        assert!(rows.iter().all(|r| r.len() >= n));
        let (near, far, c0) = (pair(1786, 493), pair(-173, -58), _mm256_set1_epi32(c0));
        for x in (0..n).step_by(16) {
            let at = |k: usize| _mm256_loadu_si256(rows[k].as_ptr().add(x) as *const __m256i);
            let two = |a: usize, b: usize| _mm256_add_epi16(at(a), at(b));
            let (a, b, c, d) = (two(3, 4), two(2, 5), two(1, 6), two(0, 7));
            let lo = _mm256_add_epi32(_mm256_madd_epi16(_mm256_unpacklo_epi16(a, b), near), _mm256_madd_epi16(_mm256_unpacklo_epi16(c, d), far));
            let hi = _mm256_add_epi32(_mm256_madd_epi16(_mm256_unpackhi_epi16(a, b), near), _mm256_madd_epi16(_mm256_unpackhi_epi16(c, d), far));
            let s = _mm256_packs_epi32(_mm256_srai_epi32(_mm256_add_epi32(lo, c0), 18), _mm256_srai_epi32(_mm256_add_epi32(hi, c0), 18));
            let s = _mm256_permute4x64_epi64(_mm256_packus_epi16(s, s), 0xd8);
            _mm_storeu_si128(out.as_mut_ptr().add(x) as *mut __m128i, _mm256_castsi256_si128(s));
        }
        n
    }
}
