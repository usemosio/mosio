//! The parts of the encoder that go over many pixels at once, for processors with AVX2.
use super::{Many, ORDER, Quant};
use std::arch::x86_64::*;
type V = __m256i;
#[inline] #[target_feature(enable = "avx2")]
fn forward(r: [V; 4]) -> [V; 4] {
    let (s0, s1, d0, d1) = (_mm256_add_epi16(r[0], r[3]), _mm256_add_epi16(r[1], r[2]), _mm256_sub_epi16(r[0], r[3]), _mm256_sub_epi16(r[1], r[2]));
    [_mm256_add_epi16(s0, s1), _mm256_add_epi16(_mm256_add_epi16(d0, d0), d1), _mm256_sub_epi16(s0, s1), _mm256_sub_epi16(d0, _mm256_add_epi16(d1, d1))]
}
#[inline] #[target_feature(enable = "avx2")]
fn inverse(r: [V; 4]) -> [V; 4] {
    let (e, f) = (_mm256_add_epi16(r[0], r[2]), _mm256_sub_epi16(r[0], r[2]));
    let (g, h) = (_mm256_sub_epi16(_mm256_srai_epi16(r[1], 1), r[3]), _mm256_add_epi16(r[1], _mm256_srai_epi16(r[3], 1)));
    [_mm256_add_epi16(e, h), _mm256_add_epi16(f, g), _mm256_sub_epi16(f, g), _mm256_sub_epi16(e, h)]
}
/// Four rows of four blocks: turned in each block.
#[inline] #[target_feature(enable = "avx2")]
fn turn(r: [V; 4]) -> [V; 4] {
    let (a, b, c, d) = (_mm256_unpacklo_epi16(r[0], r[1]), _mm256_unpackhi_epi16(r[0], r[1]), _mm256_unpacklo_epi16(r[2], r[3]), _mm256_unpackhi_epi16(r[2], r[3]));
    let (p, q, s, t) = (_mm256_unpacklo_epi32(a, c), _mm256_unpackhi_epi32(a, c), _mm256_unpacklo_epi32(b, d), _mm256_unpackhi_epi32(b, d));
    [_mm256_unpacklo_epi64(p, s), _mm256_unpackhi_epi64(p, s), _mm256_unpacklo_epi64(q, t), _mm256_unpackhi_epi64(q, t)]
}
/// From rows of four blocks to one block after the other. (Of its own two halves it is the way back too, see `rows`.)
#[inline] #[target_feature(enable = "avx2")]
fn blocks(r: [V; 4]) -> [V; 4] {
    let (a, b, c, d) = (_mm256_unpacklo_epi64(r[0], r[1]), _mm256_unpackhi_epi64(r[0], r[1]), _mm256_unpacklo_epi64(r[2], r[3]), _mm256_unpackhi_epi64(r[2], r[3]));
    [_mm256_permute2x128_si256(a, c, 0x20), _mm256_permute2x128_si256(b, d, 0x20), _mm256_permute2x128_si256(a, c, 0x31), _mm256_permute2x128_si256(b, d, 0x31)]
}
#[inline] #[target_feature(enable = "avx2")]
fn rows(b: [V; 4]) -> [V; 4] {
    let (a, c, e, d) = (_mm256_permute2x128_si256(b[0], b[2], 0x20), _mm256_permute2x128_si256(b[0], b[2], 0x31), _mm256_permute2x128_si256(b[1], b[3], 0x20), _mm256_permute2x128_si256(b[1], b[3], 0x31));
    [_mm256_unpacklo_epi64(a, e), _mm256_unpackhi_epi64(a, e), _mm256_unpacklo_epi64(c, d), _mm256_unpackhi_epi64(c, d)]
}
/// What `src` has over `pred`, 16 (or with `N` = 8, two planes of 8) pixels wide, as coefficients. # Safety: 16 (8) rows of them are there.
#[inline] #[target_feature(enable = "avx2")]
pub unsafe fn luma(src: *const u8, row: usize, pred: *const u8, prow: usize, to: &mut Many) {
    for y in 0..4 {
        let mut r = [_mm256_setzero_si256(); 4];
        for (i, r) in r.iter_mut().enumerate() {
            let k = y * 4 + i;
            // SAFETY: by the caller
            let (s, p) = unsafe { (_mm_loadu_si128(src.add(k * row) as _), _mm_loadu_si128(pred.add(k * prow) as _)) };
            *r = _mm256_sub_epi16(_mm256_cvtepu8_epi16(s), _mm256_cvtepu8_epi16(p));
        }
        let b = blocks(forward(turn(forward(r))));
        for i in 0..4 { unsafe { _mm256_store_si256(to.0[y * 4 + i].as_mut_ptr() as _, b[i]); } }
    }
}
/// The same for both planes of chroma, 8 pixels wide each: the blocks of the first, then of the second.
#[inline] #[target_feature(enable = "avx2")]
pub unsafe fn chroma(src: [*const u8; 2], row: usize, pred: &[[u8; 64]; 2], to: &mut Many) {
    for y in 0..2 {
        let mut r = [_mm256_setzero_si256(); 4];
        for (i, r) in r.iter_mut().enumerate() {
            let k = y * 4 + i;
            let (s, p) = unsafe { (_mm_unpacklo_epi64(_mm_loadl_epi64(src[0].add(k * row) as _), _mm_loadl_epi64(src[1].add(k * row) as _)),
                _mm_unpacklo_epi64(_mm_loadl_epi64(pred[0].as_ptr().add(k * 8) as _), _mm_loadl_epi64(pred[1].as_ptr().add(k * 8) as _))) };
            *r = _mm256_sub_epi16(_mm256_cvtepu8_epi16(s), _mm256_cvtepu8_epi16(p));
        }
        let b = blocks(forward(turn(forward(r))));
        for i in 0..4 { unsafe { _mm256_store_si256(to.0[i / 2 * 4 + y * 2 + i % 2].as_mut_ptr() as _, b[i]); } }
    }
}
/// Levels of one block; gives them lowest frequency first, a bit for each that is not 0, and one for each beyond 1.
#[inline] #[target_feature(enable = "avx2")]
pub fn levels<const DC: bool>(b: &mut [i16; 16], q: &Quant, to: &mut [i16; 16]) -> (u32, u32) {
    // SAFETY: arrays of 32 bytes
    unsafe {
        let mut v = _mm256_loadu_si256(b.as_ptr() as _);
        if !DC { v = _mm256_blend_epi16(v, _mm256_setr_m128i(_mm_setzero_si128(), _mm256_extracti128_si256(v, 1)), 1); }
        let a = _mm256_mulhi_epu16(_mm256_add_epi16(_mm256_abs_epi16(v), _mm256_load_si256(q.add.as_ptr() as _)), _mm256_load_si256(q.mf.as_ptr() as _));
        if _mm256_testz_si256(a, a) != 0 { _mm256_storeu_si256(b.as_mut_ptr() as _, _mm256_setzero_si256()); return (0, 0); }
        let l = _mm256_sign_epi16(a, v);
        _mm256_storeu_si256(b.as_mut_ptr() as _, l);
        const M: [[u8; 32]; 2] = { // (in each half of the register: what goes to the low half of the result, and to the high one)
            let mut m = [[0x80u8; 32]; 2]; let mut i = 0;
            while i < 16 { let from = ORDER[i] as usize; let half = from / 8; m[i / 8][half * 16 + i % 8 * 2] = (from % 8 * 2) as u8; m[i / 8][half * 16 + i % 8 * 2 + 1] = (from % 8 * 2 + 1) as u8; i += 1; }
            m
        };
        let (x, y) = (_mm256_shuffle_epi8(l, _mm256_loadu_si256(M[0].as_ptr() as _)), _mm256_shuffle_epi8(l, _mm256_loadu_si256(M[1].as_ptr() as _)));
        let (x, y) = (_mm_or_si128(_mm256_castsi256_si128(x), _mm256_extracti128_si256(x, 1)), _mm_or_si128(_mm256_castsi256_si128(y), _mm256_extracti128_si256(y, 1)));
        _mm_storeu_si128(to.as_mut_ptr() as _, x); _mm_storeu_si128(to.as_mut_ptr().add(8) as _, y);
        let some = !_mm_movemask_epi8(_mm_cmpeq_epi8(_mm_packs_epi16(x, y), _mm_setzero_si128())) as u32 & 0xffff;
        let big = _mm_movemask_epi8(_mm_cmpgt_epi8(_mm_packs_epi16(_mm_abs_epi16(x), _mm_abs_epi16(y)), _mm_set1_epi8(1))) as u32;
        (some, big)
    }
}
#[inline] #[target_feature(enable = "avx2")]
pub fn back(b: &mut [i16; 16], q: &Quant) {
    unsafe { _mm256_storeu_si256(b.as_mut_ptr() as _, _mm256_mullo_epi16(_mm256_loadu_si256(b.as_ptr() as _), _mm256_load_si256(q.back.as_ptr() as _))); }
}
/// Adds what the coefficients say to `pred` and writes it to `to`. # Safety: 16 rows of 16 are there.
#[inline] #[target_feature(enable = "avx2")]
pub unsafe fn put_luma(c: &Many, pred: *const u8, prow: usize, to: *mut u8, row: usize) {
    for y in 0..4 { unsafe {
        let b: [V; 4] = std::array::from_fn(|i| _mm256_load_si256(c.0[y * 4 + i].as_ptr() as _));
        let r = inverse(turn(inverse(rows(b))));
        for i in 0..4 {
            let k = y * 4 + i;
            let d = _mm256_srai_epi16(_mm256_add_epi16(r[i], _mm256_set1_epi16(32)), 6);
            let v = _mm256_add_epi16(d, _mm256_cvtepu8_epi16(_mm_loadu_si128(pred.add(k * prow) as _)));
            _mm_storeu_si128(to.add(k * row) as _, _mm_packus_epi16(_mm256_castsi256_si128(v), _mm256_extracti128_si256(v, 1)));
        }
    } }
}
#[inline] #[target_feature(enable = "avx2")]
pub unsafe fn put_chroma(c: &Many, pred: &[[u8; 64]; 2], to: [*mut u8; 2], row: usize) {
    for y in 0..2 { unsafe {
        let b: [V; 4] = std::array::from_fn(|i| _mm256_load_si256(c.0[i / 2 * 4 + y * 2 + i % 2].as_ptr() as _));
        let r = inverse(turn(inverse(rows(b))));
        for i in 0..4 {
            let k = y * 4 + i;
            let d = _mm256_srai_epi16(_mm256_add_epi16(r[i], _mm256_set1_epi16(32)), 6);
            let p = _mm_unpacklo_epi64(_mm_loadl_epi64(pred[0].as_ptr().add(k * 8) as _), _mm_loadl_epi64(pred[1].as_ptr().add(k * 8) as _));
            let v = _mm256_add_epi16(d, _mm256_cvtepu8_epi16(p));
            let v = _mm_packus_epi16(_mm256_castsi256_si128(v), _mm256_extracti128_si256(v, 1));
            _mm_storel_epi64(to[0].add(k * row) as _, v); _mm_storeh_pd(to[1].add(k * row) as _, _mm_castsi128_pd(v));
        }
    } }
}
/// How far two squares of 16 pixels are apart. # Safety: 16 rows of 16 are there.
#[inline] #[target_feature(enable = "avx2")]
pub unsafe fn sad(a: *const u8, arow: usize, b: *const u8, brow: usize) -> i32 {
    let mut s = _mm256_setzero_si256();
    for y in 0..8 { unsafe {
        let x = _mm256_inserti128_si256(_mm256_castsi128_si256(_mm_loadu_si128(a.add(2 * y * arow) as _)), _mm_loadu_si128(a.add((2 * y + 1) * arow) as _), 1);
        let z = _mm256_inserti128_si256(_mm256_castsi128_si256(_mm_loadu_si128(b.add(2 * y * brow) as _)), _mm_loadu_si128(b.add((2 * y + 1) * brow) as _), 1);
        s = _mm256_add_epi64(s, _mm256_sad_epu8(x, z));
    } }
    let s = _mm_add_epi64(_mm256_castsi256_si128(s), _mm256_extracti128_si256(s, 1));
    _mm_cvtsi128_si32(s) + _mm_extract_epi16(s, 4)
}
