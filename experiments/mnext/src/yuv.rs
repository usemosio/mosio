//! RGBA frames to the yuv420p that the encoder takes, so FFmpeg does not have to convert them. It gives what
//! FFmpeg's `scale=out_color_matrix=bt709:out_range=tv,format=yuv420p` gave (to within one step of a sample):
//! BT.709, studio range; chroma is the mean of two pixels across and FFmpeg's bicubic (eight rows) down.

/// What FFmpeg is told about the frames it is piped, up to and with `-i -`. Frames drawn at the size of the video
/// are converted here and arrive as yuv420p; those of a draft, drawn smaller, arrive as RGBA for FFmpeg to scale.
pub fn input_args((rw, rh): (u64, u64), (w, h): (u64, u64), fps: u32) -> Vec<String> {
    let (size, fps) = (format!("{rw}x{rh}"), fps.to_string());
    let pix: &[&str] = if (rw, rh) == (w, h) { &["yuv420p", "-color_range", "tv", "-colorspace", "bt709"] } else { &["rgba"] };
    let mut a: Vec<&str> = vec!["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt"];
    a.extend_from_slice(pix);
    a.extend_from_slice(&["-s", &size, "-framerate", &fps, "-i", "-"]);
    let vf = format!("scale={w}:{h}:flags=bilinear:out_color_matrix=bt709:out_range=tv,format=yuv420p");
    if (rw, rh) != (w, h) { a.extend_from_slice(&["-vf", &vf]); }
    a.into_iter().map(String::from).collect()
}

/// BT.709 studio range in 1/32768: Y = 16 + 219/255 (0.2126 R + 0.7152 G + 0.0722 B), and U, V about 128.
const Y: [i32; 3] = [5983, 20127, 2032];
const U: [i32; 3] = [-3298, -11094, 14392];
const V: [i32; 3] = [14392, -13073, -1319];
const Y0: i32 = (16 << 15) + (1 << 14);
/// What goes into the sum down the eight rows (1/2^18), for U and for V. FFmpeg's U sits a tenth of a step under
/// the exact value (26214) and its V does not: so do these, or its greys would flicker between 127 and 128 here
/// and not there.
const C0: [i32; 2] = [(128 << 18) + (1 << 17) - 26214, (128 << 18) + (1 << 17)];

/// The three planes of a w by h frame (both even), one after the other, into `out`.
pub fn from_rgba(rgba: &[u8], w: usize, h: usize, out: &mut Vec<u8>) {
    assert!(rgba.len() == w * h * 4 && w % 2 == 0 && h % 2 == 0);
    out.resize(w * h * 3 / 2, 0);
    let (luma, chroma) = out.split_at_mut(w * h);
    let (u, v) = chroma.split_at_mut(w * h / 4);
    #[cfg(target_arch = "x86_64")]
    let wide = std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let wide = false;
    // Chroma across first, six fraction bits kept, the last eight rows in a ring; then down.
    let cw = w / 2;
    let mut ring = vec![0i16; cw * 8 * 2];
    let (ur, vr) = ring.split_at_mut(cw * 8);
    let mut made = 0; // rows of the frame that are done, or in the ring
    for j in 0..h / 2 {
        // rows 2j-3 ..= 2j+4, the first and last row of the frame standing for those outside it
        while made < h.min(2 * j + 5) {
            let at = (made % 8) * cw;
            let row = &rgba[made * w * 4..(made + 1) * w * 4];
            let (y, u, v) = (&mut luma[made * w..(made + 1) * w], &mut ur[at..at + cw], &mut vr[at..at + cw]);
            #[cfg(target_arch = "x86_64")]
            let done = if wide { unsafe { avx2::row(row, y, u, v) } } else { 0 };
            #[cfg(not(target_arch = "x86_64"))]
            let done = 0;
            self::row(&row[done * 4..], &mut y[done..], &mut u[done / 2..], &mut v[done / 2..]);
            made += 1;
        }
        let taps: [usize; 8] = std::array::from_fn(|i| (2 * j + i).saturating_sub(3).min(h - 1) % 8 * cw);
        for (ring, out, c0) in [(&*ur, &mut u[j * cw..(j + 1) * cw], C0[0]), (&*vr, &mut v[j * cw..(j + 1) * cw], C0[1])] {
            let rows: [&[i16]; 8] = std::array::from_fn(|i| &ring[taps[i]..][..cw]);
            #[cfg(target_arch = "x86_64")]
            let done = if wide { unsafe { avx2::down(&rows, out, c0) } } else { 0 };
            #[cfg(not(target_arch = "x86_64"))]
            let done = 0;
            down(&rows, out, done, c0);
        }
    }
}

/// One row: its luma, and its chroma across.
fn row(rgba: &[u8], y: &mut [u8], u: &mut [i16], v: &mut [i16]) {
    let dot = |k: [i32; 3], p: [i32; 3]| k[0] * p[0] + k[1] * p[1] + k[2] * p[2];
    for (((p, y), u), v) in rgba.chunks_exact(8).zip(y.chunks_exact_mut(2)).zip(u).zip(v) {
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
    pub unsafe fn row(rgba: &[u8], y: &mut [u8], u: &mut [i16], v: &mut [i16]) -> usize {
        let n = y.len() & !31;
        assert!(rgba.len() >= n * 4 && u.len() >= n / 2 && v.len() >= n / 2);
        let low = _mm256_set1_epi32(0x00ff00ff);
        let (yrb, yg, y0) = (pair(Y[0], Y[2]), pair(Y[1], 0), _mm256_set1_epi32(Y0));
        let (urb, ug, vrb, vg) = (pair(U[0], U[2]), pair(U[1], 0), pair(V[0], V[2]), pair(V[1], 0));
        let half = _mm256_set1_epi32(1 << 9);
        for x in (0..n).step_by(32) {
            let mut lum = [_mm256_setzero_si256(); 4];
            let (mut cu, mut cv) = (lum, lum);
            for k in 0..4 {
                let p = _mm256_loadu_si256(rgba.as_ptr().add((x + k * 8) * 4) as *const __m256i);
                // eight pixels as (r, b) and (g, a) in 16 bits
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
