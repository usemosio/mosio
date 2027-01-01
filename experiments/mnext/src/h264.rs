//! A small H.264 encoder for drafts, in the worker that draws: one slice a picture, whole macroblocks (16x16 predicted
//! from the picture before, or from their edges), whole-pixel motion, CAVLC, no loop filter. What did not change since the
//! last picture is skipped without a look at it. Integers only, so the same pictures give the same bytes everywhere. It
//! needs AVX2; where that is missing FFmpeg encodes (`can`, and h264/none.rs for other processors). `Film` at the end
//! writes the MP4 file.

use std::io::{Seek, SeekFrom, Write};

/// Whether this encoder can take pictures of w by h at this rate and quality, on this processor: up to level 5.2, and not
/// what asks for nearly no loss (coefficients of a quantizer under 10 can be too large for the baseline profile).
pub fn can(w: u32, h: u32, fps: u32, crf: &str) -> bool {
    let all = w.div_ceil(16) as u64 * h.div_ceil(16) as u64;
    let crf = crf.parse::<f32>().unwrap_or(0.0);
    w > 0 && h > 0 && w % 2 == 0 && h % 2 == 0 && w.max(h) <= 8192 && level(all, all * fps as u64).is_some() && (10.0..=51.0).contains(&crf) && fast()
}
fn fast() -> bool { std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("bmi1") && std::arch::is_x86_feature_detected!("bmi2") && std::arch::is_x86_feature_detected!("lzcnt") && std::arch::is_x86_feature_detected!("popcnt") }

/// The level (times ten) that allows pictures of so many macroblocks, and so many of them a second.
fn level(picture: u64, second: u64) -> Option<u32> {
    [(40, 8192, 245_760), (42, 8704, 522_240), (51, 36_864, 983_040), (52, 36_864, 2_073_600)].into_iter().find(|l| picture <= l.1 && second <= l.2).map(|l| l.0)
}

struct Bits { out: Vec<u8>, acc: u64, n: u32 }
impl Bits {
    #[inline(always)]
    fn put(&mut self, v: u32, n: u32) {
        debug_assert!(n <= 32 && (n == 32 || v >> n == 0));
        self.acc = self.acc << n | v as u64;
        self.n += n;
        if self.n >= 32 { self.n -= 32; self.out.extend_from_slice(&((self.acc >> self.n) as u32).to_be_bytes()); }
    }
    #[inline(always)]
    fn ue(&mut self, v: u32) { let v = v + 1; let n = 32 - v.leading_zeros(); if n > 1 { self.put(0, n - 1); } self.put(v, n); }
    #[inline(always)]
    fn se(&mut self, v: i32) { self.ue(if v > 0 { 2 * v as u32 - 1 } else { (-2 * v) as u32 }); }
    fn end(&mut self) {
        self.put(1, 1);
        let pad = (8 - self.n % 8) % 8;
        self.put(0, pad);
        while self.n >= 8 { self.n -= 8; self.out.push((self.acc >> self.n) as u8); }
        self.acc = 0;
    }
}

const ZIGZAG: [usize; 16] = [0, 1, 4, 8, 5, 2, 3, 6, 9, 12, 13, 10, 7, 11, 14, 15];
/// Column and row of the luma blocks in the order they are written.
const BLOCK: [(usize, usize); 16] = [(0, 0), (1, 0), (0, 1), (1, 1), (2, 0), (3, 0), (2, 1), (3, 1), (0, 2), (1, 2), (0, 3), (1, 3), (2, 2), (3, 2), (2, 3), (3, 3)];
const MF: [[u32; 3]; 6] = [[13107, 5243, 8066], [11916, 4660, 7490], [10082, 4194, 6554], [9362, 3647, 5825], [8192, 3355, 5243], [7282, 2893, 4559]];
const V: [[i32; 3]; 6] = [[10, 16, 13], [11, 18, 14], [13, 20, 16], [14, 23, 18], [16, 25, 20], [18, 29, 23]];
const fn class(i: usize) -> usize { match (i / 4 % 2, i % 4 % 2) { (0, 0) => 0, (1, 1) => 1, _ => 2 } }
const CHROMA_QP: [u8; 22] = [29, 30, 31, 32, 32, 33, 34, 34, 35, 35, 36, 36, 37, 37, 37, 38, 38, 38, 39, 39, 39, 39];
/// The number each pattern of coded blocks has in a predicted macroblock.
const INTER_CBP: [u8; 48] = {
    let order: [u8; 48] = [0, 16, 1, 2, 4, 8, 32, 3, 5, 10, 12, 15, 47, 7, 11, 13, 14, 6, 9, 31, 35, 37, 42, 44, 33, 34, 36, 40, 39, 43, 45, 46, 17, 18, 20, 24, 19, 21, 26, 28, 23, 27, 29, 30, 22, 25, 38, 41];
    let (mut t, mut i) = ([0u8; 48], 0);
    while i < 48 { t[order[i] as usize] = i as u8; i += 1; }
    t
};

// The tables of 9.2 in the standard: length and value by [table][4 * coefficients + trailing ones].
const TOKEN_LEN: [[u8; 68]; 3] = [
    [1,0,0,0, 6,2,0,0, 8,6,3,0, 9,8,7,5, 10,9,8,6, 11,10,9,7, 13,11,10,8, 13,13,11,9, 13,13,13,10, 14,14,13,11, 14,14,14,13, 15,15,14,14, 15,15,15,14, 16,15,15,15, 16,16,16,15, 16,16,16,16, 16,16,16,16],
    [2,0,0,0, 6,2,0,0, 6,5,3,0, 7,6,6,4, 8,6,6,4, 8,7,7,5, 9,8,8,6, 11,9,9,6, 11,11,11,7, 12,11,11,9, 12,12,12,11, 12,12,12,11, 13,13,13,12, 13,13,13,13, 13,14,13,13, 14,14,14,13, 14,14,14,14],
    [4,0,0,0, 6,4,0,0, 6,5,4,0, 6,5,5,4, 7,5,5,4, 7,5,5,4, 7,6,6,4, 7,6,6,4, 8,7,7,5, 8,8,7,6, 9,8,8,7, 9,9,8,8, 9,9,9,8, 10,9,9,9, 10,10,10,10, 10,10,10,10, 10,10,10,10],
];
const TOKEN: [[u8; 68]; 3] = [
    [1,0,0,0, 5,1,0,0, 7,4,1,0, 7,6,5,3, 7,6,5,3, 7,6,5,4, 15,6,5,4, 11,14,5,4, 8,10,13,4, 15,14,9,4, 11,10,13,12, 15,14,9,12, 11,10,13,8, 15,1,9,12, 11,14,13,8, 7,10,9,12, 4,6,5,8],
    [3,0,0,0, 11,2,0,0, 7,7,3,0, 7,10,9,5, 7,6,5,4, 4,6,5,6, 7,6,5,8, 15,6,5,4, 11,14,13,4, 15,10,9,4, 11,14,13,12, 8,10,9,8, 15,14,13,12, 11,10,9,12, 7,11,6,8, 9,8,10,1, 7,6,5,4],
    [15,0,0,0, 15,14,0,0, 11,15,13,0, 8,12,14,12, 15,10,11,11, 11,8,9,10, 9,14,13,9, 8,10,9,8, 15,14,13,13, 11,14,10,12, 15,10,13,12, 11,14,9,12, 8,10,13,8, 13,7,9,12, 9,12,11,10, 5,8,7,6, 1,4,3,2],
];
const TOKEN_DC_LEN: [u8; 20] = [2,0,0,0, 6,1,0,0, 6,6,3,0, 6,7,7,6, 6,8,8,7];
const TOKEN_DC: [u8; 20] = [1,0,0,0, 7,1,0,0, 4,6,1,0, 3,3,2,5, 2,3,2,0];
const ZEROS_LEN: [&[u8]; 15] = [&[1,3,3,4,4,5,5,6,6,7,7,8,8,9,9,9], &[3,3,3,3,3,4,4,4,4,5,5,6,6,6,6], &[4,3,3,3,4,4,3,3,4,5,5,6,5,6], &[5,3,4,4,3,3,3,4,3,4,5,5,5], &[4,4,4,3,3,3,3,3,4,5,4,5], &[6,5,3,3,3,3,3,3,4,3,6], &[6,5,3,3,3,2,3,4,3,6], &[6,4,5,3,2,2,3,3,6], &[6,6,4,2,2,3,2,5], &[5,5,3,2,2,2,4], &[4,4,3,3,1,3], &[4,4,2,1,3], &[3,3,1,2], &[2,2,1], &[1,1]];
const ZEROS: [&[u8]; 15] = [&[1,3,2,3,2,3,2,3,2,3,2,3,2,3,2,1], &[7,6,5,4,3,5,4,3,2,3,2,3,2,1,0], &[5,7,6,5,4,3,4,3,2,3,2,1,1,0], &[3,7,5,4,6,5,4,3,3,2,2,1,0], &[5,4,3,7,6,5,4,3,2,1,1,0], &[1,1,7,6,5,4,3,2,1,1,0], &[1,1,5,4,3,3,2,1,1,0], &[1,1,1,3,3,2,2,1,0], &[1,0,1,3,2,1,1,1], &[1,0,1,3,2,1,1], &[0,1,1,2,1,3], &[0,1,1,1,1], &[0,1,1,1], &[0,1,1], &[0,1]];
const ZEROS_DC_LEN: [&[u8]; 3] = [&[1,2,3,3], &[1,2,2], &[1,1]];
const ZEROS_DC: [&[u8]; 3] = [&[1,1,1,0], &[1,1,0], &[1,0]];
const RUN_LEN: [&[u8]; 7] = [&[1,1], &[1,2,2], &[2,2,2,2], &[2,2,2,3,3], &[2,2,3,3,3,3], &[2,3,3,3,3,3,3], &[3,3,3,3,3,3,3,4,5,6,7,8,9,10,11]];
const RUN: [&[u8]; 7] = [&[1,0], &[1,1,0], &[3,2,1,0], &[3,2,1,1,0], &[3,2,3,2,1,0], &[3,0,1,3,2,5,4], &[7,6,5,4,3,2,1,1,1,1,1,1,1,1,1]];

/// Writes the levels of a block, lowest frequency first, `len` of them. `some`: a bit for each that is not 0.
/// `nc`: what the blocks beside it have (-1: the DC of a chroma plane).
#[inline(always)]
fn block(b: &mut Bits, lv: &[i16; 16], some: u32, len: usize, nc: i32) -> u8 {
    let n = some.count_ones() as usize;
    if n == 0 {
        match nc { -1 => b.put(1, 2), 8.. => b.put(3, 6), 4.. => b.put(15, 4), 2.. => b.put(3, 2), _ => b.put(1, 1) }
        return 0;
    }
    let (mut left, mut ones, mut signs) = (some, 0, 0);
    while left != 0 && ones < 3 {
        let i = 31 - left.leading_zeros();
        let v = lv[i as usize & 15];
        if v != 1 && v != -1 { break; }
        signs = signs << 1 | (v < 0) as u32; ones += 1; left ^= 1 << i;
    }
    let k = 4 * n + ones;
    let (token, size) = match nc {
        -1 => (TOKEN_DC[k] as u32, TOKEN_DC_LEN[k] as u32),
        8.. => ((4 * (n - 1) + ones) as u32, 6),
        _ => { let t = if nc >= 4 { 2 } else { (nc >= 2) as usize }; (TOKEN[t][k] as u32, TOKEN_LEN[t][k] as u32) }
    };
    b.put(token << ones | signs, size + ones as u32);
    let mut size = (n > 10 && ones < 3) as u32;
    let mut first = ones < 3;
    while left != 0 {
        let i = 31 - left.leading_zeros();
        left ^= 1 << i;
        let l = lv[i as usize & 15] as i32;
        let mut code = if l > 0 { 2 * l - 2 } else { -2 * l - 1 } as u32;
        if first { code -= 2; first = false; }
        if size == 0 {
            if code < 14 { b.put(1, code + 1); } else if code < 30 { b.put(1 << 4 | (code - 14), 19); } else { b.put(1 << 12 | (code - 30).min(4095), 28); }
            size = 1;
        } else if code < 15 << size { b.put(1 << size | (code & ((1 << size) - 1)), (code >> size) + 1 + size); }
        else { b.put(1 << 12 | (code - (15 << size)).min(4095), 28); }
        if l.abs() > 3 << (size - 1) && size < 6 { size += 1; }
    }
    // zeros before the last coefficient, all together and then before each
    let mut at = 31 - some.leading_zeros() as usize;
    let mut zeros = at + 1 - n;
    if n < len {
        let (l, v) = if nc == -1 { (ZEROS_DC_LEN[n - 1], ZEROS_DC[n - 1]) } else { (ZEROS_LEN[n - 1], ZEROS[n - 1]) };
        b.put(v[zeros] as u32, l[zeros] as u32);
    }
    let mut rest = some ^ 1 << at;
    while zeros > 0 && rest != 0 {
        let i = 31 - rest.leading_zeros() as usize;
        let (t, run) = (zeros.min(7) - 1, at - i - 1);
        b.put(RUN[t][run] as u32, RUN_LEN[t][run] as u32);
        zeros -= run; at = i; rest ^= 1 << i;
    }
    n as u8
}

/// Coefficients of a macroblock: one 4x4 block after the other, each column by column.
#[repr(align(32))]
#[derive(Clone, Copy)]
struct Many([[i16; 16]; 16]);
/// Where the coefficients are in it, lowest frequency first.
const ORDER: [u8; 16] = { let mut o = [0; 16]; let mut i = 0; while i < 16 { o[i] = (ZIGZAG[i] / 4 + ZIGZAG[i] % 4 * 4) as u8; i += 1; } o };

/// How coefficients become levels and back, at one quantizer.
#[repr(align(32))]
struct Quant { mf: [u16; 16], add: [u16; 16], back: [i16; 16], qp: i32, intra: bool }
impl Quant {
    fn new(qp: i32, intra: bool) -> Self {
        let (r, s) = ((qp % 6) as usize, (qp / 6) as u32);
        let mf = std::array::from_fn(|i| ((MF[r][class(i)] * 2 + (1 << s >> 1)) >> s) as u16);
        // a third of a step, or a sixth, is rounded up
        let add = std::array::from_fn(|i| ((1u32 << 16) / (if intra { 3 } else { 6 }) / mf[i] as u32) as u16);
        Quant { mf, add, back: std::array::from_fn(|i| (V[r][class(i)] << s) as i16), qp, intra }
    }
    #[inline(always)]
    fn dc(&self, v: i32) -> i32 {
        let (r, bits) = ((self.qp % 6) as usize, 16 + self.qp / 6);
        let a = (v.unsigned_abs() as u64 * MF[r][0] as u64 + (1u64 << bits) / if self.intra { 3 } else { 6 }) >> bits;
        if v < 0 { -(a as i32) } else { a as i32 }
    }
}

mod wide;

#[derive(Clone)]
struct Picture { y: Vec<u8>, c: [Vec<u8>; 2] }

struct Encoder {
    w: usize, h: usize, mw: usize, mh: usize, qp: i32,
    /// what was given last, filled up to whole macroblocks; and what the decoder has of the last picture and of this one
    src: Picture, was: Picture, now: Picture,
    changed: Vec<bool>,
    /// for each macroblock of this picture: how many coefficients its blocks have, where it came from (`INTRA`: nowhere)
    count: Vec<[u8; 24]>, mv: Vec<(i16, i16)>, old_mv: Vec<(i16, i16)>,
    /// this picture's number since the last key frame, how many there are from one key frame to the next, and the number
    /// of the last key frame in the video (two that follow each other need different ones)
    frame: u32, gop: u32, key: u32,
    /// which macroblocks are the same in both pictures the encoder holds
    same: Vec<bool>,
    /// the quantizer each macroblock was last written with, and this picture's
    made: Vec<u8>, now_qp: u8,
    /// how far this picture is from what it was predicted by, and the same of those before it, each half as much as the next
    cost: u64, past: u64, weight: u64,
}
/// 256 times `2.4 * log2` of the cost of a picture of 1920x1080 that is written with the quantizer asked for.
const BASE: i32 = 12700;
/// 256 times the logarithm.
fn log2(v: u64) -> i32 {
    let n = 63 - v.leading_zeros() as i32;
    let (mut m, mut r) = (if n > 31 { v >> (n - 31) } else { v << (31 - n) }, n << 8);
    for i in (0..8).rev() { m = m * m >> 31; if m >> 32 != 0 { m >>= 1; r |= 1 << i; } }
    r
}
/// How much finer a key frame is written.
const FIRST: i32 = 5;
const INTRA: (i16, i16) = (i16::MIN, 0);

impl Encoder {
    /// `first`: the number in the video of the first picture that comes.
    fn new(w: usize, h: usize, qp: i32, gop: u32, first: u32) -> Self {
        assert!(fast() && w % 2 == 0 && h % 2 == 0);
        let (mw, mh) = (w.div_ceil(16), h.div_ceil(16));
        let n = mw * mh;
        let p = Picture { y: vec![0; n * 256], c: [vec![0; n * 64], vec![0; n * 64]] };
        Encoder { w, h, mw, mh, qp, src: p.clone(), was: p.clone(), now: p, changed: vec![true; n], count: vec![[0; 24]; n], mv: vec![INTRA; n], old_mv: vec![(0, 0); n], frame: 0, gop, key: first, same: vec![false; n], made: vec![0; n], now_qp: 0, cost: 0, past: 0, weight: 0 }
    }

    /// The stream's description: the sequence and the picture parameters.
    fn head(&self, fps: u32) -> [Vec<u8>; 2] {
        let mut b = Bits { out: vec![], acc: 0, n: 0 };
        let all = (self.mw * self.mh) as u64;
        // constrained baseline
        b.put(66, 8); b.put(0xc0, 8); b.put(level(all, all * fps as u64).unwrap_or(52), 8);
        b.ue(0); b.ue(4); b.ue(2); b.ue(1); b.put(0, 1);
        b.ue(self.mw as u32 - 1); b.ue(self.mh as u32 - 1); b.put(1, 1); b.put(1, 1);
        let (cx, cy) = ((self.mw * 16 - self.w) / 2, (self.mh * 16 - self.h) / 2);
        b.put((cx + cy > 0) as u32, 1);
        if cx + cy > 0 { b.ue(0); b.ue(cx as u32); b.ue(0); b.ue(cy as u32); }
        // how it is shown: BT.709, narrow range, a steady rate
        b.put(1, 1); b.put(0, 1); b.put(0, 1); b.put(1, 1); b.put(5, 3); b.put(0, 1); b.put(1, 1); b.put(1, 8); b.put(1, 8); b.put(1, 8); b.put(0, 1);
        b.put(1, 1); b.put(1, 32); b.put(2 * fps, 32); b.put(1, 1);
        b.put(0, 1); b.put(0, 1); b.put(0, 1);
        b.put(1, 1); b.put(1, 1); b.ue(0); b.ue(0); b.ue(12); b.ue(12); b.ue(0); b.ue(1);
        b.end();
        let mut sps = vec![];
        nal(0x67, &b.out, &mut sps);
        let mut b = Bits { out: vec![], acc: 0, n: 0 };
        b.ue(0); b.ue(0); b.put(0, 1); b.put(0, 1); b.ue(0); b.ue(0); b.ue(0); b.put(0, 1); b.put(0, 2); b.se(self.qp - 26); b.se(0); b.se(0);
        b.put(1, 1); b.put(0, 1); b.put(0, 1);
        b.end();
        let mut pps = vec![];
        nal(0x68, &b.out, &mut pps);
        [sps, pps]
    }

    /// One more picture (Y, U and V planes, one after the other) at the end of `out`. True: it is a key frame.
    fn frame(&mut self, planes: &[u8], out: &mut Vec<u8>) -> bool {
        if self.frame == self.gop { self.frame = 0; self.key += self.gop; }
        self.take(planes);
        // SAFETY: the processor has all of it (`new` looks)
        unsafe { self.picture(out); }
        self.frame == 1
    }

    /// Takes the picture over, and notes which macroblocks are others than in the last one.
    fn take(&mut self, planes: &[u8]) {
        let (w, h, mw) = (self.w, self.h, self.mw);
        assert_eq!(planes.len(), w * h * 3 / 2);
        self.changed.fill(self.frame == 0);
        let (cw, ch) = (w / 2, h / 2);
        let (y, c) = planes.split_at(w * h);
        let (u, v) = c.split_at(cw * ch);
        let changed = &mut self.changed;
        let mut plane = |from: &[u8], w: usize, h: usize, to: &mut [u8], size: usize| {
            for (y, to) in to.chunks_exact_mut(mw * size).enumerate() {
                let from = &from[y.min(h - 1) * w..][..w];
                if from == &to[..w] { continue; }
                for (x, mark) in changed[y / size * mw..][..mw].iter_mut().enumerate() {
                    let (a, b) = (x * size, (x * size + size).min(w));
                    // (what the video does not reach goes on as its last column and row)
                    if to[a..b] != from[a..b] { *mark = true; to[a..b].copy_from_slice(&from[a..b]); to[b..a + size].fill(from[b - 1]); }
                }
            }
        };
        plane(y, w, h, &mut self.src.y, 16);
        plane(u, cw, ch, &mut self.src.c[0], 8);
        plane(v, cw, ch, &mut self.src.c[1], 8);
    }

    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    fn picture(&mut self, out: &mut Vec<u8>) {
        let first = self.frame == 0;
        std::mem::swap(&mut self.was, &mut self.now);
        std::mem::swap(&mut self.old_mv, &mut self.mv);
        // the more there is to write, the coarser: it is seen less where all moves
        if self.frame > 1 { self.past = self.past / 2 + self.cost; self.weight = self.weight / 2 + 256; }
        // (the first one stays to be seen wherever nothing moves after it)
        let qp = if first { self.qp - FIRST } else if self.frame < 2 { self.qp - 4 } else {
            let c = (self.past * 256 * 8160 / self.weight / (self.mw * self.mh) as u64).max(1);
            self.qp + (12 * log2(c) - 5 * BASE) / (5 * 256)
        }.clamp((self.qp - 10).max(10), (self.qp + 6).min(51));
        self.now_qp = qp as u8;
        self.cost = 0;
        let chroma = if qp < 30 { qp } else { CHROMA_QP[qp as usize - 30] as i32 };
        let q = [Quant::new(qp, first), Quant::new(chroma, first)];
        let qi = [Quant::new(qp, true), Quant::new(chroma, true)];
        let mut b = Bits { out: Vec::with_capacity(1 << 16), acc: 0, n: 0 };
        b.ue(0); b.ue(if first { 7 } else { 5 }); b.ue(0); b.put(self.frame & 255, 8);
        if first { b.ue(self.key & 0xffff); b.put(0, 2); } else { b.put(0, 1); b.put(0, 1); b.put(0, 1); }
        b.se(qp - self.qp); b.ue(1);
        // about what a bit costs, in differences of pixels
        let lambda = [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 4, 4, 4, 5, 6, 6, 7, 8, 9, 10, 11, 13, 14, 16, 18, 20, 23, 25, 29, 32, 36, 40, 45, 51, 57, 64, 72, 81, 91][qp as usize];
        let mut skipped = 0;
        for my in 0..self.mh {
            for mx in 0..self.mw { self.macroblock(&mut b, mx, my, first, &q, &qi, lambda, &mut skipped); }
        }
        if skipped > 0 { b.ue(skipped); }
        b.end();
        nal(if first { 0x65 } else { 0x61 }, &b.out, out);
        self.frame += 1;
    }

    /// The motion the ones beside a macroblock let expect, and the one of a macroblock that is skipped.
    #[inline(always)]
    fn expected(&self, mx: usize, my: usize) -> ((i16, i16), (i16, i16)) {
        let (mw, at) = (self.mw, my * self.mw + mx);
        let a = (mx > 0).then(|| self.mv[at - 1]);
        let b = (my > 0).then(|| self.mv[at - mw]);
        let c = if my == 0 { None } else if mx + 1 < mw { Some(self.mv[at - mw + 1]) } else if mx > 0 { Some(self.mv[at - mw - 1]) } else { None };
        let known = |v: Option<(i16, i16)>| v.filter(|v| *v != INTRA);
        let p = if b.is_none() && c.is_none() && a.is_some() { known(a).unwrap_or((0, 0)) } else {
            match (known(a), known(b), known(c)) {
                (Some(v), None, None) | (None, Some(v), None) | (None, None, Some(v)) => v,
                (a, b, c) => {
                    let (a, b, c) = (a.unwrap_or((0, 0)), b.unwrap_or((0, 0)), c.unwrap_or((0, 0)));
                    let mid = |a: i16, b: i16, c: i16| a.max(b).min(a.min(b).max(c));
                    (mid(a.0, b.0, c.0), mid(a.1, b.1, c.1))
                }
            }
        };
        let skip = if a.is_none() || b.is_none() || a == Some((0, 0)) || b == Some((0, 0)) { (0, 0) } else { p };
        (p, skip)
    }

    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    fn macroblock(&mut self, b: &mut Bits, mx: usize, my: usize, first: bool, q: &[Quant; 2], qi: &[Quant; 2], lambda: i32, skipped: &mut u32) {
        let (at, row, crow) = (my * self.mw + mx, self.mw * 16, self.mw * 8);
        let (y0, c0) = (my * 16 * row + mx * 16, my * 8 * crow + mx * 8);
        if !self.changed[at] && self.made[at] > self.now_qp + 3 { self.changed[at] = true; }
        if !first {
            let (_, skip) = self.expected(mx, my);
            // nothing new here: it stays as it is
            if !self.changed[at] && skip == (0, 0) { self.stay(at, y0, c0, row, crow); *skipped += 1; return; }
        }
        self.same[at] = false;
        if self.changed[at] { self.made[at] = self.now_qp; }
        let mut predc = [[0u8; 64]; 2];
        if !first {
            let (hope, skip) = self.expected(mx, my);
            let inside = |v: (i16, i16)| {
                let (x, y) = ((mx * 16) as i32 + v.0 as i32, (my * 16) as i32 + v.1 as i32);
                x >= 0 && y >= 0 && x + 16 <= row as i32 && y + 16 <= (self.mh * 16) as i32
            };
            let from = |v: (i16, i16)| (y0 as isize + v.1 as isize * row as isize + v.0 as isize) as usize;
            let sad = |v: (i16, i16)| sad16(&self.src.y[y0..], row, &self.was.y[from(v)..], row);
            let bits = |v: (i16, i16)| { let n = |d: i16| { let d = 4 * d.unsigned_abs() as u32; if d == 0 { 1 } else { 2 * (33 - d.leading_zeros()) as i32 + 1 } }; n(v.0 - hope.0) + n(v.1 - hope.1) };
            let (mut best, mut cost) = ((0, 0), i32::MAX);
            if !self.changed[at] { (best, cost) = ((0, 0), 0); } else {
                let around = [Some(skip), Some((0, 0)), Some(hope), (mx > 0).then(|| self.mv[at - 1]), (my > 0).then(|| self.mv[at - self.mw]), Some(self.old_mv[at]), (mx + 1 < self.mw).then(|| self.old_mv[at + 1]), (my + 1 < self.mh).then(|| self.old_mv[at + self.mw])];
                let mut tried = [INTRA; 8];
                for (i, v) in around.into_iter().enumerate() {
                    let Some(v) = v.filter(|v| *v != INTRA && inside(*v) && !tried[..i].contains(v)) else { continue };
                    tried[i] = v;
                    let c = sad(v) + lambda * bits(v);
                    if c < cost { (best, cost) = (v, c); }
                }
                for _ in 0..24 {
                    if cost < 256 { break; }
                    let c0 = best;
                    for d in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                        let v = (c0.0 + d.0, c0.1 + d.1);
                        if !inside(v) { continue; }
                        let c = sad(v) + lambda * bits(v);
                        if c < cost { (best, cost) = (v, c); }
                    }
                    if best == c0 { break; }
                }
            }
            // from its edges where nothing in the last picture is like it
            let intra = if cost > 48 { Some(self.edges(mx, my, y0, row)) } else { None };
            self.cost += intra.map_or(cost, |(_, c)| cost.min(c)) as u64;
            if intra.is_none_or(|(_, c)| cost <= c + 6 * lambda) {
                for k in 0..2 { moved(&self.was.c[k], crow, mx * 8, my * 8, best, &mut predc[k]); }
                let f = from(best);
                return self.inter(b, at, y0, c0, row, crow, best, hope, skip, f, &predc, q, skipped);
            }
        }
        let (mode, _) = self.edges(mx, my, y0, row);
        if !first { b.ue(*skipped); *skipped = 0; }
        self.intra(b, mx, my, y0, c0, row, crow, mode, first, qi, &mut [0u8; 256], &mut predc);
    }

    #[inline(always)]
    fn stay(&mut self, at: usize, y0: usize, c0: usize, row: usize, crow: usize) {
        if !self.same[at] {
            for r in 0..16 { let a = y0 + r * row; self.now.y[a..a + 16].copy_from_slice(&self.was.y[a..a + 16]); }
            for k in 0..2 { for r in 0..8 { let a = c0 + r * crow; self.now.c[k][a..a + 8].copy_from_slice(&self.was.c[k][a..a + 8]); } }
            self.same[at] = true;
        }
        self.count[at] = [0; 24]; self.mv[at] = (0, 0);
    }

    /// How many coefficients the blocks to the left of and above one have, as the tables are chosen by.
    #[inline(always)]
    fn beside(&self, at: usize, plane: usize, x: usize, y: usize) -> i32 {
        let (mw, wide, base) = (self.mw, if plane == 0 { 4 } else { 2 }, [0, 16, 20][plane]);
        let left = if x > 0 { Some(self.count[at][base + y * wide + x - 1]) } else if at % mw > 0 { Some(self.count[at - 1][base + y * wide + wide - 1]) } else { None };
        let up = if y > 0 { Some(self.count[at][base + (y - 1) * wide + x]) } else if at >= mw { Some(self.count[at - mw][base + (wide - 1) * wide + x]) } else { None };
        match (left, up) { (Some(a), Some(b)) => (a as i32 + b as i32 + 1) >> 1, (Some(a), None) | (None, Some(a)) => a as i32, _ => 0 }
    }

    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    #[allow(clippy::too_many_arguments)]
    fn inter(&mut self, b: &mut Bits, at: usize, y0: usize, c0: usize, row: usize, crow: usize, mv: (i16, i16), hope: (i16, i16), skip: (i16, i16), from: usize, predc: &[[u8; 64]; 2], q: &[Quant; 2], skipped: &mut u32) {
        let mut l = Many([[0; 16]; 16]);
        let (mut z, mut some) = ([[0i16; 16]; 16], [0u32; 16]);
        let mut luma = 0u32;
        if self.changed[at] {
            // SAFETY: the planes hold whole macroblocks, and `from` is that of one inside
            unsafe { wide::luma(self.src.y[y0..].as_ptr(), row, self.was.y[from..].as_ptr(), row, &mut l); }
            // a few lone ones are not worth their bits
            let mut all = 0;
            for g in 0..4 {
                let mut n = 0;
                for i in 0..4 {
                    let (x, y) = BLOCK[g * 4 + i];
                    let k = y * 4 + x;
                    let (s, big) = wide::levels::<true>(&mut l.0[k], &q[0], &mut z[k]);
                    some[k] = s; n += worth(s, big);
                }
                if n >= 4 { luma |= 1 << g; }
                all += n;
            }
            if all < 6 { luma = 0; }
        }
        let mut c = Chroma::none();
        if self.changed[at] { self.chroma(c0, crow, predc, &q[1], &mut c); }
        let cbp = luma | c.much << 4;
        self.count[at] = [0; 24]; self.mv[at] = mv;
        if cbp == 0 && mv == skip {
            *skipped += 1;
            copy::<16>(&self.was.y[from..], row, &mut self.now.y[y0..], row);
            for k in 0..2 { copy::<8>(&predc[k], 8, &mut self.now.c[k][c0..], crow); }
            return;
        }
        b.ue(*skipped); *skipped = 0;
        b.ue(0); b.se(4 * (mv.0 - hope.0) as i32); b.se(4 * (mv.1 - hope.1) as i32); b.ue(INTER_CBP[cbp as usize] as u32);
        if cbp > 0 { b.se(0); }
        for g in 0..4 {
            for i in 0..4 {
                let (x, y) = BLOCK[g * 4 + i];
                let k = y * 4 + x;
                if luma >> g & 1 == 0 { l.0[k] = [0; 16]; continue; }
                let nc = self.beside(at, 0, x, y);
                self.count[at][k] = block(b, &z[k], some[k], 16, nc);
                if some[k] != 0 { wide::back(&mut l.0[k], &q[0]); }
            }
        }
        self.write_chroma(b, at, &c);
        if luma > 0 { unsafe { wide::put_luma(&l, self.was.y[from..].as_ptr(), row, self.now.y[y0..].as_mut_ptr(), row); } }
        else { copy::<16>(&self.was.y[from..], row, &mut self.now.y[y0..], row); }
        self.back_chroma(c0, crow, predc, &q[1], &mut c);
    }

    /// The levels of both chroma planes.
    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    fn chroma(&self, c0: usize, crow: usize, pred: &[[u8; 64]; 2], q: &Quant, c: &mut Chroma) {
        // SAFETY: the planes hold whole macroblocks
        unsafe { wide::chroma([self.src.c[0][c0..].as_ptr(), self.src.c[1][c0..].as_ptr()], crow, pred, &mut c.l); }
        for k in 0..2 {
            let d: [i32; 4] = std::array::from_fn(|i| c.l.0[k * 4 + i][0] as i32);
            c.dc[k] = across(d).map(|v| q.dc(v) as i16);
            if c.dc[k] != [0; 4] { c.much = 1; }
        }
        for k in 0..2 {
            let mut n = 0;
            for i in k * 4..k * 4 + 4 { let (s, big) = wide::levels::<false>(&mut c.l.0[i], q, &mut c.z[i]); c.some[i] = s; n += worth(s, big); }
            if n >= if q.intra { 1 } else { 7 } { c.much = 2; }
        }
    }
    #[inline(always)]
    fn write_chroma(&mut self, b: &mut Bits, at: usize, c: &Chroma) {
        if c.much > 0 { for d in &c.dc {
            let mut z = [0; 16];
            z[..4].copy_from_slice(d);
            block(b, &z, (0..4).map(|i| ((d[i] != 0) as u32) << i).sum(), 4, -1);
        } }
        if c.much < 2 { return; }
        for k in 0..2 { for i in 0..4 {
            let nc = self.beside(at, k + 1, i % 2, i / 2);
            self.count[at][16 + k * 4 + i] = ac(b, &c.z[k * 4 + i], c.some[k * 4 + i], nc);
        } }
    }
    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    fn back_chroma(&mut self, c0: usize, crow: usize, pred: &[[u8; 64]; 2], q: &Quant, c: &mut Chroma) {
        let [u, v] = &mut self.now.c;
        if c.much == 0 { copy::<8>(&pred[0], 8, &mut u[c0..], crow); copy::<8>(&pred[1], 8, &mut v[c0..], crow); return; }
        for i in 0..8 { if c.much < 2 { c.l.0[i] = [0; 16]; } else if c.some[i] != 0 { wide::back(&mut c.l.0[i], q); } }
        let (step, s) = (V[(q.qp % 6) as usize][0], q.qp / 6);
        for k in 0..2 {
            let h = across(c.dc[k].map(|v| v as i32));
            for i in 0..4 { c.l.0[k * 4 + i][0] = ((h[i] * step << s) >> 1) as i16; }
        }
        unsafe { wide::put_chroma(&c.l, pred, [u[c0..].as_mut_ptr(), v[c0..].as_mut_ptr()], crow); }
    }

    /// Which way to go on from the edges is closest, and how far it is off.
    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    fn edges(&self, mx: usize, my: usize, y0: usize, row: usize) -> (u32, i32) {
        let mut best = (2, i32::MAX);
        let mut p = [0u8; 256];
        for mode in [2, 0, 1, 3] {
            if !from_edges::<16>(&self.now.y, y0, row, mx > 0, my > 0, mode, &mut p) { continue; }
            let c = sad16(&self.src.y[y0..], row, &p, 16);
            if c < best.1 { best = (mode, c); }
        }
        best
    }

    #[inline] #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt,popcnt")]
    #[allow(clippy::too_many_arguments)]
    fn intra(&mut self, b: &mut Bits, mx: usize, my: usize, y0: usize, c0: usize, row: usize, crow: usize, mode: u32, first: bool, q: &[Quant; 2], pred: &mut [u8; 256], predc: &mut [[u8; 64]; 2]) {
        let at = my * self.mw + mx;
        from_edges::<16>(&self.now.y, y0, row, mx > 0, my > 0, mode, pred);
        // (the modes of chroma are numbered otherwise: DC, across, down, plane)
        let (mut cmode, mut least) = (0, i32::MAX);
        for m in 0..4 {
            let mut p = [[0u8; 64]; 2];
            let ok = (0..2).all(|k| chroma_edges(&self.now.c[k], c0, crow, mx > 0, my > 0, m, &mut p[k]));
            if !ok { continue; }
            let c = (0..2).map(|k| (0..8).map(|r| (0..8).map(|x| (self.src.c[k][c0 + r * crow + x] as i32 - p[k][r * 8 + x] as i32).abs()).sum::<i32>()).sum::<i32>()).sum::<i32>();
            if c < least { (cmode, least) = (m, c); *predc = p; }
        }
        let mut l = Many([[0; 16]; 16]);
        // SAFETY: the planes hold whole macroblocks
        unsafe { wide::luma(self.src.y[y0..].as_ptr(), row, pred.as_ptr(), 16, &mut l); }
        let mut d: [i32; 16] = std::array::from_fn(|i| l.0[i][0] as i32);
        hadamard(&mut d);
        let dc = d.map(|v| q[0].dc(if v >= 0 { (v + 1) >> 1 } else { -((-v + 1) >> 1) }));
        let (mut z, mut some, mut n) = ([[0i16; 16]; 16], [0u32; 16], 0);
        for k in 0..16 { let (s, big) = wide::levels::<false>(&mut l.0[k], &q[0], &mut z[k]); some[k] = s; n += worth(s, big); }
        let more = n >= if first { 1 } else { 6 };
        let mut c = Chroma::none();
        self.chroma(c0, crow, predc, &q[1], &mut c);
        b.ue(if first { 0 } else { 5 } + 1 + mode + 4 * c.much + if more { 12 } else { 0 });
        b.ue(cmode); b.se(0);
        self.count[at] = [0; 24]; self.mv[at] = INTRA;
        let nc = self.beside(at, 0, 0, 0);
        let zdc: [i16; 16] = std::array::from_fn(|i| dc[ZIGZAG[i]] as i16);
        block(b, &zdc, (0..16).map(|i| ((zdc[i] != 0) as u32) << i).sum(), 16, nc);
        if more {
            for (x, y) in BLOCK {
                let k = y * 4 + x;
                let nc = self.beside(at, 0, x, y);
                self.count[at][k] = ac(b, &z[k], some[k], nc);
                if some[k] != 0 { wide::back(&mut l.0[k], &q[0]); }
            }
        } else { l = Many([[0; 16]; 16]); }
        self.write_chroma(b, at, &c);
        let mut d = dc;
        hadamard(&mut d);
        let (v, s) = (V[(q[0].qp % 6) as usize][0], q[0].qp / 6);
        for i in 0..16 { l.0[i][0] = if s >= 2 { d[i] * v << (s - 2) } else { (d[i] * v + (1 << (1 - s))) >> (2 - s) } as i16; }
        unsafe { wide::put_luma(&l, pred.as_ptr(), 16, self.now.y[y0..].as_mut_ptr(), row); }
        self.back_chroma(c0, crow, predc, &q[1], &mut c);
    }
}

/// The levels of both chroma planes: DC, the rest as it is in the blocks and in the order it is written, and how much of
/// them there is: nothing, the DC alone (1), all (2).
struct Chroma { l: Many, z: [[i16; 16]; 8], some: [u32; 8], dc: [[i16; 4]; 2], much: u32 }
impl Chroma { #[inline(always)] fn none() -> Self { Chroma { l: Many([[0; 16]; 16]), z: [[0; 16]; 8], some: [0; 8], dc: [[0; 4]; 2], much: 0 } } }

/// Writes a block whose first level is written elsewhere.
#[inline(always)]
fn ac(b: &mut Bits, z: &[i16; 16], some: u32, nc: i32) -> u8 {
    if some == 0 { return block(b, z, 0, 15, nc); }
    let mut s = [0; 16];
    s[..15].copy_from_slice(&z[1..]);
    block(b, &s, some >> 1, 15, nc)
}
#[inline(always)]
fn across(d: [i32; 4]) -> [i32; 4] { [d[0] + d[1] + d[2] + d[3], d[0] - d[1] + d[2] - d[3], d[0] + d[1] - d[2] - d[3], d[0] - d[1] - d[2] + d[3]] }
#[inline(always)]
fn copy<const N: usize>(from: &[u8], frow: usize, to: &mut [u8], row: usize) { for r in 0..N { to[r * row..][..N].copy_from_slice(&from[r * frow..][..N]); } }

/// Four by four sums and differences, both ways.
#[inline(always)]
fn hadamard(d: &mut [i32; 16]) {
    for (at, by) in [(0, 1), (4, 1), (8, 1), (12, 1), (0, 4), (1, 4), (2, 4), (3, 4)] {
        let (a, b, c, e) = (d[at], d[at + by], d[at + 2 * by], d[at + 3 * by]);
        let (s0, s1, d0, d1) = (a + e, b + c, a - e, b - c);
        (d[at], d[at + by], d[at + 2 * by], d[at + 3 * by]) = (s0 + s1, d0 + d1, s0 - s1, d0 - d1);
    }
}

/// What levels are worth: large ones a lot, lone ones less the further they are apart.
#[inline(always)]
fn worth(mut some: u32, big: u32) -> i32 {
    if big != 0 { return 9; }
    let (mut n, mut last) = (0, -1i32);
    while some != 0 {
        let i = some.trailing_zeros() as i32;
        n += [3, 2, 2, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0][(i - last - 1) as usize & 15];
        last = i; some &= some - 1;
    }
    n
}

/// Chroma moves by half as much, so between two pixels where luma moves by an odd number.
#[inline(always)]
fn moved(from: &[u8], row: usize, x: usize, y: usize, mv: (i16, i16), to: &mut [u8; 64]) {
    let (hx, hy) = ((mv.0 & 1) as usize, (mv.1 & 1) as usize);
    let at = ((y as isize + (mv.1 >> 1) as isize) * row as isize + x as isize + (mv.0 >> 1) as isize) as usize;
    for r in 0..8 {
        let a = &from[at + r * row..];
        let to = &mut to[r * 8..][..8];
        match (hx, hy) {
            (0, 0) => to.copy_from_slice(&a[..8]),
            (1, 0) => for i in 0..8 { to[i] = ((a[i] as u16 + a[i + 1] as u16 + 1) >> 1) as u8; },
            (0, _) => for i in 0..8 { to[i] = ((a[i] as u16 + a[row + i] as u16 + 1) >> 1) as u8; },
            _ => for i in 0..8 { to[i] = ((a[i] as u16 + a[i + 1] as u16 + a[row + i] as u16 + a[row + i + 1] as u16 + 2) >> 2) as u8; },
        }
    }
}

#[inline] #[target_feature(enable = "avx2")]
fn sad16(a: &[u8], arow: usize, b: &[u8], brow: usize) -> i32 {
    let (a, b) = (&a[..15 * arow + 16], &b[..15 * brow + 16]);
    // SAFETY: just checked
    unsafe { wide::sad(a.as_ptr(), arow, b.as_ptr(), brow) }
}

/// Luma from the pixels above and to the left: 0 down, 1 across, 2 their mean, 3 a slope. False: they are not there.
#[inline(always)]
fn from_edges<const N: usize>(p: &[u8], at: usize, row: usize, left: bool, up: bool, mode: u32, to: &mut [u8; 256]) -> bool {
    let above = |x: usize| p[at - row + x] as i32;
    let beside = |y: usize| p[at + y * row - 1] as i32;
    match mode {
        0 if up => for r in 0..16 { to[r * 16..][..16].copy_from_slice(&p[at - row..][..16]); },
        1 if left => for r in 0..16 { to[r * 16..][..16].fill(p[at + r * row - 1]); },
        2 => {
            let (a, b) = (if up { (0..16).map(above).sum::<i32>() } else { 0 }, if left { (0..16).map(beside).sum::<i32>() } else { 0 });
            to.fill(match (up, left) { (true, true) => (a + b + 16) >> 5, (true, false) => (a + 8) >> 4, (false, true) => (b + 8) >> 4, _ => 128 } as u8);
        }
        3 if up && left => {
            let corner = p[at - row - 1] as i32;
            let h: i32 = (1..=8).map(|i| i * (above(7 + i as usize) - if i == 8 { corner } else { above(7 - i as usize) })).sum();
            let v: i32 = (1..=8).map(|i| i * (beside(7 + i as usize) - if i == 8 { corner } else { beside(7 - i as usize) })).sum();
            let (b, c) = ((5 * h + 32) >> 6, (5 * v + 32) >> 6);
            let a = 16 * (beside(15) + above(15));
            for y in 0..16 { for x in 0..16 { to[y * 16 + x] = ((a + b * (x as i32 - 7) + c * (y as i32 - 7) + 16) >> 5).clamp(0, 255) as u8; } }
        }
        _ => return false,
    }
    true
}
#[inline(always)]
fn chroma_edges(p: &[u8], at: usize, row: usize, left: bool, up: bool, mode: u32, to: &mut [u8; 64]) -> bool {
    let above = |x: usize| p[at - row + x] as i32;
    let beside = |y: usize| p[at + y * row - 1] as i32;
    match mode {
        0 => for (bx, by) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let a = || (0..4).map(|i| above(bx * 4 + i)).sum::<i32>();
            let b = || (0..4).map(|i| beside(by * 4 + i)).sum::<i32>();
            // the block at the right takes what is above it alone, the one below what is beside it
            let v = match (up, left) {
                (true, true) if bx == by => (a() + b() + 4) >> 3,
                (true, true) => if bx == 1 { (a() + 2) >> 2 } else { (b() + 2) >> 2 },
                (true, false) => (a() + 2) >> 2, (false, true) => (b() + 2) >> 2, _ => 128,
            };
            for r in 0..4 { to[(by * 4 + r) * 8 + bx * 4..][..4].fill(v as u8); }
        },
        1 if left => for r in 0..8 { to[r * 8..][..8].fill(p[at + r * row - 1]); },
        2 if up => for r in 0..8 { to[r * 8..][..8].copy_from_slice(&p[at - row..][..8]); },
        3 if up && left => {
            let corner = p[at - row - 1] as i32;
            let h: i32 = (1..=4).map(|i| i * (above(3 + i as usize) - if i == 4 { corner } else { above(3 - i as usize) })).sum();
            let v: i32 = (1..=4).map(|i| i * (beside(3 + i as usize) - if i == 4 { corner } else { beside(3 - i as usize) })).sum();
            let (b, c) = ((34 * h + 32) >> 6, (34 * v + 32) >> 6);
            let a = 16 * (beside(7) + above(7));
            for y in 0..8 { for x in 0..8 { to[y * 8 + x] = ((a + b * (x as i32 - 3) + c * (y as i32 - 3) + 16) >> 5).clamp(0, 255) as u8; } }
        }
        _ => return false,
    }
    true
}

/// A unit of the stream, its length before it, in which no three bytes look like the start of another.
fn nal(kind: u8, body: &[u8], out: &mut Vec<u8>) {
    let at = out.len();
    out.extend_from_slice(&[0, 0, 0, 0, kind]);
    let mut from = 0;
    let mut i = 2;
    while i < body.len() {
        // (looks at every third byte while it can)
        if body[i] > 3 { i += 3; continue; }
        if body[i - 1] == 0 && body[i - 2] == 0 && i - 2 >= from { out.extend_from_slice(&body[from..i]); out.push(3); from = i; i += 2; } else { i += 1; }
    }
    out.extend_from_slice(&body[from..]);
    let n = (out.len() - at - 4) as u32;
    out[at..at + 4].copy_from_slice(&n.to_be_bytes());
}

/// An MP4 file that frames are encoded into: the pictures as they come, and what describes them at the end.
pub struct Film {
    e: Encoder, to: std::fs::File, bits: Vec<u8>, fps: u32,
    /// the length of each picture, the key frames (counted from 1) and where each begins
    sizes: Vec<u32>, keys: Vec<u32>, places: Vec<u64>, at: u64,
}
/// Where the pictures begin: `ftyp` is 24 bytes, the head of `mdat` with a length of 64 bits 16.
const DATA: u64 = 40;

impl Film {
    /// `crf` as x264 has it, a key frame every `gop` frames. `first`: the number of the first frame in the video, when
    /// this file is a part of one.
    pub fn new(out: &str, (w, h): (u32, u32), fps: u32, crf: &str, gop: u32, first: u32) -> std::io::Result<Film> {
        let mut to = std::fs::File::create(out)?;
        to.write_all(b"\0\0\0\x18ftypisom\0\0\x02\0isommp41\0\0\0\x01mdat\0\0\0\0\0\0\0\0")?;
        let qp = crf.parse::<f32>().unwrap_or(23.0).round() as i32;
        Ok(Film { e: Encoder::new(w as usize, h as usize, qp, gop, first), to, bits: vec![], fps, sizes: vec![], keys: vec![], places: vec![], at: DATA })
    }

    /// One more frame: its Y, U and V planes, one after the other.
    pub fn put(&mut self, planes: &[u8]) -> std::io::Result<()> {
        self.bits.clear();
        let key = self.e.frame(planes, &mut self.bits);
        self.sizes.push(self.bits.len() as u32);
        if key { self.keys.push(self.sizes.len() as u32); self.places.push(self.at); }
        self.at += self.bits.len() as u64;
        self.to.write_all(&self.bits)
    }

    /// Writes the rest of the file when the last frame is in it.
    pub fn end(mut self) -> std::io::Result<()> {
        fn boxed(kind: &[u8; 4], body: &[&[u8]]) -> Vec<u8> {
            let n = 8 + body.iter().map(|b| b.len()).sum::<usize>();
            let mut v = Vec::with_capacity(n);
            v.extend_from_slice(&(n as u32).to_be_bytes()); v.extend_from_slice(kind);
            for b in body { v.extend_from_slice(b); }
            v
        }
        fn words(w: &[u32]) -> Vec<u8> { w.iter().flat_map(|w| w.to_be_bytes()).collect() }
        let (w, h, frames, step, rate) = (self.e.w, self.e.h, self.sizes.len() as u32, 512u32, 512 * self.fps);
        let [sps, pps] = self.e.head(self.fps);
        // (without the length before each)
        let (sps, pps) = (&sps[4..], &pps[4..]);
        let short = |w: usize| (w as u16).to_be_bytes();
        let avcc = boxed(b"avcC", &[&[1, sps[1], sps[2], sps[3], 0xff, 0xe1], &short(sps.len()), sps, &[1], &short(pps.len()), pps]);
        let avc1 = boxed(b"avc1", &[&[0, 0, 0, 0, 0, 0, 0, 1], &[0; 16], &short(w), &short(h), &words(&[0x480000, 0x480000, 0]), &[0, 1], &[0; 32], &[0, 0x18, 0xff, 0xff], &avcc, &boxed(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]), &boxed(b"pasp", &[&words(&[1, 1])])]);
        // a chunk begins at every key frame
        let mut runs: Vec<u32> = vec![];
        for (i, k) in self.keys.iter().enumerate() {
            let n = self.keys.get(i + 1).copied().unwrap_or(frames + 1) - k;
            if runs.len() < 3 || runs[runs.len() - 2] != n { runs.extend([i as u32 + 1, n, 1]); }
        }
        let chunks = self.places.len() as u32;
        let places = if self.at < 1 << 32 { boxed(b"stco", &[&words(&[0, chunks]), &words(&self.places.iter().map(|p| *p as u32).collect::<Vec<_>>())]) }
            else { boxed(b"co64", &[&words(&[0, chunks]), &self.places.iter().flat_map(|p| p.to_be_bytes()).collect::<Vec<_>>()]) };
        let stbl = boxed(b"stbl", &[&boxed(b"stsd", &[&words(&[0, 1]), &avc1]), &boxed(b"stts", &[&words(&[0, 1, frames, step])]), &boxed(b"stss", &[&words(&[0, self.keys.len() as u32]), &words(&self.keys)]),
            &boxed(b"stsc", &[&words(&[0, runs.len() as u32 / 3]), &words(&runs)]), &boxed(b"stsz", &[&words(&[0, 0, frames]), &words(&self.sizes)]), &places]);
        let minf = boxed(b"minf", &[&boxed(b"vmhd", &[&words(&[1, 0, 0])]), &boxed(b"dinf", &[&boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])])]), &stbl]);
        let mdia = boxed(b"mdia", &[&boxed(b"mdhd", &[&words(&[0, 0, 0, rate, frames * step, 0x55c40000])]), &boxed(b"hdlr", &[&words(&[0, 0]), b"vide", &[0; 12], b"video\0"]), &minf]);
        let turn = words(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000]);
        let long = (frames as u64 * 1000 / self.fps as u64) as u32;
        let trak = boxed(b"trak", &[&boxed(b"tkhd", &[&words(&[3, 0, 0, 1, 0, long, 0, 0, 0, 0]), &turn, &words(&[(w as u32) << 16, (h as u32) << 16])]), &mdia]);
        self.to.write_all(&boxed(b"moov", &[&boxed(b"mvhd", &[&words(&[0, 0, 0, 1000, long, 0x10000, 0x1000000, 0, 0]), &turn, &[0; 24], &words(&[2])]), &trak]))?;
        // and how long the pictures are together, where the file says so
        self.to.seek(SeekFrom::Start(32))?;
        self.to.write_all(&(self.at - DATA + 16).to_be_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Pictures that ask for everything: a slope that stands still, a square of noise that moves by odd numbers of pixels
    /// and out of the picture, black and white stripes, a cut, and noise all over.
    fn pictures(w: usize, h: usize, n: usize) -> Vec<Vec<u8>> {
        let mut seed = 1u32;
        let mut noise = || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; (seed >> 24) as u8 };
        let square: Vec<u8> = (0..48 * 48).map(|_| noise()).collect();
        (0..n).map(|f| {
            let mut p = vec![0u8; w * h * 3 / 2];
            for y in 0..h { for x in 0..w {
                let (sx, sy) = ((x + 20).wrapping_sub(f * 7), (y + 9).wrapping_sub(f * 3));
                p[y * w + x] = if f == n - 1 { noise() / 255 * 219 + 16 } else if f == n / 2 { 16 + 219 * ((x + y / 3) / 3 % 2) as u8 } else if sx < 48 && sy < 48 { square[sy * 48 + sx] } else { (x * 200 / w + y * 40 / h) as u8 + 16 + 8 * (f > n / 2) as u8 };
            } }
            for y in 0..h / 2 { for x in 0..w / 2 { for k in 0..2 {
                p[w * h + k * (w * h / 4) + y * (w / 2) + x] = if f == n - 1 { 16 + noise() % 2 * 224 } else if (x + f) % 64 < 20 && y % 30 < 11 { 16 + 200 * k as u8 } else { 128 };
            } } }
            p
        }).collect()
    }

    /// What FFmpeg decodes is, to the last sample, what the encoder went on from.
    #[test]
    fn a_decoder_has_the_same_pictures() {
        if !fast() { eprintln!("no AVX2 here"); return; }
        let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
        // (sizes that are no whole macroblocks too, and key frames that follow each other)
        for (w, h, crf, gop) in [(320, 192, "10", 7), (322, 182, "18", 12), (160, 90, "28", 60), (96, 64, "51", 1), (16, 16, "20", 5)] {
            let out = std::env::temp_dir().join(format!("mnext-h264-{}-{w}.mp4", std::process::id()));
            let out = out.to_str().unwrap();
            let mut f = Film::new(out, (w as u32, h as u32), 30, crf, gop, 0).unwrap();
            let mut want = vec![];
            for p in pictures(w, h, 24) {
                f.put(&p).unwrap();
                for y in 0..h { want.extend_from_slice(&f.e.now.y[y * f.e.mw * 16..][..w]); }
                for c in &f.e.now.c { for y in 0..h / 2 { want.extend_from_slice(&c[y * f.e.mw * 8..][..w / 2]); } }
            }
            f.end().unwrap();
            let o = Command::new(&ffmpeg).args(["-v", "warning", "-nostdin", "-i", out, "-f", "rawvideo", "-pix_fmt", "yuv420p", "-"]).output().unwrap();
            let _ = std::fs::remove_file(out);
            assert!(o.status.success() && o.stderr.is_empty(), "{w}x{h}: {}", String::from_utf8_lossy(&o.stderr));
            assert_eq!(o.stdout.len(), want.len(), "{w}x{h}");
            let other = o.stdout.iter().zip(&want).position(|(a, b)| a != b);
            assert_eq!(other.map(|i| (i / (w * h * 3 / 2), i % (w * h * 3 / 2))), None, "{w}x{h}: the first other sample (picture, place)");
        }
    }
}
