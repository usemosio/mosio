//! `mosio media transcribe`: speech to text with whisper.cpp (cargo feature `transcribe`), from the decoded audio.
//!
//! Output is `mosio.transcript/1`: segment timing from Whisper, and words whose timing is Whisper's token timing,
//! flagged `"timing": "approx"` (typically about half a second off, so not for frame-accurate cuts). When the optional
//! aligner model for the language is installed (`mosio models pull align-id`), a CTC forced aligner ([`crate::align`])
//! replaces the word times with measured ones (`"timing": "ctc"`, about 20 ms granularity), the segment times snap to
//! their words, and the document says `"alignment": "ctc"`. Without it, `"alignment": "whisper"` and a note says why.
//!
//! No model is ever downloaded here: a missing model is `E_MODEL_MISSING` and the fix is `mosio models pull`.
//! Decoding runs with no context carry-over (`max-context 0`), which avoids skipped and repeated sentences.

use crate::align::{self, Alignment};
use crate::audio::RATE;
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const SCHEMA: &str = "mosio.transcript/1";
/// Whisper's input rate.
pub const WHISPER_RATE: usize = 16_000;

#[derive(Args, Debug, Clone)]
pub struct TranscribeArgs {
    pub file: PathBuf,
    /// speech model id (see `mosio models list`); it must already be installed with `mosio models pull`
    #[arg(long, default_value = crate::models::DEFAULT_MODEL)]
    pub model: String,
    /// spoken language: a two or three letter code such as `id` or `en`, or `auto` to detect it
    #[arg(long, default_value = "auto")]
    pub language: String,
    /// CPU threads (default: the available cores, at most 8)
    #[arg(long)]
    pub threads: Option<usize>,
    /// print the mosio.transcript/1 JSON document (default: one line of text per segment)
    #[arg(long)]
    pub json: bool,
    /// keep Whisper's word times even when an aligner model is installed
    #[arg(long)]
    pub no_align: bool,
    /// also write the JSON document to this file
    #[arg(short, long)]
    pub out: Option<PathBuf>,
    /// also write the segments as SubRip captions
    #[arg(long)]
    pub srt: Option<PathBuf>,
    /// also write the segments as WebVTT captions
    #[arg(long)]
    pub vtt: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start_s: f64,
    pub end_s: f64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub start_s: f64,
    pub end_s: f64,
    pub text: String,
}

/// What the engine returns: the detected language, segments and words (times in seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct Raw {
    pub language: String,
    pub segments: Vec<Segment>,
    pub words: Vec<Word>,
}

fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

pub fn validate(a: &TranscribeArgs) -> Result<()> {
    let l = a.language.as_str();
    ensure!(
        l == "auto" || ((2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase())),
        "E_TRANSCRIBE_ARGS: --language must be `auto` or a lowercase language code such as `id` or `en` (got {l:?})"
    );
    ensure!(a.threads.is_none_or(|t| (1..=256).contains(&t)), "E_TRANSCRIBE_ARGS: --threads must be 1..=256");
    Ok(())
}

// ---------------------------------------------------------------- fillers

/// How sure a word is a filler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filler {
    /// a hesitation sound, a filler wherever it appears
    Yes,
    /// a word that is a filler only in some uses (a real "so", "like", "then"); the context decides
    Maybe,
}

impl Filler {
    pub fn as_str(self) -> &'static str {
        match self {
            Filler::Yes => "yes",
            Filler::Maybe => "maybe",
        }
    }
}

/// Lowercase letters of a word, punctuation dropped.
fn norm(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The Indonesian filler list, applied to one normalised word. Pure hesitations (eee, emm, hmm, eh, anu) are
/// always fillers; discourse words (jadi, kayak, gitu, nah, terus) are only "maybe", since they are real words in
/// many sentences. Deterministic and text-only: no acoustic detection.
pub fn filler_of(word: &str) -> Option<Filler> {
    let w = norm(word);
    let is_hesitation = matches!(w.as_str(), "eh" | "ehm" | "em" | "emm" | "hm" | "hmm" | "anu" | "aa" | "aaa")
        || (w.len() >= 2 && w.bytes().all(|b| b == b'e'))
        || (w.len() >= 2 && w.bytes().all(|b| b == b'm'));
    if is_hesitation {
        return Some(Filler::Yes);
    }
    matches!(w.as_str(), "jadi" | "kayak" | "kayaknya" | "gitu" | "nah" | "terus").then_some(Filler::Maybe)
}

/// Filler flag per word. "apa namanya" (a word search) is `maybe` on both words.
pub fn tag_fillers(words: &[Word]) -> Vec<Option<Filler>> {
    let mut out: Vec<Option<Filler>> = words.iter().map(|w| filler_of(&w.text)).collect();
    for i in 0..words.len().saturating_sub(1) {
        if norm(&words[i].text) == "apa" && norm(&words[i + 1].text) == "namanya" {
            out[i] = Some(Filler::Maybe);
            out[i + 1] = Some(Filler::Maybe);
        }
    }
    out
}

// ---------------------------------------------------------------- document

/// The `mosio.transcript/1` document. `fillers` is applied when the language is Indonesian.
pub fn document(
    raw: &Raw,
    requested_language: &str,
    model: &str,
    duration_s: f64,
    threads: usize,
    media: Option<&str>,
    align: &Alignment,
) -> Value {
    let words = &raw.words;
    let id = raw.language == "id";
    let tags = if id { tag_fillers(words) } else { vec![None; words.len()] };
    let count = |f: Filler| tags.iter().filter(|t| **t == Some(f)).count();
    let word_items: Vec<Value> = words
        .iter()
        .zip(&tags)
        .enumerate()
        .map(|(i, (w, t))| {
            let timing = if align.measured.get(i).copied().unwrap_or(false) { "ctc" } else { "approx" };
            let mut v = json!({ "start_s": r3(w.start_s), "end_s": r3(w.end_s), "text": w.text, "timing": timing });
            if let Some(t) = t {
                v["filler"] = json!(t.as_str());
            }
            v
        })
        .collect();
    let segments: Vec<Value> =
        raw.segments.iter().map(|s| json!({ "start_s": r3(s.start_s), "end_s": r3(s.end_s), "text": s.text })).collect();
    json!({
        "ok": true,
        "schema": SCHEMA,
        "media": media,
        "model": model,
        "language": raw.language,
        "language_requested": requested_language,
        "duration_s": r3(duration_s),
        "params": { "threads": threads, "max_context": 0 },
        "alignment": align.method,
        "alignment_detail": { "model": align.model, "aligned_words": align.aligned_words, "total_words": align.total_words, "note": align.note },
        "timing": {
            "segments": if align.method == "ctc" { "ctc" } else { "whisper" },
            "words": if align.method == "ctc" { "ctc" } else { "approx" },
            "note": if align.method == "ctc" {
                "word times are measured by a CTC forced aligner (about 20 ms steps); a word with timing approx kept Whisper's time"
            } else {
                "word times are Whisper token times, about 0.5 s off; do not cut on them (install an aligner with `mosio models pull`)"
            },
        },
        "segments": segments,
        "words": word_items,
        "fillers": { "list": "id", "applied": id, "yes": count(Filler::Yes), "maybe": count(Filler::Maybe), "method": "text" },
    })
}

fn stamp(s: f64, sep: char) -> String {
    let ms = (s.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn srt(segments: &[Segment]) -> String {
    segments
        .iter()
        .enumerate()
        .map(|(i, s)| format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(s.start_s, ','), stamp(s.end_s, ','), s.text))
        .collect()
}

pub fn vtt(segments: &[Segment]) -> String {
    let mut o = String::from("WEBVTT\n\n");
    for s in segments {
        o += &format!("{} --> {}\n{}\n\n", stamp(s.start_s, '.'), stamp(s.end_s, '.'), s.text);
    }
    o
}

/// One line per segment, for a terminal.
pub fn text(v: &Value) -> String {
    let mut o = String::new();
    for s in v["segments"].as_array().into_iter().flatten() {
        o += &format!(
            "[{} --> {}] {}\n",
            stamp(s["start_s"].as_f64().unwrap_or(0.0), '.'),
            stamp(s["end_s"].as_f64().unwrap_or(0.0), '.'),
            s["text"].as_str().unwrap_or("")
        );
    }
    if v["alignment"] == "whisper"
        && let Some(n) = v["alignment_detail"]["note"].as_str()
    {
        o += &format!("note: {n}\n");
    }
    o
}

// ---------------------------------------------------------------- audio

/// 48 kHz interleaved stereo (the shared decode) to 16 kHz mono: mix down, windowed-sinc low-pass below the new
/// Nyquist (7.6 kHz), keep every third sample.
pub fn to_16k_mono(interleaved: &[f32]) -> Vec<f32> {
    const FACTOR: usize = (RATE as usize) / WHISPER_RATE;
    const HALF: isize = 32;
    let mono: Vec<f32> = interleaved.as_chunks::<2>().0.iter().map(|c| (c[0] + c[1]) * 0.5).collect();
    let fc = 7_600.0 / RATE as f64;
    let mut taps: Vec<f32> = (-HALF..=HALF)
        .map(|k| {
            let x = k as f64;
            let sinc = if k == 0 { 2.0 * fc } else { (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x) };
            let hann = 0.5 + 0.5 * (std::f64::consts::PI * x / (HALF as f64 + 1.0)).cos();
            (sinc * hann) as f32
        })
        .collect();
    let sum: f32 = taps.iter().sum();
    taps.iter_mut().for_each(|t| *t /= sum);
    let n = mono.len() as isize;
    (0..mono.len().div_ceil(FACTOR))
        .map(|o| {
            let c = (o * FACTOR) as isize;
            taps.iter()
                .enumerate()
                .map(|(i, t)| {
                    let j = c + i as isize - HALF;
                    if (0..n).contains(&j) { mono[j as usize] * t } else { 0.0 }
                })
                .sum()
        })
        .collect()
}

fn decode_16k(path: &Path) -> Result<(Vec<f32>, f64, Option<String>)> {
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
    let duration = s.len() as f64 / 2.0 / RATE as f64;
    Ok((to_16k_mono(&s), duration, Some(info.blake3.to_string())))
}

/// `decode_16k` for the aligner's ignored real-model test.
#[cfg(test)]
pub fn decode_16k_for_tests(path: &Path) -> Result<(Vec<f32>, f64, Option<String>)> {
    decode_16k(path)
}

// ---------------------------------------------------------------- engine

/// Is the whisper engine compiled into this binary?
pub const fn compiled() -> bool {
    cfg!(feature = "transcribe")
}

#[cfg(not(feature = "transcribe"))]
fn infer(_model: &Path, _pcm: &[f32], _language: &str, _threads: usize) -> Result<Raw> {
    anyhow::bail!(
        "E_TRANSCRIBE_UNAVAILABLE: this build of mosio does not include the speech engine (cargo feature `transcribe`); use the release binary from npm"
    )
}

#[cfg(feature = "transcribe")]
fn infer(model: &Path, pcm: &[f32], language: &str, threads: usize) -> Result<Raw> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
    whisper_rs::install_logging_hooks();
    let mut cp = WhisperContextParameters::default();
    cp.use_gpu(false);
    let ctx = WhisperContext::new_with_params(model, cp)
        .map_err(|e| anyhow::anyhow!("E_TRANSCRIBE_MODEL: cannot load {}: {e}", model.display()))?;
    let mut state = ctx.create_state().map_err(|e| anyhow::anyhow!("E_TRANSCRIBE_MODEL: {e}"))?;
    let mut p = FullParams::new(SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 });
    p.set_language(Some(language));
    p.set_n_threads(threads as i32);
    // no context carry-over between windows: avoids skipped and repeated sentences
    p.set_n_max_text_ctx(0);
    p.set_no_context(true);
    p.set_token_timestamps(true);
    p.set_suppress_nst(true);
    p.set_translate(false);
    p.set_print_special(false);
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_timestamps(false);
    state.full(p, pcm).map_err(|e| anyhow::anyhow!("E_TRANSCRIBE_FAILED: {e}"))?;
    let eot = ctx.token_eot();
    let cs = |t: i64| t as f64 / 100.0;
    let (mut segments, mut words) = (Vec::new(), Vec::new());
    for seg in state.as_iter() {
        let text = seg.to_str_lossy().map(|t| t.trim().to_string()).unwrap_or_default();
        if text.is_empty() {
            continue;
        }
        let (s0, s1) = (cs(seg.start_timestamp()), cs(seg.end_timestamp()));
        segments.push(Segment { start_s: s0, end_s: s1.max(s0), text });
        // words: a token with a leading space starts one; bytes are joined before decoding so split characters survive
        let mut cur: Option<(f64, f64, Vec<u8>)> = None;
        let flush = |cur: &mut Option<(f64, f64, Vec<u8>)>, words: &mut Vec<Word>| {
            if let Some((a, b, bytes)) = cur.take() {
                let t = String::from_utf8_lossy(&bytes).trim().to_string();
                if !t.is_empty() {
                    let a = a.clamp(s0, s1.max(s0));
                    words.push(Word { start_s: a, end_s: b.clamp(a, s1.max(a)), text: t });
                }
            }
        };
        for i in 0..seg.n_tokens() {
            let Some(tok) = seg.get_token(i) else { continue };
            if tok.token_id() >= eot {
                continue;
            }
            let Ok(bytes) = tok.to_bytes() else { continue };
            let d = tok.token_data();
            let (t0, t1) = (cs(d.t0), cs(d.t1));
            if bytes.first() == Some(&b' ') || cur.is_none() {
                flush(&mut cur, &mut words);
                cur = Some((t0, t1, bytes.to_vec()));
            } else if let Some(c) = cur.as_mut() {
                c.1 = t1;
                c.2.extend_from_slice(bytes);
            }
        }
        flush(&mut cur, &mut words);
    }
    let lang = whisper_rs::get_lang_str(state.full_lang_id_from_state()).unwrap_or(language).to_string();
    Ok(Raw { language: lang, segments, words })
}

pub fn run(a: &TranscribeArgs, lock: Option<&Path>) -> Result<Value> {
    validate(a)?;
    ensure!(
        compiled(),
        "E_TRANSCRIBE_UNAVAILABLE: this build of mosio does not include the speech engine (cargo feature `transcribe`); use the release binary from npm"
    );
    let dir = crate::models::models_dir()?;
    let model = crate::models::require(&dir, &a.model)?;
    let threads = a.threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get().min(8)));
    let (pcm, duration, media) = decode_16k(&a.file)?;
    let mut raw = infer(&model, &pcm, &a.language, threads)?;
    let alignment = align::align_words(&mut raw, &pcm, threads, lock, !a.no_align);
    let v = document(&raw, &a.language, &a.model, duration, threads, media.as_deref(), &alignment);
    if let Some(o) = &a.out {
        std::fs::write(o, serde_json::to_vec(&v)?).with_context(|| format!("writing {}", o.display()))?;
    }
    if let Some(o) = &a.srt {
        std::fs::write(o, srt(&raw.segments)).with_context(|| format!("writing {}", o.display()))?;
    }
    if let Some(o) = &a.vtt {
        std::fs::write(o, vtt(&raw.segments)).with_context(|| format!("writing {}", o.display()))?;
    }
    Ok(v)
}

/// The `transcribe` entry of the media capabilities: supported only when the engine is compiled in and the default
/// model is installed.
pub fn capability() -> Value {
    let dir = crate::models::models_dir().ok();
    let installed: Vec<&str> = dir
        .as_deref()
        .map(|d| {
            crate::models::MODELS
                .iter()
                .filter(|m| m.kind == crate::models::Kind::Speech && crate::models::is_installed(d, m))
                .map(|m| m.id)
                .collect()
        })
        .unwrap_or_default();
    let aligners: Vec<&str> = dir
        .as_deref()
        .map(|d| {
            crate::models::MODELS
                .iter()
                .filter(|m| m.kind == crate::models::Kind::Aligner && crate::models::is_installed(d, m))
                .map(|m| m.id)
                .collect()
        })
        .unwrap_or_default();
    json!({
        "supported": compiled() && installed.contains(&crate::models::DEFAULT_MODEL),
        "compiled": compiled(),
        "schema": SCHEMA,
        "models_installed": installed,
        "default_model": crate::models::DEFAULT_MODEL,
        "word_timing": if aligners.is_empty() { "approx" } else { "ctc" },
        "aligners_installed": aligners,
        "download": "never implicit; `mosio models pull ID`",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(t: &str) -> Word {
        Word { start_s: 0.0, end_s: 0.1, text: t.into() }
    }

    #[test]
    fn pure_fillers_are_yes_and_context_words_maybe() {
        for t in ["eee", "Eee,", "emm", "hmm", "eh", "anu...", "ee", "mmm"] {
            assert_eq!(filler_of(t), Some(Filler::Yes), "{t}");
        }
        for t in ["jadi", "Kayak", "gitu,", "nah", "terus"] {
            assert_eq!(filler_of(t), Some(Filler::Maybe), "{t}");
        }
        for t in ["rumah", "e", "ada", "itu", "nggak", "makan", "m"] {
            assert_eq!(filler_of(t), None, "{t}");
        }
    }

    #[test]
    fn apa_namanya_is_maybe_and_tagging_is_positional() {
        let words: Vec<Word> = ["aku", "eee", "apa", "namanya", "jadi", "pergi"].iter().map(|t| w(t)).collect();
        let t = tag_fillers(&words);
        assert_eq!(t, vec![None, Some(Filler::Yes), Some(Filler::Maybe), Some(Filler::Maybe), Some(Filler::Maybe), None]);
        // "apa" alone is not a filler
        assert_eq!(tag_fillers(&[w("apa"), w("kabar")]), vec![None, None]);
    }

    fn raw(lang: &str) -> Raw {
        Raw {
            language: lang.into(),
            segments: vec![Segment { start_s: 0.0, end_s: 2.5, text: "Eee, jadi kita mulai.".into() }],
            words: vec![
                Word { start_s: 0.0, end_s: 0.4, text: "Eee,".into() },
                Word { start_s: 0.4, end_s: 0.9, text: "jadi".into() },
                Word { start_s: 0.9, end_s: 1.3, text: "kita".into() },
            ],
        }
    }

    #[test]
    fn document_shape_and_filler_flags() {
        let v = document(&raw("id"), "auto", "turbo-q8", 2.5, 4, Some("abc"), &Alignment::whisper(3, "n"));
        assert_eq!(v["schema"], SCHEMA);
        assert_eq!((v["language"].as_str(), v["model"].as_str(), v["duration_s"].as_f64()), (Some("id"), Some("turbo-q8"), Some(2.5)));
        assert_eq!(v["segments"][0], json!({ "start_s": 0.0, "end_s": 2.5, "text": "Eee, jadi kita mulai." }));
        let words = v["words"].as_array().unwrap();
        assert!(words.iter().all(|x| x["timing"] == "approx"));
        assert_eq!(words[0]["filler"], "yes");
        assert_eq!(words[1]["filler"], "maybe");
        assert!(words[2].get("filler").is_none());
        assert_eq!((v["fillers"]["yes"].as_u64(), v["fillers"]["maybe"].as_u64()), (Some(1), Some(1)));
        // other languages: the Indonesian list is not applied
        let en = document(&raw("en"), "en", "turbo-q8", 2.5, 4, None, &Alignment::whisper(3, "n"));
        assert_eq!(en["fillers"]["applied"], false);
        assert!(en["words"].as_array().unwrap().iter().all(|x| x.get("filler").is_none()));
    }

    #[test]
    fn document_reports_the_alignment_method() {
        let v = document(&raw("id"), "id", "m", 2.5, 1, None, &Alignment::whisper(3, "pull it"));
        assert_eq!((v["alignment"].as_str(), v["timing"]["words"].as_str()), (Some("whisper"), Some("approx")));
        assert_eq!(v["alignment_detail"]["note"], "pull it");
        let ctc = Alignment {
            method: "ctc",
            model: Some("align-id"),
            note: None,
            aligned_words: 2,
            total_words: 3,
            measured: vec![true, true, false],
        };
        let v = document(&raw("id"), "id", "m", 2.5, 1, None, &ctc);
        assert_eq!((v["alignment"].as_str(), v["timing"]["segments"].as_str()), (Some("ctc"), Some("ctc")));
        let t: Vec<&str> = v["words"].as_array().unwrap().iter().map(|w| w["timing"].as_str().unwrap()).collect();
        assert_eq!(t, ["ctc", "ctc", "approx"]);
        assert_eq!(v["alignment_detail"]["aligned_words"], 2);
        assert!(!text(&v).contains("note:"));
    }

    #[test]
    fn captions_and_text() {
        let s = raw("id").segments;
        assert_eq!(srt(&s), "1\n00:00:00,000 --> 00:00:02,500\nEee, jadi kita mulai.\n\n");
        assert!(vtt(&s).starts_with("WEBVTT\n\n00:00:00.000 --> 00:00:02.500\n"));
        assert_eq!(stamp(3723.5, '.'), "01:02:03.500");
        let v = document(&raw("id"), "id", "m", 2.5, 1, None, &Alignment::whisper(3, "install it"));
        assert_eq!(text(&v), "[00:00:00.000 --> 00:00:02.500] Eee, jadi kita mulai.\nnote: install it\n");
    }

    #[test]
    fn resample_keeps_length_and_a_tone() {
        // 1 s of a 1 kHz tone, stereo 48 kHz
        let n = RATE as usize;
        let st: Vec<f32> = (0..n)
            .flat_map(|i| {
                let x = (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / RATE as f64).sin() as f32 * 0.5;
                [x, x]
            })
            .collect();
        let o = to_16k_mono(&st);
        assert_eq!(o.len(), WHISPER_RATE);
        let mid = &o[4000..12000];
        let peak = mid.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((0.47..0.53).contains(&peak), "{peak}");
        // a 12 kHz tone (above the new Nyquist) is removed
        let hi: Vec<f32> = (0..n)
            .flat_map(|i| {
                let x = (2.0 * std::f64::consts::PI * 12000.0 * i as f64 / RATE as f64).sin() as f32 * 0.5;
                [x, x]
            })
            .collect();
        let peak = to_16k_mono(&hi)[4000..12000].iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!(peak < 0.02, "{peak}");
    }

    #[test]
    fn bad_arguments_have_a_stable_code() {
        let base = TranscribeArgs {
            file: "x.wav".into(),
            model: "turbo-q8".into(),
            language: "id".into(),
            threads: None,
            no_align: false,
            json: false,
            out: None,
            srt: None,
            vtt: None,
        };
        assert!(validate(&base).is_ok());
        for bad in [TranscribeArgs { language: "Indonesian".into(), ..base.clone() }, TranscribeArgs { threads: Some(0), ..base }] {
            assert!(validate(&bad).unwrap_err().to_string().starts_with("E_TRANSCRIBE_ARGS"));
        }
    }

    #[test]
    fn capability_reports_compiled_state() {
        let c = capability();
        assert_eq!(c["schema"], SCHEMA);
        assert_eq!(c["compiled"], compiled());
        if !compiled() {
            assert_eq!(c["supported"], false);
        }
    }

    /// Needs the engine and an installed model: `MOSIO_TEST_AUDIO=clip.wav cargo test --features transcribe -- --ignored`.
    #[test]
    #[ignore = "needs the transcribe feature, an installed model and MOSIO_TEST_AUDIO"]
    fn whisper_transcribes_a_clip() {
        let file = std::env::var("MOSIO_TEST_AUDIO").expect("MOSIO_TEST_AUDIO");
        let a = TranscribeArgs {
            file: file.into(),
            model: std::env::var("MOSIO_TEST_MODEL").unwrap_or_else(|_| crate::models::DEFAULT_MODEL.into()),
            language: "id".into(),
            threads: None,
            no_align: false,
            json: true,
            out: None,
            srt: None,
            vtt: None,
        };
        let v = run(&a, None).unwrap();
        println!("{}", serde_json::to_string_pretty(&v).unwrap());
        assert!(!v["segments"].as_array().unwrap().is_empty());
    }
}
