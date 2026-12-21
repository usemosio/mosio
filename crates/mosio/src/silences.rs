//! `mosio media silences`: the silent spans of a media file's audio, measured from decoded PCM.
//!
//! Deterministic: the same PCM and parameters always give the same JSON (no clock, no randomness, no model).
//! The audio is the same 48 kHz stereo f32 decode that `waveform` and `beats` use, mixed to mono and measured as
//! RMS over 10 ms frames. A frame is silent when its level is below `threshold_db`.
//!
//! Rules, in order:
//! 1. Speech blips shorter than [`MIN_SPEECH_MS`] between silent frames (clicks, lip smacks) count as silence.
//! 2. A silent run is kept when it lasts at least `min_ms`. Short pauses inside a phrase and stop closures inside
//!    a word stay speech, so words are not split.
//! 3. Each kept run is shrunk by `pad_ms` on every side that touches speech, so a cut made at a span edge keeps a
//!    breath of room tone around the words. The edges of the file are not padded.
//! 4. Speech spans are what remains between the silent spans.

use crate::audio::RATE;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::Path;

pub const SCHEMA: &str = "mosio.silences/1";
/// Analysis frame, in milliseconds.
pub const FRAME_MS: u32 = 10;
/// Loud runs shorter than this between two silences do not split the silence.
pub const MIN_SPEECH_MS: u32 = 50;
pub const DEFAULT_THRESHOLD_DB: f64 = -35.0;
pub const DEFAULT_MIN_MS: u32 = 350;
pub const DEFAULT_PAD_MS: u32 = 80;
/// Level reported for digital silence.
const FLOOR_DB: f64 = -120.0;

#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub threshold_db: f64,
    pub min_ms: u32,
    pub pad_ms: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params { threshold_db: DEFAULT_THRESHOLD_DB, min_ms: DEFAULT_MIN_MS, pad_ms: DEFAULT_PAD_MS }
    }
}

impl Params {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.threshold_db.is_finite() && (-90.0..=-1.0).contains(&self.threshold_db),
            "E_SILENCE_ARGS: --threshold-db must be between -90 and -1 (got {})",
            self.threshold_db
        );
        ensure!((FRAME_MS..=600_000).contains(&self.min_ms), "E_SILENCE_ARGS: --min-ms must be 10..=600000 (got {})", self.min_ms);
        ensure!(
            self.pad_ms.saturating_mul(2) < self.min_ms,
            "E_SILENCE_ARGS: --pad-ms ({}) must be under half of --min-ms ({}), or no silence would be left",
            self.pad_ms,
            self.min_ms
        );
        Ok(())
    }
}

fn to_db(mean_square: f64) -> f64 {
    if mean_square <= 1e-12 { FLOOR_DB } else { (10.0 * mean_square.log10()).max(FLOOR_DB) }
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Analyse interleaved stereo f32 at [`RATE`].
pub fn analyse(interleaved: &[f32], p: &Params) -> Result<Value> {
    p.validate()?;
    let total = interleaved.len() / 2;
    let fr = (RATE / 1000 * FRAME_MS) as usize;
    let n = total.div_ceil(fr);
    // per-frame sum of squares (mono mix) and sample count
    let mut sq = Vec::with_capacity(n);
    let mut cnt = Vec::with_capacity(n);
    for f in 0..n {
        let (a, b) = (f * fr, ((f + 1) * fr).min(total));
        let mut s = 0f64;
        for i in a..b {
            let m = (interleaved[i * 2] as f64 + interleaved[i * 2 + 1] as f64) * 0.5;
            s += m * m;
        }
        sq.push(s);
        cnt.push(b - a);
    }
    let level: Vec<f64> = (0..n).map(|f| to_db(sq[f] / cnt[f] as f64)).collect();
    let mut silent: Vec<bool> = level.iter().map(|l| *l < p.threshold_db).collect();

    // rule 1: short loud blips between silent frames are silence
    let blip = (MIN_SPEECH_MS / FRAME_MS) as usize;
    let mut i = 0;
    while i < n {
        if silent[i] {
            i += 1;
            continue;
        }
        let j = (i..n).find(|&k| silent[k]).unwrap_or(n);
        if i > 0 && j < n && j - i < blip {
            silent[i..j].iter_mut().for_each(|s| *s = true);
        }
        i = j;
    }

    // rules 2 and 3: runs of at least min_ms, shrunk by pad on the sides that touch speech
    let min_frames = (p.min_ms / FRAME_MS) as usize;
    let pad = (p.pad_ms.div_ceil(FRAME_MS)) as usize;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        if !silent[i] {
            i += 1;
            continue;
        }
        let j = (i..n).find(|&k| !silent[k]).unwrap_or(n);
        if j - i >= min_frames {
            let a = if i == 0 { 0 } else { i + pad };
            let b = if j == n { n } else { j.saturating_sub(pad) };
            if b > a {
                spans.push((a, b));
            }
        }
        i = j;
    }

    // frame index -> seconds; the last frame may be short, so the end is the exact duration
    let duration_s = total as f64 / RATE as f64;
    let t = |f: usize| if f >= n { duration_s } else { f as f64 * FRAME_MS as f64 / 1000.0 };
    let span_db = |a: usize, b: usize| {
        let (s, c) = (a..b).fold((0f64, 0usize), |(s, c), f| (s + sq[f], c + cnt[f]));
        if c == 0 { FLOOR_DB } else { to_db(s / c as f64) }
    };
    let item =
        |a: usize, b: usize| json!({ "start_s": r3(t(a)), "end_s": r3(t(b)), "dur_s": r3(t(b) - t(a)), "rms_db": r1(span_db(a, b)) });

    let silences: Vec<Value> = spans.iter().map(|&(a, b)| item(a, b)).collect();
    let mut speech: Vec<Value> = Vec::new();
    let mut cur = 0;
    for &(a, b) in &spans {
        if a > cur {
            speech.push(item(cur, a));
        }
        cur = b;
    }
    if cur < n {
        speech.push(item(cur, n));
    }

    let dur = |v: &Vec<Value>| v.iter().map(|s| s["dur_s"].as_f64().unwrap_or(0.0)).sum::<f64>();
    let silence_total = dur(&silences);
    let speech_total = dur(&speech);
    let longest = silences.iter().map(|s| s["dur_s"].as_f64().unwrap_or(0.0)).fold(0.0, f64::max);
    let lead = spans.first().filter(|s| s.0 == 0).map(|s| r3(t(s.1))).unwrap_or(0.0);
    let trail = spans.last().filter(|s| s.1 == n).map(|s| r3(duration_s - t(s.0))).unwrap_or(0.0);
    let mut sorted = level.clone();
    sorted.sort_by(f64::total_cmp);
    let floor = sorted.get(sorted.len() * 15 / 100).copied().unwrap_or(FLOOR_DB);
    let peak = level.iter().copied().fold(FLOOR_DB, f64::max);

    Ok(json!({
        "schema": SCHEMA,
        "duration_s": r3(duration_s),
        "params": { "threshold_db": p.threshold_db, "min_ms": p.min_ms, "pad_ms": p.pad_ms, "frame_ms": FRAME_MS, "min_speech_ms": MIN_SPEECH_MS },
        "silences": silences,
        "speech": speech,
        "summary": {
            "silence_count": silences.len(),
            "speech_count": speech.len(),
            "silence_total_s": r3(silence_total),
            "speech_total_s": r3(speech_total),
            "speech_ratio": if duration_s > 0.0 { r3(speech_total / duration_s) } else { 0.0 },
            "longest_silence_s": r3(longest),
            "leading_silence_s": lead,
            "trailing_silence_s": trail,
            "noise_floor_db": r1(floor),
            "peak_frame_db": r1(peak),
        },
    }))
}

/// Silences of a file (the first audio stream, whole length).
pub fn file_silences(path: &Path, p: &Params) -> Result<Value> {
    p.validate()?;
    let (info, _) = crate::media::probe(path)?;
    let a = info.audio.as_ref().context("E_MEDIA_NO_AUDIO: no audio stream")?;
    let s = crate::audio::decode(
        path,
        Some(a.stream),
        a.channels,
        0,
        crate::media::Rational::int(1),
        info.duration_us.map(|d| crate::media::Rational::new(d as i128, 1_000_000)),
    )?;
    let mut v = analyse(&s, p)?;
    v["ok"] = json!(true);
    v["media"] = json!(info.blake3);
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stereo f32 at 48 kHz: `(seconds, amplitude)` segments, 220 Hz tone (amplitude 0 = digital silence).
    fn pcm(segs: &[(f64, f32)]) -> Vec<f32> {
        let mut v = Vec::new();
        let mut n = 0usize;
        for &(sec, amp) in segs {
            for _ in 0..(sec * RATE as f64).round() as usize {
                let x = amp * (2.0 * std::f64::consts::PI * 220.0 * n as f64 / RATE as f64).sin() as f32;
                v.push(x);
                v.push(x);
                n += 1;
            }
        }
        v
    }

    fn spans(v: &Value, k: &str) -> Vec<(f64, f64)> {
        v[k].as_array().unwrap().iter().map(|s| (s["start_s"].as_f64().unwrap(), s["end_s"].as_f64().unwrap())).collect()
    }

    #[test]
    fn finds_a_pause_and_pads_it() {
        // 1 s tone, 1 s silence, 1 s tone
        let v = analyse(&pcm(&[(1.0, 0.3), (1.0, 0.0), (1.0, 0.3)]), &Params::default()).unwrap();
        // 1.0..2.0 shrunk by 80 ms each side
        assert_eq!(spans(&v, "silences"), vec![(1.08, 1.92)]);
        assert_eq!(spans(&v, "speech"), vec![(0.0, 1.08), (1.92, 3.0)]);
        assert_eq!(v["silences"][0]["rms_db"], -120.0);
        assert_eq!(v["summary"]["silence_count"], 1);
        assert_eq!(v["duration_s"], 3.0);
    }

    #[test]
    fn short_gaps_and_breaths_do_not_split_speech() {
        // a 200 ms and a 300 ms gap are both under min_ms (350)
        let v = analyse(&pcm(&[(1.0, 0.3), (0.2, 0.0), (1.0, 0.3), (0.3, 0.0), (1.0, 0.3)]), &Params::default()).unwrap();
        assert!(v["silences"].as_array().unwrap().is_empty(), "{v}");
        assert_eq!(v["speech"].as_array().unwrap().len(), 1);
        assert_eq!(v["summary"]["speech_ratio"], 1.0);
    }

    #[test]
    fn edges_are_not_padded_and_lead_trail_are_reported() {
        let v = analyse(&pcm(&[(0.6, 0.0), (1.0, 0.3), (0.5, 0.0)]), &Params::default()).unwrap();
        assert_eq!(spans(&v, "silences"), vec![(0.0, 0.52), (1.68, 2.1)]);
        assert_eq!(v["summary"]["leading_silence_s"], 0.52);
        assert_eq!(v["summary"]["trailing_silence_s"], 0.42);
    }

    #[test]
    fn a_click_inside_a_silence_does_not_split_it() {
        // a 20 ms click in the middle of 1.2 s of silence
        let v = analyse(&pcm(&[(1.0, 0.3), (0.6, 0.0), (0.02, 0.3), (0.6, 0.0), (1.0, 0.3)]), &Params::default()).unwrap();
        assert_eq!(v["silences"].as_array().unwrap().len(), 1, "{v}");
    }

    #[test]
    fn threshold_decides_what_is_quiet() {
        // a -40 dB hum (rms of a 0.0141 sine is about -40 dB) is silence at -35 and speech at -45
        let segs = [(1.0, 0.3), (1.0, 0.0141), (1.0, 0.3)];
        let quiet = analyse(&pcm(&segs), &Params::default()).unwrap();
        assert_eq!(quiet["silences"].as_array().unwrap().len(), 1);
        let strict = analyse(&pcm(&segs), &Params { threshold_db: -45.0, ..Params::default() }).unwrap();
        assert!(strict["silences"].as_array().unwrap().is_empty());
        let db = quiet["silences"][0]["rms_db"].as_f64().unwrap();
        assert!((-40.5..=-39.5).contains(&db), "{db}");
    }

    #[test]
    fn deterministic_and_handles_degenerate_input() {
        let a = pcm(&[(0.5, 0.3), (0.8, 0.0), (0.5, 0.3)]);
        assert_eq!(analyse(&a, &Params::default()).unwrap(), analyse(&a, &Params::default()).unwrap());
        let empty = analyse(&[], &Params::default()).unwrap();
        assert_eq!(empty["duration_s"], 0.0);
        assert!(empty["silences"].as_array().unwrap().is_empty());
        // all silence: one span over the whole file
        let s = analyse(&pcm(&[(2.0, 0.0)]), &Params::default()).unwrap();
        assert_eq!(spans(&s, "silences"), vec![(0.0, 2.0)]);
        assert!(s["speech"].as_array().unwrap().is_empty());
    }

    #[test]
    fn bad_parameters_have_a_stable_code() {
        for p in [
            Params { threshold_db: 3.0, ..Params::default() },
            Params { threshold_db: f64::NAN, ..Params::default() },
            Params { min_ms: 0, ..Params::default() },
            Params { min_ms: 200, pad_ms: 100, ..Params::default() },
        ] {
            let e = analyse(&[], &p).unwrap_err().to_string();
            assert!(e.starts_with("E_SILENCE_ARGS"), "{e}");
        }
    }
}
