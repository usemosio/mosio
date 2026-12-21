//! The brand token contract every recipe example follows: it declares these custom properties in its first `:root`
//! rule and draws only with them (or colours mixed from them), so a brand goes in as one later `:root` rule. The same
//! rule serves the assistant (`get_composition_guide`), a new video started from a recipe (`edit_composition` with
//! `start`), the dashboard's previews and the chat card's gallery.
//!
//! Pure functions over strings, as the previous API's `brand-tokens.ts` computes them (colour maths in Oklab, WCAG
//! contrast), so both MCP servers give the same tokens for the same brand.

use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// The tokens, in contract order, with what each is for.
pub const BRAND_TOKENS: [(&str, &str); 12] = [
    ("--latar", "background"),
    ("--latar-2", "second surface: cards, panels, an alternate ground"),
    ("--utama", "the brand's main colour"),
    ("--aksen", "accent, used sparingly"),
    ("--teks", "text on --latar"),
    ("--teks-redup", "secondary text on --latar"),
    ("--teks-di-utama", "text on --utama (buttons, pills, colour fields)"),
    ("--teks-di-aksen", "text on --aksen"),
    ("--utama-di-latar", "the main colour as text or lines on --latar: --utama when it reads there, else --teks"),
    ("--aksen-di-latar", "the accent as text or lines on --latar: --aksen when it reads there, else --utama-di-latar"),
    ("--font-judul", "headline font family"),
    ("--font-isi", "body font family"),
];

/// A font file the brand uploaded (`assets/brand/fonts/…` in a video).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFile {
    pub family: String,
    pub weight: u16,
    /// `normal` or `italic`
    pub style: String,
    /// the file extension: `woff2`, `woff`, `ttf` or `otf`
    pub format: String,
}

impl FontFile {
    /// Where the file sits in a video.
    pub fn path(&self) -> String {
        format!(
            "assets/brand/fonts/{}-{}{}.{}",
            self.family.replace(' ', ""),
            self.weight,
            if self.style == "italic" { "-italic" } else { "" },
            self.format
        )
    }
}

/// What of a brand the tokens use.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brand {
    /// `#rrggbb`
    pub warna_utama: String,
    /// `#rrggbb`
    pub warna_latar: String,
    pub warna_aksen: Option<String>,
    pub font_judul: Option<String>,
    pub font_isi: Option<String>,
    pub font_files: Vec<FontFile>,
}

/// Tokens in contract order.
pub type Tokens = Vec<(&'static str, String)>;

const DARK_TEXT: &str = "#14161a";
const LIGHT_TEXT: &str = "#f7f8fa";

/// The font faces bundled under `vendor/` in every render, Studio project and card preview: family, weight, style, file.
pub fn vendor_faces() -> &'static [(String, u16, String, String)] {
    static FACES: LazyLock<Vec<(String, u16, String, String)>> =
        LazyLock::new(|| serde_json::from_str(include_str!("../data/vendor-faces.json")).unwrap_or_default());
    &FACES
}

/// The families a brand can pick that Mosio bundles (fetched from nowhere). Other bundled faces (`Inter`, …) exist
/// for recipes; a brand naming one still loads it from Google Fonts.
pub const BRAND_FONTS: [&str; 7] = ["Bebas Neue", "Archivo Black", "Poppins", "Playfair Display", "Space Grotesk", "Caveat", "Noto Sans"];

/// Whether `family` is one of [`BRAND_FONTS`].
pub fn is_vendor_font(family: &str) -> bool {
    BRAND_FONTS.contains(&family)
}

/// The stylesheet a Google Fonts family is loaded with (the original API takes a list of weights and leaves out the
/// ones the family lacks, so one URL fits every family).
pub fn google_font_stylesheet(family: &str) -> String {
    format!("https://fonts.googleapis.com/css?family={}:400,500,600,700,800,900&display=swap", family.replace(' ', "+"))
}

fn is_hex(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// Custom properties in the document's first `:root` rule, by name.
pub fn root_tokens(html: &str) -> BTreeMap<String, String> {
    static ROOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r":root\s*\{([^}]*)\}").expect("regex"));
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/\*[\s\S]*?\*/").expect("regex"));
    static PROP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(--[a-z0-9-]+)\s*:\s*([^;]+);?").expect("regex"));
    let body = ROOT.captures(html).and_then(|c| c.get(1)).map_or("", |m| m.as_str());
    let body = COMMENT.replace_all(body, "");
    PROP.captures_iter(&body).map(|c| (c[1].to_string(), c[2].trim().to_string())).collect()
}

fn channels(hex: &str) -> [f64; 3] {
    let c = |i: usize| f64::from(u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0)) / 255.0;
    [c(1), c(3), c(5)]
}

fn to_linear(c: f64) -> f64 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn from_linear(c: f64) -> f64 {
    if c <= 0.003_130_8 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// WCAG relative luminance of a `#rrggbb` colour.
pub fn luminance(hex: &str) -> f64 {
    let [r, g, b] = channels(hex).map(to_linear);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio of two `#rrggbb` colours (1 to 21).
pub fn contrast(a: &str, b: &str) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x >= y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

type Lab = [f64; 3];

#[expect(clippy::unreadable_literal, reason = "the published Oklab matrices, digit for digit")]
fn to_oklab(hex: &str) -> Lab {
    let [r, g, b] = channels(hex).map(to_linear);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
    ]
}

#[expect(clippy::unreadable_literal, reason = "the published Oklab matrices, digit for digit")]
fn from_oklab([ll, a, b]: Lab) -> String {
    let l = (ll + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (ll - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (ll - 0.0894841775 * a - 1.291485548 * b).powi(3);
    let rgb = [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
    ];
    let byte = |c: f64| {
        // JavaScript's Math.round: halves go up
        let v = (from_linear(c).clamp(0.0, 1.0) * 255.0 + 0.5).floor();
        // clamped to 0-255 above, so the cast is exact
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0-255 after the clamp")]
        let b = v as u8;
        b
    };
    format!("#{:02x}{:02x}{:02x}", byte(rgb[0]), byte(rgb[1]), byte(rgb[2]))
}

/// `a` moved toward `b` by `t` (0-1), in Oklab.
pub fn mix(a: &str, b: &str, t: f64) -> String {
    let (x, y) = (to_oklab(a), to_oklab(b));
    from_oklab([0, 1, 2].map(|i| x[i] + (y[i] - x[i]) * t))
}

/// Near-black or near-white, whichever reads better on `hex`; pure black or white when neither reaches 4.5:1.
pub fn readable_on(hex: &str) -> String {
    let near = if contrast(DARK_TEXT, hex) >= contrast(LIGHT_TEXT, hex) { DARK_TEXT } else { LIGHT_TEXT };
    if contrast(near, hex) >= 4.5 {
        return near.into();
    }
    if contrast("#000000", hex) >= contrast("#ffffff", hex) { "#000000".into() } else { "#ffffff".into() }
}

fn font_stack(family: &str) -> String {
    format!("\"{family}\", {}sans-serif", if family == "Noto Sans" { "" } else { "\"Noto Sans\", " })
}

/// The contract tokens a brand sets, from the brand and the recipe's own values (`own`, its `:root`): the brand's
/// background and main colour, its accent when it has one, a second surface that keeps the recipe's step from the
/// background, text colours that still read on each surface (the recipe's own when they do), the main colour and
/// accent for words on the background (falling back when they would not read), and with `fonts` the brand's fonts.
pub fn brand_tokens(brand: &Brand, own: &BTreeMap<String, String>, fonts: bool) -> Tokens {
    let hex = |name: &str| own.get(name).filter(|v| is_hex(v)).cloned();
    let latar = brand.warna_latar.as_str();
    let utama = brand.warna_utama.as_str();
    let mut out: BTreeMap<&'static str, String> = BTreeMap::new();
    out.insert("--latar", latar.into());
    out.insert("--utama", utama.into());
    if let Some(a) = &brand.warna_aksen {
        out.insert("--aksen", a.clone());
    }

    // the second surface keeps the recipe's lightness step from its background, tinted a little toward the brand
    let step = match (hex("--latar"), hex("--latar-2")) {
        (Some(l), Some(l2)) => to_oklab(&l2)[0] - to_oklab(&l)[0],
        _ if luminance(latar) > 0.4 => 0.04,
        _ => 0.07,
    };
    let [l, a, b] = to_oklab(latar);
    out.insert("--latar-2", mix(&from_oklab([(l + step).clamp(0.0, 1.0), a, b]), utama, 0.06));

    let teks = hex("--teks").filter(|t| contrast(t, latar) >= 4.5).unwrap_or_else(|| readable_on(latar));
    let mut redup = hex("--teks-redup").filter(|r| contrast(r, latar) >= 3.0).unwrap_or_else(|| mix(&teks, latar, 0.38));
    let mut t = 0.3;
    while contrast(&redup, latar) < 3.0 && t > 0.0 {
        redup = mix(&teks, latar, t);
        t -= 0.08;
    }
    out.insert("--teks", teks.clone());
    out.insert("--teks-redup", redup);
    out.insert("--teks-di-utama", hex("--teks-di-utama").filter(|t| contrast(t, utama) >= 4.5).unwrap_or_else(|| readable_on(utama)));

    // coloured words and lines on the background stay readable (3:1, as for large text)
    let utama_di_latar = if contrast(utama, latar) >= 3.0 { utama.to_string() } else { teks };
    out.insert("--utama-di-latar", utama_di_latar.clone());
    if let Some(aksen) = brand.warna_aksen.clone().or_else(|| hex("--aksen")) {
        out.insert("--teks-di-aksen", hex("--teks-di-aksen").filter(|t| contrast(t, &aksen) >= 4.5).unwrap_or_else(|| readable_on(&aksen)));
        out.insert("--aksen-di-latar", if contrast(&aksen, latar) >= 3.0 { aksen } else { utama_di_latar });
    }

    if fonts {
        if let Some(f) = &brand.font_judul {
            out.insert("--font-judul", font_stack(f));
        }
        if let Some(f) = &brand.font_isi {
            out.insert("--font-isi", font_stack(f));
        }
    }
    // the order the previous API's object kept: insertion order, as set above
    const ORDER: [&str; 12] = [
        "--latar",
        "--utama",
        "--aksen",
        "--latar-2",
        "--teks",
        "--teks-redup",
        "--teks-di-utama",
        "--utama-di-latar",
        "--teks-di-aksen",
        "--aksen-di-latar",
        "--font-judul",
        "--font-isi",
    ];
    ORDER.iter().filter_map(|k| out.remove(k).map(|v| (*k, v))).collect()
}

/// Faces the document declares, as `family|weight|style`.
fn declared_faces(html: &str) -> BTreeSet<String> {
    static FACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)@font-face\s*\{([^}]*)\}").expect("regex"));
    static FAMILY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)font-family\s*:\s*["']?([^"';]+)"#).expect("regex"));
    static WEIGHT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)font-weight\s*:\s*(\d+)").expect("regex"));
    static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)font-style\s*:\s*(\w+)").expect("regex"));
    FACE.captures_iter(html)
        .map(|c| {
            let body = &c[1];
            let family = FAMILY.captures(body).map(|m| m[1].trim().to_string()).unwrap_or_default();
            let weight = WEIGHT.captures(body).map_or_else(|| "400".to_string(), |m| m[1].to_string());
            let style = STYLE.captures(body).map_or_else(|| "normal".to_string(), |m| m[1].to_string());
            format!("{family}|{weight}|{style}")
        })
        .collect()
}

/// The brand as CSS: an `@import` for a Google Fonts family, an `@font-face` for every uploaded or bundled face of its
/// fonts the document does not declare yet, and one `:root` rule with its tokens.
pub fn brand_token_css(tokens: &Tokens, brand: &Brand, html: &str) -> String {
    let has = |k: &str| tokens.iter().any(|(t, _)| *t == k);
    let mut families: Vec<&str> = Vec::new();
    for (token, family) in [("--font-judul", &brand.font_judul), ("--font-isi", &brand.font_isi)] {
        if let Some(f) = family
            && has(token)
            && !families.contains(&f.as_str())
        {
            families.push(f);
        }
    }
    let declared = declared_faces(html);
    let uploaded: BTreeSet<&str> = brand.font_files.iter().map(|f| f.family.as_str()).collect();
    let italic = |style: &str| if style == "italic" { " font-style: italic;" } else { "" };
    let mut lines: Vec<String> = families
        .iter()
        .filter(|f| !is_vendor_font(f) && !uploaded.contains(*f))
        .map(|f| format!("@import url(\"{}\");", google_font_stylesheet(f)))
        .collect();
    // the brand's own files win over a bundled or Google family of the same name
    lines.extend(
        brand
            .font_files
            .iter()
            .filter(|f| families.contains(&f.family.as_str()) && !declared.contains(&format!("{}|{}|{}", f.family, f.weight, f.style)))
            .map(|f| {
                format!(
                    "@font-face {{ font-family: \"{}\"; src: url(\"{}\"); font-weight: {};{} }}",
                    f.family,
                    f.path(),
                    f.weight,
                    italic(&f.style)
                )
            }),
    );
    lines.extend(
        vendor_faces()
            .iter()
            .filter(|(family, weight, style, _)| {
                families.contains(&family.as_str())
                    && !uploaded.contains(family.as_str())
                    && !declared.contains(&format!("{family}|{weight}|{style}"))
            })
            .map(|(family, weight, style, file)| {
                format!("@font-face {{ font-family: \"{family}\"; src: url(\"vendor/{file}\"); font-weight: {weight};{} }}", italic(style))
            }),
    );
    let rule = tokens.iter().map(|(k, v)| format!("  {k}: {v};")).collect::<Vec<_>>().join("\n");
    lines.push(format!(":root {{\n{rule}\n}}"));
    lines.join("\n")
}

/// The document with the brand's tokens as a `<style data-brand>` at the end of its head, after the recipe's own
/// `:root`, so the brand wins.
pub fn apply_brand_tokens(html: &str, brand: &Brand, fonts: bool) -> String {
    let tokens = brand_tokens(brand, &root_tokens(html), fonts);
    let css = brand_token_css(&tokens, brand, html);
    html.replacen("</head>", &format!("<style data-brand>\n{css}\n</style>\n</head>"), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_and_readable_text_follow_wcag() {
        assert!((contrast("#000000", "#ffffff") - 21.0).abs() < 1e-9);
        assert!((contrast("#777777", "#777777") - 1.0).abs() < 1e-9);
        assert_eq!(readable_on("#ffffff"), DARK_TEXT);
        assert_eq!(readable_on("#000000"), LIGHT_TEXT);
        assert_eq!(mix("#000000", "#000000", 0.5), "#000000");
        assert_eq!(mix("#ffffff", "#ffffff", 0.5), "#ffffff");
    }

    #[test]
    fn the_first_root_rule_is_read_without_comments() {
        let t = root_tokens("<style>:root { --latar: #101010; /* --utama: #ff0000; */ --teks:#fafafa }\n:root{--latar:#000}</style>");
        assert_eq!(t.get("--latar").map(String::as_str), Some("#101010"));
        assert_eq!(t.get("--teks").map(String::as_str), Some("#fafafa"));
        assert!(!t.contains_key("--utama"));
    }
}
