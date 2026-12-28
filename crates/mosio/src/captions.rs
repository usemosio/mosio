//! Native captions (NM4): SRT / WebVTT parsing (cues are part of window cache keys, so editing one cue only
//! invalidates the windows it overlaps) and rendering with libass onto transparent RGBA frames. Fonts come only from
//! declared project files (`fontsdir`), never from the system. Other rich, animated captions stay in HTML scenes.
//!
//! User caption bytes never reach an FFmpeg demuxer: SRT/VTT cues are parsed here and written out as a
//! Mosio-generated ASS script; a user `.ass`/`.ssa` script is validated (it must start with `[Script Info]`, no
//! embedded `[Fonts]`/`[Graphics]`). Both are rendered by FFmpeg's `ass` filter, which reads the script with libass
//! (`ass_read_file`) instead of `avformat_open_input` (the `subtitles` filter autodetects any demuxer: DASH, concat,
//! HLS and their network references).
//!
//! The `word-highlight` style preset turns word timings (a `.json` word list, WebVTT inline timestamps, or cue text
//! spread over the cue by length) into pages of a few words with the spoken word highlighted, still as one
//! Mosio-generated ASS script rendered by the same libass path (docs/media/WORD-CAPTIONS.md).

use crate::project::CaptionTrack;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cue {
    pub start_us: i64,
    pub end_us: i64,
    pub text: String,
    /// word-preset pages only: the page's words with their timings (part of window cache keys)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Word {
    pub start_us: i64,
    pub end_us: i64,
    pub text: String,
    /// a space before this word on its line (false between CJK characters)
    pub space: bool,
    /// this word starts a new line of its page (set by pagination)
    pub br: bool,
}

fn ts(s: &str) -> Result<i64> {
    // 00:01:02,345 | 01:02.345 | 00:01:02.345
    let s = s.trim().replace(',', ".");
    let (hms, ms) = s.split_once('.').unwrap_or((&s, "0"));
    let parts: Vec<i64> =
        hms.split(':').map(|p| p.trim().parse::<i64>()).collect::<Result<_, _>>().context("E_CAPTION_PARSE: timestamp")?;
    let secs = match parts.as_slice() {
        [h, m, s] => h.checked_mul(3600).zip(m.checked_mul(60)).and_then(|(h, m)| h.checked_add(m)).and_then(|x| x.checked_add(*s)),
        [m, s] => m.checked_mul(60).and_then(|m| m.checked_add(*s)),
        _ => bail!("E_CAPTION_PARSE: timestamp '{s}'"),
    };
    // at most three fractional digits, all ASCII (slicing by bytes would split a multi-byte character)
    let frac: String = ms.chars().take(3).collect();
    ensure!(frac.chars().all(|c| c.is_ascii_digit()), "E_CAPTION_PARSE: timestamp '{s}'");
    let ms = format!("{frac:0<3}").parse::<i64>()?;
    secs.and_then(|s| s.checked_mul(1_000_000)).and_then(|us| us.checked_add(ms * 1000)).context("E_CAPTION_PARSE: timestamp out of range")
}

/// Parse SRT or WebVTT cues. ASS files are not parsed (styled scripts go to libass as they are).
pub fn parse(text: &str) -> Result<Vec<Cue>> {
    // a lone CR is a line break for libass, so it is one here too: it can never start an ASS line
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut cues = Vec::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        let Some(ti) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let Some((a, b)) = lines[ti].split_once("-->") else { bail!("E_CAPTION_PARSE: cue timing line without '-->'") };
        let b = b.split_whitespace().next().unwrap_or("");
        let (start_us, end_us) = (ts(a)?, ts(b)?);
        ensure!(end_us > start_us, "E_CAPTION_PARSE: cue ends before it starts at {}", lines[ti]);
        cues.push(Cue { start_us, end_us, text: lines[ti + 1..].join("\n"), words: Vec::new() });
    }
    ensure!(!cues.is_empty() || !text.contains("-->"), "E_CAPTION_PARSE: no cues");
    Ok(cues)
}

pub fn is_ass(src: &str) -> bool {
    src.ends_with(".ass") || src.ends_with(".ssa")
}

/// Caption files are small text: anything bigger is refused before it is read.
pub const MAX_CAPTION_BYTES: u64 = 4 << 20;

fn read_caption(p: &Path) -> Result<String> {
    let m = std::fs::metadata(p).with_context(|| format!("E_ASSET_MISSING: {}", p.display()))?;
    ensure!(
        m.is_file() && m.len() <= MAX_CAPTION_BYTES,
        "E_CAPTION_PARSE: {} is not a caption file under {MAX_CAPTION_BYTES} bytes",
        p.display()
    );
    let b = std::fs::read(p).with_context(|| format!("E_ASSET_MISSING: {}", p.display()))?;
    String::from_utf8(b).map_err(|_| anyhow::anyhow!("E_CAPTION_PARSE: {} is not UTF-8 text", p.display()))
}

/// A user ASS/SSA script is accepted only when it looks like one: `[Script Info]` first, only the standard
/// sections, no embedded fonts or graphics (they would bypass the declared-font isolation).
pub fn check_ass(text: &str) -> Result<()> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    ensure!(t.starts_with("[Script Info]"), "E_CAPTION_PARSE: an ASS/SSA script must start with [Script Info]");
    // libass splits lines on CR as well as LF
    for line in t.split(['\n', '\r']) {
        let l = line.trim();
        if l.starts_with('[') {
            ensure!(
                matches!(
                    l.to_ascii_lowercase().as_str(),
                    "[script info]" | "[v4+ styles]" | "[v4 styles]" | "[events]" | "[aegisub project garbage]"
                ),
                "E_CAPTION_PARSE: ASS section {l} is not allowed (embedded fonts and graphics are refused)"
            );
        }
    }
    Ok(())
}

pub fn load(dir: &Path, c: &CaptionTrack, w: u32, h: u32) -> Result<Option<Vec<Cue>>> {
    let text = read_caption(&dir.join(&c.src))?;
    if is_ass(&c.src) {
        check_ass(&text)?;
        return Ok(None);
    }
    Ok(Some(cues_from_text(c, &text, w, h)?))
}

/// The cues a non-ASS track renders at output size `w`x`h`: SRT/VTT cues, or word-preset pages (their line breaks
/// depend on the output width).
pub fn cues_from_text(c: &CaptionTrack, text: &str, w: u32, h: u32) -> Result<Vec<Cue>> {
    if !is_words(c) {
        return parse(text);
    }
    let groups = if c.src.ends_with(".json") { vec![parse_words_json(text)?] } else { words_from_cues(&parse(text)?)? };
    let (per_line, lines) = page_words(c);
    let (_, lr, _) = word_layout(c, w, h);
    let size = c.style.size_px.unwrap_or(56).max(1);
    let line_units = (w.saturating_sub(2 * lr) as u64 * 100 / size as u64).max(100);
    let pages = paginate(&groups, per_line, lines, line_units);
    // every word event repeats its page: refuse scripts that would grow far past the input
    let est: usize = pages.iter().map(|p| p.words.len() * (p.text.len() + 200)).sum();
    ensure!(
        est <= MAX_SCRIPT_BYTES,
        "E_CAPTION_WORDS: the word captions would generate a {} MiB script (limit {} MiB); use fewer words per page or split the track",
        est >> 20,
        MAX_SCRIPT_BYTES >> 20
    );
    Ok(pages)
}

// ---- word-by-word captions (style preset "word-highlight") ----

pub const WORD_PRESET: &str = "word-highlight";
/// Bumped when the word layout or event format changes (part of the window cache key for word-preset tracks).
pub const WORD_RENDERER: &str = "word-preset-v3";
/// A pause this long (or a sentence end) starts a new page.
const PAGE_GAP_US: i64 = 600_000;
const MAX_WORDS: usize = 20_000;
const MAX_WORD_CHARS: usize = 64;
const MAX_SCRIPT_BYTES: usize = 32 << 20;

pub fn is_words(c: &CaptionTrack) -> bool {
    c.style.preset.is_some()
}

fn page_words(c: &CaptionTrack) -> (usize, usize) {
    (c.style.max_words_per_line.unwrap_or(3).clamp(1, 8) as usize, c.style.max_lines.unwrap_or(2).clamp(1, 3) as usize)
}

/// Characters written without spaces between them (Han, kana): each is its own word unit.
fn is_cjk_unit(ch: char) -> bool {
    matches!(ch as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}

/// CJK punctuation and fullwidth forms: they stay attached to the unit before them.
fn is_cjk_punct(ch: char) -> bool {
    matches!(ch as u32, 0x3000..=0x303F | 0xFF00..=0xFFEF)
}

/// Approximate advance in hundredths of an em: wide (CJK, Hangul, fullwidth) 100, other 62.
fn char_units(ch: char) -> u64 {
    if is_cjk_unit(ch) || is_cjk_punct(ch) || matches!(ch as u32, 0x1100..=0x11FF | 0xAC00..=0xD7AF) { 100 } else { 62 }
}

fn units(s: &str) -> u64 {
    s.chars().map(char_units).sum()
}

const SPACE_UNITS: u64 = 28;

/// A whitespace-free token split into word units: CJK characters one by one (punctuation stays with the character
/// before it), other runs whole.
fn split_units(token: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for ch in token.chars() {
        let last_cjk = out.last().and_then(|u| u.chars().last()).is_some_and(|l| is_cjk_unit(l) || is_cjk_punct(l));
        let new = match out.last() {
            None => true,
            Some(_) if is_cjk_punct(ch) => false,
            Some(_) => is_cjk_unit(ch) || last_cjk,
        };
        if new {
            out.push(String::new());
        }
        if let Some(u) = out.last_mut() {
            u.push(ch);
        }
    }
    out
}

/// Push `token` timed [t0, t1) as word units (time shared by length); `space` is the space before the first unit.
fn push_units(out: &mut Vec<Word>, token: &str, t0: i64, t1: i64, space: bool) {
    let us = split_units(token);
    let total: i64 = us.iter().map(|u| u.chars().count() as i64).sum::<i64>().max(1);
    let at = |c: i64| t0 + ((t1 - t0) as i128 * c as i128 / total as i128) as i64;
    let mut acc = 0;
    for (k, u) in us.into_iter().enumerate() {
        let n = u.chars().count() as i64;
        let (a, b) = (at(acc), at(acc + n));
        out.push(Word { start_us: a, end_us: b.max(a + 1), text: u, space: space && k == 0, br: false });
        acc += n;
    }
}

/// No space between two CJK units, as in running CJK text.
fn spaced(prev: Option<&Word>, next: &str) -> bool {
    let cjk = |c: char| is_cjk_unit(c) || is_cjk_punct(c);
    match (prev.and_then(|p| p.text.chars().last()), next.chars().next()) {
        (None, _) => false,
        (Some(a), Some(b)) => !(cjk(a) && cjk(b)),
        _ => true,
    }
}

/// Validation for the word preset fields (`mosio check`): (code, message, fix).
pub fn check_preset(c: &CaptionTrack) -> Vec<(&'static str, String, &'static str)> {
    let s = &c.style;
    let mut out = Vec::new();
    let Some(preset) = &s.preset else {
        let set: Vec<&str> = [
            ("highlight_color", s.highlight_color.is_some()),
            ("pop", s.pop.is_some()),
            ("max_words_per_line", s.max_words_per_line.is_some()),
            ("max_lines", s.max_lines.is_some()),
            ("position", s.position.is_some()),
            ("safe_area", s.safe_area.is_some()),
        ]
        .into_iter()
        .filter_map(|(k, on)| on.then_some(k))
        .collect();
        if !set.is_empty() {
            out.push((
                "E_CAPTION_STYLE",
                format!("captions '{}' set {set:?}, which apply only with a preset", c.id),
                "add \"preset\": \"word-highlight\"",
            ));
        }
        return out;
    };
    if preset != WORD_PRESET {
        out.push(("E_CAPTION_PRESET", format!("captions '{}' preset '{preset}' is unknown", c.id), "use \"word-highlight\""));
    }
    if is_ass(&c.src) {
        out.push((
            "E_CAPTION_PRESET",
            format!("captions '{}' use a preset with an ASS script {}", c.id, c.src),
            "use .json word timings, .vtt or .srt",
        ));
    }
    if let Some(v) = &s.highlight_color
        && !valid_color(v)
    {
        out.push(("E_CAPTION_STYLE", format!("captions '{}' highlight_color '{v}' is not #RRGGBB", c.id), "use a hex colour like #FFD400"));
    }
    if let Some(n) = s.max_words_per_line
        && !(1..=8).contains(&n)
    {
        out.push(("E_CAPTION_STYLE", format!("captions '{}' max_words_per_line {n}", c.id), "use 1..=8"));
    }
    if let Some(n) = s.max_lines
        && !(1..=3).contains(&n)
    {
        out.push(("E_CAPTION_STYLE", format!("captions '{}' max_lines {n}", c.id), "use 1..=3"));
    }
    if let Some(p) = &s.punctuation
        && !matches!(p.as_str(), "trim" | "keep")
    {
        out.push(("E_CAPTION_STYLE", format!("captions '{}' punctuation '{p}'", c.id), "use trim or keep"));
    }
    if let Some(p) = &s.position
        && !matches!(p.as_str(), "bottom" | "center" | "top")
    {
        out.push(("E_CAPTION_STYLE", format!("captions '{}' position '{p}'", c.id), "use bottom, center or top"));
    }
    out
}

#[derive(Deserialize)]
struct WordFile {
    words: Vec<WordIn>,
}

#[derive(Deserialize)]
struct WordIn {
    #[serde(alias = "word")]
    text: String,
    /// seconds (`start_s`/`end_s` as `mosio media transcribe --json` writes them)
    #[serde(alias = "start_s")]
    start: f64,
    #[serde(alias = "end_s")]
    end: f64,
}

fn secs_us(v: f64) -> Option<i64> {
    (v.is_finite() && (0.0..1e6).contains(&v)).then(|| (v * 1e6).round() as i64)
}

/// A `.json` word list: `{"words": [{"text": "Hey", "start": 0.0, "end": 0.32}, ...]}` (seconds; `word` is accepted
/// for `text` and `start_s`/`end_s` for the times, so a `mosio.transcript/1` document reads as it is; other fields are
/// ignored). Words must be in order; an end past the next start is cut back to it.
pub fn parse_words_json(text: &str) -> Result<Vec<Word>> {
    let f: WordFile = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| anyhow::anyhow!("E_CAPTION_WORDS: {e}"))?;
    ensure!(!f.words.is_empty(), "E_CAPTION_WORDS: the word list is empty");
    ensure!(f.words.len() <= MAX_WORDS, "E_CAPTION_WORDS: more than {MAX_WORDS} words");
    let mut timed: Vec<(&str, i64, i64)> = Vec::with_capacity(f.words.len());
    for (i, w) in f.words.iter().enumerate() {
        let t = w.text.trim();
        ensure!(!t.is_empty() && !t.contains(char::is_whitespace), "E_CAPTION_WORDS: word {i} is empty or contains whitespace");
        ensure!(
            !t.chars().any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}')),
            "E_CAPTION_WORDS: word {i} contains a control character"
        );
        ensure!(t.chars().count() <= MAX_WORD_CHARS, "E_CAPTION_WORDS: word {i} is longer than {MAX_WORD_CHARS} characters");
        let (Some(a), Some(b)) = (secs_us(w.start), secs_us(w.end)) else { bail!("E_CAPTION_WORDS: word {i} '{t}' has an invalid time") };
        ensure!(b > a, "E_CAPTION_WORDS: word {i} '{t}' ends at or before it starts");
        if let Some(p) = timed.last_mut() {
            ensure!(a >= p.1, "E_CAPTION_WORDS: word {i} '{t}' starts before the word before it");
            // an end past the next start is cut back to it
            p.2 = p.2.min(a).max(p.1 + 1);
        }
        timed.push((t, a, b));
    }
    let mut out: Vec<Word> = Vec::with_capacity(timed.len());
    for (t, a, b) in timed {
        let space = spaced(out.last(), t);
        push_units(&mut out, t, a, b, space);
    }
    ensure!(out.len() <= MAX_WORDS, "E_CAPTION_WORDS: more than {MAX_WORDS} words");
    Ok(out)
}

/// Words of SRT/VTT cues, one group per cue. Cues are taken in time order and each is cut at the next cue's start
/// (rolling, overlapping cues as in auto-generated WebVTT never draw outside their own interval). WebVTT inline
/// timestamps (`<00:00:01.200>`) start the words after them; words between two known times share that span in
/// proportion to their length. Other tags are dropped.
pub fn words_from_cues(cues: &[Cue]) -> Result<Vec<Vec<Word>>> {
    let mut sorted: Vec<&Cue> = cues.iter().collect();
    sorted.sort_by_key(|q| q.start_us);
    let (mut groups, mut count) = (Vec::new(), 0usize);
    for (qi, q) in sorted.iter().enumerate() {
        // (start, text) segments split at inline timestamps
        let mut segs: Vec<(i64, String)> = Vec::new();
        let (mut t_cur, mut cur) = (q.start_us, String::new());
        let mut rest = q.text.as_str();
        while let Some(i) = rest.find('<') {
            cur.push_str(&rest[..i]);
            let Some(j) = rest[i..].find('>') else {
                rest = &rest[i..];
                break;
            };
            let tag = &rest[i + 1..i + j];
            if tag.starts_with(|ch: char| ch.is_ascii_digit()) {
                let t = ts(tag)?;
                ensure!(t >= t_cur && t <= q.end_us, "E_CAPTION_WORDS: inline timestamp <{tag}> is out of order or outside its cue");
                segs.push((t_cur, std::mem::take(&mut cur)));
                t_cur = t;
            } else {
                cur.push(' ');
            }
            rest = &rest[i + j + 1..];
        }
        cur.push_str(rest);
        segs.push((t_cur, cur));
        let mut g: Vec<Word> = Vec::new();
        for (k, (t0, txt)) in segs.iter().enumerate() {
            let t1 = segs.get(k + 1).map_or(q.end_us, |s| s.0);
            let ws: Vec<&str> = txt.split_whitespace().collect();
            let total: i64 = ws.iter().map(|w| w.chars().count() as i64).sum();
            let mut acc = 0i64;
            for w in ws {
                let n = w.chars().count() as i64;
                let at = |c: i64| t0 + ((t1 - t0) as i128 * c as i128 / total.max(1) as i128) as i64;
                let space = spaced(g.last(), w);
                push_units(&mut g, w, at(acc), at(acc + n).max(at(acc) + 1), space);
                acc += n;
            }
        }
        // the next cue (in time order) starts this cue's successor: nothing of this one is drawn after it
        if let Some(next) = sorted.get(qi + 1).map(|n| n.start_us) {
            g.retain(|w| w.start_us < next);
            for w in &mut g {
                w.end_us = w.end_us.min(next);
            }
        }
        count += g.len();
        ensure!(count <= MAX_WORDS, "E_CAPTION_WORDS: more than {MAX_WORDS} words");
        if !g.is_empty() {
            groups.push(g);
        }
    }
    Ok(groups)
}

/// Pages of at most `per_line` words per line and `lines` lines, lines also broken by width (`line_units`,
/// hundredths of an em, so unspaced CJK wraps too). A sentence end or a pause also ends a page. A page shows until
/// its last word ends, never past the next page's start; the words' line breaks are set (`br`).
pub fn paginate(groups: &[Vec<Word>], per_line: usize, lines: usize, line_units: u64) -> Vec<Cue> {
    let mut pages: Vec<Vec<Word>> = Vec::new();
    for g in groups {
        let mut cur: Vec<Word> = Vec::new();
        let (mut line, mut in_line, mut line_w) = (0usize, 0usize, 0u64);
        for (i, w) in g.iter().enumerate() {
            let mut w = w.clone();
            // centisecond times (ASS resolution): events and the page interval in window keys agree exactly
            (w.start_us, w.end_us) = (cs_round(w.start_us), cs_round(w.end_us));
            let ww = units(&w.text);
            let add = ww + if w.space && in_line > 0 { SPACE_UNITS } else { 0 };
            if in_line > 0 && (in_line == per_line || line_w + add > line_units) {
                if line + 1 == lines {
                    pages.push(std::mem::take(&mut cur));
                    line = 0;
                } else {
                    line += 1;
                }
                (in_line, line_w) = (0, 0);
            }
            w.br = in_line == 0 && !cur.is_empty();
            line_w += if in_line == 0 { ww } else { add };
            in_line += 1;
            cur.push(w);
            let last = cur.last().map_or("", |x| x.text.as_str());
            let sentence = last.ends_with(['.', '!', '?', '。', '！', '？']);
            let pause = g.get(i + 1).is_some_and(|n| n.start_us - g[i].end_us >= PAGE_GAP_US);
            if sentence || pause {
                pages.push(std::mem::take(&mut cur));
                (line, in_line, line_w) = (0, 0, 0);
            }
        }
        if !cur.is_empty() {
            pages.push(cur);
        }
    }
    pages.retain(|p| !p.is_empty());
    let starts: Vec<i64> = pages.iter().map(|p| p[0].start_us).collect();
    pages
        .into_iter()
        .enumerate()
        .map(|(i, mut words)| {
            words[0].br = false;
            let mut end = words.last().map_or(0, |w| w.end_us);
            if let Some(&next) = starts.get(i + 1) {
                end = end.min(next).max(words[0].start_us + 1);
            }
            let mut text = String::new();
            for (j, w) in words.iter().enumerate() {
                if j > 0 {
                    text.push_str(if w.br {
                        "\n"
                    } else if w.space {
                        " "
                    } else {
                        ""
                    });
                }
                text.push_str(&w.text);
            }
            Cue { start_us: words[0].start_us, end_us: end, text, words }
        })
        .collect()
}

/// Alignment and margins (L, R, V) of a word-preset track: safe areas keep vertical video captions clear of the
/// platform UI (bottom bar, side buttons). The outline is added so the drawn glyphs, not only the text box, stay out.
fn word_layout(c: &CaptionTrack, w: u32, h: u32) -> (u32, u32, u32) {
    let s = &c.style;
    let pos = s.position.as_deref().unwrap_or("bottom");
    let align = match pos {
        "top" => 8,
        "center" => 5,
        _ => 2,
    };
    let mv = s.margin_v_px.unwrap_or(120);
    if !s.safe_area.unwrap_or(true) {
        return (align, 40, mv);
    }
    let ol = s.outline_px.unwrap_or(3);
    let portrait = h > w;
    let safe_v = match (portrait, pos) {
        (_, "center") => 0,
        (true, "top") => h * 15 / 100 + ol,
        (true, _) => h * 24 / 100 + ol,
        (false, _) => h * 8 / 100 + ol,
    };
    (align, w * if portrait { 12 } else { 6 } / 100 + ol, mv.max(safe_v))
}

/// The text a word shows with `punctuation: trim`: edge punctuation off, `?` and `!` kept, inner marks kept
/// ("it's", "3.5"), and a trailing full stop kept on an abbreviation that has another one ("U.S.").
pub fn trim_punct(t: &str) -> String {
    const LEAD: &[char] = &[
        '"', '\u{201C}', '\u{201D}', '\u{2018}', '(', '[', '\u{00BF}', '\u{00A1}', '\u{00AB}', '\u{2039}', '\u{2014}', '\u{2013}',
        '\u{2026}',
    ];
    const TRAIL: &[char] = &[
        ',', '.', ';', ':', '"', '\u{201C}', '\u{201D}', ')', ']', '\u{00BB}', '\u{203A}', '\u{2014}', '\u{2013}', '\u{2026}', '\u{FF0C}',
        '\u{3001}', '\u{3002}', '\u{FF1B}', '\u{FF1A}',
    ];
    let s = t.trim_start_matches(LEAD);
    let mut end = s.len();
    for (i, ch) in s.char_indices().rev() {
        if !TRAIL.contains(&ch) {
            break;
        }
        // "U.S." keeps its last full stop: the token has another one before it
        if ch == '.' && s[..i].trim_end_matches('.').contains('.') {
            break;
        }
        end = i;
    }
    let out = &s[..end];
    if out.chars().any(char::is_alphanumeric) { out.to_string() } else { String::new() }
}

/// One event per word: the whole page with that word highlighted, from the word's start until the next word starts,
/// always inside the page's interval (the interval window cache keys and layer activity use).
fn word_events(c: &CaptionTrack, pages: &[Cue], off_us: i64, out: &mut String) {
    let s = &c.style;
    let hl = ass_color(s.highlight_color.as_deref().unwrap_or("#FFD400"));
    let pop = s.pop.unwrap_or(true);
    let keep = s.punctuation.as_deref() == Some("keep");
    for p in pages {
        // what each word shows; a word that shows nothing (punctuation only) is skipped, its line break and space
        // move to the next word shown, and the word before it stays highlighted until the next word shown starts
        let mut shown: Vec<(usize, String, bool, bool)> = Vec::new();
        let (mut br, mut sp) = (false, false);
        for (j, x) in p.words.iter().enumerate() {
            let t = if keep { x.text.clone() } else { trim_punct(&x.text) };
            br |= x.br;
            sp |= x.space;
            if t.is_empty() {
                continue;
            }
            shown.push((j, t, br, sp));
            (br, sp) = (false, false);
        }
        for (n, (i, _, _, _)) in shown.iter().enumerate() {
            let w = &p.words[*i];
            let start = w.start_us.max(p.start_us);
            let end = shown.get(n + 1).map_or(p.end_us, |nw| p.words[nw.0].start_us).min(p.end_us);
            if end <= start {
                continue;
            }
            let mut text = String::from("{\\q2}");
            for (m, (_, xt, xbr, xsp)) in shown.iter().enumerate() {
                let x = (xt, *xbr, *xsp);
                if m > 0 {
                    text.push_str(if x.1 {
                        "\\N"
                    } else if x.2 {
                        " "
                    } else {
                        ""
                    });
                }
                if m == n {
                    text.push_str(&format!("{{\\c{hl}"));
                    if pop {
                        text.push_str("\\fscx70\\fscy70\\t(0,70,\\fscx112\\fscy112)\\t(70,140,\\fscx100\\fscy100)");
                    }
                    text.push('}');
                    text.push_str(&esc_ass(x.0));
                    text.push_str("{\\r}");
                } else {
                    text.push_str(&esc_ass(x.0));
                }
            }
            out.push_str(&format!("Dialogue: 0,{},{},Default,,0,0,0,,{text}\n", ass_time(start + off_us), ass_time(end + off_us)));
        }
    }
}

/// The filters around `ass` that move an ASS/SSA track by its offset (each with its leading comma; empty without an
/// offset): the frames pass libass on shifted timestamps and get their own back. `setpts` drops the stream's frame
/// rate, and FFmpeg would then write its default 25 fps and drop frames to fit, so `fps` states the rate again. It
/// passes every frame only when the timestamps are whole frames, so both are rounded: `setpts` cuts the fraction
/// off, and `15/TB/49` is a hair off 15, which put two frames on one timestamp (`fps` then dropped one, and
/// returned nothing for a window of one frame).
fn offset_filters(offset_frames: i32, fps: u32) -> (String, String) {
    if offset_frames == 0 {
        return (String::new(), String::new());
    }
    (format!(",setpts=round(PTS-{offset_frames}/TB/{fps})"), format!(",setpts=round(PTS+{offset_frames}/TB/{fps}),fps={fps}"))
}

/// Cues visible in global frames [f0, f1) (after the track's frame offset).
pub fn cues_in(cues: &[Cue], fps: u32, offset_frames: i32, f0: u64, f1: u64) -> Vec<Cue> {
    let off = offset_frames as i64 * 1_000_000 / fps as i64;
    let (t0, t1) = (f0 as i64 * 1_000_000 / fps as i64, f1 as i64 * 1_000_000 / fps as i64);
    cues.iter().filter(|c| c.end_us + off > t0 && c.start_us + off < t1).cloned().collect()
}

/// `#RRGGBB` (validated by `check_color`).
pub fn valid_color(hex: &str) -> bool {
    hex.len() == 7 && hex.starts_with('#') && hex[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn ass_color(hex: &str) -> String {
    // #RRGGBB -> &H00BBGGRR (anything else, refused by `check`, falls back to white instead of panicking)
    if !valid_color(hex) {
        return "&H00FFFFFF".into();
    }
    let h = &hex[1..];
    format!("&H00{}{}{}", &h[4..6], &h[2..4], &h[0..2]).to_uppercase()
}

fn cs_round(us: i64) -> i64 {
    (us.max(0) + 5_000) / 10_000 * 10_000
}

fn ass_time(us: i64) -> String {
    // H:MM:SS.cc, rounded to the nearest centisecond (ASS resolution)
    let cs = (us.max(0) + 5_000) / 10_000;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6_000 % 60, cs / 100 % 60, cs % 100)
}

/// Cue text as ASS event text: SRT/VTT <i>/<b>/<u> become ASS overrides, other tags are dropped, braces and
/// backslashes cannot start an override, line breaks become `\N`.
fn ass_text(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(i) = rest.find('<') {
        out.push_str(&esc_ass(&rest[..i]));
        let after = &rest[i..];
        match after.find('>') {
            Some(j) => {
                let tag = after[1..j].trim().to_ascii_lowercase();
                out.push_str(match tag.as_str() {
                    "i" => "{\\i1}",
                    "/i" => "{\\i0}",
                    "b" => "{\\b1}",
                    "/b" => "{\\b0}",
                    "u" => "{\\u1}",
                    "/u" => "{\\u0}",
                    _ => "",
                });
                rest = &after[j + 1..];
            }
            None => {
                out.push_str(&esc_ass(after));
                rest = "";
            }
        }
    }
    out.push_str(&esc_ass(rest));
    out
}

fn esc_ass(s: &str) -> String {
    s.replace('\\', "\u{29F5}").replace('{', "\u{FF5B}").replace('}', "\u{FF5D}").replace("\r\n", "\\N").replace(['\n', '\r'], "\\N")
}

/// The ASS script Mosio renders for SRT/VTT cues: the track style in output pixels (PlayRes = output size), the
/// track offset folded into the event times.
pub fn ass_script(c: &CaptionTrack, cues: &[Cue], w: u32, h: u32, fps: u32) -> String {
    let s = &c.style;
    let off_us = c.offset_frames as i64 * 1_000_000 / fps as i64;
    let (align, margin_lr, margin_v) = if is_words(c) { word_layout(c, w, h) } else { (2, 40, s.margin_v_px.unwrap_or(120)) };
    let mut out = format!(
        "[Script Info]\nScriptType: v4.00+\nPlayResX: {w}\nPlayResY: {h}\nWrapStyle: 0\nScaledBorderAndShadow: yes\n\n\
         [V4+ Styles]\nFormat: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, \
         Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n\
         Style: Default,{},{},{},&H000000FF,{},&H00000000,{},0,0,0,100,100,0,0,1,{},0,{align},{margin_lr},{margin_lr},{margin_v},1\n\n\
         [Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n",
        s.font.clone().unwrap_or_else(|| "Inter".into()),
        s.size_px.unwrap_or(56),
        ass_color(s.color.as_deref().unwrap_or("#FFFFFF")),
        ass_color(s.outline_color.as_deref().unwrap_or("#000000")),
        if s.bold.unwrap_or(true) { -1 } else { 0 },
        s.outline_px.unwrap_or(3),
    );
    if is_words(c) {
        word_events(c, cues, off_us, &mut out);
        return out;
    }
    for q in cues {
        out.push_str(&format!(
            "Dialogue: 0,{},{},Default,,0,0,0,,{}\n",
            ass_time(q.start_us + off_us),
            ass_time(q.end_us + off_us),
            ass_text(&q.text)
        ));
    }
    out
}

/// Streams RGBA caption overlay frames for global frames [f0, f1).
pub struct CaptionRender {
    child: Child,
    out: ChildStdout,
    frame_bytes: usize,
    ring: crate::ffjob::StderrRing,
    watchdog: crate::ffjob::Watchdog,
}

/// The faces of the caption track's font files, read from each file's `name` table ([`crate::fontname`]): no fc-scan
/// or fontconfig process, no system fonts involved, the same on every platform.
pub fn declared_faces(dir: &Path, c: &CaptionTrack) -> Result<Vec<crate::fontname::Face>> {
    let mut out = Vec::new();
    for f in &c.fonts {
        let bytes = std::fs::read(dir.join(f)).with_context(|| format!("E_ASSET_MISSING: {f}"))?;
        out.extend(crate::fontname::faces(&bytes).map_err(|why| anyhow::anyhow!("E_CAPTION_FONT: {f} is not a readable font: {why}"))?);
    }
    Ok(out)
}

/// Font families declared by the caption track's font files: every legacy and typographic family name, sorted.
pub fn declared_families(dir: &Path, c: &CaptionTrack) -> Result<Vec<String>> {
    Ok(crate::fontname::all_families(&declared_faces(dir, c)?))
}

/// The family the track asks for must be one of its declared fonts: libass otherwise falls back silently to
/// whatever is installed on the host, which changes pixels between machines.
pub fn check_font(dir: &Path, c: &CaptionTrack) -> Result<Vec<String>> {
    let fam = c.style.font.clone().unwrap_or_else(|| "Inter".into());
    ensure!(
        !fam.is_empty() && fam.chars().all(|ch| ch.is_ascii_alphanumeric() || " _-".contains(ch)),
        "E_CAPTION_FONT: font name '{fam}' may only contain letters, digits, space, '_' and '-'"
    );
    ensure!(
        !c.fonts.is_empty() || c.src.ends_with(".ass"),
        "E_CAPTION_FONT: captions '{}' declare no font files (system fonts are never used)",
        c.id
    );
    let fams = declared_families(dir, c)?;
    if !(c.src.ends_with(".ass") || c.src.ends_with(".ssa")) {
        ensure!(
            fams.iter().any(|f| f.eq_ignore_ascii_case(&fam)),
            "E_CAPTION_FONT: captions '{}' ask for '{fam}', declared fonts provide {:?}",
            c.id,
            fams
        );
    }
    Ok(fams)
}

/// The track as the generated script uses it, after [`check_font`]: the face is named by its legacy family (name ID
/// 1), because libass matches a `fontsdir` font by that name with every font provider (fontconfig on Linux,
/// DirectWrite on Windows, CoreText on macOS), while a typographic family ("Inter" for "Inter ExtraBold") is found
/// only through fontconfig. A user's ASS/SSA script is left as written.
pub fn script_track(dir: &Path, c: &CaptionTrack) -> Result<CaptionTrack> {
    check_font(dir, c)?;
    let mut c = c.clone();
    if !is_ass(&c.src) {
        let want = c.style.font.clone().unwrap_or_else(|| "Inter".into());
        if let Some(name) = crate::fontname::resolve(&declared_faces(dir, &c)?, &want, c.style.bold.unwrap_or(true)) {
            c.style.font = Some(name);
        }
    }
    Ok(c)
}

/// Unique name for a temporary file one directory above its target (same file system, so the rename is atomic, and
/// outside the fonts directory, so fontconfig never scans a half-written font). One process, many threads.
fn temp_next_to(dst: &Path) -> PathBuf {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = dst.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = dst.parent().and_then(Path::parent).or(dst.parent()).unwrap_or(Path::new("."));
    dir.join(format!(".{name}.{}-{n}.tmp", std::process::id()))
}

/// Copy `src` over `dst` by rename, so a reader that has `dst` open (or mapped) keeps the complete old file.
fn replace_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    let tmp = temp_next_to(dst);
    std::fs::copy(src, &tmp)?;
    std::fs::rename(&tmp, dst).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn write_replace(dst: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = temp_next_to(dst);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dst).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// What libass needs on disk for one caption track, and the filter text that draws it: hash-named copies in the work
/// directory (fonts, script), the fontconfig file that limits libass to them, and the `ass` filter with the track's
/// offset folded in.
struct Prepared {
    conf: PathBuf,
    /// `setpts` pair around the `ass` filter (empty without an offset), each with its leading comma
    shift: String,
    unshift: String,
    /// `ass=...`
    ass: String,
}

/// The script and filter of one track, laid out for `layout` (line breaks, sizes and margins in its pixels) and drawn on a
/// `raster` of the same shape: libass scales a script from its PlayRes to the frame, so a half-size draft shows the
/// captions of the full-size render.
fn prepare_scaled(dir: &Path, c: &CaptionTrack, layout: (u32, u32), raster: (u32, u32), fps: u32, work: &Path) -> Result<Prepared> {
    let (w, h) = layout;
    let c = &script_track(dir, c)?;
    // ffmpeg runs in the work directory; the fontconfig file it is given must not depend on that
    let work = &std::path::absolute(work)?;
    // every path in the filter graph is one Mosio chose and relative to the work directory, where ffmpeg runs:
    // hash-named copies, so no user text (project paths, asset names, a Windows drive letter) is ever parsed by
    // the filter-graph syntax
    let tag = blake3::hash(format!("{}|{}", c.id, c.src).as_bytes()).to_hex()[..16].to_string();
    let fonts = work.join(format!("fonts-{tag}"));
    std::fs::create_dir_all(&fonts)?;
    for (i, f) in c.fonts.iter().enumerate() {
        let src = dir.join(f);
        let ext = src.extension().and_then(|e| e.to_str()).filter(|e| e.chars().all(|ch| ch.is_ascii_alphanumeric())).unwrap_or("otf");
        let dst = fonts.join(format!("font-{i}.{ext}"));
        // always copied (a work directory left by a killed process with the same pid must not serve stale fonts),
        // and replaced atomically: the windows of one render share this directory and run at once, and a copy
        // that truncated the file in place cut it out from under another window's libass (ffmpeg died with no
        // message, E_CAPTION_RENDER "failed to fill whole buffer")
        replace_file(&src, &dst).with_context(|| format!("E_ASSET_MISSING: {}", src.display()))?;
    }
    // libass through fontconfig sees only this directory (no host fonts)
    let conf = fonts.join("fonts.conf");
    let xml = |p: &Path| p.display().to_string().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    write_replace(
        &conf,
        format!(
            "<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n<fontconfig><dir>{}</dir><cachedir>{}</cachedir></fontconfig>\n",
            xml(&fonts),
            xml(&fonts.join("cache"))
        )
        .as_bytes(),
    )?;
    // the script libass reads: generated by Mosio for SRT/VTT, a validated copy for ASS/SSA
    let text = read_caption(&dir.join(&c.src))?;
    let (script, shift, unshift) = if is_ass(&c.src) {
        check_ass(&text)?;
        let (sh, un) = offset_filters(c.offset_frames, fps);
        (text, sh, un)
    } else {
        let script = ass_script(c, &cues_from_text(c, &text, w, h)?, w, h, fps);
        // the generated script obeys the same rules as a user script, and every event is one line
        check_ass(&script)?;
        ensure!(!script.contains('\r'), "E_CAPTION_PARSE: generated script contains a carriage return");
        (script, String::new(), String::new())
    };
    let sub_name = format!("subs-{tag}-{}.ass", &blake3::hash(script.as_bytes()).to_hex()[..16]);
    write_replace(&work.join(&sub_name), script.as_bytes())?;
    let ass = format!("ass=filename='{sub_name}':fontsdir='fonts-{tag}':alpha=1:original_size={}x{}", raster.0, raster.1);
    Ok(Prepared { conf, shift, unshift, ass })
}

/// The filter text that burns every caption track into a `raster` video (libass, the same images as
/// [`CaptionRender`]), and the fontconfig file the FFmpeg that runs it must be given. The captions are laid out for
/// `layout`, as in [`prepare_scaled`]. Paths in the filter are relative to `work`, where that FFmpeg runs. None
/// without tracks.
pub fn burn_filter(
    dir: &Path,
    tracks: &[CaptionTrack],
    layout: (u32, u32),
    raster: (u32, u32),
    fps: u32,
    work: &Path,
) -> Result<Option<(String, PathBuf)>> {
    let mut chain = Vec::new();
    let mut conf = None;
    for c in tracks {
        let p = prepare_scaled(dir, c, layout, raster, fps, work)?;
        let parts = [p.shift.trim_start_matches(','), &p.ass, p.unshift.trim_start_matches(',')];
        chain.push(parts.iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(","));
        conf.get_or_insert(p.conf);
    }
    Ok(conf.map(|c| (chain.join(","), c)))
}

impl CaptionRender {
    #[cfg(test)]
    #[expect(clippy::too_many_arguments)]
    pub fn start(dir: &Path, c: &CaptionTrack, w: u32, h: u32, fps: u32, f0: u64, f1: u64, work: &Path) -> Result<CaptionRender> {
        Self::start_scaled(dir, c, (w, h), (w, h), fps, f0, f1, work)
    }

    /// [`CaptionRender::start`] for a raster smaller than the size the captions are laid out for (the half-size draft).
    #[expect(clippy::too_many_arguments)]
    pub fn start_scaled(
        dir: &Path,
        c: &CaptionTrack,
        layout: (u32, u32),
        (w, h): (u32, u32),
        fps: u32,
        f0: u64,
        f1: u64,
        work: &Path,
    ) -> Result<CaptionRender> {
        let work = &std::path::absolute(work)?;
        let Prepared { conf, shift, unshift, ass } = prepare_scaled(dir, c, layout, (w, h), fps, work)?;
        let vf = format!("trim=start_frame={f0}:end_frame={f1}{shift},{ass}{unshift},format=rgba");
        let mut cmd = crate::childenv::command("ffmpeg");
        cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-threads", "1", "-f", "lavfi", "-i"])
            .arg(format!("color=c=black@0.0:s={w}x{h}:r={fps},format=rgba"))
            .args(["-vf", &vf, "-frames:v", &(f1 - f0).to_string(), "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .env("FONTCONFIG_FILE", &conf)
            .current_dir(work)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = crate::ffjob::prepare(&mut cmd).spawn().context("E_FFMPEG_MISSING")?;
        let watchdog = crate::ffjob::Watchdog::start(child.id(), std::time::Duration::from_secs(60));
        // the child is judged only while a frame is being waited for (see `next`): the renderer is idle, by design,
        // while its consumer is busy elsewhere
        watchdog.pause();
        let out = child.stdout.take().unwrap();
        let ring = crate::ffjob::StderrRing::drain(child.stderr.take().unwrap(), 50, |_| {});
        Ok(CaptionRender { child, out, frame_bytes: (w * h * 4) as usize, ring, watchdog })
    }

    pub fn next(&mut self) -> Result<Vec<u8>> {
        let mut b = vec![0u8; self.frame_bytes];
        self.watchdog.resume();
        let read = self.out.read_exact(&mut b);
        self.watchdog.pause();
        if let Err(e) = read {
            self.watchdog.disarm();
            let _ = self.child.wait();
            if let Some(code) = self.watchdog.fired() {
                bail!("{code}: caption rendering stopped ({})", if code == "E_CANCELLED" { "cancelled" } else { "no progress for 60 s" });
            }
            let status = self.child.try_wait().ok().flatten().map(|st| st.to_string()).unwrap_or_default();
            bail!("E_CAPTION_RENDER: {e} (ffmpeg {status}): {}", self.ring.text());
        }
        self.watchdog.tick();
        Ok(b)
    }
}

impl Drop for CaptionRender {
    fn drop(&mut self) {
        self.watchdog.disarm();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_and_vtt() {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\nHello\nworld\n\n2\n00:00:03,000 --> 00:00:04,000\nBye\n";
        let c = parse(srt).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0], Cue { start_us: 1_000_000, end_us: 2_500_000, text: "Hello\nworld".into(), words: vec![] });
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000 align:center\nHi\n";
        assert_eq!(parse(vtt).unwrap()[0].start_us, 1_000_000);
        assert!(parse("1\n00:00:02,000 --> 00:00:01,000\nx\n").is_err());
    }

    #[test]
    fn an_offset_track_keeps_the_frame_rate() {
        assert_eq!(offset_filters(0, 30), (String::new(), String::new()));
        // the rate is stated again after the pair: without it a 30 fps render came out with 25 fps worth of frames
        assert_eq!(offset_filters(15, 30), (",setpts=round(PTS-15/TB/30)".into(), ",setpts=round(PTS+15/TB/30),fps=30".into()));
        assert_eq!(offset_filters(-15, 24).1, ",setpts=round(PTS+-15/TB/24),fps=24");
    }

    /// An ASS track with an offset through the real caption path: every frame of a window arrives, also of a
    /// one-frame window and at a rate whose frame duration is not exact in binary (49 fps), and the cue is moved by
    /// the offset. Needs ffmpeg and Inter Bold like the golden test below; skipped without them.
    #[test]
    fn an_offset_ass_track_renders_every_frame() {
        let font = std::env::var("MOSIO_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/opentype/inter/Inter-Bold.otf".into());
        let have = |b: &str| std::process::Command::new(b).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
        if !Path::new(&font).is_file() || !have("ffmpeg") {
            eprintln!("SKIPPED an_offset_ass_track_renders_every_frame: needs ffmpeg and {font}");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mosio-capoff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(&font, dir.join("f.otf")).unwrap();
        let (w, h) = (180u32, 320u32);
        // one cue from 1.00 s to 3.00 s
        let mut script = ass_script(&track("a.srt"), &[], w, h, 30);
        script.push_str("Dialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,HELLO\n");
        std::fs::write(dir.join("a.ass"), script).unwrap();
        let inked = |f: &[u8]| f.as_chunks::<4>().0.iter().any(|p| p[3] > 0);
        for fps in [30u32, 49] {
            for off in [-15i32, 0, 15] {
                let mut c = track("a.ass");
                c.offset_frames = off;
                let work = dir.join(format!("work-{fps}-{off}"));
                std::fs::create_dir_all(&work).unwrap();
                let window = |f0: u64, f1: u64| -> Vec<Vec<u8>> {
                    let mut r = CaptionRender::start(&dir, &c, w, h, fps, f0, f1, &work).unwrap();
                    (f0..f1).map(|i| r.next().unwrap_or_else(|e| panic!("fps {fps} offset {off} [{f0}, {f1}) frame {i}: {e:#}"))).collect()
                };
                // the cue starts on frame `fps + off`; one frame of slack on each side for the rounding of its edge
                let start = (fps as i32 + off) as u64;
                let n = 2 * fps as u64;
                let all = window(0, n);
                assert!(!inked(&all[start as usize - 2]), "fps {fps} offset {off}: blank before the cue");
                assert!(inked(&all[start as usize + 1]), "fps {fps} offset {off}: the cue is moved by the offset");
                // windows of one frame (the preview) and windows that do not start at 0 show the same frames
                for f in [0, start - 2, start + 1] {
                    assert_eq!(window(f, f + 1), all[f as usize..=f as usize], "fps {fps} offset {off}: frame {f} alone");
                }
                assert_eq!(window(start - 5, start + 5), all[start as usize - 5..start as usize + 5], "fps {fps} offset {off}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn window_selection_uses_offsets() {
        let c = vec![
            Cue { start_us: 1_000_000, end_us: 2_000_000, text: "a".into(), words: vec![] },
            Cue { start_us: 5_000_000, end_us: 6_000_000, text: "b".into(), words: vec![] },
        ];
        assert_eq!(cues_in(&c, 30, 0, 0, 60).len(), 1);
        assert_eq!(cues_in(&c, 30, 0, 60, 120).len(), 0);
        assert_eq!(cues_in(&c, 30, 30, 60, 90).len(), 1, "offset by 1 s moves cue a into [2 s, 3 s)");
    }

    #[test]
    fn ass_colours_are_bgr() {
        assert_eq!(ass_color("#ff8800"), "&H000088FF");
        // malformed colours never panic (check() refuses them with E_CAPTION_STYLE)
        for bad in ["#aéééé", "#12345", "ff8800", "#gg0000", ""] {
            assert!(!valid_color(bad), "{bad}");
            assert_eq!(ass_color(bad), "&H00FFFFFF");
        }
    }

    fn track(src: &str) -> CaptionTrack {
        serde_json::from_value(serde_json::json!({ "id": "cc", "src": src, "fonts": ["f.otf"],
            "style": { "font": "Inter", "size_px": 48, "color": "#FFCC00", "margin_v_px": 100 } }))
        .unwrap()
    }

    #[test]
    fn srt_becomes_a_mosio_ass_script() {
        // libass reads only this generated script; cue text cannot inject overrides or sections
        let cues = parse("1\n00:00:01,004 --> 00:00:02,500\n<i>Hi</i> {\\pos(0,0)} a\\Nb\nline 2\n").unwrap();
        let mut t = track("assets/c.srt");
        t.offset_frames = 30;
        let a = ass_script(&t, &cues, 1080, 1920, 30);
        assert!(a.starts_with("[Script Info]\n"));
        assert!(a.contains("PlayResX: 1080\nPlayResY: 1920"));
        assert!(a.contains("Style: Default,Inter,48,&H0000CCFF,"));
        let ev: Vec<&str> = a.lines().filter(|l| l.starts_with("Dialogue:")).collect();
        assert_eq!(ev.len(), 1);
        // +1 s offset folded in; centisecond rounding
        assert!(ev[0].starts_with("Dialogue: 0,0:00:02.00,0:00:03.50,Default,,0,0,0,,"), "{}", ev[0]);
        assert!(ev[0].ends_with("{\\i1}Hi{\\i0} \u{FF5B}\u{29F5}pos(0,0)\u{FF5D} a\u{29F5}Nb\\Nline 2"), "{}", ev[0]);
        check_ass(&a).unwrap();
    }

    #[test]
    fn a_lone_cr_never_starts_an_ass_line() {
        // libass breaks lines on CR; cue text must not inject events, styles or sections
        let srt = "1\r00:00:01,000 --> 00:00:02,000\ra\rDialogue: 0,0:00:00.00,0:00:09.00,Default,,0,0,0,,INJECTED\r[Fonts]\r\r";
        let cues = parse(srt).unwrap();
        assert_eq!(cues.len(), 1);
        let a = ass_script(&track("assets/c.srt"), &cues, 640, 360, 30);
        assert!(!a.contains('\r'));
        let lines: Vec<&str> = a.split(['\n', '\r']).collect();
        assert_eq!(lines.iter().filter(|l| l.starts_with("Dialogue:")).count(), 1, "{a}");
        assert!(!lines.iter().any(|l| l.trim() == "[Fonts]"));
        check_ass(&a).unwrap();
        assert_eq!(esc_ass("x\ry\r\nz"), "x\\Ny\\Nz");
        for bad in ["[Script Info]\nTitle: x\r[Fonts]\rfontname: a.ttf\n", "[Script Info]\r[Graphics]\r"] {
            assert!(format!("{:#}", check_ass(bad).unwrap_err()).contains("E_CAPTION_PARSE"), "{bad:?}");
        }
    }

    #[test]
    fn user_ass_must_be_a_plain_script() {
        assert!(check_ass("\u{feff}[Script Info]\nTitle: x\n\n[V4+ Styles]\n\n[Events]\n").is_ok());
        for bad in [
            "<?xml version=\"1.0\"?><MPD><Period><BaseURL>http://127.0.0.1:8999/x.vtt</BaseURL></Period></MPD>",
            "ffconcat version 1.0\nfile /etc/passwd\n",
            "#EXTM3U\n#EXTINF:1,\nhttp://127.0.0.1/x\n",
            "[Script Info]\n[Fonts]\nfontname: x.ttf\n",
            "[Script Info]\n[Graphics]\n",
        ] {
            assert!(format!("{:#}", check_ass(bad).unwrap_err()).contains("E_CAPTION_PARSE"), "{bad}");
        }
    }
    fn words_track(src: &str, extra: serde_json::Value) -> CaptionTrack {
        let mut style = serde_json::json!({ "font": "Inter", "size_px": 32, "preset": "word-highlight", "highlight_color": "#FFD400" });
        for (k, v) in extra.as_object().unwrap() {
            style[k] = v.clone();
        }
        serde_json::from_value(serde_json::json!({ "id": "w", "src": src, "fonts": ["f.otf"], "style": style })).unwrap()
    }

    const WORDS: &str = r#"{"words": [
        {"text": "Make", "start": 0.10, "end": 0.30}, {"text": "every", "start": 0.30, "end": 0.55},
        {"text": "word", "start": 0.55, "end": 0.80}, {"text": "land", "start": 0.80, "end": 1.00},
        {"word": "on", "start": 1.00, "end": 1.15, "probability": 0.9}, {"text": "time.", "start": 1.15, "end": 1.50},
        {"text": "Then", "start": 1.60, "end": 1.80}, {"text": "go.", "start": 1.80, "end": 2.00}
    ]}"#;

    #[test]
    fn word_json_pages_break_on_size_and_sentences() {
        let w = parse_words_json(WORDS).unwrap();
        assert_eq!(w.len(), 8);
        assert_eq!((w[4].text.as_str(), w[4].start_us), ("on", 1_000_000));
        let pages = paginate(&[w], 2, 2, 10_000);
        let texts: Vec<&str> = pages.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Make every\nword land", "on time.", "Then go."]);
        assert_eq!((pages[0].start_us, pages[0].end_us), (100_000, 1_000_000));
        // 5 words at 3 per line fill as 3 + 2
        // a mosio.transcript/1 document (`mosio media transcribe --json`) is a word list as it is
        let tr = parse_words_json(
            r#"{"schema":"mosio.transcript/1","segments":[{"start_s":0.1,"end_s":0.6,"text":"Halo semua"}],
               "words":[{"text":"Halo","start_s":0.1,"end_s":0.3,"timing":"ctc"},{"text":"semua","start_s":0.3,"end_s":0.6,"timing":"ctc"}]}"#,
        )
        .unwrap();
        assert_eq!(tr.len(), 2);
        let w5 = parse_words_json(r#"{"words":[{"text":"a","start":0,"end":0.1},{"text":"b","start":0.1,"end":0.2},{"text":"c","start":0.2,"end":0.3},{"text":"d","start":0.3,"end":0.4},{"text":"e","start":0.4,"end":0.5}]}"#).unwrap();
        assert_eq!(paginate(&[w5], 3, 2, 10_000)[0].text, "a b c\nd e");
    }

    #[test]
    fn word_json_errors_are_typed() {
        for bad in [
            "not json",
            r#"{"words": []}"#,
            r#"{"words": [{"text": " ", "start": 0, "end": 1}]}"#,
            r#"{"words": [{"text": "a", "start": 1, "end": 1}]}"#,
            r#"{"words": [{"text": "a", "start": -1, "end": 1}]}"#,
            r#"{"words": [{"text": "a", "start": 1, "end": 2}, {"text": "b", "start": 0.5, "end": 3}]}"#,
            r#"{"words": [{"text": "a\nb", "start": 0, "end": 1}]}"#,
        ] {
            assert!(format!("{:#}", parse_words_json(bad).unwrap_err()).starts_with("E_CAPTION_WORDS"), "{bad}");
        }
        // overlapping ends are cut back to the next start
        let w = parse_words_json(r#"{"words": [{"text": "a", "start": 0, "end": 2}, {"text": "b", "start": 1, "end": 3}]}"#).unwrap();
        assert_eq!(w[0].end_us, 1_000_000);
    }

    #[test]
    fn vtt_inline_timestamps_and_untimed_cues_give_words() {
        let vtt =
            "WEBVTT\n\n00:01.000 --> 00:02.000\n<v Ana>Hi <00:01.400><c.x>there</c> <00:01.500>you\n\n00:03.000 --> 00:04.000\nab abcdef\n";
        let g = words_from_cues(&parse(vtt).unwrap()).unwrap();
        assert_eq!(g.len(), 2, "one group per cue");
        let t: Vec<(&str, i64, i64)> = g[0].iter().map(|w| (w.text.as_str(), w.start_us, w.end_us)).collect();
        assert_eq!(t, [("Hi", 1_000_000, 1_400_000), ("there", 1_400_000, 1_500_000), ("you", 1_500_000, 2_000_000)]);
        // no word timings: spread over the cue by length (2 + 6 characters)
        assert_eq!((g[1][0].end_us, g[1][1].start_us), (3_250_000, 3_250_000));
        let bad = "WEBVTT\n\n00:01.000 --> 00:02.000\na <00:03.000>b\n";
        assert!(format!("{:#}", words_from_cues(&parse(bad).unwrap()).unwrap_err()).starts_with("E_CAPTION_WORDS"));
    }

    #[test]
    fn trimmed_words_lose_edge_punctuation_only() {
        for (raw, shown) in [
            ("Honestly,", "Honestly"),
            ("exciting.", "exciting"),
            ("\u{201C}Hello\u{201D}", "Hello"),
            ("(maybe)", "maybe"),
            ("wait...", "wait"),
            ("it's", "it's"),
            ("3.5", "3.5"),
            ("U.S.", "U.S."),
            ("Why?", "Why?"),
            ("Go!", "Go!"),
            ("sekarang,", "sekarang"),
            ("\u{2014}", ""),
            (",", ""),
            ("\u{4F60}\u{597D}\u{3002}", "\u{4F60}\u{597D}"),
        ] {
            assert_eq!(trim_punct(raw), shown, "{raw}");
        }
    }

    #[test]
    fn word_preset_hides_punctuation_unless_kept() {
        let words = r#"{"words": [
            {"text": "Honestly,", "start": 0.1, "end": 0.4}, {"text": "it's", "start": 0.4, "end": 0.6},
            {"text": "\u2014", "start": 0.6, "end": 0.7}, {"text": "exciting.", "start": 0.7, "end": 1.2}
        ]}"#;
        let line = |extra: serde_json::Value| -> Vec<String> {
            let c = words_track("assets/w.json", extra);
            let a = ass_script(&c, &cues_from_text(&c, words, 1080, 1920).unwrap(), 1080, 1920, 30);
            a.lines().filter(|l| l.starts_with("Dialogue:")).map(String::from).collect()
        };
        let ev = line(serde_json::json!({ "pop": false }));
        // the dash shows nothing and gets no event: "it's" stays lit until "exciting" starts
        assert_eq!(ev.len(), 3, "{ev:?}");
        // the dash's line break moves to the next word shown
        assert!(ev[0].ends_with("{\\c&H0000D4FF}Honestly{\\r} it's\\Nexciting"), "{}", ev[0]);
        assert!(ev[1].starts_with("Dialogue: 0,0:00:00.40,0:00:00.70,"), "{}", ev[1]);
        let kept = line(serde_json::json!({ "pop": false, "punctuation": "keep" }));
        assert_eq!(kept.len(), 4);
        assert!(kept[0].ends_with("Honestly,{\\r} it's \u{2014}\\Nexciting."), "{}", kept[0]);
        let c = words_track("assets/w.json", serde_json::json!({ "punctuation": "none" }));
        assert!(check_preset(&c).iter().any(|(code, m, _)| *code == "E_CAPTION_STYLE" && m.contains("punctuation")));
    }

    #[test]
    fn word_preset_script_highlights_one_word_per_event() {
        let c = words_track("assets/w.json", serde_json::json!({ "max_words_per_line": 2, "max_lines": 2 }));
        let cues = cues_from_text(&c, WORDS, 1080, 1920).unwrap();
        let a = ass_script(&c, &cues, 1080, 1920, 30);
        check_ass(&a).unwrap();
        // 9:16 safe area: bottom-centre, 24 % of the height clear at the bottom, 12 % at the sides, plus the outline
        assert!(a.contains(",0,2,132,132,463,1\n"), "{a}");
        let ev: Vec<&str> = a.lines().filter(|l| l.starts_with("Dialogue:")).collect();
        assert_eq!(ev.len(), 8);
        assert_eq!(
            ev[1],
            "Dialogue: 0,0:00:00.30,0:00:00.55,Default,,0,0,0,,{\\q2}Make {\\c&H0000D4FF\\fscx70\\fscy70\\t(0,70,\\fscx112\\fscy112)\\t(70,140,\\fscx100\\fscy100)}every{\\r}\\Nword land"
        );
        // events are contiguous inside a page; the last one ends with the page
        assert!(ev[3].starts_with("Dialogue: 0,0:00:00.80,0:00:01.00,"), "{}", ev[3]);
        // no pop, centred, no safe area
        let c = words_track("assets/w.json", serde_json::json!({ "pop": false, "position": "center", "safe_area": false }));
        let a = ass_script(&c, &cues_from_text(&c, WORDS, 1080, 1920).unwrap(), 1080, 1920, 30);
        assert!(a.contains(",0,5,40,40,120,1\n") && !a.contains("\\fscx"), "{a}");
        // word text cannot inject overrides
        let c = words_track("assets/w.json", serde_json::json!({}));
        let a = ass_script(
            &c,
            &cues_from_text(&c, r#"{"words":[{"text":"{\\pos(0,0)}","start":0,"end":1}]}"#, 640, 360).unwrap(),
            640,
            360,
            30,
        );
        assert!(a.contains("\u{FF5B}\u{29F5}pos(0,0)\u{FF5D}"), "{a}");
    }

    #[test]
    fn word_preset_validation_codes() {
        let codes = |c: &CaptionTrack| check_preset(c).into_iter().map(|e| e.0).collect::<Vec<_>>();
        assert!(codes(&words_track("a.json", serde_json::json!({}))).is_empty());
        assert_eq!(codes(&words_track("a.json", serde_json::json!({ "preset": "karaoke" }))), ["E_CAPTION_PRESET"]);
        assert_eq!(codes(&words_track("a.ass", serde_json::json!({}))), ["E_CAPTION_PRESET"]);
        for bad in [
            serde_json::json!({ "highlight_color": "yellow" }),
            serde_json::json!({ "max_words_per_line": 0 }),
            serde_json::json!({ "max_words_per_line": 9 }),
            serde_json::json!({ "max_lines": 4 }),
            serde_json::json!({ "position": "left" }),
        ] {
            assert_eq!(codes(&words_track("a.json", bad.clone())), ["E_CAPTION_STYLE"], "{bad}");
        }
        let mut plain = track("a.srt");
        plain.style.pop = Some(true);
        assert_eq!(codes(&plain), ["E_CAPTION_STYLE"]);
        assert!(codes(&track("a.srt")).is_empty());
    }

    /// Golden render of a short 9:16 clip through the real caption path (FFmpeg `ass` filter, libass, the
    /// declared font only). Needs ffmpeg and Inter Bold (MOSIO_TEST_FONT, default the sandbox's
    /// /usr/share/fonts/opentype/inter/Inter-Bold.otf); skipped without them. `MOSIO_BLESS=1` rewrites the golden.
    /// The windows of one render share a work directory and start together: none may break another's fonts.
    /// Needs ffmpeg and Inter Bold like the golden test below; skipped without them.
    #[test]
    fn windows_sharing_a_work_dir_render_concurrently() {
        let font = std::env::var("MOSIO_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/opentype/inter/Inter-Bold.otf".into());
        let have = |b: &str| std::process::Command::new(b).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
        if !Path::new(&font).is_file() || !have("ffmpeg") {
            eprintln!("SKIPPED windows_sharing_a_work_dir_render_concurrently: needs ffmpeg and {font}");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mosio-capwin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::copy(&font, dir.join("f.otf")).unwrap();
        std::fs::write(dir.join("assets/w.json"), WORDS).unwrap();
        let c = words_track("assets/w.json", serde_json::json!({ "outline_px": 2, "size_px": 22 }));
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let frames: Vec<Vec<Vec<u8>>> = std::thread::scope(|sc| {
            #[expect(clippy::needless_collect, reason = "spawn every window before joining any, so they run at once")]
            let hs: Vec<_> = (0..12u64)
                .map(|k| {
                    let (dir, c, work) = (&dir, &c, &work);
                    sc.spawn(move || {
                        let (f0, f1) = (k * 5, k * 5 + 10);
                        let mut r = CaptionRender::start(dir, c, 360, 640, 30, f0, f1, work).unwrap();
                        (f0..f1).map(|_| r.next().unwrap()).collect::<Vec<_>>()
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        // windows that overlap agree frame for frame
        for k in 0..11 {
            assert_eq!(frames[k][5..], frames[k + 1][..5], "window {k} and {} differ where they overlap", k + 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The built-in draft of a scenes-and-captions project burns its captions into the half-size render: the script
    /// keeps the full-size layout and libass draws it on the smaller raster. Needs the font like the tests around it.
    #[test]
    fn the_burn_filter_lays_out_for_the_full_size_on_a_smaller_raster() {
        let font = std::env::var("MOSIO_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/opentype/inter/Inter-Bold.otf".into());
        if !Path::new(&font).is_file() {
            eprintln!("SKIPPED the_burn_filter_lays_out_for_the_full_size_on_a_smaller_raster: needs {font}");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mosio-capburn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::copy(&font, dir.join("f.otf")).unwrap();
        std::fs::write(dir.join("assets/w.json"), WORDS).unwrap();
        let c = words_track("assets/w.json", serde_json::json!({ "outline_px": 2, "size_px": 22 }));
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let (vf, _) = burn_filter(&dir, std::slice::from_ref(&c), (360, 640), (180, 320), 30, &work).unwrap().unwrap();
        assert!(vf.contains("original_size=180x320"), "{vf}");
        let name = vf.split("filename='").nth(1).unwrap().split('\'').next().unwrap();
        let script = std::fs::read_to_string(work.join(name)).unwrap();
        assert!(script.contains("PlayResX: 360\nPlayResY: 640"), "{script}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn word_captions_golden_916() {
        let font = std::env::var("MOSIO_TEST_FONT").unwrap_or_else(|_| "/usr/share/fonts/opentype/inter/Inter-Bold.otf".into());
        let have = |b: &str| std::process::Command::new(b).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok();
        if !Path::new(&font).is_file() || !have("ffmpeg") {
            eprintln!("SKIPPED word_captions_golden_916: needs ffmpeg and {font}");
            return;
        }
        let dir = std::env::temp_dir().join(format!("mosio-wordcap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::copy(&font, dir.join("f.otf")).unwrap();
        std::fs::write(dir.join("assets/w.json"), WORDS).unwrap();
        // `keep`: the golden guards rendering; punctuation trimming has its own tests
        let c = words_track("assets/w.json", serde_json::json!({ "outline_px": 2, "size_px": 22, "punctuation": "keep" }));
        let (w, h, fps, n) = (360u32, 640u32, 30u32, 66u64);
        let render = |tag: &str| -> Vec<Vec<u8>> {
            let work = dir.join(format!("work-{tag}"));
            std::fs::create_dir_all(&work).unwrap();
            let mut r = CaptionRender::start(&dir, &c, w, h, fps, 0, n, &work).unwrap();
            (0..n).map(|_| r.next().unwrap()).collect()
        };
        let a = render("a");
        assert_eq!(a, render("b"), "word captions render deterministically");
        fn px(f: &[u8], w: u32, x: u32, y: u32) -> &[u8] {
            &f[((y * w + x) * 4) as usize..][..4]
        }
        let any = |f: &[u8], pred: &dyn Fn(&[u8]) -> bool, rows: std::ops::Range<u32>| {
            (rows.start..rows.end).any(|y| (0..w).any(|x| pred(px(f, w, x, y))))
        };
        let yellow = |p: &[u8]| p[3] == 255 && p[0] > 230 && p[1] > 190 && p[2] < 40;
        let inked = |p: &[u8]| p[3] > 0;
        // frame 0 is before the first word; frame 9 shows "every" highlighted
        assert!(!any(&a[0], &inked, 0..h), "nothing before the first word");
        assert!(any(&a[9], &yellow, 0..h), "active word in the highlight colour");
        // safe area (24 % bottom, 12 % sides; 1 % slack for the outline and the pop overshoot)
        for f in &a {
            assert!(!any(f, &inked, h - h * 23 / 100..h), "caption inside the bottom safe band");
            assert!(
                !(0..h).any(|y| (0..w * 11 / 100).chain(w - w * 11 / 100..w).any(|x| inked(px(f, w, x, y)))),
                "caption inside a side band"
            );
        }
        // the hashes hold only for the font bytes and FFmpeg build they were made with (the pinned CI image): on any
        // other toolchain the structural checks above still run and only the hash comparison is skipped
        let ff = crate::childenv::command("ffmpeg").arg("-version").output().unwrap();
        let ff_line =
            String::from_utf8_lossy(&ff.stdout).lines().next().unwrap_or("").split_whitespace().take(3).collect::<Vec<_>>().join(" ");
        let ident = format!("font blake3 {}\n{ff_line}\n", blake3::hash(&std::fs::read(&font).unwrap()).to_hex());
        let hashes: Vec<String> = (0..n as usize).step_by(6).map(|i| format!("{i}:{}", &blake3::hash(&a[i]).to_hex()[..16])).collect();
        let got = format!("{ident}{}\n", hashes.join("\n"));
        let g = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/word-captions-916.txt");
        if std::env::var_os("MOSIO_BLESS").is_some() {
            std::fs::write(&g, &got).unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
        let want = std::fs::read_to_string(&g).expect("missing golden; run with MOSIO_BLESS=1");
        if !want.starts_with(&ident) {
            eprintln!("SKIPPED word_captions_golden_916 hash comparison: font or FFmpeg build differs from the golden's\n{ident}");
            return;
        }
        assert_eq!(got, want, "frame hashes differ from tests/golden/word-captions-916.txt");
    }

    #[test]
    fn overlapping_and_out_of_order_cues_stay_inside_their_pages() {
        let c = words_track("assets/w.srt", serde_json::json!({}));
        let check = |srt: &str| {
            let pages = cues_from_text(&c, srt, 1080, 1920).unwrap();
            let a = ass_script(&c, &pages, 1080, 1920, 30);
            let t = |s: &str| -> i64 { ts(s).unwrap() };
            for l in a.lines().filter(|l| l.starts_with("Dialogue:")) {
                let f: Vec<&str> = l.splitn(4, ',').collect();
                let (s0, s1) = (t(f[1]), t(f[2]));
                assert!(s1 > s0, "empty event {l}");
                assert!(pages.iter().any(|p| p.start_us <= s0 && s1 <= p.end_us), "event outside every page: {l}\n{pages:?}");
            }
            // pages never overlap: one page on screen at a time
            for w in pages.windows(2) {
                assert!(w[0].end_us <= w[1].start_us, "{pages:?}");
            }
            pages
        };
        // a long cue overlapped by a short one: the long cue is cut where the short one starts
        let p = check("1\n00:00:00,000 --> 00:00:03,000\na b c d e f g h\n\n2\n00:00:02,000 --> 00:00:02,100\nx y\n");
        let all: Vec<&str> = p.iter().flat_map(|p| p.words.iter().map(|w| w.text.as_str())).collect();
        assert_eq!(all, ["a", "b", "c", "d", "e", "f", "x", "y"], "words starting after 2 s in the first cue are cut");
        // out of order: sorted by time, nothing lost
        let p = check("1\n00:00:05,000 --> 00:00:06,000\nlate words here\n\n2\n00:00:01,000 --> 00:00:02,000\nearly words\n");
        assert_eq!(p.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["early words", "late words here"]);
        assert_eq!((p[1].start_us, p[1].end_us), (5_000_000, 6_000_000));
        // rolling auto-generated WebVTT: each cue repeats the last line and overlaps the next
        let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:02.000\none <00:00:00.500>two <00:00:01.000>three\n\n\
                   00:00:01.500 --> 00:00:03.500\nthree <00:00:02.000>four <00:00:02.500>five\n";
        let c = words_track("assets/w.vtt", serde_json::json!({}));
        let pages = cues_from_text(&c, vtt, 1080, 1920).unwrap();
        let a = ass_script(&c, &pages, 1080, 1920, 30);
        for l in a.lines().filter(|l| l.starts_with("Dialogue:")) {
            let f: Vec<&str> = l.splitn(4, ',').collect();
            let (s0, s1) = (ts(f[1]).unwrap(), ts(f[2]).unwrap());
            assert!(s1 > s0 && pages.iter().any(|p| p.start_us <= s0 && s1 <= p.end_us), "{l}");
        }
    }

    #[test]
    fn cjk_wraps_by_width_without_spaces() {
        let c = words_track("assets/w.vtt", serde_json::json!({ "max_words_per_line": 8, "max_lines": 2, "size_px": 60 }));
        let vtt = "WEBVTT\n\n00:00:00.000 --> 00:00:04.000\n今日はとても良い天気ですね。明日も晴れるでしょう\n";
        let pages = cues_from_text(&c, vtt, 1080, 1920).unwrap();
        // the sentence end (。) closes the first page; no spaces between CJK units; lines break by count and width
        assert_eq!(pages[0].text, "今日はとても良い\n天気ですね。");
        assert!(!pages.iter().any(|p| p.text.contains(' ')));
        // width: at 120 px a line holds (1080 - 2 x 132) / 120 = 6.8 em, so at most 6 wide characters
        let c = words_track("assets/w.vtt", serde_json::json!({ "max_words_per_line": 8, "max_lines": 3, "size_px": 120 }));
        let pages = cues_from_text(&c, vtt, 1080, 1920).unwrap();
        for l in pages[0].text.lines() {
            assert!(l.chars().count() <= 6, "{l}: (1080 - 264) / 120 = 6.8 em");
        }
        // JSON words: mixed scripts keep spaces only where a Latin word is involved
        let c = words_track("assets/w.json", serde_json::json!({}));
        let j =
            r#"{"words":[{"text":"新","start":0,"end":0.2},{"text":"品","start":0.2,"end":0.4},{"text":"Mosio","start":0.4,"end":0.8}]}"#;
        assert_eq!(cues_from_text(&c, j, 1080, 1920).unwrap()[0].text, "新品 Mosio");
    }

    #[test]
    fn word_input_limits() {
        for bad in [
            r#"{"words": [{"text": "a\u0000b", "start": 0, "end": 1}]}"#,
            r#"{"words": [{"text": "a b", "start": 0, "end": 1}]}"#,
            r#"{"words": [{"text": "a b", "start": 0, "end": 1}]}"#,
        ] {
            assert!(format!("{:#}", parse_words_json(bad).unwrap_err()).starts_with("E_CAPTION_WORDS"), "{bad}");
        }
        let long = format!(r#"{{"words": [{{"text": "{}", "start": 0, "end": 1}}]}}"#, "x".repeat(65));
        assert!(format!("{:#}", parse_words_json(&long).unwrap_err()).contains("longer than 64"));
        // 20 000 words of 64 characters, 24 per page: the generated script would be far over the cap
        let words: Vec<String> = (0..20_000)
            .map(|i| format!(r#"{{"text":"{}","start":{},"end":{}}}"#, "w".repeat(64), i as f64 * 0.1, i as f64 * 0.1 + 0.05))
            .collect();
        let big = format!(r#"{{"words":[{}]}}"#, words.join(","));
        let c = words_track("assets/w.json", serde_json::json!({ "max_words_per_line": 8, "max_lines": 3, "size_px": 1 }));
        assert!(format!("{:#}", cues_from_text(&c, &big, 1080, 1920).unwrap_err()).starts_with("E_CAPTION_WORDS"));
    }

    /// The family check and the script's font name come from the font files themselves (no fc-scan, so the same on
    /// Windows and macOS): a typographic family is accepted and written as the legacy family of the nearest weight.
    #[test]
    fn caption_fonts_are_read_without_fc_scan_and_named_by_their_legacy_family() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("assets/fonts")).unwrap();
        std::fs::write(dir.path().join("assets/fonts/m.otf"), crate::fontname::tests::font("Inter Medium", Some("Inter"), 500)).unwrap();
        std::fs::write(dir.path().join("assets/fonts/x.otf"), crate::fontname::tests::font("Inter ExtraBold", Some("Inter"), 800)).unwrap();
        std::fs::write(dir.path().join("assets/fonts/l.ttf"), crate::fontname::tests::font("Lilita One", None, 400)).unwrap();
        let mut c = track("a.srt");
        c.fonts = vec!["assets/fonts/m.otf".into(), "assets/fonts/x.otf".into(), "assets/fonts/l.ttf".into()];
        c.style.font = Some("Inter".into());
        assert_eq!(check_font(dir.path(), &c).unwrap(), ["Inter", "Inter ExtraBold", "Inter Medium", "Lilita One"]);
        assert_eq!(script_track(dir.path(), &c).unwrap().style.font.as_deref(), Some("Inter ExtraBold"));
        c.style.bold = Some(false);
        assert_eq!(script_track(dir.path(), &c).unwrap().style.font.as_deref(), Some("Inter Medium"));
        c.style.font = Some("Lilita One".into());
        assert_eq!(script_track(dir.path(), &c).unwrap().style.font.as_deref(), Some("Lilita One"));
        c.style.font = Some("Roboto".into());
        assert!(format!("{:#}", check_font(dir.path(), &c).unwrap_err()).starts_with("E_CAPTION_FONT"));
        std::fs::write(dir.path().join("assets/fonts/l.ttf"), b"not a font").unwrap();
        assert!(format!("{:#}", check_font(dir.path(), &c).unwrap_err()).contains("is not a readable font"));
    }
}
