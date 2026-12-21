//! Craft checks for `mosio inspect`: findings about how a film reads and sounds, not whether it renders. They are all
//! warnings with a computed fix; none of them changes what is rendered.
//!
//! - `W_TEXT_HOLD_SHORT`: a line of text is fully legible for less time than it takes to read (see [`reading_floor_s`]).
//! - `W_DEAD_SPAN`: nothing on screen changes for more than [`DEAD_SPAN_S`].
//! - `W_BLANK_FIRST_FRAME`: the film opens on a frame of one flat colour.
//! - `W_NO_AUDIO`: a film longer than [`SILENT_FILM_S`] has no sound source.
//!
//! The first two need every frame and come from the opt-in `--motion` pass; the other two are always on. Everything
//! here is pure, so it is unit-tested without a browser.

use crate::project::Project;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Every code this module can emit (documented in docs/CLI.md and docs/TROUBLESHOOTING.md; the tests check both).
#[cfg(test)]
const CODES: &[&str] = &["W_TEXT_HOLD_SHORT", "W_DEAD_SPAN", "W_BLANK_FIRST_FRAME", "W_NO_AUDIO"];

/// Reading time. A viewer needs a fixed moment to find a line plus a little per word, and never less than a floor:
/// `max(READ_MIN_S, READ_BASE_S + READ_PER_WORD_S * words)` seconds with the whole line legible.
pub const READ_MIN_S: f64 = 1.2;
pub const READ_BASE_S: f64 = 0.4;
pub const READ_PER_WORD_S: f64 = 0.32;
/// A span of identical frames longer than this (seconds) is dead air.
pub const DEAD_SPAN_S: f64 = 3.0;
/// A film longer than this (seconds) without any sound source is reported.
pub const SILENT_FILM_S: f64 = 15.0;
/// A text swapped in place faster than this (seconds) is animation (a typewriter, a ticker), not a line to read.
const SWAP_MIN_S: f64 = 0.25;
/// A film may open on an empty frame and fade its first element in from the background: only a frame that is still
/// one flat colour this long (seconds) after the start is reported.
pub const BLANK_GRACE_S: f64 = 0.5;
/// Largest per-channel difference from the first pixel for a frame to count as one flat colour.
const BLANK_TOLERANCE: u8 = 3;
/// At most this many occurrences are listed in a finding (`count` has the total).
const MAX_LISTED: usize = 8;

/// Seconds a line of `words` words must stay fully legible.
pub fn reading_floor_s(words: usize) -> f64 {
    (READ_BASE_S + READ_PER_WORD_S * words as f64).max(READ_MIN_S)
}

/// The most words a hold of `s` seconds can carry (0 when even one word needs longer).
pub fn words_within(s: f64) -> usize {
    if s + 1e-9 < READ_MIN_S { 0 } else { ((s - READ_BASE_S) / READ_PER_WORD_S + 1e-9).floor().max(0.0) as usize }
}

/// Words of a line: whitespace-separated tokens with at least one letter or digit.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// Frames needed to cover `s` seconds.
pub fn frames_for(s: f64, fps: f64) -> u32 {
    (s * fps - 1e-9).ceil().max(0.0) as u32
}

fn secs(f: u32, fps: f64) -> f64 {
    (f as f64 / fps * 1000.0).round() / 1000.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// One legible line on one frame: a digest of its text, its word count and whether it is a bare number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    key: u64,
    words: u32,
    numeric: bool,
}

impl Line {
    pub fn of(text: &str) -> Line {
        let h = blake3::hash(text.trim().as_bytes());
        let key = u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap_or_default());
        let numeric = text.chars().any(|c| c.is_ascii_digit()) && !text.chars().any(char::is_alphabetic);
        Line { key, words: word_count(text) as u32, numeric }
    }

    /// The line's word count.
    pub fn words(self) -> usize {
        self.words as usize
    }
}

/// Per-element legible text over the probed frames of one scene (`None` = not fully legible on that frame).
pub struct TextTracks {
    frames: usize,
    index: HashMap<String, usize>,
    names: Vec<String>,
    data: Vec<Vec<Option<Line>>>,
}

impl TextTracks {
    pub fn new(frames: u32) -> TextTracks {
        TextTracks { frames: frames as usize, index: HashMap::new(), names: Vec::new(), data: Vec::new() }
    }

    /// Record that element `id` shows `text` fully legible at frame `f`; false when the element cap is reached.
    pub fn add(&mut self, f: u32, id: &str, text: &str) -> bool {
        let i = match self.index.get(id) {
            Some(&i) => i,
            None => {
                if self.names.len() >= crate::review::MOTION_MAX_ELEMENTS {
                    return false;
                }
                self.names.push(id.to_string());
                self.data.push(vec![None; self.frames]);
                self.index.insert(id.to_string(), self.names.len() - 1);
                self.names.len() - 1
            }
        };
        if let Some(slot) = self.data[i].get_mut(f as usize) {
            *slot = Some(Line::of(text));
        }
        true
    }
}

/// `W_TEXT_HOLD_SHORT` for one scene. A hold is a run of frames on which the element shows the same text fully
/// legible. It is judged when it ends with the text leaving (or the scene ending); a hold still running where the
/// probe stopped early is not judged, nor one still running at the end of the film (`last`: players hold the end
/// card), nor a count-up (a number replaced by a number) or a swap faster than [`SWAP_MIN_S`]. `probed` is the number
/// of probed frames (a prefix of the scene's `scene_frames`).
pub fn hold_findings(scene: &str, probed: u32, scene_frames: u32, last: bool, fps: f64, t: &TextTracks) -> Vec<Value> {
    let mut out = Vec::new();
    let probed = (probed as usize).min(t.frames);
    let swap_min = frames_for(SWAP_MIN_S, fps) as usize;
    for (i, id) in t.names.iter().enumerate() {
        let d = &t.data[i][..probed];
        let mut short: Vec<(usize, usize, Line)> = Vec::new();
        let mut a = 0;
        while a < probed {
            let Some(line) = d[a] else {
                a += 1;
                continue;
            };
            let mut b = a + 1;
            while b < probed && d[b] == Some(line) {
                b += 1;
            }
            let len = b - a;
            let judged = match d.get(b).copied().flatten() {
                _ if b == probed => !last && probed as u32 >= scene_frames,
                Some(next) => !(line.numeric && next.numeric) && len >= swap_min,
                None => true,
            };
            if judged && len >= 2 && line.words > 0 && (len as u32) < frames_for(reading_floor_s(line.words as usize), fps) {
                short.push((a, len, line));
            }
            a = b;
        }
        let Some(&(a, len, line)) = short.first() else { continue };
        let w = line.words as usize;
        let floor = reading_floor_s(w);
        let need = frames_for(floor, fps);
        let have = len as f64 / fps;
        let fit = words_within(have);
        let mut fix = format!(
            "hold the text {}s longer: at least {need} frames ({}s) fully legible, from {len} now",
            round2(floor - have),
            round2(floor)
        );
        let mut opts = vec![json!({ "action": "hold", "min_frames": need, "from_frames": len })];
        if fit >= 1 && fit < w {
            fix.push_str(&format!(", or cut it to {fit} words"));
            opts.push(json!({ "action": "cut_words", "from_words": w, "to_words": fit }));
        }
        fix.push_str("; keep the motion speed and the type size");
        out.push(json!({ "code": "W_TEXT_HOLD_SHORT", "severity": "warning", "scene": scene, "id": id,
            "frame": a, "time_s": secs(a as u32, fps), "words": w, "hold_s": round2(have), "needed_s": round2(floor),
            "frames": short.iter().take(MAX_LISTED).map(|s| s.0).collect::<Vec<_>>(), "count": short.len(),
            "detail": format!("{w}-word text is fully legible for {}s (frames {a}-{}); reading it needs at least {}s", round2(have), a + len - 1, round2(floor)),
            "fix": fix, "fix_options": opts }));
    }
    out
}

/// `W_DEAD_SPAN` for one scene from the per-frame capture digests (`None` = unknown, never equal to anything): every
/// run of identical frames longer than [`DEAD_SPAN_S`], reported once per scene with the first span and a list.
pub fn dead_spans(scene: &str, shots: &[Option<u64>], fps: f64) -> Option<Value> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut a = 0;
    while a < shots.len() {
        let mut b = a + 1;
        while b < shots.len() && shots[a].is_some() && shots[b] == shots[a] {
            b += 1;
        }
        if (b - a) as f64 / fps > DEAD_SPAN_S + 1e-9 {
            spans.push((a, b - a));
        }
        a = b;
    }
    let &(a, len) = spans.first()?;
    let keep = (DEAD_SPAN_S * fps).floor() as usize;
    let cut = len - keep;
    let list: Vec<Value> =
        spans.iter().take(MAX_LISTED).map(|&(s, n)| json!({ "from": s, "to": s + n - 1, "seconds": round2(n as f64 / fps) })).collect();
    let more = if spans.len() > 1 { format!(" ({} such spans in the scene)", spans.len()) } else { String::new() };
    Some(json!({ "code": "W_DEAD_SPAN", "severity": "warning", "scene": scene, "frame": a, "time_s": secs(a as u32, fps),
        "seconds": round2(len as f64 / fps), "spans": list, "count": spans.len(),
        "detail": format!("nothing on screen changes for {}s (frames {a}-{}){more}", round2(len as f64 / fps), a + len - 1),
        "fix": format!("give the span a new event within {DEAD_SPAN_S}s (the next line or word, a counter, a mark arriving, one quiet ambient layer), or cut {cut} frames ({}s) from it", round2(cut as f64 / fps)),
        "fix_options": [{ "action": "animate", "from_frame": a, "to_frame": a + len - 1 }, { "action": "cut", "from_frame": a + keep, "frames": cut }] }))
}

/// The colour of a frame that is one flat colour (every pixel within a small tolerance of the first), else `None`.
pub fn blank_color(rgba: &[u8]) -> Option<[u8; 3]> {
    let (px, _) = rgba.as_chunks::<4>();
    let first = px.first()?;
    let near = |a: u8, b: u8| a.abs_diff(b) <= BLANK_TOLERANCE;
    px.iter().all(|p| near(p[0], first[0]) && near(p[1], first[1]) && near(p[2], first[2])).then_some([first[0], first[1], first[2]])
}

/// Still images and external-renderer artifacts: picture-only clip sources.
fn is_still(src: &str) -> bool {
    let s = src.to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".webp", ".bmp", ".tif", ".tiff", ".avif", ".svg"].iter().any(|e| s.ends_with(e))
}

fn is_artifact(src: &str) -> bool {
    src.to_ascii_lowercase().ends_with(".artifact.json")
}

/// A clip whose picture changes over time: on a picture track, not a still image, not frozen (`speed` 0) and not
/// fully transparent.
fn moving_picture(kind: &str, c: &crate::project::Clip) -> bool {
    let zero = |v: &Value| v.as_f64() == Some(0.0) || v.as_str().is_some_and(|x| x.trim().parse::<f64>() == Ok(0.0));
    let frozen = c.speed.as_ref().is_some_and(zero);
    kind != "audio" && !is_still(&c.src) && !frozen && c.opacity != Some(0.0)
}

/// For each of `frames` frames of a scene that starts at global frame `start`: whether a moving media clip is
/// composited there. The HTML capture does not include media, so those frames are never part of a dead span.
pub fn media_moving(p: &Project, start: u64, frames: u32) -> Vec<bool> {
    let mut m = vec![false; frames as usize];
    for t in &p.tracks {
        for c in t.clips.iter().filter(|c| moving_picture(&t.kind, c)) {
            let (a, b) = (u64::from(c.start), u64::from(c.start) + u64::from(c.frames));
            for (f, slot) in m.iter_mut().enumerate() {
                let g = start + f as u64;
                *slot |= g >= a && g < b;
            }
        }
    }
    m
}

/// Whether the HTML capture of frame 0 is the picture the film opens on: not when a media clip is composited
/// at frame 0 (the capture does not include it).
pub fn first_frame_judged(p: &Project) -> bool {
    !p.tracks.iter().any(|t| t.kind != "audio" && t.clips.iter().any(|c| c.start == 0))
}

/// `W_BLANK_FIRST_FRAME` for the first scene.
pub fn blank_first_frame(scene: &str, c: [u8; 3]) -> Value {
    let hex = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    json!({ "code": "W_BLANK_FIRST_FRAME", "severity": "warning", "scene": scene, "frame": 0, "time_s": 0.0, "color": hex,
        "grace_s": BLANK_GRACE_S,
        "detail": format!("the film opens on a frame of one flat colour ({hex}) and is still empty {BLANK_GRACE_S}s later"),
        "fix": "have the title or key visual on screen at frame 0 (set its settled state before the timeline starts, or begin the entrance part-way through); players and feeds show the first frame as the poster",
        "fix_options": [{ "action": "show", "frame": 0 }] })
}

/// Whether the project has any sound source: an `audio` entry, an audio track clip, or a video clip that plays its
/// own sound (whether the file has an audio stream is not probed, so such a clip counts; still images and
/// external-renderer artifacts never do).
fn has_sound(p: &Project) -> bool {
    !p.audio.is_empty()
        || p.tracks.iter().any(|t| {
            !t.mute
                && t.clips
                    .iter()
                    .any(|c| !c.mute && (t.kind == "audio" || (c.audio != Some(false) && !is_still(&c.src) && !is_artifact(&c.src))))
        })
}

/// `W_NO_AUDIO`: the film is longer than [`SILENT_FILM_S`] and has no sound source.
pub fn silent_film(p: &Project) -> Option<Value> {
    let fps = p.fps.as_f64();
    if fps <= 0.0 || has_sound(p) {
        return None;
    }
    let d = p.total_frames() as f64 / fps;
    (d > SILENT_FILM_S + 1e-9).then(|| json!({ "code": "W_NO_AUDIO", "severity": "warning", "source": "check",
        "duration_s": round2(d), "threshold_s": SILENT_FILM_S,
        "detail": format!("the film runs {}s with no sound (no audio entry, audio track or video clip with sound)", round2(d)),
        "fix": format!("add a music bed or a voice-over (an entry in `audio`, or an audio track); a film over {SILENT_FILM_S}s without sound plays as unfinished. If silence is intended (muted autoplay with captions), ignore this warning"),
        "fix_options": [{ "action": "add_audio" }] }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(v: Value) -> Project {
        let mut base = json!({ "mosio": 0, "name": "t", "width": 64, "height": 36, "fps": 30, "seed": 1,
            "libraries": [], "shared": [], "assets": [], "scenes": [{ "id": "a", "src": "a.html", "frames": 600 }],
            "transitions": [], "audio": [] });
        for (k, x) in v.as_object().unwrap() {
            base[k] = x.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn reading_floor_follows_the_rule() {
        assert_eq!(reading_floor_s(1), 1.2);
        assert_eq!(reading_floor_s(2), 1.2);
        assert!((reading_floor_s(7) - 2.64).abs() < 1e-9);
        assert!((reading_floor_s(10) - 3.6).abs() < 1e-9);
        assert_eq!(words_within(1.0), 0);
        assert_eq!(words_within(1.2), 2);
        assert_eq!(words_within(2.64), 7);
        assert!(reading_floor_s(words_within(2.0)) <= 2.0 && reading_floor_s(words_within(2.0) + 1) > 2.0);
        assert_eq!(word_count("  Ship it — today!  "), 3);
        assert_eq!(word_count("98%"), 1);
    }

    fn tracks(frames: u32, rows: &[(&str, u32, u32, &str)]) -> TextTracks {
        let mut t = TextTracks::new(frames);
        for &(id, a, b, text) in rows {
            for f in a..b {
                t.add(f, id, text);
            }
        }
        t
    }

    #[test]
    fn flags_a_line_that_leaves_before_it_can_be_read() {
        // 7 words need 2.64 s = 80 frames at 30 fps; this one is legible for 16
        let t = tracks(120, &[("s/flash", 10, 26, "Seven words that vanish far too soon"), ("s/ok", 30, 120, "Read me")]);
        let f = hold_findings("s", 120, 120, false, 30.0, &t);
        assert_eq!(f.len(), 1, "{f:#?}");
        assert_eq!(
            (f[0]["code"].as_str(), f[0]["id"].as_str(), f[0]["frame"].as_u64()),
            (Some("W_TEXT_HOLD_SHORT"), Some("s/flash"), Some(10))
        );
        assert_eq!((f[0]["words"].as_u64(), f[0]["needed_s"].as_f64(), f[0]["hold_s"].as_f64()), (Some(7), Some(2.64), Some(0.53)));
        assert_eq!(f[0]["fix_options"][0], json!({ "action": "hold", "min_frames": 80, "from_frames": 16 }));
        assert!(f[0]["fix"].as_str().unwrap().contains("2.11s longer"), "{}", f[0]["fix"]);
        // 0.53 s carries no word at all, so cutting words is not offered
        assert_eq!(f[0]["fix_options"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn offers_a_word_cut_when_it_fits() {
        // 10 words need 3.6 s; 2 s (60 frames) carries 5
        let t = tracks(90, &[("s/long", 0, 60, "one two three four five six seven eight nine ten")]);
        let f = hold_findings("s", 90, 90, false, 30.0, &t);
        assert_eq!(f[0]["fix_options"][1], json!({ "action": "cut_words", "from_words": 10, "to_words": 5 }));
        assert!(f[0]["fix"].as_str().unwrap().contains("cut it to 5 words"));
    }

    #[test]
    fn counters_fast_swaps_and_unfinished_holds_are_not_judged() {
        let mut t = TextTracks::new(90);
        for f in 0..90 {
            // a count-up, 3 frames per value, that lands on 10% and holds 2 s
            t.add(f, "s/count", &format!("{}%", (f / 3).min(10)));
            // a typewriter, one character per 3 frames, complete at frame 57
            t.add(f, "s/type", &"typewriter line here".chars().take(1 + f as usize / 3).collect::<String>());
        }
        for f in 60..90 {
            t.add(f, "s/tail", "still on screen when the probe stops");
        }
        // the typewriter's final text holds 33 frames = 1.1 s for 3 words (needs 1.36 s) and ends at the scene end
        let f = hold_findings("s", 90, 90, false, 30.0, &t);
        let ids: Vec<&str> = f.iter().filter_map(|x| x["id"].as_str()).collect();
        assert!(!ids.contains(&"s/count"), "{ids:?}");
        assert!(ids.contains(&"s/type") && ids.contains(&"s/tail"), "{ids:?}");
        assert_eq!(f.iter().find(|x| x["id"] == "s/type").unwrap()["frame"].as_u64(), Some(57));
        // probed 90 of 900 frames: holds still running at the probe end are unknown
        let g = hold_findings("s", 90, 900, false, 30.0, &t);
        assert!(g.iter().all(|x| x["id"] != "s/tail" && x["id"] != "s/type"), "{g:#?}");
        // the last scene of the film: a hold that runs to the end is the end card, not judged; one that leaves still is
        let mut e = tracks(90, &[("s/card", 60, 90, "an end card line of several words here")]);
        for f in 10..20 {
            e.add(f, "s/gone", "leaves after one third of a second");
        }
        let h = hold_findings("s", 90, 90, true, 30.0, &e);
        assert_eq!(h.iter().filter_map(|x| x["id"].as_str()).collect::<Vec<_>>(), vec!["s/gone"]);
    }

    #[test]
    fn flags_spans_of_identical_frames_over_three_seconds() {
        let mut shots: Vec<Option<u64>> = (0..30).map(Some).collect();
        shots.extend(std::iter::repeat_n(Some(99), 100)); // 3.33 s still
        shots.extend((200..230).map(Some));
        shots.extend(std::iter::repeat_n(Some(7), 90)); // exactly 3 s: allowed
        let f = dead_spans("s", &shots, 30.0).unwrap();
        assert_eq!((f["code"].as_str(), f["frame"].as_u64(), f["count"].as_u64()), (Some("W_DEAD_SPAN"), Some(30), Some(1)));
        assert_eq!(f["spans"], json!([{ "from": 30, "to": 129, "seconds": 3.33 }]));
        assert_eq!(f["fix_options"][1], json!({ "action": "cut", "from_frame": 120, "frames": 10 }));
        let moving: Vec<Option<u64>> = (0..300).map(Some).collect();
        assert!(dead_spans("s", &moving, 30.0).is_none());
        assert!(dead_spans("s", &[None; 300], 30.0).is_none(), "unknown digests never match");
    }

    #[test]
    fn frames_under_moving_media_are_marked() {
        let p = project(json!({ "tracks": [
            { "id": "v", "kind": "video", "clips": [
                { "id": "cut", "src": "assets/cut.mp4", "start": 100, "frames": 50 },
                { "id": "frozen", "src": "assets/cut.mp4", "start": 300, "frames": 50, "speed": 0 },
                { "id": "photo", "src": "assets/photo.png", "start": 400, "frames": 50 } ] },
            { "id": "a", "kind": "audio", "clips": [{ "id": "m", "src": "assets/m.wav", "start": 0, "frames": 600 }] } ] }));
        // a scene that starts at global frame 90: the cut covers its frames 10..60
        let m = media_moving(&p, 90, 400);
        assert_eq!(m.iter().filter(|&&x| x).count(), 50);
        assert!(m[10] && m[59] && !m[9] && !m[60]);
        assert!(!m[215] && !m[315], "a frozen clip and a still do not move");
        // a still scene under the cut: the covered frames break the span, so no 3 s run remains
        let shots: Vec<Option<u64>> = m.iter().map(|&x| if x { None } else { Some(1) }).take(100).collect();
        assert!(dead_spans("s", &shots, 30.0).is_none());
    }

    #[test]
    fn a_flat_frame_is_blank_and_any_mark_is_not() {
        let mut px: Vec<u8> = [11u8, 16, 32, 255].repeat(64 * 36);
        px[4..8].copy_from_slice(&[13, 17, 30, 255]); // within tolerance (encoder noise)
        assert_eq!(blank_color(&px), Some([11, 16, 32]));
        px[400..404].copy_from_slice(&[240, 240, 240, 255]);
        assert_eq!(blank_color(&px), None);
        assert_eq!(blank_color(&[]), None);
        assert_eq!(blank_first_frame("a", [11, 16, 32])["color"], "#0b1020");
    }

    #[test]
    fn a_long_silent_film_is_reported_and_any_sound_clears_it() {
        let f = silent_film(&project(json!({}))).unwrap();
        assert_eq!((f["code"].as_str(), f["duration_s"].as_f64()), (Some("W_NO_AUDIO"), Some(20.0)));
        let short = project(json!({ "scenes": [{ "id": "a", "src": "a.html", "frames": 450 }] }));
        assert!(silent_film(&short).is_none(), "exactly 15 s is allowed");
        let music = project(json!({ "audio": [{ "id": "m", "src": "m.wav" }], "assets": ["m.wav"] }));
        assert!(silent_film(&music).is_none());
        let clip = |audio: Value, mute: bool| {
            project(
                json!({ "tracks": [{ "id": "v", "kind": "video", "clips": [{ "id": "c", "src": "c.mp4", "start": 30, "frames": 60, "audio": audio, "mute": mute }] }] }),
            )
        };
        assert!(silent_film(&clip(json!(true), false)).is_none());
        assert!(silent_film(&clip(json!(false), false)).is_some());
        assert!(silent_film(&clip(json!(true), true)).is_some());
        assert!(first_frame_judged(&clip(json!(true), false)));
        let still = |src: &str| {
            project(json!({ "tracks": [{ "id": "v", "kind": "video", "clips": [{ "id": "c", "src": src, "start": 30, "frames": 60 }] }] }))
        };
        assert!(silent_film(&still("assets/photo.JPG")).is_some(), "a still is not sound");
        assert!(silent_film(&still("renders/orbit.artifact.json")).is_some(), "a render artifact is not sound");
        assert!(silent_film(&still("assets/cam.mp4")).is_none());
    }

    #[test]
    fn the_craft_fixture_is_long_silent_and_judged_from_frame_zero() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/inspect-craft");
        let p = Project::load(&dir).unwrap();
        assert!(first_frame_judged(&p));
        assert_eq!(silent_film(&p).unwrap()["duration_s"].as_f64(), Some(20.0));
        let with_sound = Project::load(&dir.join("../nm-audio")).unwrap();
        assert!(silent_film(&with_sound).is_none());
        assert!(!first_frame_judged(&with_sound), "a still is composited at frame 0");
    }

    #[test]
    fn every_code_is_documented() {
        for (name, doc) in
            [("CLI.md", include_str!("../../../docs/CLI.md")), ("TROUBLESHOOTING.md", include_str!("../../../docs/TROUBLESHOOTING.md"))]
        {
            for c in CODES {
                assert!(doc.contains(&format!("`{c}`")), "{c} missing in docs/{name}");
            }
        }
    }
}
