//! Word alignment for `mosio media transcribe`: a CTC forced aligner that replaces Whisper's coarse word times.
//!
//! Whisper's token times are typically about half a second off. A character-level CTC acoustic model (wav2vec2,
//! ONNX, run in the helper process `mosio __ctc`) tells, frame by frame (20 ms), how likely each character is. Given
//! the words Whisper already transcribed, the best monotonic path through those frames (Viterbi over the CTC trellis)
//! places every word on the audio. The audio is aligned one Whisper segment at a time, with a little padding, so
//! memory stays bounded and a wrong segment cannot disturb the others.
//!
//! The aligner is optional: with no model for the language, no model installed, or no runtime, the words keep
//! Whisper's times and the document says so (`"alignment": "whisper"`). Nothing here downloads anything; the model
//! and the runtime come from `mosio models pull`.

use crate::transcript::{Raw, Segment, Word};
use anyhow::{Context, Result, bail};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

/// An aligner model: which language it serves and how its output classes map to characters.
pub struct Spec {
    /// the id in the model catalogue (`mosio models list`)
    pub model: &'static str,
    pub language: &'static str,
    /// the character of every class from index 0; `|` is the word delimiter
    pub vocab: &'static str,
    /// number of output classes (the characters, then unknown and blank)
    pub classes: usize,
    pub blank: usize,
}

pub const SPECS: &[Spec] = &[Spec { model: "align-id", language: "id", vocab: "mhreza|kgsxlfbvncdpotywiju", classes: 28, blank: 27 }];

pub fn spec_for_language(lang: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.language == lang)
}

/// Longest audio window sent to the model (seconds); a longer segment is left on Whisper's times.
const MAX_WINDOW_S: f64 = 40.0;
/// Audio added before and after a segment, to absorb Whisper's edge error.
const PAD_S: f64 = 0.5;
const RATE: f64 = 16_000.0;
const NEG: f32 = -1e30;

impl Spec {
    fn delim(&self) -> Option<usize> {
        self.vocab.chars().position(|c| c == '|')
    }

    /// Class ids of the characters of a word that the model knows (case folded; digits, punctuation and unknown letters
    /// are dropped).
    pub fn tokens(&self, word: &str) -> Vec<usize> {
        word.chars().flat_map(char::to_lowercase).filter(|&c| c != '|').filter_map(|c| self.vocab.chars().position(|v| v == c)).collect()
    }
}

// ---------------------------------------------------------------- CTC trellis

/// Log-softmax of every row of a `[frames, classes]` matrix, in place.
pub fn log_softmax(logits: &mut [f32], classes: usize) {
    for row in logits.chunks_exact_mut(classes) {
        let m = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let lse = m + row.iter().map(|x| (x - m).exp()).sum::<f32>().ln();
        row.iter_mut().for_each(|x| *x -= lse);
    }
}

/// Zero mean, unit variance, as the model was trained.
pub fn normalise(x: &[f32]) -> Vec<f32> {
    let n = x.len().max(1) as f32;
    let mean = x.iter().sum::<f32>() / n;
    let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n;
    let inv = 1.0 / (var + 1e-7).sqrt();
    x.iter().map(|v| (v - mean) * inv).collect()
}

/// The best CTC path of `tokens` through `[frames, classes]` log-probabilities. Returns, per token, the first and last
/// frame at which the path is on that token, or `None` when the audio is too short for the text.
pub fn viterbi(lp: &[f32], classes: usize, tokens: &[usize], blank: usize) -> Option<Vec<(usize, usize)>> {
    let t_len = lp.len() / classes;
    let l = tokens.len();
    if l == 0 {
        return Some(Vec::new());
    }
    if t_len == 0 || tokens.iter().any(|&t| t >= classes) {
        return None;
    }
    let s_len = 2 * l + 1;
    let ext = |s: usize| if s.is_multiple_of(2) { blank } else { tokens[s / 2] };
    // a token state may be entered from two states back when that is a different token (the blank between is skipped)
    let can_skip = |s: usize| s >= 3 && !s.is_multiple_of(2) && ext(s) != ext(s - 2);
    let mut prev = vec![NEG; s_len];
    let mut cur = vec![NEG; s_len];
    let mut back = vec![0u8; t_len * s_len];
    prev[0] = lp[blank];
    prev[1] = lp[tokens[0]];
    for t in 1..t_len {
        let row = &lp[t * classes..(t + 1) * classes];
        for s in 0..s_len {
            let mut best = (prev[s], 0u8);
            if s >= 1 && prev[s - 1] > best.0 {
                best = (prev[s - 1], 1);
            }
            if can_skip(s) && prev[s - 2] > best.0 {
                best = (prev[s - 2], 2);
            }
            cur[s] = if best.0 <= NEG { NEG } else { best.0 + row[ext(s)] };
            back[t * s_len + s] = best.1;
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let end = if prev[s_len - 1] >= prev[s_len - 2] { s_len - 1 } else { s_len - 2 };
    if prev[end] <= NEG {
        return None;
    }
    // walk back from the end; going backwards, the first visit of a token state is its last frame
    let (mut first, mut last) = (vec![usize::MAX; l], vec![usize::MAX; l]);
    let mut s = end;
    for t in (0..t_len).rev() {
        if !s.is_multiple_of(2) {
            let i = s / 2;
            first[i] = t;
            if last[i] == usize::MAX {
                last[i] = t;
            }
        }
        s -= usize::from(back[t * s_len + s]);
    }
    Some(first.into_iter().zip(last).collect())
}

// ---------------------------------------------------------------- word placement

/// Where the model's logits come from; the helper process in production, a fake in tests.
pub trait Emitter {
    /// `(logits, frames, classes)` for 16 kHz mono audio that is already normalised.
    fn logits(&mut self, pcm: &[f32]) -> Result<(Vec<f32>, usize, usize)>;
}

/// Contiguous word index ranges, one per segment: a word belongs to the last segment that starts at or before it.
pub fn partition(segments: &[Segment], words: &[Word]) -> Vec<std::ops::Range<usize>> {
    let mut out = vec![0..0; segments.len()];
    let mut j = 0;
    for (i, w) in words.iter().enumerate() {
        while j + 1 < segments.len() && w.start_s >= segments[j + 1].start_s - 1e-6 {
            j += 1;
        }
        if segments.is_empty() {
            break;
        }
        if out[j].is_empty() {
            out[j] = i..i;
        }
        out[j].end = i + 1;
    }
    out
}

#[derive(Debug, Default, PartialEq)]
pub struct Stats {
    pub aligned: usize,
    pub total: usize,
}

/// Replace the word times of `raw` with measured ones, segment by segment; returns which words were measured. Words that
/// cannot be aligned (digits, symbols, a segment the model could not fit) keep Whisper's time, kept in order.
pub fn align_raw(spec: &Spec, raw: &mut Raw, pcm: &[f32], em: &mut dyn Emitter) -> Result<(Vec<bool>, Stats)> {
    let delim = spec.delim();
    let ranges = partition(&raw.segments, &raw.words);
    let mut measured = vec![false; raw.words.len()];
    let dur_s = pcm.len() as f64 / RATE;
    for (seg, range) in raw.segments.iter().zip(&ranges) {
        if range.is_empty() {
            continue;
        }
        let (w0, w1) = ((seg.start_s - PAD_S).max(0.0), (seg.end_s + PAD_S).min(dur_s));
        if w1 - w0 < 0.1 || w1 - w0 > MAX_WINDOW_S {
            continue;
        }
        let audio = normalise(&pcm[(w0 * RATE) as usize..((w1 * RATE) as usize).min(pcm.len())]);
        // tokens of the segment, with the span of each word in them
        let (mut tokens, mut spans) = (Vec::new(), Vec::new());
        for i in range.clone() {
            let tk = spec.tokens(&raw.words[i].text);
            if tk.is_empty() {
                continue;
            }
            if let (Some(d), false) = (delim, tokens.is_empty()) {
                tokens.push(d);
            }
            spans.push((i, tokens.len(), tokens.len() + tk.len()));
            tokens.extend(tk);
        }
        if tokens.is_empty() {
            continue;
        }
        let (mut logits, frames, classes) = em.logits(&audio)?;
        if classes != spec.classes || logits.len() != frames * classes {
            bail!("E_ALIGN_INFER: the model has {classes} classes, {} were expected", spec.classes);
        }
        log_softmax(&mut logits, classes);
        let Some(path) = viterbi(&logits, classes, &tokens, spec.blank) else { continue };
        let stride = (audio.len() as f64 / RATE) / frames as f64;
        for (i, a, b) in spans {
            let (start, end) = (w0 + path[a].0 as f64 * stride, w0 + (path[b - 1].1 + 1) as f64 * stride);
            raw.words[i].start_s = start;
            raw.words[i].end_s = end;
            measured[i] = true;
        }
    }
    order_words(&mut raw.words, &measured);
    snap_segments(&mut raw.segments, &ranges, &raw.words, &measured);
    let stats = Stats { aligned: measured.iter().filter(|m| **m).count(), total: raw.words.len() };
    Ok((measured, stats))
}

/// Keep unmeasured words between their measured neighbours and every word ordered.
fn order_words(words: &mut [Word], measured: &[bool]) {
    let (mut prev_start, mut prev_end) = (0.0f64, 0.0f64);
    for i in 0..words.len() {
        let next_start = (i + 1..words.len()).find(|&j| measured[j]).map(|j| words[j].start_s);
        let w = &mut words[i];
        if !measured[i] {
            w.start_s = w.start_s.max(prev_end);
            if let Some(n) = next_start {
                w.start_s = w.start_s.min(n);
                w.end_s = w.end_s.min(n);
            }
        }
        w.start_s = w.start_s.max(prev_start);
        w.end_s = w.end_s.max(w.start_s);
        (prev_start, prev_end) = (w.start_s, w.end_s);
    }
}

/// Captions follow the measured words: a segment that has measured words starts at its first word and ends at its last.
fn snap_segments(segments: &mut [Segment], ranges: &[std::ops::Range<usize>], words: &[Word], measured: &[bool]) {
    for (seg, r) in segments.iter_mut().zip(ranges) {
        if r.is_empty() || !measured[r.clone()].iter().any(|m| *m) {
            continue;
        }
        seg.start_s = words[r.start].start_s;
        seg.end_s = words[r.end - 1].end_s.max(seg.start_s);
    }
    for i in 0..segments.len().saturating_sub(1) {
        let next = segments[i + 1].start_s;
        if segments[i].end_s > next {
            segments[i].end_s = next.max(segments[i].start_s);
        }
    }
}

// ---------------------------------------------------------------- the engine (helper process)

pub struct Engine {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl Engine {
    pub fn spawn(lib: &Path, lib_sha256: &str, model: &Path, threads: usize) -> Result<Engine> {
        // the test binary is not `mosio`, so the real-model test names the built executable
        #[cfg(test)]
        let exe = std::env::var_os("MOSIO_TEST_EXE").map(std::path::PathBuf::from);
        #[cfg(not(test))]
        let exe = None;
        let exe = match exe {
            Some(e) => e,
            None => std::env::current_exe().context("E_ALIGN_INFER: cannot locate the running mosio executable")?,
        };
        let mut cmd = Command::new(exe);
        cmd.arg("__ctc").arg("--lib").arg(lib).args(["--lib-sha256", lib_sha256]).arg("--model").arg(model);
        cmd.args(["--threads", &threads.to_string()]);
        crate::lifecycle::harden(&mut cmd);
        // Linux only: macOS does not enforce RLIMIT_AS; Windows has no address-space limit per child yet (a job memory
        // limit is the planned equivalent)
        #[cfg(target_os = "linux")]
        // SAFETY: setrlimit is async-signal-safe.
        unsafe {
            use std::os::unix::process::CommandExt;
            cmd.pre_exec(|| {
                let lim = libc::rlimit { rlim_cur: 12 << 30, rlim_max: 12 << 30 };
                if libc::setrlimit(libc::RLIMIT_AS, &lim) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("E_ALIGN_INFER: spawning mosio __ctc")?;
        let (stdin, stdout) = (child.stdin.take().context("stdin")?, child.stdout.take().context("stdout")?);
        Ok(Engine { child, stdin, stdout })
    }

    fn failure(&mut self, what: &str, e: &std::io::Error) -> anyhow::Error {
        let _ = self.child.kill();
        let mut err = String::new();
        if let Some(mut s) = self.child.stderr.take() {
            let _ = s.read_to_string(&mut err);
        }
        let _ = self.child.wait();
        let err = err.trim();
        if err.starts_with("E_") {
            anyhow::anyhow!("{err}")
        } else {
            anyhow::anyhow!("E_ALIGN_INFER: {what}: {e}{}", if err.is_empty() { String::new() } else { format!(" ({err})") })
        }
    }
}

impl Emitter for Engine {
    fn logits(&mut self, pcm: &[f32]) -> Result<(Vec<f32>, usize, usize)> {
        let mut req = Vec::with_capacity(4 + pcm.len() * 4);
        req.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        pcm.iter().for_each(|x| req.extend_from_slice(&x.to_le_bytes()));
        if let Err(e) = self.stdin.write_all(&req).and_then(|()| self.stdin.flush()) {
            return Err(self.failure("sending audio", &e));
        }
        let mut head = [0u8; 8];
        if let Err(e) = self.stdout.read_exact(&mut head) {
            return Err(self.failure("the helper stopped", &e));
        }
        let (t, c) = (
            u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize,
            u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize,
        );
        if t == 0 || c == 0 || t.saturating_mul(c) > 1 << 28 {
            bail!("E_ALIGN_INFER: the helper returned an unusable shape {t}x{c}");
        }
        let mut bytes = vec![0u8; t * c * 4];
        if let Err(e) = self.stdout.read_exact(&mut bytes) {
            return Err(self.failure("the helper stopped", &e));
        }
        Ok((bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect(), t, c))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------------------------------------------------------------- entry point

/// What happened to the word times, for the document.
#[derive(Debug, Clone, PartialEq)]
pub struct Alignment {
    /// `"ctc"` when at least one word got a measured time, else `"whisper"`
    pub method: &'static str,
    pub model: Option<&'static str>,
    /// why the aligner did not run, and what to do about it
    pub note: Option<String>,
    pub aligned_words: usize,
    pub total_words: usize,
    /// per word: measured by the aligner
    pub measured: Vec<bool>,
}

impl Alignment {
    pub fn whisper(words: usize, note: impl Into<String>) -> Alignment {
        Alignment {
            method: "whisper",
            model: None,
            note: Some(note.into()),
            aligned_words: 0,
            total_words: words,
            measured: vec![false; words],
        }
    }
}

/// Align `raw`'s words in place when an aligner for its language is installed; otherwise leave them and say why.
pub fn align_words(raw: &mut Raw, pcm: &[f32], threads: usize, lock: Option<&Path>, enabled: bool) -> Alignment {
    align_in(raw, pcm, threads, lock, enabled, crate::models::models_dir())
}

fn align_in(raw: &mut Raw, pcm: &[f32], threads: usize, lock: Option<&Path>, enabled: bool, dir: Result<std::path::PathBuf>) -> Alignment {
    let n = raw.words.len();
    if !enabled {
        return Alignment::whisper(n, "word alignment was turned off with --no-align");
    }
    let Some(spec) = spec_for_language(&raw.language) else {
        return Alignment::whisper(n, format!("no aligner model for language {:?}; word times are Whisper's", raw.language));
    };
    if n == 0 {
        return Alignment::whisper(0, "no words to align");
    }
    let hint = format!("run `mosio models pull {}` once to get word times accurate to about 20 ms", spec.model);
    let Ok(dir) = dir else { return Alignment::whisper(n, hint) };
    let Ok(m) = crate::models::find(spec.model) else { return Alignment::whisper(n, hint) };
    if !crate::models::is_installed(&dir, m) {
        return Alignment::whisper(n, format!("aligner model {} is not installed; {hint}", spec.model));
    }
    let engine = || -> Result<Engine> {
        let lock = lock.context("E_ALIGN_RUNTIME: no toolchain.lock.json found, so the ONNX Runtime library cannot be located")?;
        let (lib, sha) = crate::models::runtime_for_aligner(lock, false)?;
        Engine::spawn(&lib, &sha, &crate::models::path_of(&dir, m), threads)
    };
    let mut eng = match engine() {
        Ok(e) => e,
        Err(e) => return Alignment::whisper(n, format!("the aligner could not start ({e:#}); {hint}")),
    };
    let backup = raw.clone();
    match align_raw(spec, raw, pcm, &mut eng) {
        Ok((measured, stats)) if stats.aligned > 0 => Alignment {
            method: "ctc",
            model: Some(spec.model),
            note: None,
            aligned_words: stats.aligned,
            total_words: stats.total,
            measured,
        },
        Ok(_) => {
            *raw = backup;
            Alignment::whisper(n, "the aligner could not place any word; word times are Whisper's")
        }
        Err(e) => {
            *raw = backup;
            Alignment::whisper(n, format!("the aligner failed ({e:#}); word times are Whisper's"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: usize = 5; // classes of the synthetic model: 0 'a', 1 'b', 2 '|', 3 unknown, 4 blank
    const BLANK: usize = 4;

    /// Emissions where `frames[t]` is the class that is nearly certain at frame t.
    fn emissions(frames: &[usize]) -> Vec<f32> {
        let mut lp = Vec::new();
        for &c in frames {
            let mut row = vec![-9.0f32; C];
            row[c] = -0.01;
            lp.extend(row);
        }
        lp
    }

    #[test]
    fn viterbi_finds_the_frames_of_each_token() {
        // . a a . b . . a  -> tokens a b a
        let lp = emissions(&[4, 0, 0, 4, 1, 4, 4, 0]);
        let spans = viterbi(&lp, C, &[0, 1, 0], BLANK).unwrap();
        assert_eq!(spans, vec![(1, 2), (4, 4), (7, 7)]);
    }

    #[test]
    fn repeated_tokens_need_a_blank_between_them() {
        // "a a": a . a
        let ok = emissions(&[0, 4, 0]);
        assert_eq!(viterbi(&ok, C, &[0, 0], BLANK).unwrap(), vec![(0, 0), (2, 2)]);
        // two frames cannot hold two equal tokens (it needs the blank between them)
        let no = emissions(&[0, 0]);
        assert!(viterbi(&no, C, &[0, 0], BLANK).is_none());
        // different tokens may touch without a blank
        let touch = emissions(&[0, 1]);
        assert_eq!(viterbi(&touch, C, &[0, 1], BLANK).unwrap(), vec![(0, 0), (1, 1)]);
    }

    #[test]
    fn too_short_audio_and_bad_tokens_are_refused() {
        assert!(viterbi(&emissions(&[0, 1]), C, &[0, 1, 0], BLANK).is_none());
        assert!(viterbi(&emissions(&[0, 1]), C, &[9], BLANK).is_none());
        assert_eq!(viterbi(&emissions(&[0]), C, &[], BLANK), Some(vec![]));
    }

    #[test]
    fn viterbi_prefers_the_louder_path_when_the_audio_is_slack() {
        // 'b' is loud at frames 6..8 only; with leading and trailing blanks the word must sit there
        let mut frames = vec![4usize; 10];
        frames[6] = 1;
        frames[7] = 1;
        let spans = viterbi(&emissions(&frames), C, &[1], BLANK).unwrap();
        assert_eq!(spans, vec![(6, 7)]);
    }

    #[test]
    fn log_softmax_rows_sum_to_one_and_keep_order() {
        let mut x = vec![1.0, 2.0, 3.0, 0.0, 0.0, 0.0];
        log_softmax(&mut x, 3);
        for row in x.chunks(3) {
            assert!((row.iter().map(|v| v.exp()).sum::<f32>() - 1.0).abs() < 1e-5);
        }
        assert!(x[2] > x[1] && x[1] > x[0]);
        assert!((x[3] - x[4]).abs() < 1e-6);
    }

    #[test]
    fn normalise_gives_zero_mean_unit_variance() {
        let y = normalise(&[1.0, 2.0, 3.0, 4.0]);
        assert!(y.iter().sum::<f32>().abs() < 1e-5);
        assert!((y.iter().map(|v| v * v).sum::<f32>() / 4.0 - 1.0).abs() < 1e-3);
        assert!(normalise(&[0.5; 8]).iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn indonesian_tokens_fold_case_and_drop_unknown_characters() {
        let s = spec_for_language("id").unwrap();
        assert_eq!(s.tokens("Aku,"), vec![5, 7, 25]);
        assert_eq!(s.tokens("2024"), Vec::<usize>::new());
        assert_eq!(s.tokens("ber-main"), s.tokens("bermain"));
        assert_eq!(s.delim(), Some(6));
        assert_eq!(s.vocab.chars().count() + 2, s.classes);
        assert!(spec_for_language("en").is_none());
    }

    fn w(t: &str, a: f64, b: f64) -> Word {
        Word { start_s: a, end_s: b, text: t.into() }
    }
    fn seg(a: f64, b: f64) -> Segment {
        Segment { start_s: a, end_s: b, text: String::new() }
    }

    #[test]
    fn words_are_partitioned_by_segment_start() {
        let segs = [seg(0.0, 2.0), seg(2.0, 4.0), seg(6.0, 7.0)];
        let words = [w("a", 0.1, 0.3), w("b", 1.0, 1.5), w("c", 2.0, 2.5), w("d", 6.0, 6.5)];
        assert_eq!(partition(&segs, &words), vec![0..2, 2..3, 3..4]);
        assert_eq!(partition(&[], &words), Vec::<std::ops::Range<usize>>::new());
        assert_eq!(partition(&segs, &[]), vec![0..0, 0..0, 0..0]);
    }

    /// A fake model for the 28-class Indonesian layout: speaks the given characters at the given frames (20 ms each).
    struct Fake {
        script: Vec<(usize, char)>,
        frames: usize,
    }
    impl Emitter for Fake {
        fn logits(&mut self, pcm: &[f32]) -> Result<(Vec<f32>, usize, usize)> {
            let spec = spec_for_language("id").unwrap();
            assert!(pcm.len() >= self.frames * 320, "the window must cover the script");
            let mut l = vec![-9.0f32; self.frames * 28];
            for t in 0..self.frames {
                l[t * 28 + 27] = 0.0;
            }
            for &(t, c) in &self.script {
                let i = spec.vocab.chars().position(|v| v == c).unwrap();
                l[t * 28 + 27] = -9.0;
                l[t * 28 + i] = 0.0;
            }
            Ok((l, self.frames, 28))
        }
    }

    #[test]
    fn words_get_measured_times_and_segments_snap_to_them() {
        let spec = spec_for_language("id").unwrap();
        // 3 s of audio; the segment is 0.0..3.0 (Whisper's guess), the words really sit at 1.0 s and 1.5 s
        let mut raw = Raw {
            language: "id".into(),
            segments: vec![seg(0.0, 3.0)],
            words: vec![w("ya", 0.2, 0.6), w("ok", 0.8, 1.2), w("2024", 1.4, 2.0)],
        };
        let pcm = vec![0.1f32; 3 * 16_000];
        // window = 0..3.0 s (padding clamps), 150 frames of 20 ms. y@50 a@52 | @56 o@75 k@77
        let mut fake = Fake { script: vec![(50, 'y'), (52, 'a'), (56, '|'), (75, 'o'), (77, 'k')], frames: 150 };
        let (measured, st) = align_raw(spec, &mut raw, &pcm, &mut fake).unwrap();
        assert_eq!(measured, vec![true, true, false]);
        assert_eq!(st, Stats { aligned: 2, total: 3 });
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
        assert!(near(raw.words[0].start_s, 1.0) && near(raw.words[0].end_s, 1.06), "{:?}", raw.words[0]);
        assert!(near(raw.words[1].start_s, 1.5) && near(raw.words[1].end_s, 1.56), "{:?}", raw.words[1]);
        // the unalignable word keeps a Whisper time, kept after the previous word
        assert!(raw.words[2].start_s >= raw.words[1].end_s && raw.words[2].end_s >= raw.words[2].start_s);
        // the segment now spans its words
        assert!(near(raw.segments[0].start_s, 1.0), "{:?}", raw.segments[0]);
        assert!(raw.segments[0].end_s >= 1.56);
    }

    #[test]
    fn a_model_with_the_wrong_class_count_is_an_error() {
        struct Bad;
        impl Emitter for Bad {
            fn logits(&mut self, _: &[f32]) -> Result<(Vec<f32>, usize, usize)> {
                Ok((vec![0.0; 40], 10, 4))
            }
        }
        let mut raw = Raw { language: "id".into(), segments: vec![seg(0.0, 1.0)], words: vec![w("ya", 0.1, 0.5)] };
        let e = align_raw(spec_for_language("id").unwrap(), &mut raw, &vec![0.1; 16_000], &mut Bad).unwrap_err();
        assert!(e.to_string().starts_with("E_ALIGN_INFER"), "{e}");
    }

    #[test]
    fn unalignable_and_oversized_segments_keep_whisper_times() {
        struct Never;
        impl Emitter for Never {
            fn logits(&mut self, _: &[f32]) -> Result<(Vec<f32>, usize, usize)> {
                panic!("must not run");
            }
        }
        let spec = spec_for_language("id").unwrap();
        // only digits: no tokens; and a segment longer than the window limit
        let mut raw = Raw {
            language: "id".into(),
            segments: vec![seg(0.0, 1.0), seg(2.0, 60.0)],
            words: vec![w("123", 0.1, 0.5), w("halo", 2.1, 2.5)],
        };
        let before = raw.clone();
        let (m, st) = align_raw(spec, &mut raw, &vec![0.1; 16_000 * 61], &mut Never).unwrap();
        assert_eq!((m, st.aligned), (vec![false, false], 0));
        assert_eq!(raw.words, before.words);
        assert_eq!(raw.segments, before.segments);
    }

    #[test]
    fn fallbacks_say_why() {
        let mut raw = Raw { language: "en".into(), segments: vec![seg(0.0, 1.0)], words: vec![w("hello", 0.1, 0.5)] };
        let a = align_words(&mut raw, &[0.0; 16_000], 1, None, true);
        assert_eq!((a.method, a.aligned_words, a.total_words), ("whisper", 0, 1));
        assert!(a.note.unwrap().contains("no aligner model for language"));
        let a = align_words(&mut raw, &[0.0; 16_000], 1, None, false);
        assert!(a.note.unwrap().contains("--no-align"));
        let mut id = Raw { language: "id".into(), ..raw };
        // no model directory entry for the aligner in a fresh models dir
        let d = tempfile::tempdir().unwrap();
        let a = align_in(&mut id, &[0.0; 16_000], 1, None, true, Ok(d.path().to_path_buf()));
        assert_eq!(a.method, "whisper");
        assert!(a.note.unwrap().contains("mosio models pull align-id"));
    }

    /// Runs the real model: `MOSIO_TEST_EXE=target/release/mosio MOSIO_TEST_AUDIO=clip.wav MOSIO_TEST_TEXT="kata kata" cargo test -- --ignored`.
    /// Needs the aligner installed (`mosio models pull align-id`), `MOSIO_LOCK` or a lock next to the binary.
    #[test]
    #[ignore = "needs the aligner model, the ONNX Runtime library, ffmpeg and MOSIO_TEST_AUDIO + MOSIO_TEST_TEXT"]
    fn the_real_model_places_words_on_a_clip() {
        let file = std::env::var("MOSIO_TEST_AUDIO").expect("MOSIO_TEST_AUDIO");
        let text = std::env::var("MOSIO_TEST_TEXT").expect("MOSIO_TEST_TEXT");
        let lock = crate::doctor::find_lock(None).expect("toolchain.lock.json");
        let (pcm, duration, _) = crate::transcript::decode_16k_for_tests(Path::new(&file)).unwrap();
        let words: Vec<Word> = text.split_whitespace().map(|t| w(t, 0.0, 0.1)).collect();
        // one segment over the whole clip with evenly spread (wrong) word times
        let n = words.len() as f64;
        let words: Vec<Word> =
            words.into_iter().enumerate().map(|(i, x)| w(&x.text, duration * i as f64 / n, duration * (i as f64 + 1.0) / n)).collect();
        let mut raw = Raw { language: "id".into(), segments: vec![seg(0.0, duration)], words };
        let a = align_words(&mut raw, &pcm, 4, Some(&lock), true);
        println!("{a:?}");
        for x in &raw.words {
            println!("{:.3} {:.3} {}", x.start_s, x.end_s, x.text);
        }
        assert_eq!(a.method, "ctc", "{:?}", a.note);
        assert!(a.aligned_words > 0);
        assert!(raw.words.windows(2).all(|p| p[0].start_s <= p[1].start_s));
    }
}
