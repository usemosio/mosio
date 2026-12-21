//! The rules check and consistency score of a scene against a Kit (`kit::check_scene`). Pure text work, no I/O.
//!
//! Four categories, weighted: strict rule words in visible text (40), colours in the scene's CSS (30), fonts (20) and the
//! logo (10). Each category scores its weight times the share of its checks that passed; a category with nothing to check
//! counts as passed. The score is the rounded sum, 0-100.
//!
//! Colour distance is the Euclidean distance in Oklab scaled by 100 (black to white is 100, a visible "different shade of
//! the same hue" is about 5-10). A colour is off-palette when that distance is more than [`COLOR_DELTA_MAX`] from every
//! Kit colour and every colour token derived from them. White, black, transparent and near-greys (Oklab chroma
//! below [`GREY_CHROMA`]) are ignored: scenes use them freely.

use super::Core;
use crate::tokens;
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// A colour farther than this (Oklab distance x 100) from every Kit colour and token is off-palette.
pub const COLOR_DELTA_MAX: f64 = 25.0;
/// Colours with an Oklab chroma (x 1) below this are treated as greys and ignored.
pub const GREY_CHROMA: f64 = 0.03;

pub const WEIGHT_TEXT: u8 = 40;
pub const WEIGHT_COLORS: u8 = 30;
pub const WEIGHT_FONTS: u8 = 20;
pub const WEIGHT_LOGO: u8 = 10;

/// What a hit is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleKind {
    Word,
    Color,
    Font,
    Logo,
}

/// `strict` hits are the ones a plan may refuse a render for; `warn` ones are reported only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Strict,
    Warn,
}

/// One thing the scene does that the Kit does not allow.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct RuleHit {
    pub kind: RuleKind,
    pub severity: Severity,
    /// The word found, the colour (`#rrggbb`), the font family, or `logo`.
    pub text: String,
    /// Why it is a hit: the rule's own text, the nearest Kit colour and distance, the Kit's fonts, what to add.
    pub detail: String,
}

/// How one category fared.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct CheckResult {
    pub kind: RuleKind,
    pub weight: u8,
    pub checked: usize,
    pub failed: usize,
    /// `failed == 0` (also when there was nothing to check).
    pub passed: bool,
}

impl CheckResult {
    fn new(kind: RuleKind, weight: u8, checked: usize, failed: usize) -> CheckResult {
        CheckResult { kind, weight, checked, failed: failed.min(checked), passed: failed == 0 }
    }

    /// Points earned, `weight x (checked - failed) / checked`; the whole weight when nothing was checked.
    pub fn earned(&self) -> f64 {
        if self.checked == 0 {
            return f64::from(self.weight);
        }
        // counts are small
        #[expect(clippy::cast_precision_loss, reason = "counts of words, colours and fonts in one scene")]
        let share = (self.checked - self.failed) as f64 / self.checked as f64;
        f64::from(self.weight) * share
    }
}

/// The result of checking one scene.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct SceneCheck {
    /// 0-100.
    pub score: u8,
    pub hits: Vec<RuleHit>,
    /// One per category, in the order text, colours, fonts, logo.
    pub checks: Vec<CheckResult>,
}

impl SceneCheck {
    /// The strict hits (what a `strict` plan refuses a render for).
    pub fn strict_hits(&self) -> Vec<&RuleHit> {
        self.hits.iter().filter(|h| h.severity == Severity::Strict).collect()
    }
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| match Regex::new($pat) {
            Ok(r) => r,
            // a literal pattern checked by the tests below
            Err(e) => unreachable!("bad pattern {}: {e}", $pat),
        });
    };
}

re!(SCRIPT, r"(?is)<script\b.*?</script\s*>");
re!(STYLE_BLOCK, r"(?is)<style\b[^>]*>(.*?)</style\s*>");
re!(COMMENT, r"(?s)<!--.*?-->");
re!(TAG, r"(?s)<[^>]*>");
re!(STYLE_ATTR, r#"(?is)\bstyle\s*=\s*(?:"([^"]*)"|'([^']*)')"#);
re!(DECL, r"(?i)([a-z-]+)\s*:\s*([^;{}]+)");
re!(HEX, r"(?i)#([0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3})\b");
re!(FUNC_COLOR, r"(?i)\b(rgba?|hsla?)\(([^)]*)\)");
re!(IMG_SRC, r#"(?is)<img\b[^>]*?\bsrc\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#);

/// Lowercase, without diacritics, for case- and accent-insensitive matching ("Pemerintah" = "PEMERINTAH", "café" = "cafe").
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
            'ç' | 'ć' | 'č' => out.push('c'),
            'ď' | 'đ' => out.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'ı' => out.push('i'),
            'ł' => out.push('l'),
            'ñ' | 'ń' | 'ň' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => out.push('o'),
            'ř' => out.push('r'),
            'ś' | 'š' | 'ş' => out.push('s'),
            'ť' => out.push('t'),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'ź' | 'ż' | 'ž' => out.push('z'),
            'ß' => out.push_str("ss"),
            'æ' => out.push_str("ae"),
            'œ' => out.push_str("oe"),
            other => out.push(other),
        }
    }
    out
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&rsquo;", "'")
}

/// The text a viewer reads: the HTML without comments, `<script>`, `<style>` and tags, entities decoded, whitespace collapsed.
/// Tags become spaces, so "a<b>b</b>" reads "a b" (words are never glued across elements).
pub fn visible_text(html: &str) -> String {
    let s = COMMENT.replace_all(html, " ");
    let s = SCRIPT.replace_all(&s, " ");
    let s = STYLE_BLOCK.replace_all(&s, " ");
    let s = TAG.replace_all(&s, " ");
    decode_entities(&s).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `phrase` (already folded) occurs in `text` (already folded) with non-alphanumeric characters (or the edges) around it.
fn has_word(text: &str, phrase: &str) -> bool {
    if phrase.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(pos) = text[from..].find(phrase) {
        let start = from + pos;
        let end = start + phrase.len();
        let before_ok = text[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after_ok = text[end..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            return true;
        }
        // step one char past the match start
        from = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The CSS the scene carries: every `<style>` block and every `style=""` attribute.
fn css_of(html: &str) -> String {
    let mut css = String::new();
    let no_script = SCRIPT.replace_all(html, " ");
    for c in STYLE_BLOCK.captures_iter(&no_script) {
        css.push_str(c.get(1).map_or("", |m| m.as_str()));
        css.push('\n');
    }
    let no_style = STYLE_BLOCK.replace_all(&no_script, " ");
    for c in STYLE_ATTR.captures_iter(&no_style) {
        css.push_str(c.get(1).or_else(|| c.get(2)).map_or("", |m| m.as_str()));
        css.push_str(";\n");
    }
    css
}

type Rgb = [u8; 3];

fn hex_of(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn parse_hex(h: &str) -> Option<Rgb> {
    let byte = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        3 => {
            let d = |i: usize| h.get(i..=i).and_then(|s| byte(&format!("{s}{s}")));
            Some([d(0)?, d(1)?, d(2)?])
        }
        6 => Some([byte(&h[0..2])?, byte(&h[2..4])?, byte(&h[4..6])?]),
        // #rrggbbaa: fully transparent is not a colour
        8 => (byte(&h[6..8])? != 0).then_some([byte(&h[0..2])?, byte(&h[2..4])?, byte(&h[4..6])?]),
        _ => None,
    }
}

/// A CSS number or percentage as a fraction (`50%` = 0.5; plain numbers are divided by `scale`).
fn part(s: &str, scale: f64) -> Option<f64> {
    let s = s.trim().trim_end_matches("deg");
    match s.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok().map(|v| v / 100.0),
        None => s.parse::<f64>().ok().map(|v| v / scale),
    }
}

fn byte_of(f: f64) -> u8 {
    // clamped to 0-255 first
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0-255 after the clamp")]
    let b = (f.clamp(0.0, 1.0) * 255.0).round() as u8;
    b
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> Rgb {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 { l * (1.0 + s) } else { l + s - l * s };
    let p = 2.0 * l - q;
    let ch = |t: f64| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [byte_of(ch(h + 1.0 / 3.0)), byte_of(ch(h)), byte_of(ch(h - 1.0 / 3.0))]
}

/// `rgb(…)`, `rgba(…)`, `hsl(…)`, `hsla(…)` arguments (comma or space separated, optional `/ alpha`).
fn parse_func(name: &str, args: &str) -> Option<Rgb> {
    let norm = args.replace(['/', ','], " ");
    let p: Vec<&str> = norm.split_whitespace().collect();
    if p.len() < 3 {
        return None;
    }
    if p.get(3).and_then(|a| part(a, 1.0)).is_some_and(|a| a <= 0.0) {
        return None;
    }
    if name.to_ascii_lowercase().starts_with("rgb") {
        Some([byte_of(part(p[0], 255.0)?), byte_of(part(p[1], 255.0)?), byte_of(part(p[2], 255.0)?)])
    } else {
        // hue in degrees (a bare number or `deg`), saturation and lightness are percentages
        let h = p[0].trim_end_matches("deg").parse::<f64>().ok()?;
        Some(hsl_to_rgb(h, part(p[1], 100.0)?, part(p[2], 100.0)?))
    }
}

type Lab = [f64; 3];

#[expect(clippy::unreadable_literal, reason = "the published Oklab matrices, digit for digit")]
fn oklab(c: Rgb) -> Lab {
    let lin = |v: u8| {
        let c = f64::from(v) / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin(c[0]), lin(c[1]), lin(c[2]));
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
    ]
}

/// The distance between two colours: Euclidean in Oklab, times 100 (black to white = 100).
pub fn color_delta(a: &str, b: &str) -> Option<f64> {
    let (x, y) = (oklab(parse_hex(a.trim_start_matches('#'))?), oklab(parse_hex(b.trim_start_matches('#'))?));
    Some(100.0 * ((x[0] - y[0]).powi(2) + (x[1] - y[1]).powi(2) + (x[2] - y[2]).powi(2)).sqrt())
}

fn ignorable(c: Rgb) -> bool {
    let l = oklab(c);
    (l[1] * l[1] + l[2] * l[2]).sqrt() < GREY_CHROMA
}

/// The colours a CSS text uses, as distinct `#rrggbb` in first-seen order (named colours and keywords are not read).
fn css_colors(css: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for d in DECL.captures_iter(css) {
        let value = d.get(2).map_or("", |m| m.as_str());
        // (position, colour) so hex and functions keep the order they were written in
        let mut found: Vec<(usize, Rgb)> = Vec::new();
        for m in HEX.captures_iter(value) {
            if let (Some(whole), Some(rgb)) = (m.get(0), m.get(1).and_then(|h| parse_hex(h.as_str()))) {
                found.push((whole.start(), rgb));
            }
        }
        for m in FUNC_COLOR.captures_iter(value) {
            if let (Some(whole), Some(n), Some(a)) = (m.get(0), m.get(1), m.get(2))
                && let Some(rgb) = parse_func(n.as_str(), a.as_str())
            {
                found.push((whole.start(), rgb));
            }
        }
        found.sort_by_key(|(p, _)| *p);
        for (_, rgb) in found {
            let hex = hex_of(rgb);
            if !ignorable(rgb) && seen.insert(hex.clone()) {
                out.push(hex);
            }
        }
    }
    out
}

/// The Kit's colours and the colour tokens derived from them.
fn palette(core: &Core) -> Vec<String> {
    let mut out: Vec<String> = core.colors.values().cloned().collect();
    if let Some(b) = core.brand() {
        for (_, v) in tokens::brand_tokens(&b, &BTreeMap::new(), false) {
            // derived greys (muted text) would let almost any dull colour pass, and greys are ignored anyway
            if v.len() == 7 && v.starts_with('#') && parse_hex(&v[1..]).is_some_and(|c| !ignorable(c)) {
                out.push(v);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

const GENERIC_FONTS: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "emoji",
    "math",
    "fangsong",
    "inherit",
    "initial",
    "unset",
    "revert",
    "-apple-system",
    "blinkmacsystemfont",
    // the bundled fallback of every brand font stack
    "noto sans",
];

fn css_fonts(css: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for d in DECL.captures_iter(css) {
        if !d.get(1).is_some_and(|n| n.as_str().eq_ignore_ascii_case("font-family")) {
            continue;
        }
        let value = d.get(2).map_or("", |m| m.as_str());
        // split at commas outside quotes and parentheses
        let (mut depth, mut quote, mut cur) = (0usize, None::<char>, String::new());
        let mut parts = Vec::new();
        for c in value.chars() {
            match (c, quote) {
                ('"' | '\'', None) => quote = Some(c),
                (q, Some(open)) if q == open => quote = None,
                ('(', None) => depth += 1,
                (')', None) => depth = depth.saturating_sub(1),
                (',', None) if depth == 0 => {
                    parts.push(std::mem::take(&mut cur));
                    continue;
                }
                _ => {}
            }
            cur.push(c);
        }
        parts.push(cur);
        for p in parts {
            let name = p.trim().trim_matches(['"', '\'']).trim().trim_end_matches("!important").trim().trim_matches(['"', '\'']).trim();
            if name.is_empty() || name.contains("var(") || name.contains("env(") {
                continue;
            }
            if seen.insert(fold(name)) {
                out.push(name.to_string());
            }
        }
    }
    out
}

fn rule_words(core: &Core) -> Vec<(String, String, Severity)> {
    let mut out = Vec::new();
    for r in &core.strict_rules {
        let text = r.get("text").and_then(Value::as_str).unwrap_or_default().trim().to_string();
        let sev = if r.get("severity").and_then(Value::as_str) == Some("warn") { Severity::Warn } else { Severity::Strict };
        for w in r.get("words").and_then(Value::as_array).into_iter().flatten() {
            if let Some(w) = w.as_str().map(str::trim).filter(|w| !w.is_empty()) {
                out.push((w.to_string(), text.clone(), sev));
            }
        }
    }
    out
}

/// Checks one scene's HTML against a (resolved) Kit: strict rule words in the visible text, colours and fonts in its CSS,
/// and the logo.
pub fn check_scene(core: &Core, html: &str) -> SceneCheck {
    let mut hits = Vec::new();

    // text: every rule word is one check
    let words = rule_words(core);
    let text = fold(&visible_text(html));
    let mut failed = 0;
    for (w, rule, sev) in &words {
        if has_word(&text, &fold(w)) {
            failed += 1;
            hits.push(RuleHit { kind: RuleKind::Word, severity: *sev, text: w.clone(), detail: rule.clone() });
        }
    }
    let text_check = CheckResult::new(RuleKind::Word, WEIGHT_TEXT, words.len(), failed);

    // colours: every distinct non-grey colour in the CSS is one check, when the Kit has colours
    let css = css_of(html);
    let pal = palette(core);
    let (mut checked, mut failed) = (0, 0);
    if !pal.is_empty() {
        for c in css_colors(&css) {
            checked += 1;
            let nearest = pal.iter().filter_map(|p| color_delta(&c, p).map(|d| (d, p))).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, p)) = nearest
                && d > COLOR_DELTA_MAX
            {
                failed += 1;
                hits.push(RuleHit {
                    kind: RuleKind::Color,
                    severity: Severity::Warn,
                    detail: format!("{d:.0} dari {p}, warna Kit terdekat (batas {COLOR_DELTA_MAX:.0})"),
                    text: c,
                });
            }
        }
    }
    let color_check = CheckResult::new(RuleKind::Color, WEIGHT_COLORS, checked, failed);

    // fonts: every distinct family is one check, when the Kit names fonts
    let kit_fonts: Vec<String> = core.fonts.values().map(|f| fold(f)).collect();
    let (mut checked, mut failed) = (0, 0);
    if !kit_fonts.is_empty() {
        for f in css_fonts(&css) {
            let key = fold(&f);
            if GENERIC_FONTS.contains(&key.as_str()) {
                continue;
            }
            checked += 1;
            if !kit_fonts.contains(&key) {
                failed += 1;
                let names: Vec<&str> = core.fonts.values().map(String::as_str).collect();
                hits.push(RuleHit {
                    kind: RuleKind::Font,
                    severity: Severity::Warn,
                    text: f,
                    detail: format!("Font Kit: {}", names.join(", ")),
                });
            }
        }
    }
    let font_check = CheckResult::new(RuleKind::Font, WEIGHT_FONTS, checked, failed);

    // logo: one check when the Kit has a logo
    let logo_check = match core.logo.as_deref() {
        None => CheckResult::new(RuleKind::Logo, WEIGHT_LOGO, 0, 0),
        Some(logo) => {
            let file = logo.rsplit('/').next().unwrap_or(logo).to_lowercase();
            let present = IMG_SRC.captures_iter(html).any(|c| {
                let src = c.get(1).or_else(|| c.get(2)).or_else(|| c.get(3)).map_or("", |m| m.as_str()).to_lowercase();
                (!file.is_empty() && src.contains(&file)) || src.contains("assets/kit/")
            });
            if !present {
                hits.push(RuleHit {
                    kind: RuleKind::Logo,
                    severity: Severity::Warn,
                    text: "logo".into(),
                    detail: format!("Logo Kit ({logo}) tidak dipakai di scene ini"),
                });
            }
            CheckResult::new(RuleKind::Logo, WEIGHT_LOGO, 1, usize::from(!present))
        }
    };

    let checks = vec![text_check, color_check, font_check, logo_check];
    let total: f64 = checks.iter().map(CheckResult::earned).sum();
    // 0-100 after the clamp
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0-100 after the clamp")]
    let score = total.round().clamp(0.0, 100.0) as u8;
    SceneCheck { score, hits, checks }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kit::parse;

    const KIT: &str = "---\nname: Kopi Senja\ncolors: { background: \"#0b1020\", primary: \"#7c5cff\", accent: \"#22d3ee\" }\nfonts: { heading: Space Grotesk, body: Noto Sans }\nlogo: kit/logo.svg\nrules:\n  strict:\n    - { text: \"Jangan sebut pemerintah\", words: [\"pemerintah\", \"gratis selamanya\"] }\n---\n";

    fn core() -> Core {
        parse(KIT).unwrap().core()
    }

    const CLEAN: &str = "<html><head><style>body{background:#0b1020;color:#fff;font-family:'Space Grotesk',sans-serif} h1{color:#22d3ee} p{font-family:\"Noto Sans\"}</style></head><body><img src=\"assets/kit/logo.svg\"><h1>Kopi enak</h1></body></html>";

    #[test]
    fn a_clean_scene_scores_100() {
        let r = check_scene(&core(), CLEAN);
        assert_eq!(r.score, 100, "{:?}", r.hits);
        assert!(r.hits.is_empty());
        assert_eq!(r.checks.len(), 4);
        assert!(r.checks.iter().all(|c| c.passed));
    }

    #[test]
    fn finds_a_banned_word_with_diacritics_in_visible_text_only() {
        let html = CLEAN.replace("Kopi enak", "Dari PÉMERINTÀH, <b>gratis</b> selamanya");
        let r = check_scene(&core(), &html);
        let words: Vec<&str> = r.hits.iter().filter(|h| h.kind == RuleKind::Word).map(|h| h.text.as_str()).collect();
        assert_eq!(words, ["pemerintah", "gratis selamanya"]);
        assert!(r.hits.iter().all(|h| h.severity == Severity::Strict) && r.strict_hits().len() == 2);
        assert_eq!(r.hits[0].detail, "Jangan sebut pemerintah");
        assert_eq!(r.score, 60);
        // not in visible text: a script, a style, a comment, an attribute, or inside a longer word
        let hidden = CLEAN.replace(
            "<h1>Kopi enak</h1>",
            "<script>var x='pemerintah'</script><!-- pemerintah --><div title=\"pemerintah\">pemerintahan</div>",
        );
        assert!(check_scene(&core(), &hidden).hits.is_empty());
    }

    #[test]
    fn flags_an_off_palette_colour_but_not_greys_or_close_shades() {
        let html =
            CLEAN.replace("h1{color:#22d3ee}", "h1{color:#ff3d00} i{color:#777;border-color:rgb(124,92,250)} b{color:hsl(0,0%,90%)}");
        let r = check_scene(&core(), &html);
        let colors: Vec<&str> = r.hits.iter().filter(|h| h.kind == RuleKind::Color).map(|h| h.text.as_str()).collect();
        assert_eq!(colors, ["#ff3d00"], "{:?}", r.hits);
        assert!(r.hits[0].detail.contains("batas 25"));
        assert!(r.score < 100 && r.score >= 80, "{}", r.score);
        // hsl and short hex are read too
        let hsl = CLEAN.replace("h1{color:#22d3ee}", "h1{color:hsl(120,100%,40%)} u{color:#f0f}");
        let c: Vec<String> = css_colors(&css_of(&hsl));
        assert!(c.contains(&"#00cc00".to_string()) && c.contains(&"#ff00ff".to_string()), "{c:?}");
    }

    #[test]
    fn flags_a_font_that_is_not_the_kits() {
        let html = CLEAN.replace("p{font-family:\"Noto Sans\"}", "p{font-family:Comic Sans MS, cursive} em{font-family:var(--x), Arial}");
        let r = check_scene(&core(), &html);
        let fonts: Vec<&str> = r.hits.iter().filter(|h| h.kind == RuleKind::Font).map(|h| h.text.as_str()).collect();
        assert_eq!(fonts, ["Comic Sans MS", "Arial"]);
        // 3 distinct non-generic families checked (Space Grotesk, Comic Sans MS, Arial), 2 failed: 20 x 1/3 = 6.67
        assert_eq!(r.score, 100 - 13);
    }

    #[test]
    fn flags_a_missing_logo_and_accepts_either_form_of_it() {
        let none = CLEAN.replace("<img src=\"assets/kit/logo.svg\">", "");
        let r = check_scene(&core(), &none);
        assert_eq!(r.score, 90);
        assert_eq!(r.hits[0].kind, RuleKind::Logo);
        let by_name = CLEAN.replace("assets/kit/logo.svg", "https://x.test/img/Logo.svg?v=2");
        assert!(check_scene(&core(), &by_name).hits.is_empty());
        let by_dir = CLEAN.replace("logo.svg", "other.png");
        assert!(check_scene(&core(), &by_dir).hits.is_empty());
        // a Kit without a logo has nothing to check
        let no_logo = parse("---\nname: X\n---\n").unwrap().core();
        assert_eq!(check_scene(&no_logo, "<p>hi</p>").score, 100);
    }

    #[test]
    fn score_math_is_weighted_and_empty_categories_pass() {
        let words = parse("---\nname: X\nrules: { strict: [ { text: t, words: [a1, b2, c3, d4] } ] }\n---\n").unwrap().core();
        // one of four words: 40 x 3/4 = 30, the rest empty = 60
        let r = check_scene(&words, "<p>a1 here</p>");
        assert_eq!(r.score, 90);
        assert_eq!((r.checks[0].checked, r.checks[0].failed, r.checks[0].passed), (4, 1, false));
        assert!(r.checks[1..].iter().all(|c| c.checked == 0 && c.passed));
        // everything wrong: a word, a colour, a font and no logo
        let worst = check_scene(
            &parse(
                "---\nname: X\ncolors: { background: \"#000000\", primary: \"#0000ff\" }\nfonts: { heading: Lora }\nlogo: l.png\nrules: { strict: [ { text: t, words: [zz] } ] }\n---\n",
            )
            .unwrap()
            .core(),
            "<style>p{color:#ffcc00;font-family:Arial}</style><p>zz</p>",
        );
        assert_eq!(worst.score, 0, "{:?}", worst.hits);
        assert_eq!(worst.hits.len(), 4);
        let json = serde_json::to_value(&worst).unwrap();
        assert_eq!(json["hits"][0]["kind"], "word");
        assert_eq!(json["hits"][0]["severity"], "strict");
    }

    #[test]
    fn folds_and_matches_words_at_boundaries() {
        assert_eq!(fold("Çafé ÑANDÚ Straße"), "cafe nandu strasse");
        assert_eq!(fold("e\u{301}"), "e");
        assert!(has_word("aku suka kopi.", "kopi"));
        assert!(!has_word("kopitiam", "kopi"));
        assert!(has_word("kopi kopitiam kopi", "kopi"));
        assert_eq!(visible_text("<p>a<b>b</b></p><style>x{}</style> &amp; <script>1</script>"), "a b &");
    }

    #[test]
    fn color_delta_scale() {
        assert!((color_delta("#000000", "#ffffff").unwrap() - 100.0).abs() < 0.5);
        assert!(color_delta("#7c5cff", "#7c5cfa").unwrap() < 2.0);
        assert!(color_delta("#7c5cff", "#ff3d00").unwrap() > COLOR_DELTA_MAX);
    }
}
