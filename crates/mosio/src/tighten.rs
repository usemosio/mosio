//! `mosio media tighten`: a cut plan for a talking-head recording, made from its word timings.
//!
//! Input: word timings (a `mosio.transcript/1` document, a `{"words": [...]}` caption list, or a Deepgram-style
//! `results.channels[0].alternatives[0].words` response). Output (`mosio.tighten/1`): the clips that keep the
//! speech, laid end to end on the project's frame grid (only project clip fields, ready to paste into a video
//! track; per-clip word indexes and edge margins are in `segments`), the words retimed onto that timeline (ready for the
//! `word-highlight` caption preset), what was dropped and why, and the joins a person should listen to.
//!
//! Rules, in order:
//! 1. Drop hesitation fillers ("uh", "um", "eee", "anu", or a word flagged `filler: "yes"`), the first of a word
//!    said twice in a row ("is is"), the first of a two-word phrase said twice ("and I'm and I'm"), and the words
//!    the caller names with `--drop-index` (a false start, an aside).
//! 2. Kept words form runs. A dropped word or a pause longer than `max_pause` ends a run.
//! 3. A run becomes a clip from its first word's start minus `pad` to its last word's end plus `pad`, never past the
//!    middle of the gap to the neighbouring word, so a cut edge always sits between two words.
//! 4. Each clip starts on a project frame of the source (`source_in` = whole frames / fps, an exact rational) and
//!    lasts whole frames; clips follow each other with no gap.
//! 5. Kept words move with their clip. Punctuation the dropped words leave behind is tidied: "I, uh, think" reads
//!    "I think", and a sentence that began with the dropped word starts with a capital.
//!
//! Deterministic: no clock, no model, the same input and options always give the same JSON.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::Path;

pub const SCHEMA: &str = "mosio.tighten/1";
const FILLERS: &[&str] = &["uh", "uhm", "um", "umm", "erm", "er", "ah", "hmm", "mm", "mhm", "eh", "ehm", "eee", "emm", "em", "anu"];
/// Words people say twice on purpose.
const DOUBLES: &[&str] = &["very", "really", "so", "no", "yes", "bye", "ha", "had", "that", "sama", "hati", "pelan"];
/// A cut edge closer than this to a word may clip it: listed for a person to hear.
const TIGHT_EDGE_S: f64 = 0.04;

#[derive(Debug, Clone)]
pub struct Opts {
    pub fps: u32,
    pub max_pause: f64,
    pub pad: f64,
    pub drop_fillers: bool,
    pub drop_repeats: bool,
    pub drop_index: Vec<usize>,
    pub from: Option<f64>,
    pub to: Option<f64>,
    pub max_s: Option<f64>,
    pub src: Option<String>,
    pub min_frames: u64,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            fps: 30,
            max_pause: 0.45,
            pad: 0.08,
            drop_fillers: true,
            drop_repeats: true,
            drop_index: Vec::new(),
            from: None,
            to: None,
            max_s: None,
            src: None,
            min_frames: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub filler: bool,
}

/// Words from any of the accepted shapes, in time order.
pub fn parse_words(v: &Value) -> Result<Vec<Word>> {
    let list = v
        .get("words")
        .or_else(|| v.pointer("/results/channels/0/alternatives/0/words"))
        .and_then(Value::as_array)
        .context("E_TIGHTEN_WORDS: no word list (expected `words`, or Deepgram `results.channels[0].alternatives[0].words`)")?;
    let num = |w: &Value, keys: &[&str]| keys.iter().find_map(|k| w.get(*k).and_then(Value::as_f64));
    let mut out = Vec::with_capacity(list.len());
    for (i, w) in list.iter().enumerate() {
        let text = ["punctuated_word", "text", "word"]
            .iter()
            .find_map(|k| w.get(*k).and_then(Value::as_str))
            .with_context(|| format!("E_TIGHTEN_WORDS: word {i} has no text"))?
            .trim()
            .to_string();
        let (Some(start), Some(end)) = (num(w, &["start", "start_s"]), num(w, &["end", "end_s"])) else {
            bail!("E_TIGHTEN_WORDS: word {i} ({text}) has no start and end");
        };
        ensure!(
            start.is_finite() && end.is_finite() && start >= 0.0 && end >= start,
            "E_TIGHTEN_WORDS: word {i} ({text}) has times {start}..{end}"
        );
        if let Some(prev) = out.last().map(|p: &Word| p.start) {
            ensure!(start + 1e-6 >= prev, "E_TIGHTEN_WORDS: words are not in time order at word {i} ({text})");
        }
        let filler = match w.get("filler") {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => s == "yes",
            _ => false,
        };
        if !text.is_empty() {
            out.push(Word { text, start, end, filler });
        }
    }
    ensure!(!out.is_empty(), "E_TIGHTEN_WORDS: the word list is empty");
    Ok(out)
}

fn norm(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric() || *c == '\'').flat_map(char::to_lowercase).collect()
}

fn ends_sentence(t: &str) -> bool {
    t.ends_with(['.', '!', '?', '…'])
}

/// Why each word is dropped (`None` = kept).
fn mark_drops(words: &[Word], o: &Opts) -> Vec<Option<&'static str>> {
    let n = words.len();
    let k: Vec<String> = words.iter().map(|w| norm(&w.text)).collect();
    let mut why: Vec<Option<&'static str>> = vec![None; n];
    for i in 0..n {
        let outside = o.from.is_some_and(|f| words[i].start < f) || o.to.is_some_and(|t| words[i].end > t);
        if outside {
            why[i] = Some("range");
        } else if o.drop_fillers && (words[i].filler || FILLERS.contains(&k[i].as_str())) {
            why[i] = Some("filler");
        }
    }
    if o.drop_repeats {
        for i in 0..n.saturating_sub(1) {
            if why[i].is_none() && !k[i].is_empty() && k[i] == k[i + 1] && !DOUBLES.contains(&k[i].as_str()) {
                why[i] = Some("repeat");
            }
        }
        for i in 0..n.saturating_sub(3) {
            if !k[i].is_empty() && (k[i] == k[i + 2] && k[i + 1] == k[i + 3]) && why[i..i + 2].iter().all(Option::is_none) {
                why[i] = Some("repeat");
                why[i + 1] = Some("repeat");
            }
        }
    }
    for &i in &o.drop_index {
        if i < n && why[i].is_none() {
            why[i] = Some("asked");
        }
    }
    why
}

/// The cut plan as `mosio.tighten/1` JSON.
pub fn plan(words: &[Word], o: &Opts) -> Result<Value> {
    ensure!((1..=240).contains(&o.fps), "E_TIGHTEN_ARGS: --fps must be 1..=240");
    ensure!(o.pad.is_finite() && (0.0..=1.0).contains(&o.pad), "E_TIGHTEN_ARGS: --pad must be 0..=1 s");
    ensure!(
        o.max_pause.is_finite() && o.max_pause > 2.0 * o.pad && o.max_pause <= 10.0,
        "E_TIGHTEN_ARGS: --max-pause must be above 2 x --pad and at most 10 s"
    );
    ensure!(o.max_s.is_none_or(|m| m.is_finite() && m > 0.0), "E_TIGHTEN_ARGS: --max-s must be positive");
    let fps = o.fps as f64;
    let why = mark_drops(words, o);
    // runs of kept words
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for i in 0..words.len() {
        if why[i].is_some() {
            if !cur.is_empty() {
                runs.push(std::mem::take(&mut cur));
            }
            continue;
        }
        if let Some(&p) = cur.last()
            && words[i].start - words[p].end > o.max_pause
        {
            runs.push(std::mem::take(&mut cur));
        }
        cur.push(i);
    }
    if !cur.is_empty() {
        runs.push(cur);
    }
    // tidy text: punctuation and capitals left by dropped words
    let mut text: Vec<String> = words.iter().map(|w| w.text.clone()).collect();
    for i in 0..words.len() {
        if why[i].is_some() || i + 1 >= words.len() || why[i + 1].is_none() {
            continue;
        }
        // kept word i, then a dropped stretch, then the next kept word j
        let Some(j) = (i + 1..words.len()).find(|&j| why[j].is_none()) else { continue };
        let last_dropped = &words[j - 1].text;
        if ends_sentence(last_dropped) && !ends_sentence(&text[i]) {
            // "for, uh." keeps the full stop: "for."
            let base = text[i].trim_end_matches([',', ';', ':']).to_string();
            text[i] = format!("{base}{}", &last_dropped[last_dropped.trim_end_matches(['.', '!', '?', '…']).len()..]);
        } else if text[i].ends_with(',') && !ends_sentence(&text[i]) {
            text[i].pop();
        }
    }
    for j in 0..words.len() {
        if why[j].is_some() || j == 0 || why[j - 1].is_none() {
            continue;
        }
        let prev_kept = (0..j).rev().find(|&i| why[i].is_none());
        let starts_sentence = prev_kept.is_none_or(|i| ends_sentence(&text[i]));
        let dropped_capital = words[(prev_kept.map_or(0, |i| i + 1))..j].first().is_some_and(|w| w.text.starts_with(char::is_uppercase));
        if starts_sentence && dropped_capital {
            let mut c = text[j].chars();
            if let Some(f) = c.next().filter(|f| f.is_lowercase()) {
                text[j] = f.to_uppercase().chain(c).collect();
            }
        }
    }
    // clips on the frame grid
    let mut clips = Vec::new();
    let mut segments = Vec::new();
    let mut out_words = Vec::new();
    let mut joins = Vec::new();
    let mut t: u64 = 0;
    let mut kept_until = None;
    for r in &runs {
        let (a, b) = (r[0], *r.last().unwrap());
        let mut lo = (words[a].start - o.pad).max(0.0);
        let mut hi = words[b].end + o.pad;
        if a > 0 {
            lo = lo.max((words[a - 1].end + words[a].start) / 2.0);
        }
        if b + 1 < words.len() {
            hi = hi.min((words[b].end + words[b + 1].start) / 2.0);
        }
        let in_f = (lo * fps).round().max(0.0) as u64;
        let src_in = in_f as f64 / fps;
        let frames = ((hi - src_in) * fps).round().max(0.0) as u64;
        if frames < o.min_frames {
            continue;
        }
        if let Some(m) = o.max_s
            && (t + frames) as f64 / fps > m + 1e-9
        {
            break;
        }
        let edge_in = words[a].start - src_in;
        let edge_out = src_in + frames as f64 / fps - words[b].end;
        if !clips.is_empty() {
            joins.push(json!({ "frame": t, "time": t as f64 / fps, "source_cut": [kept_until, src_in],
                "listen": edge_in < TIGHT_EDGE_S || joins_tight(&segments) }));
        }
        let id = format!("t{:02}", clips.len());
        // clips hold only project clip fields, so they paste into mosio.json as they are; what the plan knows
        // about each clip beyond that goes in `segments`, in the same order
        let mut c = json!({ "id": id, "start": t, "frames": frames, "source_in": rational(in_f, o.fps) });
        segments.push(json!({ "id": id, "source_out_s": round3(src_in + frames as f64 / fps), "first_word": a, "last_word": b,
            "edge_in_s": round3(edge_in), "edge_out_s": round3(edge_out) }));
        if let Some(s) = &o.src {
            c["src"] = json!(s);
        }
        let clip_end = (t + frames) as f64 / fps;
        for &i in r {
            let s = (t as f64 / fps + words[i].start - src_in).max(t as f64 / fps);
            let e = (t as f64 / fps + words[i].end - src_in).min(clip_end);
            out_words.push(json!({ "text": text[i], "start": round3(s), "end": round3(e.max(s)) }));
        }
        clips.push(c);
        kept_until = Some(src_in + frames as f64 / fps);
        t += frames;
    }
    ensure!(!clips.is_empty(), "E_TIGHTEN_EMPTY: no speech is left after the drops (check --from/--to and --max-s)");
    let dropped: Vec<Value> = why
        .iter()
        .enumerate()
        .filter_map(|(i, w)| {
            w.map(|r| json!({ "index": i, "text": words[i].text, "start": words[i].start, "end": words[i].end, "reason": r }))
        })
        .filter(|d| d["reason"] != "range")
        .collect();
    let span = |f: Option<f64>, d: f64| f.unwrap_or(d);
    let src_from = span(o.from, 0.0);
    let src_to = span(o.to, words.last().map_or(0.0, |w| w.end));
    Ok(json!({
        "schema": SCHEMA, "ok": true, "fps": o.fps,
        "params": { "max_pause_s": o.max_pause, "pad_s": o.pad, "drop_fillers": o.drop_fillers, "drop_repeats": o.drop_repeats,
                    "drop_index": o.drop_index, "from_s": o.from, "to_s": o.to, "max_s": o.max_s },
        "clips": clips, "segments": segments, "words": out_words, "dropped": dropped, "joins": joins,
        "summary": { "clips": clips.len(), "cuts": clips.len().saturating_sub(1), "frames": t, "duration_s": round3(t as f64 / fps),
                     "source_s": round3(src_to - src_from), "removed_s": round3((src_to - src_from) - t as f64 / fps),
                     "dropped_words": dropped.len(), "listen": joins.iter().filter(|j| j["listen"] == true).count() },
    }))
}

fn joins_tight(segments: &[Value]) -> bool {
    segments.last().and_then(|c| c["edge_out_s"].as_f64()).is_some_and(|e| e < TIGHT_EDGE_S)
}

fn rational(num: u64, den: u32) -> String {
    let g = gcd(num, den as u64).max(1);
    format!("{}/{}", num / g, den as u64 / g)
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

/// The command: read the words file, plan, optionally write the caption word list.
pub fn run(file: &Path, o: &Opts, words_out: Option<&Path>) -> Result<Value> {
    let bytes = std::fs::read(file).with_context(|| format!("E_TIGHTEN_WORDS: cannot read {}", file.display()))?;
    ensure!(bytes.len() <= 64 << 20, "E_TIGHTEN_WORDS: {} is over 64 MiB", file.display());
    let v: Value = serde_json::from_slice(&bytes).with_context(|| format!("E_TIGHTEN_WORDS: {} is not JSON", file.display()))?;
    let words = parse_words(&v)?;
    let p = plan(&words, o)?;
    if let Some(w) = words_out {
        std::fs::write(w, serde_json::to_vec_pretty(&json!({ "words": p["words"] }))?)?;
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(text: &str, start: f64, end: f64) -> Word {
        Word { text: text.into(), start, end, filler: false }
    }

    fn talk() -> Vec<Word> {
        // "Honestly, it's exciting. I, uh, think all astronauts are is is explorers."
        vec![
            w("Honestly,", 1.60, 2.10),
            w("it's", 2.14, 2.30),
            w("exciting.", 2.34, 2.90),
            w("I,", 3.00, 3.12),
            w("uh,", 3.20, 3.28),
            w("think", 3.40, 3.62),
            w("all", 3.66, 3.80),
            w("astronauts", 3.84, 4.50),
            w("are", 4.54, 4.70),
            w("is", 5.40, 5.52),
            w("is", 5.60, 5.72),
            w("explorers.", 5.76, 6.40),
        ]
    }

    #[test]
    fn fillers_repeats_and_pauses_become_cuts() {
        let p = plan(&talk(), &Opts::default()).unwrap();
        let reasons: Vec<(u64, &str)> =
            p["dropped"].as_array().unwrap().iter().map(|d| (d["index"].as_u64().unwrap(), d["reason"].as_str().unwrap())).collect();
        assert_eq!(reasons, [(4, "filler"), (9, "repeat")]);
        // runs: [0..3] | [5..8] (filler) | [10..11] (repeat + 0.7 s pause)
        let clips = p["clips"].as_array().unwrap();
        assert_eq!(clips.len(), 3);
        // clips follow each other on the frame grid; source_in is a whole frame
        let mut t = 0;
        for c in clips {
            assert_eq!(c["start"].as_u64().unwrap(), t);
            t += c["frames"].as_u64().unwrap();
            let (n, d) = c["source_in"].as_str().unwrap().split_once('/').unwrap();
            assert_eq!(30 % d.parse::<u64>().unwrap(), 0, "{n}/{d}");
        }
        assert_eq!(p["summary"]["frames"].as_u64().unwrap(), t);
        // a cut edge never reaches into a neighbouring word
        let words = talk();
        for (c, sg) in clips.iter().zip(p["segments"].as_array().unwrap()) {
            // every planned clip is a valid project clip as it stands
            let mut pc = c.clone();
            pc["src"] = json!("assets/media/talk.mp4");
            serde_json::from_value::<crate::project::Clip>(pc).unwrap();
            assert_eq!(sg["id"], c["id"]);
            let si = c["source_in"]
                .as_str()
                .unwrap()
                .split_once('/')
                .map(|(a, b)| a.parse::<f64>().unwrap() / b.parse::<f64>().unwrap())
                .unwrap();
            let so = sg["source_out_s"].as_f64().unwrap();
            for (i, wd) in words.iter().enumerate() {
                let inside = (sg["first_word"].as_u64().unwrap() as usize..=sg["last_word"].as_u64().unwrap() as usize).contains(&i);
                if !inside {
                    assert!(wd.end <= si + 0.034 || wd.start >= so - 0.034, "clip {} cuts into word {i} {:?}", c["id"], wd);
                }
            }
        }
    }

    #[test]
    fn punctuation_left_by_a_filler_is_tidied() {
        let p = plan(&talk(), &Opts::default()).unwrap();
        let text: Vec<&str> = p["words"].as_array().unwrap().iter().map(|w| w["text"].as_str().unwrap()).collect();
        assert_eq!(text, ["Honestly,", "it's", "exciting.", "I", "think", "all", "astronauts", "are", "is", "explorers."]);
        // a sentence that began with a dropped "Uh," starts with a capital
        let v = vec![w("done.", 0.5, 0.8), w("Uh,", 1.0, 1.2), w("it's", 1.3, 1.5), w("novel.", 1.55, 2.0)];
        let p = plan(&v, &Opts::default()).unwrap();
        let text: Vec<&str> = p["words"].as_array().unwrap().iter().map(|w| w["text"].as_str().unwrap()).collect();
        assert_eq!(text, ["done.", "It's", "novel."]);
    }

    #[test]
    fn retimed_words_stay_inside_their_clip_and_in_order() {
        let p = plan(&talk(), &Opts::default()).unwrap();
        let ws = p["words"].as_array().unwrap();
        let mut last = 0.0;
        for x in ws {
            let (s, e) = (x["start"].as_f64().unwrap(), x["end"].as_f64().unwrap());
            assert!(s >= last - 1e-9 && e >= s, "{x}");
            last = s;
        }
        assert!(last <= p["summary"]["duration_s"].as_f64().unwrap());
        // the first kept word keeps its pad: 0.08 s of room tone, snapped to the frame grid
        assert!((ws[0]["start"].as_f64().unwrap() - 0.067).abs() < 0.02, "{}", ws[0]);
    }

    #[test]
    fn two_word_repeats_drop_indices_and_length_cap() {
        let v = vec![
            w("and", 0.0, 0.2),
            w("I'm", 0.22, 0.4),
            w("and", 0.45, 0.6),
            w("I'm", 0.62, 0.8),
            w("looking", 0.82, 1.2),
            w("forward.", 1.22, 1.7),
        ];
        let p = plan(&v, &Opts::default()).unwrap();
        let text: Vec<&str> = p["words"].as_array().unwrap().iter().map(|w| w["text"].as_str().unwrap()).collect();
        assert_eq!(text, ["and", "I'm", "looking", "forward."]);
        let p = plan(&talk(), &Opts { drop_index: vec![0], ..Opts::default() }).unwrap();
        assert_eq!(p["words"][0]["text"], "It's"); // the dropped opener took the capital with it
        let p = plan(&talk(), &Opts { max_s: Some(2.0), ..Opts::default() }).unwrap();
        assert_eq!(p["clips"].as_array().unwrap().len(), 1);
        assert!(p["summary"]["duration_s"].as_f64().unwrap() <= 2.0);
        // deliberate doubles stay
        let v = vec![w("very", 0.0, 0.2), w("very", 0.25, 0.45), w("important.", 0.5, 1.0)];
        assert_eq!(plan(&v, &Opts::default()).unwrap()["dropped"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn accepts_transcript_caption_and_deepgram_shapes() {
        let t = json!({ "schema": "mosio.transcript/1", "words": [ { "text": "eee", "start_s": 0.1, "end_s": 0.3, "filler": "yes" },
            { "text": "Halo", "start_s": 0.5, "end_s": 0.9, "filler": "no" } ] });
        let ws = parse_words(&t).unwrap();
        assert!(ws[0].filler && !ws[1].filler);
        let d = json!({ "results": { "channels": [ { "alternatives": [ { "words": [
            { "word": "hello", "punctuated_word": "Hello,", "start": 0.1, "end": 0.4 } ] } ] } ] } });
        assert_eq!(parse_words(&d).unwrap()[0].text, "Hello,");
        assert_eq!(parse_words(&json!({ "words": [ { "text": "a", "start": 1, "end": 2 } ] })).unwrap()[0].end, 2.0);
        for bad in [
            json!({}),
            json!({ "words": [] }),
            json!({ "words": [ { "text": "a", "start": 2, "end": 1 } ] }),
            json!({ "words": [ { "text": "a", "start": 2, "end": 3 }, { "text": "b", "start": 1, "end": 1.5 } ] }),
        ] {
            assert!(parse_words(&bad).unwrap_err().to_string().starts_with("E_TIGHTEN_WORDS"), "{bad}");
        }
        assert!(plan(&talk(), &Opts { fps: 0, ..Opts::default() }).unwrap_err().to_string().starts_with("E_TIGHTEN_ARGS"));
        assert!(plan(&talk(), &Opts { from: Some(100.0), ..Opts::default() }).unwrap_err().to_string().starts_with("E_TIGHTEN_EMPTY"));
    }

    #[test]
    fn deterministic() {
        let a = serde_json::to_string(&plan(&talk(), &Opts::default()).unwrap()).unwrap();
        let b = serde_json::to_string(&plan(&talk(), &Opts::default()).unwrap()).unwrap();
        assert_eq!(a, b);
    }
}
