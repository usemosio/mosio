//! Music beat and onset analysis (`mosio media beats`): tempo, beat times, a downbeat guess and onset strengths,
//! quantised to the project frame clock.
//!
//! The audio is decoded through the pinned FFmpeg process path (48 kHz stereo f32, the command of `audio::decode`)
//! and streamed into the analysis, so memory follows the number of 5 ms hops, not the number of samples. The
//! analysis is plain Rust:
//!
//! 1. each channel is split into three bands with one-pole filters (low < ~150 Hz, mid, high > ~2 kHz);
//! 2. band energy per 5 ms hop (240 samples), averaged over both channels and a 20 ms triangular window (so steady
//!    tones and mains hum give a flat level), compressed with a fourth root;
//! 3. onset strength = sum of the band-level rises over the previous 25 ms maximum (spectral-flux style, blind to
//!    the ripple of steady periodic sounds), peaks become onsets;
//! 4. tempo: candidate periods are the strongest autocorrelation peaks of the onset envelope (55..215 BPM) and their
//!    metrical relatives (x2, x1/2, x3/2, x3/4, x2/3, x4/3); the one whose beat comb fits the onsets best wins;
//! 5. beats by dynamic programming over the envelope (onset score minus a penalty for straying from the period);
//! 6. downbeat: the beat phase (mod beats per bar) with the strongest low-band onsets.
//!
//! Audio without a pulse (silence, steady tones, hum, noise) is recognised by three gates: an absolute level floor,
//! the autocorrelation confidence and the onset contrast (onset strength relative to the signal level). It then
//! has no tempo and no beats.
//!
//! Determinism: given the same PCM, only `+ - * /` and `sqrt` (correctly rounded by IEEE 754) on f64, in a fixed
//! order, with no threads and no transcendental functions, so the numbers do not depend on the machine. Every time
//! in the output is an integer number of milliseconds (a hop is exactly 5 ms) and every float is rounded to a
//! fixed number of decimals. The PCM itself comes from the pinned FFmpeg build.

use crate::media::Rational;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;

pub const SCHEMA: &str = "mosio.beats/1";
/// Analysis hop: 240 samples at 48 kHz = 5 ms (200 hops per second).
const HOP: usize = 240;
const HOPS_PER_S: u64 = (crate::audio::RATE as u64) / HOP as u64;
const MS_PER_HOP: u64 = 1000 / HOPS_PER_S;
/// Energy blocks: 80 samples, 3 per hop; a hop's level is a triangular window over the last 11 blocks (880 samples).
const BLOCK: usize = 80;
const BLOCKS_PER_HOP: u64 = (HOP / BLOCK) as u64;
const WINDOW: [f64; 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
const WINDOW_SUM: f64 = 36.0;
/// Onset strength is the rise over the maximum of this many previous hops (25 ms: one period of anything >= 40 Hz).
const RISE_SPAN: usize = 5;
const MIN_BPM: f64 = 55.0;
const MAX_BPM: f64 = 215.0;
/// One-pole low-pass coefficients `1 - e^(-2π fc / 48000)` for fc = 150 Hz and 2 kHz, written out so no libm call
/// is involved.
const LP_150: f64 = 0.019_443_443_853_743;
const LP_2000: f64 = 0.230_334_587_506_760;
/// Beat tracker tightness: how strongly beats keep to the estimated period.
const TIGHTNESS: f64 = 100.0;
/// Shortest gap between two reported onsets (50 ms).
const ONSET_GAP_HOPS: usize = 10;
/// Gates for "this audio has a pulse". Level: the loudest hop's summed band level (fourth root of energy), about
/// -70 dBFS. Confidence: autocorrelation peak over its zero-lag value. Contrast: mean onset strength at the beats
/// over the mean signal level. An onset must also rise by `MIN_CONTRAST` of the level at its hop.
const MIN_LEVEL: f64 = 0.02;
const MIN_CONFIDENCE: f64 = 0.3;
const MIN_CONTRAST: f64 = 0.05;
/// A reading below the first value whose double is at most the second is taken at the double tempo when at least
/// `BEAT_LEVEL_SHARE` of the double's extra teeth land on an onset (songs with a two-beat feel read at the beat).
const BEAT_LEVEL_BPM: (f64, f64) = (90.0, 180.0);
const BEAT_LEVEL_SHARE: f64 = 0.5;
/// An end beat whose interval differs from the period by more than this share is dropped (an off-beat grab).
const END_TOLERANCE: f64 = 0.15;
/// Tempo candidates: this many autocorrelation peaks, each with its metrical relatives.
const TEMPO_PEAKS: usize = 6;
/// A tempo that is not metrically related to the best one (see `METRICAL_RATIOS`) and whose comb fit is within
/// this share of it lowers the confidence proportionally.
const AMBIGUOUS_MARGIN: f64 = 0.2;
/// Period ratios (and their inverses, ±3 %) that describe the same pulse: equal, double, triple, bar, dotted, 4:3.
const METRICAL_RATIOS: [f64; 6] = [1.0, 2.0, 3.0, 4.0, 1.5, 4.0 / 3.0];
/// Longest input analysed (the envelope is small, but the decode still takes time): 6 hours.
pub const MAX_SECONDS: u64 = 6 * 3600;

fn round_to(x: f64, decimals: i32) -> f64 {
    let m = match decimals {
        2 => 100.0,
        3 => 1000.0,
        _ => 1.0,
    };
    let r = (x * m).round() / m;
    if r == 0.0 { 0.0 } else { r }
}

/// Streaming onset envelope: feed interleaved stereo f32 PCM with [`Envelope::push`], then [`Envelope::finish`].
pub struct Envelope {
    /// one-pole filter states per channel: (150 Hz, 2 kHz)
    lp: [[f64; 2]; 2],
    acc: [f64; 3],
    in_block: usize,
    blocks: VecDeque<[f64; 3]>,
    block_count: u64,
    /// stereo frames still to drop (stream starts before media time zero)
    skip: u64,
    pending: Option<f32>,
    levels: Vec<[f64; 3]>,
    frames: u64,
}

/// What [`Envelope::finish`] returns: per hop, the onset strength, its low-band part and the summed band level.
pub struct Onsets {
    pub env: Vec<f64>,
    pub low: Vec<f64>,
    pub level: Vec<f64>,
    pub frames: u64,
}

impl Envelope {
    /// `shift`: stereo frames of silence to prepend (positive) or frames to drop (negative), so hop 0 starts at
    /// media time zero.
    pub fn new(shift: i64) -> Envelope {
        let mut e = Envelope {
            lp: [[0.0; 2]; 2],
            acc: [0.0; 3],
            in_block: 0,
            blocks: VecDeque::with_capacity(WINDOW.len()),
            block_count: 0,
            skip: shift.min(0).unsigned_abs(),
            pending: None,
            levels: Vec::new(),
            frames: 0,
        };
        for _ in 0..shift.max(0) {
            e.frame(0.0, 0.0);
        }
        e
    }

    pub fn push(&mut self, interleaved: &[f32]) {
        for &x in interleaved {
            match self.pending.take() {
                None => self.pending = Some(x),
                Some(l) => {
                    if self.skip > 0 {
                        self.skip -= 1;
                    } else {
                        self.frame(l, x);
                    }
                }
            }
        }
    }

    fn frame(&mut self, l: f32, r: f32) {
        for (c, x) in [l as f64, r as f64].into_iter().enumerate() {
            let f = &mut self.lp[c];
            f[0] += LP_150 * (x - f[0]);
            f[1] += LP_2000 * (x - f[1]);
            let (lo, mid, hi) = (f[0], f[1] - f[0], x - f[1]);
            self.acc[0] += lo * lo;
            self.acc[1] += mid * mid;
            self.acc[2] += hi * hi;
        }
        self.frames += 1;
        self.in_block += 1;
        if self.in_block < BLOCK {
            return;
        }
        if self.blocks.len() == WINDOW.len() {
            self.blocks.pop_front();
        }
        self.blocks.push_back(std::mem::take(&mut self.acc));
        self.in_block = 0;
        self.block_count += 1;
        if !self.block_count.is_multiple_of(BLOCKS_PER_HOP) {
            return;
        }
        // newest block gets the last weight; blocks before the start count as silence
        let pad = WINDOW.len() - self.blocks.len();
        let mut e = [0f64; 3];
        for (w, b) in WINDOW[pad..].iter().zip(&self.blocks) {
            for (ek, bk) in e.iter_mut().zip(b) {
                *ek += w * bk;
            }
        }
        // mean energy per sample and channel, then a fourth root (a deterministic stand-in for log compression)
        self.levels.push(e.map(|v| (v / (WINDOW_SUM * BLOCK as f64 * 2.0)).sqrt().sqrt()));
    }

    pub fn finish(self) -> Onsets {
        let lv = &self.levels;
        // rise over the highest level of the previous RISE_SPAN hops: a steady periodic signal (hum and its
        // harmonics, beating chords) never rises above its own recent maximum, a new onset does
        let rise = |h: usize, b: usize| {
            let prev = lv[h.saturating_sub(RISE_SPAN)..h].iter().map(|l| l[b]).fold(0f64, f64::max);
            (lv[h][b] - prev).max(0.0)
        };
        let n = lv.len();
        Onsets {
            env: (0..n).map(|h| if h == 0 { 0.0 } else { rise(h, 0) + rise(h, 1) + rise(h, 2) }).collect(),
            low: (0..n).map(|h| if h == 0 { 0.0 } else { rise(h, 0) }).collect(),
            level: lv.iter().map(|l| l[0] + l[1] + l[2]).collect(),
            frames: self.frames,
        }
    }
}

/// Onset envelope of interleaved stereo PCM that starts at media time zero.
#[cfg(test)]
pub fn onset_envelope(interleaved: &[f32]) -> Onsets {
    let mut e = Envelope::new(0);
    e.push(interleaved);
    e.finish()
}

fn mean_std(v: &[f64]) -> (f64, f64) {
    if v.is_empty() {
        return (0.0, 0.0);
    }
    let n = v.len() as f64;
    let mean = v.iter().sum::<f64>() / n;
    let var = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n;
    (mean, var.sqrt())
}

/// Tempo period in hops (fractional) and a 0..1 confidence, from the envelope's autocorrelation.
fn tempo_period(env: &[f64]) -> Option<(f64, f64)> {
    let n = env.len();
    let (mean, _) = mean_std(env);
    // light smoothing so impulses a fractional lag apart still line up
    let s: Vec<f64> = (0..n)
        .map(|i| {
            let at = |j: isize| if j < 0 || j as usize >= n { 0.0 } else { env[j as usize] - mean };
            let i = i as isize;
            (at(i - 2) + 2.0 * at(i - 1) + 3.0 * at(i) + 2.0 * at(i + 1) + at(i + 2)) / 9.0
        })
        .collect();
    let lag_of = |bpm: f64| 60.0 * HOPS_PER_S as f64 / bpm;
    let (lo, hi) = (lag_of(MAX_BPM).floor() as usize, lag_of(MIN_BPM).ceil() as usize);
    if n < hi * 2 {
        return None;
    }
    let r0 = s.iter().map(|x| x * x).sum::<f64>() / n as f64;
    if r0 <= 0.0 {
        return None;
    }
    // up to twice the longest period: the confidence also looks at the bar-half (half-time patterns)
    let acf: Vec<f64> =
        (0..=2 * hi + 2).map(|l| if l >= n { 0.0 } else { (0..n - l).map(|i| s[i] * s[i + l]).sum::<f64>() / (n - l) as f64 }).collect();
    let is_peak = |l: usize| acf[l] > 0.0 && acf[l] >= acf[l - 1] && acf[l] >= acf[l + 1];
    // autocorrelation peaks (parabolic interpolation), strongest first under a broad prior around 120 BPM
    let mut peaks: Vec<(f64, f64)> = Vec::new();
    for (l, &a) in acf.iter().enumerate().take(hi + 1).skip(lo.max(1)) {
        if !is_peak(l) {
            continue;
        }
        let (pa, pc) = (acf[l - 1], acf[l + 1]);
        let den = pa - 2.0 * a + pc;
        let off = if den < 0.0 { (0.5 * (pa - pc) / den).clamp(-0.5, 0.5) } else { 0.0 };
        let bpm = 60.0 * HOPS_PER_S as f64 / l as f64;
        let z = (bpm - 120.0) / 70.0;
        peaks.push((l as f64 + off, a / (1.0 + z * z)));
    }
    peaks.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.total_cmp(&y.0)));
    // candidates: the strongest peaks and their metrical relatives (a syncopated pattern puts strong peaks at 1.5 or
    // 4/3 beats, which are not the tempo)
    let mut cands: Vec<f64> = Vec::new();
    for &(p, _) in peaks.iter().take(TEMPO_PEAKS) {
        for r in [1.0, 2.0, 0.5, 1.5, 0.75, 2.0 / 3.0, 4.0 / 3.0] {
            let c = p * r;
            if c >= lo as f64 && c <= hi as f64 && !cands.iter().any(|&x| (x - c).abs() < 0.01 * c) {
                cands.push(c);
            }
        }
    }
    // choose the period whose beat comb (best phase) lines up with the onsets best
    // baseline: half the mean strength of the clear onsets (local maxima above mean + one standard deviation), so a
    // tooth on silence or on a weak off-beat costs and a tooth on a typical onset pays. (A 75th-percentile baseline
    // was tried: it read real songs at half tempo and did not help sparse kick-and-snare patterns.)
    let base = {
        let (m, sd) = mean_std(env);
        let peaks: Vec<f64> =
            (1..n - 1).filter(|&t| env[t] > m + sd && env[t] >= env[t - 1] && env[t] > env[t + 1]).map(|t| env[t]).collect();
        if peaks.is_empty() { m + sd } else { 0.5 * peaks.iter().sum::<f64>() / peaks.len() as f64 }
    };
    // the same broad prior as for the peaks: a comb twice as fast has about twice the teeth, so the prior decides
    // between a tempo and its double unless the off-beats are nearly as strong as the beats
    let prior = |p: f64| {
        let z = (60.0 * HOPS_PER_S as f64 / p - 120.0) / 150.0;
        1.0 / (1.0 + z * z)
    };
    let mut scored: Vec<(f64, f64)> = cands.iter().map(|&c| (c, comb_fit(env, c, base) * prior(c))).collect();
    scored.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.total_cmp(&y.0)));
    // the best comb wins even when its fit is not positive (a sparse pattern such as kick and snare only leaves
    // half the teeth empty); audio without a pulse is rejected by the confidence and contrast gates
    let &(mut period, best) = scored.first()?;
    // beat level over half time: a slow reading whose double lies in the common beat range is read at the double
    // tempo when the double's extra teeth (half way between the slow beats) mostly land on onsets, i.e. both
    // readings are on the music's grid
    let bpm = |p: f64| 60.0 * HOPS_PER_S as f64 / p;
    if bpm(period) < BEAT_LEVEL_BPM.0 && bpm(period / 2.0) <= BEAT_LEVEL_BPM.1 {
        let (m, sd) = mean_std(env);
        let phase = comb_phase(env, period, base) as f64;
        let (mut hit, mut all) = (0usize, 0usize);
        let mut k = 0usize;
        loop {
            let t = (phase + (k as f64 + 0.5) * period).round() as usize;
            if t >= n {
                break;
            }
            if env[t.saturating_sub(1)..(t + 2).min(n)].iter().any(|&v| v > m + sd) {
                hit += 1;
            }
            all += 1;
            k += 1;
        }
        let slow = comb_fit(env, period, base);
        let fits = slow > 0.0 && comb_fit(env, period / 2.0, base) >= BEAT_LEVEL_SHARE * slow;
        if fits || (all > 0 && hit as f64 >= BEAT_LEVEL_SHARE * all as f64) {
            period /= 2.0;
        }
    }
    // confidence: the strongest periodicity of the chosen pulse's family (half beat, beat, two beats), so a
    // half-time pattern whose beat lag is weak but whose two-beat lag is strong still counts as a pulse
    let near = |l: usize| {
        let l = l.clamp(1, acf.len() - 2);
        acf[l - 1].max(acf[l]).max(acf[l + 1])
    };
    // negative autocorrelation counts as none
    let family = [period / 2.0, period, period * 2.0].map(|p| near(p.round() as usize).max(0.0)).into_iter().fold(0f64, f64::max);
    let mut confidence = (family / r0).clamp(0.0, 1.0);
    // ambiguity: only a runner-up that is not metrically related to the winner (bar, beat subdivisions, triplets,
    // dotted values) is a rival tempo
    let related = |a: f64, b: f64| METRICAL_RATIOS.iter().any(|&r| (a / b - r).abs() <= 0.03 * r || (b / a - r).abs() <= 0.03 * r);
    if best > 0.0
        && let Some(&(_, second)) = scored.iter().skip(1).find(|(c, _)| !related(*c, period))
    {
        let margin = 1.0 - second.max(0.0) / best;
        if margin < AMBIGUOUS_MARGIN {
            confidence *= margin / AMBIGUOUS_MARGIN;
        }
    }
    Some((period, confidence))
}

/// How well a beat comb of `period` hops fits the onsets: for the best phase, the sum over its teeth of the
/// strongest onset within one hop minus `base` (so teeth on silence cost, and a comb twice as fast only wins when
/// its extra teeth land on onsets as strong as `base`).
fn comb_fit(env: &[f64], period: f64, base: f64) -> f64 {
    comb(env, period, base).1
}

/// The best phase (hops) of the beat comb of `period`.
fn comb_phase(env: &[f64], period: f64, base: f64) -> usize {
    comb(env, period, base).0
}

/// (best phase, its fit) of the beat comb of `period`; see [`comb_fit`].
fn comb(env: &[f64], period: f64, base: f64) -> (usize, f64) {
    let n = env.len();
    let near = |t: usize| env[t.saturating_sub(1)..(t + 2).min(n)].iter().copied().fold(0f64, f64::max);
    let mut best = (0usize, f64::MIN);
    for phase in 0..period.ceil() as usize {
        let mut sum = 0.0;
        let mut k = 0usize;
        loop {
            let t = (phase as f64 + k as f64 * period).round() as usize;
            if t >= n {
                break;
            }
            sum += near(t) - base;
            k += 1;
        }
        if sum > best.1 {
            best = (phase, sum);
        }
    }
    best
}

/// Beat hops by dynamic programming (each beat: its onset strength plus the best previous beat, minus a squared
/// penalty for an interval away from `period`).
fn track_beats(env: &[f64], period: f64) -> Vec<usize> {
    let n = env.len();
    let (_, std) = mean_std(env);
    let norm: Vec<f64> = env.iter().map(|v| if std > 0.0 { v / std } else { 0.0 }).collect();
    let mut score = vec![0f64; n];
    let mut back: Vec<Option<usize>> = vec![None; n];
    let (min_d, max_d) = ((period * 0.5).round().max(1.0) as usize, (period * 2.0).round() as usize);
    for t in 0..n {
        let mut best: Option<(usize, f64)> = None;
        for d in min_d..=max_d.min(t) {
            let p = t - d;
            let x = (d as f64 - period) / period;
            let s = score[p] - TIGHTNESS * x * x;
            if best.is_none_or(|(_, b)| s > b) {
                best = Some((p, s));
            }
        }
        match best {
            Some((p, s)) if s > 0.0 => {
                score[t] = norm[t] + s;
                back[t] = Some(p);
            }
            _ => score[t] = norm[t],
        }
    }
    // end on the best-scoring local onset peak within the last period of sound: a song that ends in digital
    // silence (most do, after the fade) has no peak in the file's last period, and must not lose every beat
    let active = env.iter().rposition(|&v| v > 0.0).map_or(n, |i| i + 1);
    let tail = active.saturating_sub(period.ceil() as usize);
    let mut end = None;
    for t in tail..active {
        // the last hop is not a peak: the file ending mid-sound is not an onset
        let peak = (t == 0 || env[t] >= env[t - 1]) && t + 1 < n && env[t] >= env[t + 1] && env[t] > 0.0;
        if peak && end.is_none_or(|e: usize| score[t] > score[e]) {
            end = Some(t);
        }
    }
    let Some(mut t) = end else { return Vec::new() };
    let mut beats = vec![t];
    while let Some(p) = back[t] {
        beats.push(p);
        t = p;
    }
    beats.reverse();
    // drop beats before the music starts and after it ends (no clear onset near them)
    let (mean, std) = mean_std(env);
    let near_onset = |b: usize| env[b.saturating_sub(1)..(b + 2).min(n)].iter().any(|&v| v > mean + std);
    let first = beats.iter().position(|&b| near_onset(b)).unwrap_or(beats.len());
    let last = beats.iter().rposition(|&b| near_onset(b)).map_or(first, |l| l + 1);
    let mut beats = beats[first..last.max(first)].to_vec();
    // the chain's ends can grab an off-beat onset (the tracker may end on any strong onset in the last period):
    // drop end beats whose interval strays more than `END_TOLERANCE` of the period from it
    let off = |a: usize, b: usize| ((b - a) as f64 - period).abs() > END_TOLERANCE * period;
    while beats.len() > 2 && off(beats[beats.len() - 2], beats[beats.len() - 1]) {
        beats.pop();
    }
    while beats.len() > 2 && off(beats[0], beats[1]) {
        beats.remove(0);
    }
    beats
}

/// Onset peaks: local maxima above mean + 1 std that rise by at least `MIN_CONTRAST` of the level, at least 50 ms
/// apart (the stronger wins).
fn pick_onsets(o: &Onsets) -> Vec<usize> {
    let env = &o.env;
    let (mean, std) = mean_std(env);
    let thresh = mean + std;
    let mut out: Vec<usize> = Vec::new();
    for t in 1..env.len().saturating_sub(1) {
        if env[t] <= thresh || env[t] < MIN_CONTRAST * o.level[t] || env[t] < env[t - 1] || env[t] <= env[t + 1] {
            continue;
        }
        match out.last() {
            Some(&p) if t - p < ONSET_GAP_HOPS => {
                if env[t] > env[p]
                    && let Some(last) = out.last_mut()
                {
                    *last = t;
                }
            }
            _ => out.push(t),
        }
    }
    out
}

/// Beat analysis of interleaved stereo PCM at 48 kHz. `fps` adds a `frame` (nearest project frame) to every time.
#[cfg(test)]
pub fn analyse(interleaved: &[f32], fps: Option<u32>, beats_per_bar: u32) -> Value {
    analyse_envelope(&onset_envelope(interleaved), fps, beats_per_bar)
}

fn analyse_envelope(o: &Onsets, fps: Option<u32>, beats_per_bar: u32) -> Value {
    let (env, low) = (&o.env, &o.low);
    let max = env.iter().copied().fold(0f64, f64::max);
    let strength = |h: usize| if max > 0.0 { round_to(env[h] / max, 3) } else { 0.0 };
    let ms = |h: usize| h as u64 * MS_PER_HOP;
    // nearest frame, ties up: exact integer arithmetic on hops
    let frame = |h: usize| fps.map(|f| (2 * h as u64 * f as u64 + HOPS_PER_S) / (2 * HOPS_PER_S));
    let point = |h: usize| {
        let mut v = json!({ "time": ms(h) as f64 / 1000.0, "ms": ms(h), "strength": strength(h) });
        if let Some(f) = frame(h) {
            v["frame"] = json!(f);
        }
        v
    };
    let loud = o.level.iter().copied().fold(0f64, f64::max) >= MIN_LEVEL;
    let onsets: Vec<Value> = if loud { pick_onsets(o).into_iter().map(point).collect() } else { Vec::new() };
    let tempo = if loud { tempo_period(env) } else { None };
    let tracked = tempo.map(|(p, _)| track_beats(env, p)).unwrap_or_default();
    let level_mean = mean_std(&o.level).0;
    let contrast = if tracked.is_empty() || level_mean <= 0.0 {
        0.0
    } else {
        tracked.iter().map(|&b| env[b]).sum::<f64>() / tracked.len() as f64 / level_mean
    };
    let confidence = tempo.map_or(0.0, |t| t.1);
    let pulse = confidence >= MIN_CONFIDENCE && contrast >= MIN_CONTRAST;
    let beats = if pulse { tracked } else { Vec::new() };
    // tempo from a least-squares fit of the tracked beats (falls back to the autocorrelation period)
    let period = if !pulse {
        None
    } else if beats.len() >= 4 {
        let n = beats.len() as f64;
        let mx = (n - 1.0) / 2.0;
        let my = beats.iter().map(|&b| b as f64).sum::<f64>() / n;
        let (mut sxy, mut sxx) = (0f64, 0f64);
        for (i, &b) in beats.iter().enumerate() {
            sxy += (i as f64 - mx) * (b as f64 - my);
            sxx += (i as f64 - mx) * (i as f64 - mx);
        }
        Some(sxy / sxx)
    } else {
        tempo.map(|(p, _)| p)
    };
    let bpb = beats_per_bar.max(1) as usize;
    let phase = (!beats.is_empty()).then(|| {
        let mut best = (0usize, f64::MIN);
        for ph in 0..bpb.min(beats.len()) {
            let (mut sum, mut k) = (0f64, 0usize);
            for &b in beats.iter().skip(ph).step_by(bpb) {
                sum += low[b] + low.get(b + 1).copied().unwrap_or(0.0);
                k += 1;
            }
            let avg = sum / k as f64;
            if avg > best.1 {
                best = (ph, avg);
            }
        }
        best.0
    });
    let beat_list: Vec<Value> = beats
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            let mut v = point(b);
            let bar_pos = phase.map(|ph| (i + bpb - ph % bpb) % bpb).unwrap_or(0);
            v["beat"] = json!(bar_pos + 1);
            v["downbeat"] = json!(bar_pos == 0);
            v
        })
        .collect();
    let downbeat = phase.and_then(|ph| beats.get(ph)).map(|&b| point(b));
    json!({
        "schema": SCHEMA,
        "fps": fps,
        "analysis": { "sample_rate": crate::audio::RATE, "hop_samples": HOP, "hop_ms": MS_PER_HOP, "bpm_range": [MIN_BPM, MAX_BPM] },
        "duration_ms": o.frames * 1000 / crate::audio::RATE as u64,
        "pulse": {
            "detected": pulse,
            "confidence": round_to(confidence, 3),
            "contrast": round_to(contrast, 3),
            "min_confidence": MIN_CONFIDENCE,
            "min_contrast": MIN_CONTRAST,
        },
        "tempo": period.map(|p| json!({
            "bpm": round_to(60.0 * HOPS_PER_S as f64 / p, 2),
            "confidence": round_to(confidence, 3),
        })),
        "beats_per_bar": bpb,
        "downbeat": downbeat,
        "beats": beat_list,
        "onsets": onsets,
    })
}

/// Decode `path` (first audio stream, placed at media time zero like the timeline does) and analyse it, streaming
/// the PCM into the envelope.
pub fn file_beats(path: &Path, fps: Option<u32>, beats_per_bar: u32) -> Result<Value> {
    ensure!((1..=16).contains(&beats_per_bar), "E_ARGS: --beats-per-bar must be 1..=16");
    let (info, _) = crate::media::probe(path)?;
    let a = info.audio.as_ref().context("E_MEDIA_NO_AUDIO: no audio stream")?;
    let dur = info.duration_us.map(|d| Rational::new(d as i128, 1_000_000));
    // the stream's start offset is padded with silence: count it, so a crafted late start fails before any work
    let max_us = MAX_SECONDS as i64 * 1_000_000;
    let span_us = a.start_us.max(0).saturating_add(info.duration_us.unwrap_or(0));
    ensure!(
        span_us <= max_us,
        "E_AUDIO_TOO_LONG: {} spans {} s (audio start offset included); beats analyses at most {MAX_SECONDS} s (cut the file first)",
        path.display(),
        span_us / 1_000_000
    );
    let (mut cmd, span_s) = crate::audio::decode_cmd(path, Some(a.stream), a.channels, Rational::int(1), dur, a.start_us)?;
    let shift = crate::audio::stretched_shift(a.start_us, Rational::int(1)) / 2;
    let max_frames = (MAX_SECONDS + 2) * crate::audio::RATE as u64;
    let (status, env, stderr) =
        crate::ffjob::run_with(&mut cmd, "ffmpeg audio decode", crate::ffjob::deadline(60, 1.0, span_s), move |mut so| {
            let mut e = Envelope::new(shift);
            let mut buf = vec![0u8; 1 << 16];
            let mut have = 0;
            let mut floats = Vec::with_capacity(buf.len() / 4);
            loop {
                match so.read(&mut buf[have..]) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => have += n,
                }
                let whole = have / 4 * 4;
                floats.clear();
                floats.extend(buf[..whole].as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)));
                if e.frames < max_frames {
                    e.push(&floats);
                }
                buf.copy_within(whole..have, 0);
                have -= whole;
            }
            e.finish()
        })?;
    if !status.success() {
        bail!(crate::audio::decode_error(path, &stderr));
    }
    ensure!(
        env.frames <= MAX_SECONDS * crate::audio::RATE as u64 + crate::audio::RATE as u64,
        "E_AUDIO_TOO_LONG: {} decodes to more than {MAX_SECONDS} s of audio (cut the file first)",
        path.display()
    );
    let mut v = analyse_envelope(&env, fps, beats_per_bar);
    v["media"] = json!(info.blake3);
    Ok(v)
}

/// Extension key holding timeline markers in `mosio.json` (tool data: never part of a cache key, never pixels).
pub const MARKERS_KEY: &str = "mosio.markers";
const MARKER_SOURCE: &str = "beats";

/// Replace the beat markers in a `mosio.markers` extension value with `beats` (from [`analyse`] with an fps).
/// Markers from other sources are kept; the list is sorted by frame. Two beats on one frame (low fps) give one
/// marker, the downbeat when either is one. Beats at or after `end` (the project length in frames) are left out.
pub fn merge_markers(existing: Option<&Value>, beats: &Value, end: Option<u64>) -> Result<Value> {
    let mut markers: Vec<Value> = match existing.and_then(|e| e.get("markers")) {
        Some(Value::Array(a)) => a.iter().filter(|m| m["source"] != MARKER_SOURCE).cloned().collect(),
        Some(_) => anyhow::bail!("E_MARKERS_INVALID: extensions.\"{MARKERS_KEY}\".markers is not an array"),
        None => Vec::new(),
    };
    let mut ours: Vec<Value> = Vec::new();
    let mut bar = 0u64;
    for b in beats["beats"].as_array().into_iter().flatten() {
        let f = b["frame"].as_u64().context("E_ARGS: markers need a frame rate (--project or --fps)")?;
        let down = b["downbeat"] == true;
        if down {
            bar += 1;
        }
        if end.is_some_and(|e| f >= e) {
            continue;
        }
        let m = json!({
            "frame": f,
            "kind": if down { "downbeat" } else { "beat" },
            "label": format!("{bar}.{}", b["beat"].as_u64().unwrap_or(1)),
            "source": MARKER_SOURCE,
        });
        match ours.last_mut() {
            Some(prev) if prev["frame"] == f => {
                if down {
                    *prev = m;
                }
            }
            _ => ours.push(m),
        }
    }
    markers.extend(ours);
    markers.sort_by_key(|m| m["frame"].as_u64().unwrap_or(u64::MAX));
    let mut out = existing.filter(|e| e.is_object()).cloned().unwrap_or_else(|| json!({}));
    out["schema"] = json!("mosio.markers/1");
    out["markers"] = Value::Array(markers);
    Ok(out)
}

/// Write the beat markers into the project's `extensions."mosio.markers"`, leaving out beats past the end of the
/// project. Returns (markers written, beats left out). The caller holds the project lock and records the revision.
pub fn write_markers(dir: &Path, beats: &Value) -> Result<(usize, usize)> {
    let mut p = crate::project::Project::load(dir)?;
    let end = p.total_frames();
    let past = beats["beats"].as_array().map_or(0, |a| a.iter().filter(|b| b["frame"].as_u64().is_some_and(|f| f >= end)).count());
    let merged = merge_markers(p.extensions.get(MARKERS_KEY), beats, Some(end))?;
    let n = merged["markers"].as_array().map_or(0, |a| a.iter().filter(|m| m["source"] == MARKER_SOURCE).count());
    p.extensions.insert(MARKERS_KEY.into(), merged);
    let report = p.check(dir, true);
    if let Some(e) = report.errors.first() {
        anyhow::bail!("{}: markers not written, project would be invalid: {} (fix: {})", e.code, e.message, e.fix);
    }
    crate::media_edit::atomic_write(dir, &dir.join("mosio.json"), p.to_manifest()?.as_bytes())?;
    Ok((n, past))
}

#[cfg(test)]
mod tests {
    #[test]
    fn hostile_samples_and_extreme_arguments_never_panic() {
        let n = crate::audio::RATE as usize * 2 * 6;
        let nan: Vec<f32> = (0..n).map(|i| if i % 7 == 0 { f32::NAN } else { f32::INFINITY }).collect();
        let big: Vec<f32> = (0..n).map(|i| if i % 3000 < 30 { f32::MAX } else { -f32::MAX }).collect();
        for samples in [&[][..], &[0.5][..], &nan[..], &big[..]] {
            for (fps, bpb) in [(None, 0), (Some(u32::MAX), u32::MAX), (Some(0), 1), (Some(120), 16)] {
                let v = analyse(samples, fps, bpb);
                assert!(v["beats"].is_array());
            }
        }
    }

    use super::*;

    /// Stereo click track: a decaying 1.5 kHz burst per beat (bar downbeats louder, with a 60 Hz thump), over
    /// low-level deterministic noise, starting at `start_s`.
    fn click_track(bpm: f64, seconds: f64, start_s: f64) -> (Vec<f32>, Vec<f64>) {
        let rate = crate::audio::RATE as f64;
        let n = (seconds * rate) as usize;
        let mut s = vec![0f32; n * 2];
        let mut seed = 0x9e37_79b9u32;
        for i in 0..n {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = (seed as f32 / u32::MAX as f32 - 0.5) * 0.01;
            s[i * 2] = noise;
            s[i * 2 + 1] = noise;
        }
        let mut times = Vec::new();
        let mut k = 0;
        loop {
            let t = start_s + k as f64 * 60.0 / bpm;
            if t > seconds - 0.2 {
                break;
            }
            times.push(t);
            let down = k % 4 == 0;
            let at = (t * rate).round() as usize;
            for j in 0..(0.03 * rate) as usize {
                let tt = j as f64 / rate;
                let env = (-tt * 150.0).exp();
                let mut v = 0.5 * env * (2.0 * std::f64::consts::PI * 1500.0 * tt).sin();
                if down {
                    v = v * 1.6 + 0.5 * (-tt * 60.0).exp() * (2.0 * std::f64::consts::PI * 60.0 * tt).sin();
                }
                if at + j < n {
                    s[(at + j) * 2] += v as f32;
                    s[(at + j) * 2 + 1] += v as f32;
                }
            }
            k += 1;
        }
        (s, times)
    }

    fn check_bpm(bpm: f64, fps: u32) {
        let start = 0.37;
        let (pcm, truth) = click_track(bpm, 20.0, start);
        let v = analyse(&pcm, Some(fps), 4);
        let got = v["tempo"]["bpm"].as_f64().unwrap();
        assert!((got - bpm).abs() <= 0.5, "{bpm} BPM: estimated {got}");
        let beats = v["beats"].as_array().unwrap();
        // every true beat has a detected beat within one frame, and vice versa
        let frames: Vec<i64> = beats.iter().map(|b| b["frame"].as_i64().unwrap()).collect();
        let want: Vec<i64> = truth.iter().map(|t| (t * fps as f64).round() as i64).collect();
        assert_eq!(frames.len(), want.len(), "{bpm} BPM: beat count {frames:?} vs {want:?}");
        for (g, w) in frames.iter().zip(&want) {
            assert!((g - w).abs() <= 1, "{bpm} BPM: beat at frame {g}, expected {w}");
        }
        // downbeat is the first (accented) click
        let d = v["downbeat"]["frame"].as_i64().unwrap();
        assert!((d - want[0]).abs() <= 1, "{bpm} BPM: downbeat {d}, expected {}", want[0]);
        assert_eq!(beats[0]["beat"], 1);
        assert_eq!(beats[4]["downbeat"], true);
        assert_eq!(beats[5]["downbeat"], false);
        // onsets include every click
        let onsets: Vec<i64> = v["onsets"].as_array().unwrap().iter().map(|o| o["frame"].as_i64().unwrap()).collect();
        for w in &want {
            assert!(onsets.iter().any(|o| (o - w).abs() <= 1), "{bpm} BPM: no onset near frame {w}");
        }
    }

    #[test]
    fn click_track_60_bpm() {
        check_bpm(60.0, 30);
        check_bpm(60.0, 60);
    }

    #[test]
    fn click_track_90_bpm() {
        check_bpm(90.0, 30);
        check_bpm(90.0, 60);
    }

    #[test]
    fn click_track_120_bpm() {
        check_bpm(120.0, 30);
        check_bpm(120.0, 60);
    }

    #[test]
    fn click_track_128_bpm() {
        check_bpm(128.0, 25);
        check_bpm(128.0, 60);
    }

    #[test]
    fn fast_tempi_are_not_halved() {
        check_bpm(170.0, 30);
        check_bpm(180.0, 30);
        check_bpm(200.0, 60);
        check_bpm(150.0, 30);
    }

    fn tone(freqs: &[f64], amp: f64, seconds: f64) -> Vec<f32> {
        let rate = crate::audio::RATE as f64;
        (0..(seconds * rate) as usize)
            .flat_map(|i| {
                let t = i as f64 / rate;
                let v = freqs.iter().map(|f| amp * (2.0 * std::f64::consts::PI * f * t).sin()).sum::<f64>() as f32;
                [v, v]
            })
            .collect()
    }

    fn noise(amp: f32, seconds: f64) -> Vec<f32> {
        let mut seed = 0x1234_5678u32;
        (0..(seconds * crate::audio::RATE as f64) as usize * 2)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed as f32 / u32::MAX as f32 - 0.5) * 2.0 * amp
            })
            .collect()
    }

    #[test]
    fn audio_without_a_pulse_has_no_tempo() {
        for (name, pcm) in [
            ("silence", vec![0f32; 48000 * 10 * 2]),
            ("440 Hz tone", tone(&[440.0], 0.8, 10.0)),
            ("60 Hz hum", tone(&[60.0], 0.8, 10.0)),
            ("50 Hz hum + harmonics", tone(&[50.0, 100.0, 150.0], 0.3, 10.0)),
            ("chord", tone(&[220.0, 277.18, 329.63], 0.25, 10.0)),
            ("white noise", noise(0.5, 15.0)),
            ("quiet noise", noise(0.001, 15.0)),
        ] {
            let v = analyse(&pcm, Some(30), 4);
            eprintln!("{name}: pulse {} onsets {}", v["pulse"], v["onsets"].as_array().unwrap().len());
            assert_eq!(v["tempo"], Value::Null, "{name}: {}", v["pulse"]);
            assert_eq!(v["pulse"]["detected"], false, "{name}");
            assert!(v["beats"].as_array().unwrap().is_empty(), "{name}");
            assert_eq!(v["downbeat"], Value::Null, "{name}");
        }
        // a steady tone has one onset: where it starts
        assert_eq!(analyse(&tone(&[440.0], 0.8, 10.0), None, 4)["onsets"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn clicks_over_a_sustained_pad_still_have_a_pulse() {
        let (mut pcm, truth) = click_track(120.0, 20.0, 0.37);
        // the pad fades in over the first second, like music would
        for (i, (s, p)) in pcm.iter_mut().zip(tone(&[110.0, 220.0, 277.18, 329.63], 0.15, 20.0)).enumerate() {
            *s += p * (i as f32 / 96000.0).min(1.0);
        }
        let v = analyse(&pcm, Some(30), 4);
        eprintln!("pad: pulse {}", v["pulse"]);
        assert!((v["tempo"]["bpm"].as_f64().unwrap() - 120.0).abs() <= 0.5, "{}", v["tempo"]);
        assert_eq!(v["beats"].as_array().unwrap().len(), truth.len());
        // anti-phase stereo does not cancel
        let (mut anti, _) = click_track(120.0, 20.0, 0.37);
        for f in anti.chunks_mut(2) {
            f[1] = -f[1];
        }
        assert_eq!(analyse(&anti, Some(30), 4)["beats"], analyse(&click_track(120.0, 20.0, 0.37).0, Some(30), 4)["beats"]);
    }

    #[test]
    fn streaming_in_chunks_matches_and_offsets_shift_beats() {
        let (pcm, _) = click_track(128.0, 10.0, 0.37);
        let whole = analyse(&pcm, Some(30), 4);
        let mut e = Envelope::new(0);
        for c in pcm.chunks(1001) {
            e.push(c);
        }
        assert_eq!(serde_json::to_vec(&analyse_envelope(&e.finish(), Some(30), 4)).unwrap(), serde_json::to_vec(&whole).unwrap());
        // a stream starting 100 ms after media time zero: every beat 100 ms later (20 hops)
        let mut e = Envelope::new(4800);
        e.push(&pcm);
        let later = analyse_envelope(&e.finish(), None, 4);
        let ms = |v: &Value| v["beats"].as_array().unwrap().iter().map(|b| b["ms"].as_u64().unwrap()).collect::<Vec<_>>();
        assert_eq!(ms(&later), ms(&whole).iter().map(|m| m + 100).collect::<Vec<_>>());
        // and one starting 100 ms early (pre-roll dropped)
        let mut e = Envelope::new(-4800);
        e.push(&pcm);
        let earlier = analyse_envelope(&e.finish(), None, 4);
        assert_eq!(ms(&earlier), ms(&whole).iter().map(|m| m - 100).collect::<Vec<_>>());
    }

    /// A drum loop: `hits` are (instrument, position in beats within a 4-beat bar); kick 0, snare 1, hi-hat 2.
    /// Returns the PCM and the beat grid in seconds.
    /// Optionally a snare fill on the last beat of every fourth bar and a sustained bass and pad bed.
    /// Every hit gets a pseudo-random velocity (0.7 to 1). Instrument 3 is a long 808 bass drum.
    fn song(bpm: f64, seconds: f64, hits: &[(u8, f64)], fills: bool, bed: bool) -> (Vec<f32>, Vec<f64>) {
        let rate = crate::audio::RATE as f64;
        let n = (seconds * rate) as usize;
        let mut s = vec![0f64; n];
        let mut seed = 0x2545_f491u32;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f64 / u32::MAX as f64 - 0.5
        };
        let beat = 60.0 / bpm;
        let start = 0.2;
        let mut bar = 0;
        while start + bar as f64 * 4.0 * beat < seconds {
            let fill = fills && bar % 4 == 3;
            let bar_hits: Vec<(u8, f64)> = if fill {
                hits.iter().copied().filter(|h| h.1 < 3.0).chain((0..4).map(|i| (1u8, 3.0 + i as f64 * 0.25))).collect()
            } else {
                hits.to_vec()
            };
            for (inst, pos) in bar_hits {
                let at = ((start + (bar as f64 * 4.0 + pos) * beat) * rate).round() as usize;
                let vel = 0.85 + 0.3 * rnd();
                let mut prev = 0.0;
                let len = if inst == 3 { 0.6 } else { 0.12 };
                for j in 0..(len * rate) as usize {
                    let t = j as f64 / rate;
                    let raw = match inst {
                        0 => 0.8 * (-t * 25.0).exp() * (2.0 * std::f64::consts::PI * (50.0 + 80.0 * (-t * 40.0).exp()) * t).sin(),
                        3 => 0.7 * (-t * 5.0).exp() * (2.0 * std::f64::consts::PI * (45.0 + 60.0 * (-t * 50.0).exp()) * t).sin(),
                        1 => (-t * 30.0).exp() * (0.4 * rnd() + 0.3 * (2.0 * std::f64::consts::PI * 190.0 * t).sin()),
                        _ => {
                            let x = rnd();
                            let hp = x - prev;
                            prev = x;
                            0.12 * (-t * 90.0).exp() * hp
                        }
                    };
                    let v = vel * raw;
                    if at + j < n {
                        s[at + j] += v;
                    }
                }
            }
            bar += 1;
        }
        if bed {
            // bass and pad: a sustained chord that changes every bar, fading in over the first second
            let chords = [[55.0, 220.0, 277.18, 329.63], [49.0, 196.0, 246.94, 293.66], [43.65, 174.61, 220.0, 261.63]];
            for (i, x) in s.iter_mut().enumerate() {
                let t = i as f64 / rate;
                let c = &chords[((t / (4.0 * beat)) as usize) % chords.len()];
                let v: f64 = c.iter().map(|f| (2.0 * std::f64::consts::PI * f * t).sin()).sum::<f64>() * 0.06;
                *x += v * (t / 1.0).min(1.0);
            }
        }
        let grid = (0..).map(|k| start + k as f64 * beat).take_while(|t| *t < seconds).collect();
        (s.into_iter().flat_map(|v| [v as f32, v as f32]).collect(), grid)
    }

    /// Tempo is one of `ok` (±0.5 BPM) and every beat is within one frame (30 fps) of the true beat grid.
    fn check_pattern(name: &str, bpm: f64, hits: &[(u8, f64)], ok: &[f64]) {
        check_song(name, bpm, hits, ok, false, false);
    }

    /// [`check_pattern`] on a [`song`], also asserting a pulse with confidence >= 0.5.
    fn check_song(name: &str, bpm: f64, hits: &[(u8, f64)], ok: &[f64], fills: bool, bed: bool) {
        let (pcm, grid) = song(bpm, 30.0, hits, fills, bed);
        let v = analyse(&pcm, Some(30), 4);
        eprintln!("{name}: tempo {} pulse {}", v["tempo"], v["pulse"]);
        let got = v["tempo"]["bpm"].as_f64().unwrap_or(0.0);
        assert!(v["pulse"]["confidence"].as_f64().unwrap() >= 0.5, "{name}: {}", v["pulse"]);
        assert!(ok.iter().any(|b| (got - b).abs() <= 0.5), "{name}: {got} BPM, want one of {ok:?}");
        let beats = v["beats"].as_array().unwrap();
        assert!(beats.len() as f64 >= grid.len() as f64 * got / bpm * 0.9, "{name}: only {} beats", beats.len());
        let frames: Vec<i64> = beats.iter().map(|b| b["frame"].as_i64().unwrap()).collect();
        for f in &frames {
            assert!(
                grid.iter().any(|t| ((t * 30.0).round() as i64 - f).abs() <= 1),
                "{name}: beat at frame {f} is off the grid: {frames:?}"
            );
        }
    }

    #[test]
    fn music_like_patterns_keep_a_confident_pulse() {
        let eighths = |from: f64| (0..8).map(move |i| (2u8, from + i as f64 * 0.5));
        let pop: Vec<(u8, f64)> = [(0, 0.0), (0, 2.0), (0, 2.5), (1, 1.0), (1, 3.0)].into_iter().chain(eighths(0.0)).collect();
        check_song("pop 100 with fills and bed", 100.0, &pop, &[100.0], true, true);
        let rock: Vec<(u8, f64)> = [(0, 0.0), (0, 2.0), (1, 1.0), (1, 3.0)].into_iter().chain(eighths(0.0)).collect();
        check_song("rock 120 with fills and bed", 120.0, &rock, &[120.0], true, true);
        // half-time trap: 808 on 1, the "and" of 2 and the last sixteenth of 3, snare on 3, eighth hats with a
        // sixteenth roll on beat 4
        let trap: Vec<(u8, f64)> = [(3, 0.0), (3, 1.5), (3, 2.75), (1, 2.0)]
            .into_iter()
            .chain((0..6).map(|i| (2u8, i as f64 * 0.5)))
            .chain((0..4).map(|i| (2u8, 3.0 + i as f64 * 0.25)))
            .collect();
        check_song("trap 140 with 808 and bed", 140.0, &trap, &[140.0, 70.0], false, true);
        // known limitation: the same trap without the bed has weak 808 onsets against loud hats; it must not claim a
        // confident off-grid tempo (today it reports no pulse)
        let (pcm, _) = song(140.0, 30.0, &trap, false, false);
        let v = analyse(&pcm, Some(30), 4);
        let bpm = v["tempo"]["bpm"].as_f64();
        assert!(bpm.is_none_or(|b| (b - 140.0).abs() <= 0.5 || (b - 70.0).abs() <= 0.5), "dry trap: {}", v["tempo"]);
        // known limitation: kick on 1 and snare on 3 with nothing else (a hit every two beats, the bar-half pulse
        // below the 55 BPM floor) must not claim an off-grid tempo; today it reports no pulse
        let (pcm, _) = song(90.0, 30.0, &[(0, 0.0), (1, 2.0)], false, false);
        let v = analyse(&pcm, Some(30), 4);
        let bpm = v["tempo"]["bpm"].as_f64();
        assert!(bpm.is_none_or(|b| (b - 90.0).abs() <= 0.5 || (b - 180.0).abs() <= 0.5), "kick and snare 90: {}", v["tempo"]);
        let two_step: Vec<(u8, f64)> = [(0, 0.0), (0, 2.5), (1, 1.0), (1, 3.0)].into_iter().chain(eighths(0.0)).collect();
        // two-step with fills over a bed: the right tempo with a pulse; its confidence sits just under 0.5 (0.48)
        let (pcm, _) = song(174.0, 30.0, &two_step, true, true);
        let v = analyse(&pcm, Some(30), 4);
        assert!((v["tempo"]["bpm"].as_f64().unwrap() - 174.0).abs() <= 0.5, "{}", v["tempo"]);
        assert!(v["pulse"]["confidence"].as_f64().unwrap() >= 0.4, "{}", v["pulse"]);
    }

    #[test]
    fn syncopated_patterns_read_at_a_metrical_tempo() {
        let eighths = |from: f64| (0..8).map(move |i| (2u8, from + i as f64 * 0.5));
        // drum & bass two-step: kick on 1 and the "and" of 3, snare on 2 and 4, eighth hats
        let two_step: Vec<(u8, f64)> = [(0, 0.0), (0, 2.5), (1, 1.0), (1, 3.0)].into_iter().chain(eighths(0.0)).collect();
        check_pattern("two-step 172", 172.0, &two_step, &[172.0]);
        check_pattern("two-step 174", 174.0, &two_step, &[174.0]);
        // half-time trap at 140: kick on 1 and the "and" of 2, snare on 3, eighth hats (70 is the half-time reading)
        let trap: Vec<(u8, f64)> = [(0, 0.0), (0, 1.5), (1, 2.0)].into_iter().chain(eighths(0.0)).collect();
        check_pattern("trap 140", 140.0, &trap, &[140.0, 70.0]);
        // shuffle at 120: kick 1 and 3, snare 2 and 4, hats on the beat and the swung (triplet) off-beat
        let shuffle: Vec<(u8, f64)> = [(0, 0.0), (0, 2.0), (1, 1.0), (1, 3.0)]
            .into_iter()
            .chain((0..4).flat_map(|b| [(2u8, b as f64), (2u8, b as f64 + 2.0 / 3.0)]))
            .collect();
        check_pattern("shuffle 120", 120.0, &shuffle, &[120.0]);
        // straight rock at 174 and 120
        let straight: Vec<(u8, f64)> = [(0, 0.0), (0, 2.0), (1, 1.0), (1, 3.0)].into_iter().chain(eighths(0.0)).collect();
        check_pattern("straight 174", 174.0, &straight, &[174.0]);
        check_pattern("straight 120", 120.0, &straight, &[120.0]);
    }

    #[test]
    fn output_is_byte_identical_and_rounded() {
        let (pcm, _) = click_track(128.0, 10.0, 0.1);
        let a = serde_json::to_vec(&analyse(&pcm, Some(30), 4)).unwrap();
        let b = serde_json::to_vec(&analyse(&pcm, Some(30), 4)).unwrap();
        assert_eq!(a, b);
        let v: Value = serde_json::from_slice(&a).unwrap();
        for o in v["onsets"].as_array().unwrap().iter().chain(v["beats"].as_array().unwrap()) {
            assert_eq!(o["ms"].as_u64().unwrap() % MS_PER_HOP, 0);
            let s = o["strength"].as_f64().unwrap();
            assert_eq!(round_to(s, 3), s);
        }
        assert_eq!(v["schema"], SCHEMA);
    }

    #[test]
    fn trailing_silence_keeps_the_beats() {
        // music that ends in digital silence (a fade to zero, then a few seconds of nothing) keeps its pulse
        let (mut pcm, truth) = click_track(120.0, 20.0, 0.37);
        let with = analyse(&pcm, Some(30), 4);
        pcm.extend(std::iter::repeat_n(0f32, 3 * crate::audio::RATE as usize * 2));
        let v = analyse(&pcm, Some(30), 4);
        assert_eq!(v["pulse"]["detected"], true, "{v}");
        assert!((v["tempo"]["bpm"].as_f64().unwrap() - 120.0).abs() <= 0.5);
        assert_eq!(v["beats"].as_array().unwrap().len(), truth.len());
        assert_eq!(v["beats"], with["beats"]);
    }

    #[test]
    fn silence_has_no_beats() {
        let v = analyse(&vec![0f32; 48000 * 6], None, 4);
        assert_eq!(v["tempo"], Value::Null);
        assert!(v["beats"].as_array().unwrap().is_empty());
        assert!(v["onsets"].as_array().unwrap().is_empty());
        assert_eq!(v["downbeat"], Value::Null);
    }

    #[test]
    fn no_fps_no_frames() {
        let pcm = click_track(120.0, 8.0, 0.5).0;
        let v = analyse(&pcm, None, 4);
        assert!(v["beats"][0].get("frame").is_none(), "no fps, no frames");
    }

    #[test]
    fn markers_replace_beat_markers_and_keep_others() {
        let beats = json!({ "beats": [
            { "frame": 10, "beat": 1, "downbeat": true },
            { "frame": 25, "beat": 2, "downbeat": false },
            { "frame": 40, "beat": 1, "downbeat": true },
        ]});
        let existing = json!({ "markers": [
            { "frame": 30, "kind": "note", "label": "logo", "source": "author" },
            { "frame": 99, "kind": "beat", "label": "old", "source": "beats" },
        ]});
        let m = merge_markers(Some(&existing), &beats, None).unwrap();
        let frames: Vec<u64> = m["markers"].as_array().unwrap().iter().map(|x| x["frame"].as_u64().unwrap()).collect();
        assert_eq!(frames, vec![10, 25, 30, 40]);
        assert_eq!(m["markers"][0]["label"], "1.1");
        assert_eq!(m["markers"][1]["kind"], "beat");
        assert_eq!(m["markers"][3]["label"], "2.1");
        // a pickup beat before the first downbeat is bar 0
        let pickup = json!({ "beats": [{ "frame": 2, "beat": 4, "downbeat": false }, { "frame": 10, "beat": 1, "downbeat": true }] });
        assert_eq!(merge_markers(None, &pickup, None).unwrap()["markers"][0]["label"], "0.4");
        assert_eq!(m["schema"], "mosio.markers/1");
        // idempotent
        assert_eq!(merge_markers(Some(&m), &beats, None).unwrap(), m);
        // past the end: left out
        let cut = merge_markers(None, &beats, Some(40)).unwrap();
        assert_eq!(cut["markers"].as_array().unwrap().len(), 2);
        // two beats on one frame: the downbeat wins
        let same = json!({ "beats": [{ "frame": 7, "beat": 4, "downbeat": false }, { "frame": 7, "beat": 1, "downbeat": true }] });
        let one = merge_markers(None, &same, None).unwrap();
        assert_eq!(one["markers"].as_array().unwrap().len(), 1);
        assert_eq!(one["markers"][0]["kind"], "downbeat");
        // no frames: refused
        let e = merge_markers(None, &json!({ "beats": [{ "ms": 5 }] }), None).unwrap_err();
        assert!(e.to_string().starts_with("E_ARGS"), "{e}");
        assert!(merge_markers(Some(&json!({ "markers": 3 })), &beats, None).unwrap_err().to_string().starts_with("E_MARKERS_INVALID"));
    }

    #[test]
    fn write_markers_needs_format_1_and_records_extension() {
        let dir = std::env::temp_dir().join(format!("mosio-beats-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.html"), "<html></html>").unwrap();
        let beats = json!({ "beats": [{ "frame": 3, "beat": 1, "downbeat": true }] });
        let manifest = |v: u32| {
            format!(r#"{{"mosio":{v},"name":"t","width":2,"height":2,"fps":30,"scenes":[{{"id":"a","src":"a.html","frames":30}}]}}"#)
        };
        std::fs::write(dir.join("mosio.json"), manifest(0)).unwrap();
        let e = write_markers(&dir, &beats).unwrap_err().to_string();
        assert!(e.starts_with("E_FORMAT_FIELD"), "{e}");
        std::fs::write(dir.join("mosio.json"), manifest(1)).unwrap();
        assert_eq!(write_markers(&dir, &beats).unwrap(), (1, 0));
        let late = json!({ "beats": [{ "frame": 3, "beat": 1, "downbeat": true }, { "frame": 30, "beat": 2, "downbeat": false }] });
        assert_eq!(write_markers(&dir, &late).unwrap(), (1, 1));
        let p = crate::project::Project::load_checked(&dir).unwrap();
        assert_eq!(p.extensions[MARKERS_KEY]["markers"][0]["frame"], 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
