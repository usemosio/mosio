//! Sound that scene HTML declares: `<audio>` elements and `<video data-has-audio="true">`. A page's own media never
//! reaches a render's sound track: Mosio mixes only what mosio.json declares (the `audio` list and audio tracks). So
//! `mosio import-hyperframes` carries these elements into audio tracks ([`carry`]), and `mosio check` and
//! `mosio render` warn about any that mosio.json does not mix ([`unmixed_issues`]) instead of rendering a silent video
//! that looks like a success.

use crate::project::{Issue, Project};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

static MEDIA_OPEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<(audio|video)\b((?:"[^"]*"|'[^']*'|[^>"'])*)>"#).unwrap());
static ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"([a-zA-Z_:][-a-zA-Z0-9_:.]*)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+)))?"#).unwrap());
static SOURCE_SRC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?is)<source\b[^>]*\bsrc\s*=\s*["']([^"']+)["']"#).unwrap());
/// Raw-text and comment regions: a media tag inside them is not an element.
static HIDDEN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<!--.*?-->|<script\b.*?</script\s*>|<style\b.*?</style\s*>").unwrap());

/// One `<audio>` or `<video>` element of a document.
#[derive(Debug, Clone)]
pub struct MediaTag {
    /// `audio` or `video`
    pub kind: &'static str,
    /// lower-case attribute names; a bare attribute (`muted`) has an empty value
    pub attrs: BTreeMap<String, String>,
    /// its `src`, or the first `<source src>` inside it
    pub src: Option<String>,
    /// byte span of the whole element (opening tag to closing tag)
    pub span: (usize, usize),
    pub line: usize,
}

impl MediaTag {
    pub fn attr(&self, k: &str) -> Option<&str> {
        self.attrs.get(k).map(String::as_str)
    }
    pub fn id(&self) -> Option<&str> {
        self.attr("id").filter(|s| !s.is_empty())
    }
    /// The element makes sound when played: an `<audio>`, or a `<video>` marked `data-has-audio="true"`; never when
    /// muted or hidden (`data-hidden`).
    pub fn sounds(&self) -> bool {
        let on = self.kind == "audio" || self.attr("data-has-audio") == Some("true");
        on && self.attr("muted").is_none() && self.attr("data-hidden").is_none_or(|v| v == "false")
    }
    /// `<audio id="a1" src="assets/a.wav">` for messages.
    pub fn describe(&self) -> String {
        let id = self.id().map(|i| format!(" id=\"{i}\"")).unwrap_or_default();
        let src = self.src.as_deref().map(|s| format!(" src=\"{s}\"")).unwrap_or_default();
        format!("<{}{id}{src}>", self.kind)
    }
}

/// The `<audio>` and `<video>` elements of `html`, in document order.
pub fn media_tags(html: &str) -> Vec<MediaTag> {
    let hidden: Vec<(usize, usize)> = HIDDEN.find_iter(html).map(|m| (m.start(), m.end())).collect();
    let inside = |i: usize| hidden.iter().any(|&(a, b)| a <= i && i < b);
    let mut out = Vec::new();
    for c in MEDIA_OPEN.captures_iter(html) {
        let m = c.get(0).expect("whole match");
        if inside(m.start()) {
            continue;
        }
        let kind = if c[1].eq_ignore_ascii_case("audio") { "audio" } else { "video" };
        let body = c[2].trim_end();
        let mut attrs = BTreeMap::new();
        for a in ATTR.captures_iter(body.trim_end_matches('/')) {
            let v = a.get(2).or(a.get(3)).or(a.get(4)).map_or("", |v| v.as_str());
            attrs.entry(a[1].to_ascii_lowercase()).or_insert_with(|| v.to_string());
        }
        // the element ends at its closing tag; a self-closed tag (`<audio ... />`) is the whole element
        let end = if body.ends_with('/') {
            m.end()
        } else {
            let close = format!("</{kind}");
            html[m.end()..]
                .to_ascii_lowercase()
                .find(&close)
                .and_then(|i| html[m.end() + i..].find('>').map(|j| m.end() + i + j + 1))
                .unwrap_or(m.end())
        };
        let src = attrs
            .get("src")
            .filter(|s| !s.is_empty())
            .cloned()
            .or_else(|| SOURCE_SRC.captures(&html[m.end()..end]).map(|s| s[1].to_string()));
        out.push(MediaTag { kind, attrs, src, span: (m.start(), end), line: html[..m.start()].matches('\n').count() + 1 });
    }
    out
}

/// A `src` as a project-relative path (`./a.wav` and `/a.wav` are `a.wav`); `None` for a URL or a data URI.
pub fn project_path(src: &str) -> Option<String> {
    let s = src.split(['?', '#']).next().unwrap_or("").trim();
    if s.is_empty() || s.contains("://") || s.starts_with("//") || s.starts_with("data:") || s.starts_with("blob:") {
        return None;
    }
    let s = s.trim_start_matches("./").trim_start_matches('/');
    (!s.split('/').any(|p| p == "..")).then(|| s.to_string())
}

/// The files mosio.json mixes: the `audio` list, every audio track clip and every video track clip that keeps its sound.
fn mixed_files(p: &Project) -> HashSet<String> {
    let mut set: HashSet<String> = p.audio.iter().map(|a| a.src.clone()).collect();
    for t in &p.tracks {
        for c in &t.clips {
            if t.kind == "audio" || c.audio != Some(false) {
                set.insert(c.src.clone());
            }
        }
    }
    set
}

/// Scene documents larger than this are not scanned (the lint has the same bound).
const MAX_SCENE_BYTES: u64 = 8 << 20;

/// `W_SCENE_AUDIO_NOT_MIXED`, once per sounding element of a scene whose file mosio.json does not mix: it plays
/// nothing in the render.
pub fn unmixed_issues(p: &Project, dir: &Path) -> Vec<Issue> {
    let mixed = mixed_files(p);
    let mut out = Vec::new();
    for s in &p.scenes {
        let f = dir.join(&s.src);
        if std::fs::metadata(&f).map_or(true, |m| m.len() > MAX_SCENE_BYTES) {
            continue;
        }
        let Ok(html) = std::fs::read_to_string(&f) else { continue };
        for t in media_tags(&html).into_iter().filter(MediaTag::sounds) {
            let file = t.src.as_deref().and_then(project_path);
            if file.as_ref().is_some_and(|f| mixed.contains(f)) {
                continue;
            }
            out.push(Issue {
                code: "W_SCENE_AUDIO_NOT_MIXED",
                message: format!(
                    "scene '{}' {}:{}: {} plays nothing in the render: Mosio mixes only the audio mosio.json declares",
                    s.id,
                    s.src,
                    t.line,
                    t.describe()
                ),
                fix: match file {
                    Some(f) => format!(
                        "add {f} to mosio.json as an audio track clip (or to \"audio\"), then remove the element; `mosio import-hyperframes` does this for HyperFrames projects"
                    ),
                    None => "copy the file into the project and add it to mosio.json as an audio track clip".into(),
                },
            });
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// Carrying HyperFrames media clips into audio tracks

/// What [`carry`] made of a document's sounding media: the audio tracks for mosio.json, the document without the
/// `<audio>` elements that were carried, a summary per clip and a note for everything that could not be carried.
pub struct Carried {
    pub tracks: Vec<Value>,
    pub html: String,
    pub clips: Vec<Value>,
    pub notes: Vec<String>,
}

fn num(t: &MediaTag, k: &str) -> Option<f64> {
    t.attr(k).and_then(|v| v.trim().trim_end_matches('s').parse::<f64>().ok()).filter(|v| v.is_finite())
}

/// A decimal string for `source_in` / `speed` (exact; a float would not be).
fn decimal(v: f64) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn clip_id(raw: Option<&str>, n: usize, used: &mut HashSet<String>) -> String {
    let base: String = raw
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let base = if base.is_empty() { format!("audio-{n}") } else { base };
    let mut id = base.clone();
    let mut k = 2;
    while !used.insert(id.clone()) {
        id = format!("{base}-{k}");
        k += 1;
    }
    id
}

/// Carry every sounding `<audio>` and `<video data-has-audio="true">` clip of a HyperFrames composition into
/// mosio.json audio tracks: `data-start` and `data-duration` (seconds; no duration: to the end of the composition),
/// `data-media-start` (the in-point), `data-playback-rate`, `data-volume` (1 = 0 dB, 0 = muted) and
/// `data-fade-in`/`data-fade-out`. `files` are the project files the import copied; a clip whose file is not among them
/// (a URL, a missing file) is left in the document and named in the notes, as is anything else that cannot be carried.
/// Clips on one HyperFrames track share an audio track unless they overlap. A `<video>` keeps its element (its
/// pictures); its sound is carried from the same file.
pub fn carry(html: &str, dur: f64, fps: u32, files: &[String]) -> Carried {
    let total = (dur * fps as f64).round() as i64;
    let frame = |s: f64| (s * fps as f64).round() as i64;
    let mut notes = Vec::new();
    let mut used = HashSet::new();
    let mut lanes: BTreeMap<String, Vec<Vec<Value>>> = BTreeMap::new();
    let mut summary = Vec::new();
    let mut remove: Vec<(usize, usize)> = Vec::new();
    for (n, t) in media_tags(html).into_iter().enumerate() {
        let what = t.describe();
        if !t.sounds() {
            continue;
        }
        let Some(src) = t.src.as_deref() else {
            notes.push(format!("{what} (index.html line {}) has no src: not carried", t.line));
            continue;
        };
        let Some(file) = project_path(src).filter(|f| files.contains(f)) else {
            notes.push(format!(
                "{what} (index.html line {}): {src} is not a file in the project (only project files can be mixed): not carried, the render has no sound from it",
                t.line
            ));
            continue;
        };
        let start = frame(num(&t, "data-start").unwrap_or(0.0).max(0.0));
        if start >= total {
            notes.push(format!("{what} starts at or after the end of the composition: not carried"));
            continue;
        }
        let mut frames = num(&t, "data-duration").map_or(total - start, |d| frame(d).max(1));
        if start + frames > total {
            notes.push(format!("{what} runs past the end of the composition: carried up to the end"));
            frames = total - start;
        }
        let rate = num(&t, "data-playback-rate").unwrap_or(1.0);
        if !(0.25..=8.0).contains(&rate) {
            notes.push(format!("{what}: data-playback-rate {rate} is outside what Mosio mixes (0.25 to 8): not carried"));
            continue;
        }
        let mut clip = json!({ "id": clip_id(t.id(), n + 1, &mut used), "src": file, "start": start, "frames": frames });
        if let Some(i) = num(&t, "data-media-start").filter(|v| *v > 0.0) {
            clip["source_in"] = json!(decimal(i));
        }
        if (rate - 1.0).abs() > 1e-9 {
            clip["speed"] = json!(decimal(rate));
        }
        match num(&t, "data-volume") {
            Some(v) if v <= 0.0 => clip["mute"] = json!(true),
            Some(v) if (v - 1.0).abs() > 1e-9 => clip["gain_db"] = json!((20.0 * v.log10() * 100.0).round() / 100.0),
            _ => {}
        }
        let (mut fin, mut fout) =
            (num(&t, "data-fade-in").map_or(0, |s| frame(s).max(0)), num(&t, "data-fade-out").map_or(0, |s| frame(s).max(0)));
        if fin + fout > frames {
            notes.push(format!("{what}: its fades are longer than the clip: shortened to fit"));
            let k = frames as f64 / (fin + fout) as f64;
            (fin, fout) = ((fin as f64 * k).floor() as i64, (fout as f64 * k).floor() as i64);
        }
        if fin > 0 {
            clip["fade_in"] = json!(fin);
        }
        if fout > 0 {
            clip["fade_out"] = json!(fout);
        }
        if t.attr("data-automation").is_some() {
            notes.push(format!("{what}: its volume automation is not carried (the clip plays at its data-volume)"));
        }
        if t.attr("loop").is_some() {
            notes.push(format!("{what}: loop is not carried (the file plays once)"));
        }
        let lane = t.attr("data-track-index").unwrap_or("").to_string();
        summary
            .push(json!({ "id": clip["id"], "src": file, "start_s": start as f64 / fps as f64, "duration_s": frames as f64 / fps as f64,
            "from": what }));
        // overlapping clips on one track would be crossfaded by the mixer: such a clip gets a track of its own
        let tracks = lanes.entry(lane).or_default();
        let free = tracks.iter_mut().find(|clips| {
            clips.iter().all(|c| {
                let (a, b) = (c["start"].as_i64().unwrap_or(0), c["start"].as_i64().unwrap_or(0) + c["frames"].as_i64().unwrap_or(0));
                start >= b || start + frames <= a
            })
        });
        match free {
            Some(clips) => clips.push(clip),
            None => tracks.push(vec![clip]),
        }
        if t.kind == "audio" {
            remove.push(t.span);
        }
    }
    let mut tracks = Vec::new();
    for (lane, groups) in lanes {
        for (k, clips) in groups.into_iter().enumerate() {
            let base = if lane.is_empty() { "audio".to_string() } else { format!("audio-{}", crate::hyperframes::scene_id(&lane)) };
            let id = if k == 0 { base } else { format!("{base}-{}", k + 1) };
            tracks.push(json!({ "id": id, "kind": "audio", "clips": clips }));
        }
    }
    let mut out = html.to_string();
    for (a, b) in remove.into_iter().rev() {
        out.replace_range(a..b, "");
    }
    if !summary.is_empty() {
        notes.push(format!(
            "{} audio clip(s) carried into mosio.json audio tracks (start, duration, in-point, rate, volume, fades); their <audio> elements were removed from the scenes",
            summary.len()
        ));
    }
    Carried { tracks, html: out, clips: summary, notes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_tags_skip_comments_and_scripts_and_find_sources() {
        let html = r#"<body><!-- <audio src="x.wav"></audio> --><script>var s = '<audio src="y.wav">';</script>
<audio class="clip" id="a1" data-start="1" src="./assets/a.wav"></audio>
<audio id="a2"><source src="assets/b.mp3" type="audio/mpeg"></audio>
<video id="v" src="clip.mp4" muted></video><video id="w" src="w.mp4" data-has-audio="true"/></body>"#;
        let tags = media_tags(html);
        assert_eq!(tags.iter().map(|t| t.id().unwrap()).collect::<Vec<_>>(), ["a1", "a2", "v", "w"]);
        assert_eq!(tags[0].src.as_deref(), Some("./assets/a.wav"));
        assert_eq!(tags[1].src.as_deref(), Some("assets/b.mp3"));
        assert_eq!(tags.iter().map(MediaTag::sounds).collect::<Vec<_>>(), [true, true, false, true]);
        assert_eq!(&html[tags[0].span.0..tags[0].span.1], r#"<audio class="clip" id="a1" data-start="1" src="./assets/a.wav"></audio>"#);
        assert_eq!(project_path("./assets/a.wav?v=2").as_deref(), Some("assets/a.wav"));
        assert_eq!(project_path("https://x.test/a.wav"), None);
        assert_eq!(project_path("../a.wav"), None);
    }

    #[test]
    fn clips_carry_timing_trim_rate_volume_and_fades() {
        let html = r#"<div data-composition-id="m" data-duration="10">
<audio class="clip" id="vo" data-start="0" data-duration="4" data-track-index="1" data-volume="0.5" data-fade-out="0.5" src="assets/vo.wav"></audio>
<audio class="clip" id="vo2" data-start="4" data-duration="4" data-track-index="1" data-media-start="1.25" data-playback-rate="1.5" src="assets/vo.wav"></audio>
<audio class="clip" id="bed" data-start="2" data-track-index="1" data-volume="0" src="assets/bed.mp3" loop></audio>
<audio class="clip" id="far" data-start="3" src="https://cdn.test/x.wav"></audio>
<video id="cam" class="clip" data-start="8" data-duration="5" data-has-audio="true" src="assets/cam.mp4"></video></div>"#;
        let files = ["assets/vo.wav", "assets/bed.mp3", "assets/cam.mp4"].map(String::from);
        let c = carry(html, 10.0, 30, &files);
        let clips: Vec<&Value> = c.tracks.iter().flat_map(|t| t["clips"].as_array().unwrap()).collect();
        let by = |id: &str| clips.iter().find(|c| c["id"] == id).copied().unwrap_or_else(|| panic!("{id} in {clips:?}"));
        assert_eq!(by("vo")["start"], 0);
        assert_eq!(by("vo")["frames"], 120);
        assert_eq!(by("vo")["gain_db"], -6.02);
        assert_eq!(by("vo")["fade_out"], 15);
        assert_eq!(by("vo2")["source_in"], "1.25");
        assert_eq!(by("vo2")["speed"], "1.5");
        assert_eq!(by("bed")["mute"], true);
        assert_eq!(by("bed")["frames"], 240, "no duration: to the end of the composition");
        assert_eq!(by("cam")["frames"], 60, "clamped to the end");
        // vo and vo2 share track 1; bed overlaps them and gets its own track
        assert_eq!(c.tracks.iter().map(|t| t["id"].as_str().unwrap()).collect::<Vec<_>>(), ["audio", "audio-1", "audio-1-2"]);
        assert!(c.notes.iter().any(|n| n.contains("https://cdn.test/x.wav") && n.contains("not carried")), "{:?}", c.notes);
        assert!(c.notes.iter().any(|n| n.contains("loop is not carried")));
        assert!(c.notes.iter().any(|n| n.contains("runs past the end")));
        assert!(!c.html.contains("assets/vo.wav") && !c.html.contains("assets/bed.mp3"), "carried <audio> elements are removed");
        assert!(c.html.contains("https://cdn.test/x.wav"), "an element that was not carried stays (and check warns about it)");
        assert!(c.html.contains("assets/cam.mp4"), "a <video> keeps its pictures");
    }
}
