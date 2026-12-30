//! Canvas 2D on Skia. The page's context (canvas2d.js) writes its calls into a buffer of numbers; `Canvas2D::run`
//! plays that buffer on a raster surface.
use skia_safe::{
    self as sk, gradient_shader, surfaces, BlendMode, Color4f, Data, Font, ImageInfo, Matrix, Paint, PaintStyle, PathBuilder,
    PathFillType, RRect, Rect, Shader, Surface, TileMode, Typeface,
};
use std::collections::HashMap;

#[derive(Clone)]
enum Style { Color(Color4f), Gradient(u32), Pattern(u32) }

/// A picture tiled over what is filled, as `createPattern` took it.
struct Pattern { img: sk::Image, /* the size of the picture's pixels against its size in the page */ scale: f32, tile: (TileMode, TileMode), matrix: Matrix }

struct Gradient { kind: [f32; 7], stops: Vec<(f32, Color4f)> }

#[derive(Clone)]
struct State {
    fill: Style, stroke: Style, line_width: f32, cap: sk::PaintCap, join: sk::PaintJoin, miter: f32, dash: Vec<f32>, dash_offset: f32,
    alpha: f32, blend: BlendMode, shadow_color: Color4f, shadow_blur: f32, shadow_offset: (f32, f32), font: Font, /* its place in `Fonts` */ face: usize, /* letterSpacing */ spacing: f32, align: u8, baseline: u8, /* families of the font when none has a file */ nofont: Option<String>,
    /* asked for by the font: what a fallback font without it is thickened or slanted to */ bold: bool, italic: bool,
    word_spacing: f32, /* fontVariantCaps: none, small-caps, all-small-caps */ caps: u8, rtl: bool, no_kern: bool,
    /* imageSmoothingEnabled, and imageSmoothingQuality: low, medium, high */ smooth: bool, quality: u8, filter: Option<sk::ImageFilter>,
}

/// Canvas text asked for in a family no font file was given for: Chromium would take a font of the machine.
pub static MISSING_FONTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// A font file: its family in lower case (a generic name or "*" for one of the machine's fonts), weight, whether it
/// is italic, and the same file for shaping.
struct Face { family: String, /* one weight, or the range an @font-face rule gives */ weight: (i32, i32), italic: bool, system: bool, /* from an @font-face rule */ declared: bool, tf: Typeface, shaper: Option<harfrust::font::Font> }
pub struct Fonts { faces: Vec<Face>, /* the @font-face files taken so far */ seen: usize }

/// Text shaped as Chromium's canvas does it: runs of glyphs, each in the font that has its letters, with their
/// places from the start of the text on the baseline; the advance of all of it; and the box of its ink.
pub struct Shaped { runs: Vec<(Font, Vec<sk::GlyphId>, Vec<sk::Point>)>, width: f32, ink: Rect }

/// A font's lines, as `measureText` reports them and `textBaseline` uses them.
struct Lines { ascent: f32, descent: f32, em_ascent: f32, em_descent: f32 }

impl Fonts {
    /// `files` are the page's fonts; `system` the machine's, under the names they stand in for.
    pub fn new(files: &[Vec<u8>], system: &[(String, Vec<u8>)]) -> Self {
        let mgr = crate::fonts::manager();
        let face = |name: Option<&str>, f: &Vec<u8>| {
            let tf = mgr.new_from_data(Data::new_copy(f), None)?;
            let style = tf.font_style();
            Some(Face { family: name.map(str::to_string).unwrap_or_else(|| tf.family_name().to_lowercase()), weight: (*style.weight(), *style.weight()), italic: style.slant() != sk::font_style::Slant::Upright,
                system: name.is_some(), declared: false, shaper: harfrust::font::Font::new(f.clone(), 0), tf })
        };
        Fonts { faces: files.iter().filter_map(|f| face(None, f)).chain(system.iter().filter(|s| s.0 != blitz_dom::util::MONOSPACE_ITSELF).filter_map(|(n, f)| face(Some(n), f))).collect(), seen: 0 }
    }
    /// Takes the font files the page's @font-face rules have brought since the last call. A canvas finds them by the
    /// family, weight and style of the rule, as Chromium does, whatever the file calls itself.
    pub fn take_page_fonts(&mut self) {
        let fetched: Vec<blitz_dom::util::PageFont> = { let f = blitz_dom::util::PAGE_FONTS.lock().unwrap(); f[self.seen.min(f.len())..].to_vec() };
        // (asked on every canvas call)
        if fetched.is_empty() { return; }
        self.seen += fetched.len();
        let mgr = crate::fonts::manager();
        for p in fetched {
            let Some(tf) = mgr.new_from_data(Data::new_copy(&p.bytes), None) else { continue };
            self.faces.push(Face { family: p.family.to_lowercase(), weight: (p.weight.0 as i32, p.weight.1 as i32), italic: p.italic, system: false, declared: true, shaper: harfrust::font::Font::new(p.bytes, 0), tf });
        }
    }
    /// A CSS font shorthand as canvas takes it: `[style] [weight] <size>px <family>[, ...]`.
    /// The font, its face, and the families asked for when none of them has a font file that can stand for it as
    /// Chromium's would (the first file is used then).
    fn font(&self, css: &str) -> Option<(Font, usize, Option<String>)> {
        let (mut weight, mut italic) = (400, false);
        let mut size = None;
        let mut rest = "";
        let mut it = css.split_whitespace();
        while let Some(tok) = it.next() {
            let t = tok.split('/').next().unwrap();
            if let Some(px) = t.strip_suffix("px").and_then(|v| v.parse::<f32>().ok()) {
                size = Some(px);
                rest = css[css.find(tok).unwrap() + tok.len()..].trim();
                break;
            }
            match t { "bold" => weight = 700, "italic" | "oblique" => italic = true, "normal" => {}, _ => { if let Ok(w) = t.parse::<i32>() { weight = w } } }
        }
        let size = size?;
        let found = rest.split(',').map(|f| f.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase()).find_map(|fam| {
            // an @font-face family stands before a file or a machine's font of the same name
            let declared = self.faces.iter().any(|f| f.declared && f.family == fam);
            self.faces.iter().enumerate().filter(|(_, f)| f.family == fam && f.declared == declared).min_by_key(|(_, f)| ((f.italic != italic) as i32, (f.weight.0 - weight).max(weight - f.weight.1).max(0))).map(|(i, _)| i)
        });
        let i = found.or((!self.faces.is_empty()).then_some(0));
        let (tf, face_weight, face_italic) = match i {
            // Chromium does not thicken or slant a file that is bold or italic itself, whatever its rule says
            Some(i) => { let f = &self.faces[i]; let own = f.tf.font_style(); (f.tf.clone(), if f.declared { f.weight.1.max(*own.weight()) } else { f.weight.1 }, f.italic || own.slant() != sk::font_style::Slant::Upright) }
            None => (crate::fonts::manager().legacy_make_typeface(None, Default::default())?, 400, false),
        };
        // Chromium makes the bold and the slant a family has no file for; of the machine's fonts it has those files
        let (bold, slant) = (weight >= 600 && face_weight < 600, italic && !face_italic);
        let missing = (found.is_none() || (self.faces[found.unwrap()].system && (bold || slant))).then(|| rest.trim().to_string());
        let mut font = Font::new(tf, size);
        font.set_subpixel(true);
        font.set_edging(sk::font::Edging::AntiAlias);
        font.set_hinting(sk::FontHinting::None);
        font.set_linear_metrics(true);
        font.set_embolden(bold);
        if slant { font.set_skew_x(-0.25); }
        Some((font, i.unwrap_or(usize::MAX), missing))
    }
    /// The face a letter is drawn in: the font's own when it has the letter, else the first that has it.
    fn face_for(&self, own: usize, c: char) -> usize {
        let has = |f: &Face| f.tf.unichar_to_glyph(c as i32) != 0;
        if self.faces.get(own).is_none_or(has) { return own; }
        // a Unicode space the font has no glyph for is shaped from the font's own space, at the width of its kind
        if matches!(c as u32, 0xA0 | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000) && self.faces[own].tf.unichar_to_glyph(' ' as i32) != 0 { return own; }
        self.faces.iter().position(|f| f.family == "*" && has(f)).or_else(|| self.faces.iter().position(has)).unwrap_or(own)
    }
    fn shape(&self, st: &State, text: &str) -> Shaped {
        let (font, own, spacing) = (&st.font, st.face, st.spacing);
        let mut out = Shaped { runs: vec![], width: 0.0, ink: Rect::new_empty() };
        // letters that join the one before them stay in its run: marks, joiners, variation selectors
        let joins = |c: char| matches!(c as u32, 0x200D | 0xFE00..=0xFE0F | 0x300..=0x36F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F);
        let tag = |t: &[u8; 4]| harfrust::Tag::new(t);
        let feature = |t: &[u8; 4], v: u32| harfrust::Feature::new(tag(t), v, ..);
        // small capitals: the font's own when it has them, else capitals at 0.7 of the size, as Chromium makes them
        let has_smcp = st.caps > 0 && self.faces.get(own).and_then(|f| f.shaper.as_ref()).is_some_and(|sh| {
            let glyph = |f: &[harfrust::Feature]| { let mut b = harfrust::Buffer::new(); b.push_str("a"); b.guess_segment_properties(); harfrust::shape(&harfrust::ShaperFont::new(sh), &mut b, harfrust::ShapeOptions::new().features(f)).ok().map(|_| b.glyph_infos()[0].glyph_id) };
            glyph(&[]) != glyph(&[feature(b"smcp", 1)])
        });
        let mut features = vec![];
        if st.no_kern { features.push(feature(b"kern", 0)); }
        if has_smcp { features.push(feature(b"smcp", 1)); if st.caps == 2 { features.push(feature(b"c2sc", 1)); } }
        // runs of one direction, in the order they stand on the line (the bidirectional algorithm, with the
        // context's `direction` as the paragraph's), each split where the font changes
        let rtl_letter = |c: char| matches!(c as u32, 0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff);
        let text: String = text.chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).collect();
        let mixed = st.rtl || text.chars().any(rtl_letter);
        let runs: Vec<(&str, Option<bool>)> = if mixed {
            let level = if st.rtl { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
            let info = unicode_bidi::BidiInfo::new(&text, Some(level));
            info.paragraphs.iter().flat_map(|p| { let (levels, runs) = info.visual_runs(p, p.range.clone()); runs.into_iter().map(|r| (&text[r.clone()], Some(levels[r.start].is_rtl()))).collect::<Vec<_>>() }).collect()
        } else { vec![(&text[..], None)] };
        let mut parts: Vec<(usize, bool, String, Option<bool>)> = vec![];
        for (run, rtl) in runs {
            let mut own_parts: Vec<(usize, bool, String, Option<bool>)> = vec![];
            for c in run.chars() {
                let small = st.caps > 0 && !has_smcp && (c.is_lowercase() || (st.caps == 2 && c.is_uppercase()));
                let c = if small { c.to_uppercase().next().unwrap_or(c) } else { c };
                let joined = joins(c) && !own_parts.is_empty();
                let (face, small) = if joined { let p = own_parts.last().unwrap(); (p.0, p.1) } else { (self.face_for(own, c), small) };
                match own_parts.last_mut() { Some(p) if p.0 == face && p.1 == small => p.2.push(c), _ => own_parts.push((face, small, c.to_string(), rtl)) }
            }
            if rtl == Some(true) { own_parts.reverse(); }
            parts.append(&mut own_parts);
        }
        // Chromium shapes a text word by word, each space by itself: a font's kerning with the space is not applied
        let parts = parts.into_iter().flat_map(|(face, small, part, rtl)| {
            let mut words: Vec<(usize, bool, String, Option<bool>)> = part.split_inclusive(' ').flat_map(|w| {
                let (word, space) = w.strip_suffix(' ').map_or((w, ""), |word| (word, " "));
                [word, space].into_iter().filter(|w| !w.is_empty()).map(|w| (face, small, w.to_string(), rtl)).collect::<Vec<_>>()
            }).collect();
            if rtl == Some(true) { words.reverse(); }
            words
        });
        for (face, small, part, rtl) in parts {
            let size = if small { font.size() * 0.7 } else { font.size() };
            let mut run_font = font.clone();
            if face != own {
                run_font = Font::new(self.faces[face].tf.clone(), size); run_font.set_subpixel(true); run_font.set_hinting(sk::FontHinting::None); run_font.set_linear_metrics(true);
                let style = self.faces[face].tf.font_style();
                run_font.set_embolden(st.bold && *style.weight() < 600);
                if st.italic && style.slant() == sk::font_style::Slant::Upright { run_font.set_skew_x(-0.25); }
            }
            run_font.set_size(size);
            let (mut glyphs, mut at) = (vec![], vec![]);
            let shaped = self.faces.get(face).and_then(|f| f.shaper.as_ref()).and_then(|shaper| {
                let mut buffer = harfrust::Buffer::new();
                buffer.push_str(&part);
                buffer.guess_segment_properties();
                if let Some(rtl) = rtl { buffer.set_direction(if rtl { harfrust::Direction::RightToLeft } else { harfrust::Direction::LeftToRight }); }
                harfrust::shape(&harfrust::ShaperFont::new(shaper), &mut buffer, harfrust::ShapeOptions::new().features(&features)).ok()?;
                Some(buffer)
            });
            match shaped {
                Some(buffer) => {
                    let scale = size / run_font.typeface().units_per_em().unwrap_or(1000) as f32;
                    for (g, p) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
                        glyphs.push(g.glyph_id as sk::GlyphId);
                        at.push(sk::Point::new(out.width + p.x_offset as f32 * scale, -p.y_offset as f32 * scale));
                        let space = if part[g.cluster as usize..].starts_with([' ', '\u{a0}']) { st.word_spacing } else { 0.0 };
                        out.width += p.x_advance as f32 * scale + spacing + space;
                    }
                }
                None => {
                    glyphs = part.chars().map(|c| run_font.unichar_to_glyph(c as i32)).collect();
                    let mut widths = vec![0.0; glyphs.len()];
                    run_font.get_widths(&glyphs, &mut widths);
                    for (w, c) in widths.into_iter().zip(part.chars()) { at.push(sk::Point::new(out.width, 0.0)); out.width += w + spacing + if c == ' ' { st.word_spacing } else { 0.0 }; }
                }
            }
            let mut boxes = vec![Rect::new_empty(); glyphs.len()];
            run_font.get_bounds(&glyphs, &mut boxes, None);
            for (b, p) in boxes.iter().zip(&at) { if !b.is_empty() { let b = b.with_offset(*p); if out.ink.is_empty() { out.ink = b } else { out.ink.join(b); } } }
            out.runs.push((run_font, glyphs, at));
        }
        out
    }
}

/// Chromium rounds a font's ascent and descent to whole pixels, and takes the em box from the OS/2 table's typo
/// lines, made as tall as the font size.
fn lines(font: &Font) -> Lines {
    let (_, m) = font.metrics();
    let (ascent, descent) = ((-m.ascent).round(), m.descent.round());
    let os2 = font.typeface().copy_table_data(u32::from_be_bytes(*b"OS/2"));
    let typo = os2.as_ref().map(|d| d.as_bytes()).filter(|b| b.len() >= 72).map(|b| (i16::from_be_bytes([b[68], b[69]]) as f32, -(i16::from_be_bytes([b[70], b[71]]) as f32)));
    let (a, d) = typo.filter(|t| t.0 + t.1 > 0.0).unwrap_or((ascent, descent));
    let em_ascent = if a + d > 0.0 { (a * font.size() / (a + d) * 64.0).round() / 64.0 } else { font.size() };
    Lines { ascent, descent, em_ascent, em_descent: font.size() - em_ascent }
}

/// The contrast and gamma Chromium on Linux gives its glyph masks, the canvas's as the page's (anyrender_skia has the
/// same two numbers): dark text comes out thicker and light text thinner than with Skia's own.
fn surface_props() -> sk::SurfaceProps {
    let p = sk::SurfaceProps::default();
    sk::SurfaceProps::new_with_text_properties(p.flags(), p.pixel_geometry(), 0.2, 1.2)
}

pub struct Canvas2D {
    surface: Surface, pub w: i32, pub h: i32, /* the size drawn at: w and h times `scale` */ pub sw: i32, pub sh: i32, scale: f32, path: PathBuilder, st: State, stack: Vec<State>, gradients: HashMap<u32, Gradient>,
    pub dirty: bool, pub unsup: Vec<String>,
    patterns: HashMap<u32, Pattern>, /* the context's path while a Path2D is drawn */ paths: Vec<PathBuilder>, /* made with alpha: false */ opaque: bool,
}

/// A CSS colour, read by the engine that reads the page's styles (color-mix(), lab() and the rest), in sRGB.
pub fn color(s: &str) -> Option<Color4f> {
    blitz_dom::parse_color(s).map(|c| Color4f::new(c[0], c[1], c[2], c[3]))
}

/// How Chromium gives a colour back from `fillStyle`: `#rrggbb` when opaque, `rgba(...)` else; colours of the newer
/// spaces as they were written. Empty for a string that is no colour.
pub fn canonical(s: &str) -> String {
    let Some(c) = color(s) else { return String::new() };
    let low = s.trim().to_ascii_lowercase();
    if low.starts_with("color-mix(in srgb,") {
        let n = |v: f32| { let t = format!("{:.6}", v); t.trim_end_matches('0').trim_end_matches('.').to_string() };
        return format!("color(srgb {} {} {}{})", n(c.r), n(c.g), n(c.b), if c.a < 1.0 { format!(" / {}", n(c.a)) } else { String::new() });
    }
    if ["lab(", "lch(", "oklab(", "oklch(", "color(", "color-mix("].iter().any(|p| low.starts_with(p)) { return s.trim().to_string(); }
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if b(c.a) == 255 { format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b)) } else {
        let a = (c.a * 1000.0).round() / 1000.0;
        format!("rgba({}, {}, {}, {a})", b(c.r), b(c.g), b(c.b))
    }
}

/// The colour matrices of the CSS filter functions, from the Filter Effects specification.
fn matrix(m: [f32; 9], add: f32) -> [f32; 20] {
    [m[0], m[1], m[2], 0.0, add, m[3], m[4], m[5], 0.0, add, m[6], m[7], m[8], 0.0, add, 0.0, 0.0, 0.0, 1.0, 0.0]
}

/// `ctx.filter`: a list of CSS filter functions, applied to each drawing in the canvas's own pixels (`k` of them to a
/// CSS px). Ok(None) is "none"; Err(true) a string Chromium ignores; Err(false) one that is not drawn here (url()).
fn filter(text: &str, k: f32) -> Result<Option<sk::ImageFilter>, bool> {
    let text = text.trim().to_ascii_lowercase();
    if text == "none" { return Ok(None); }
    // the functions, each with what is between its brackets (which may have brackets of its own)
    let (mut list, mut rest) = (vec![], text.as_str());
    while !rest.is_empty() {
        let open = rest.find('(').ok_or(true)?;
        let mut depth = 0;
        let close = rest.char_indices().skip(open).find(|&(_, c)| { if c == '(' { depth += 1 } else if c == ')' { depth -= 1 } depth == 0 }).ok_or(true)?.0;
        list.push((rest[..open].trim(), rest[open + 1..close].trim()));
        rest = rest[close + 1..].trim_start();
    }
    if list.is_empty() { return Err(true); }
    let px = |v: &str| v.strip_suffix("px").or((v == "0").then_some(v)).and_then(|v| v.parse::<f32>().ok()).ok_or(true);
    let amount = |v: &str| if v.is_empty() { Ok(1.0) } else { v.strip_suffix('%').map(|p| p.parse::<f32>().map(|p| p / 100.0)).unwrap_or_else(|| v.parse::<f32>()).ok().filter(|a| *a >= 0.0).ok_or(true) };
    let mut out: Option<sk::ImageFilter> = None;
    for (name, arg) in list {
        let colours = |m: [f32; 20], input| sk::image_filters::color_filter(sk::color_filters::matrix_row_major(&m, None), input, None);
        out = match name {
            "blur" => { let r = if arg.is_empty() { 0.0 } else { px(arg)? }; if r < 0.0 { return Err(true); } if r == 0.0 { out } else { sk::image_filters::blur((r * k, r * k), TileMode::Decal, out, None) } }
            "brightness" => { let a = amount(arg)?; colours(matrix([a, 0.0, 0.0, 0.0, a, 0.0, 0.0, 0.0, a], 0.0), out) }
            "contrast" => { let a = amount(arg)?; colours(matrix([a, 0.0, 0.0, 0.0, a, 0.0, 0.0, 0.0, a], 0.5 - 0.5 * a), out) }
            "invert" => { let a = amount(arg)?.min(1.0); let d = 1.0 - 2.0 * a; colours(matrix([d, 0.0, 0.0, 0.0, d, 0.0, 0.0, 0.0, d], a), out) }
            "opacity" => { let a = amount(arg)?.min(1.0); let mut m = matrix([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0], 0.0); m[18] = a; colours(m, out) }
            "grayscale" => { let g = 1.0 - amount(arg)?.min(1.0); colours(matrix([0.2126 + 0.7874 * g, 0.7152 - 0.7152 * g, 0.0722 - 0.0722 * g, 0.2126 - 0.2126 * g, 0.7152 + 0.2848 * g, 0.0722 - 0.0722 * g, 0.2126 - 0.2126 * g, 0.7152 - 0.7152 * g, 0.0722 + 0.9278 * g], 0.0), out) }
            "sepia" => { let g = 1.0 - amount(arg)?.min(1.0); colours(matrix([0.393 + 0.607 * g, 0.769 - 0.769 * g, 0.189 - 0.189 * g, 0.349 - 0.349 * g, 0.686 + 0.314 * g, 0.168 - 0.168 * g, 0.272 - 0.272 * g, 0.534 - 0.534 * g, 0.131 + 0.869 * g], 0.0), out) }
            "saturate" => { let a = amount(arg)?; colours(matrix([0.213 + 0.787 * a, 0.715 - 0.715 * a, 0.072 - 0.072 * a, 0.213 - 0.213 * a, 0.715 + 0.285 * a, 0.072 - 0.072 * a, 0.213 - 0.213 * a, 0.715 - 0.715 * a, 0.072 + 0.928 * a], 0.0), out) }
            "hue-rotate" => {
                let turn = [("deg", std::f32::consts::PI / 180.0), ("grad", std::f32::consts::PI / 200.0), ("rad", 1.0), ("turn", std::f32::consts::TAU)].iter().find_map(|(u, f)| arg.strip_suffix(u).and_then(|v| v.parse::<f32>().ok()).map(|v| v * f));
                let (s, c) = turn.or((arg.is_empty() || arg == "0").then_some(0.0)).ok_or(true)?.sin_cos();
                colours(matrix([0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928, 0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283, 0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072], 0.0), out)
            }
            "drop-shadow" => {
                // two or three lengths, and a colour before or after them
                let (mut lengths, mut shade, mut word, mut depth) = (vec![], String::new(), String::new(), 0);
                for c in arg.chars().chain([' ']) {
                    if c == '(' { depth += 1 } else if c == ')' { depth -= 1 }
                    if c != ' ' || depth > 0 { word.push(c); continue; }
                    if word.is_empty() { continue; }
                    match px(&word) { Ok(v) => lengths.push(v), Err(_) => shade = word.clone() }
                    word.clear();
                }
                if !(2..=3).contains(&lengths.len()) { return Err(true); }
                let shade = if shade.is_empty() { Color4f::new(0.0, 0.0, 0.0, 1.0) } else { color(&shade).ok_or(true)? };
                let sigma = lengths.get(2).copied().unwrap_or(0.0) * k;
                sk::image_filters::drop_shadow((lengths[0] * k, lengths[1] * k), (sigma, sigma), shade, None, out, None)
            }
            "url" => return Err(false),
            _ => return Err(true),
        };
    }
    Ok(out)
}

/// The part `s` of a picture, enlarged to the pixels whose centres the device box `d` covers (within the canvas and
/// the margin a shadow or blur can bring back into it), as Skia's fixed-point bilinear filter makes them.
fn enlarge(img: &sk::Image, s: Rect, d: Rect, size: (i32, i32)) -> Option<(sk::Image, Rect)> {
    let span = |lo: f32, hi: f32, n: i32| (((lo - 0.5).ceil() as i32).max(-n), ((hi - 0.5).ceil() as i32).min(2 * n));
    let ((x0, x1), (y0, y1)) = (span(d.left, d.right, size.0), span(d.top, d.bottom, size.1));
    // the source pixels it may read: those of the part asked for that the picture has
    let (left, top) = ((s.left.floor() as i32).max(0), (s.top.floor() as i32).max(0));
    let (w, h) = ((s.right.ceil() as i32).min(img.width()) - left, (s.bottom.ceil() as i32).min(img.height()) - top);
    if x1 <= x0 || y1 <= y0 || w <= 0 || h <= 0 { return None; }
    let info = |w: i32, h: i32| ImageInfo::new((w, h), sk::ColorType::RGBA8888, sk::AlphaType::Premul, None);
    let mut src = vec![0u8; w as usize * h as usize * 4];
    if !img.read_pixels(&info(w, h), &mut src, w as usize * 4, (left, top), sk::image::CachingHint::Allow) { return None; }
    // for each place along one side: the two source pixels and the second one's weight
    let taps = |from: i32, to: i32, d0: f32, dl: f32, s0: f32, sl: f32, first: i32, n: i32| -> Vec<(usize, usize, u32)> {
        (from..to).map(|i| {
            let at = s0 as f64 + (i as f64 + 0.5 - d0 as f64) * sl as f64 / dl as f64 - 0.5 - first as f64;
            let fixed = (at * 65536.0).floor() as i64 >> 12;
            let k = (fixed >> 4) as i32;
            (k.clamp(0, n - 1) as usize, (k + 1).clamp(0, n - 1) as usize, (fixed & 15) as u32)
        }).collect()
    };
    let across = taps(x0, x1, d.left, d.width(), s.left, s.width(), left, w);
    let down = taps(y0, y1, d.top, d.height(), s.top, s.height(), top, h);
    let mut out = Vec::with_capacity(across.len() * down.len() * 4);
    for &(r0, r1, fy) in &down {
        for &(c0, c1, fx) in &across {
            let (a, b, c, e) = ((r0 * w as usize + c0) * 4, (r0 * w as usize + c1) * 4, (r1 * w as usize + c0) * 4, (r1 * w as usize + c1) * 4);
            let (wa, wb, wc, we) = ((16 - fx) * (16 - fy), fx * (16 - fy), (16 - fx) * fy, fx * fy);
            out.extend((0..4).map(|k| ((src[a + k] as u32 * wa + src[b + k] as u32 * wb + src[c + k] as u32 * wc + src[e + k] as u32 * we) >> 8) as u8));
        }
    }
    let big = sk::images::raster_from_data(&info(x1 - x0, y1 - y0), Data::new_copy(&out), (x1 - x0) as usize * 4)?;
    Some((big, Rect::from_ltrb(x0 as f32, y0 as f32, x1 as f32, y1 as f32)))
}

/// The composite operations that change the canvas where the drawing is not, too.
fn everywhere(b: BlendMode) -> bool { matches!(b, BlendMode::SrcIn | BlendMode::SrcOut | BlendMode::DstIn | BlendMode::DstATop | BlendMode::Src) }

fn blend(s: &str) -> Option<BlendMode> {
    Some(match s {
        "source-over" => BlendMode::SrcOver, "lighter" => BlendMode::Plus, "multiply" => BlendMode::Multiply, "screen" => BlendMode::Screen, "overlay" => BlendMode::Overlay,
        "darken" => BlendMode::Darken, "lighten" => BlendMode::Lighten, "color-dodge" => BlendMode::ColorDodge, "color-burn" => BlendMode::ColorBurn,
        "hard-light" => BlendMode::HardLight, "soft-light" => BlendMode::SoftLight, "difference" => BlendMode::Difference, "exclusion" => BlendMode::Exclusion,
        "hue" => BlendMode::Hue, "saturation" => BlendMode::Saturation, "color" => BlendMode::Color, "luminosity" => BlendMode::Luminosity,
        "source-in" => BlendMode::SrcIn, "source-out" => BlendMode::SrcOut, "source-atop" => BlendMode::SrcATop, "destination-over" => BlendMode::DstOver,
        "destination-in" => BlendMode::DstIn, "destination-out" => BlendMode::DstOut, "destination-atop" => BlendMode::DstATop, "xor" => BlendMode::Xor, "copy" => BlendMode::Src,
        _ => return None,
    })
}

/// What `f` draws with the matrix `m` on `c` for a layer with this filter, as a picture of no more than the pixels
/// `drawn` and its place (no picture: nothing to be seen). A layer of the whole canvas starts further out the further
/// its filter reaches, and what is sampled is rounded from there: the drawing is made in a surface that starts there
/// too, so its pixels are the same. The memory of a new surface is only taken where something is drawn.
fn apart(c: &sk::Canvas, m: &Matrix, drawn: sk::IRect, filter: Option<&sk::ImageFilter>, f: impl Fn(&sk::Canvas)) -> Option<(Option<sk::Image>, (i32, i32))> {
    let Some(clip) = c.device_clip_bounds() else { return Some((None, (0, 0))) };
    // (Skia gives a layer with a filter one more pixel on each side)
    let whole = filter.map_or(clip, |f| f.filter_bounds(clip, &Matrix::new_identity(), sk::image_filter::MapDirection::Reverse, None).with_outset((1, 1)));
    let Some(r) = sk::IRect::intersect(&drawn, &whole) else { return Some((None, (0, 0))) };
    if whole.width() > 1 << 14 || whole.height() > 1 << 14 { return None; }
    let mut surface = c.new_surface(&c.image_info().with_dimensions((whole.width(), whole.height())), None)?;
    let part = r.with_offset((-whole.left, -whole.top));
    let on = surface.canvas();
    on.clip_irect(part, None);
    on.set_matrix(&Matrix::concat(&Matrix::translate((-whole.left as f32, -whole.top as f32)), m).into());
    f(on);
    Some((Some(surface.image_snapshot_with_bounds(part)?), (r.left, r.top)))
}

impl Canvas2D {
    /// `scale` draws the canvas smaller than the page asked for (draft); the page still sees `w` by `h`.
    /// With `gpu`, the canvas is a texture of that context.
    pub fn new(w: i32, h: i32, scale: f32, fonts: &Fonts, gpu: Option<&mut sk::gpu::DirectContext>) -> Self {
        let (w, h) = (w.max(1), h.max(1));
        let (sw, sh) = (((w as f32 * scale).ceil() as i32).max(1), ((h as f32 * scale).ceil() as i32).max(1));
        let info = ImageInfo::new_n32_premul((sw, sh), None);
        let mut surface = gpu.and_then(|g| sk::gpu::surfaces::render_target(g, sk::gpu::Budgeted::Yes, &info, None, sk::gpu::SurfaceOrigin::TopLeft, Some(&surface_props()), false, None))
            .unwrap_or_else(|| surfaces::raster(&info, None, Some(&surface_props())).unwrap());
        surface.canvas().clear(sk::Color::TRANSPARENT);
        if scale != 1.0 { surface.canvas().scale((scale, scale)); }
        let black = Color4f::new(0.0, 0.0, 0.0, 1.0);
        let st = State {
            fill: Style::Color(black), stroke: Style::Color(black), line_width: 1.0, cap: sk::PaintCap::Butt, join: sk::PaintJoin::Miter, miter: 10.0, dash: vec![], dash_offset: 0.0,
            alpha: 1.0, blend: BlendMode::SrcOver, shadow_color: Color4f::new(0.0, 0.0, 0.0, 0.0), shadow_blur: 0.0, shadow_offset: (0.0, 0.0),
            font: Font::default(), face: usize::MAX, spacing: 0.0, align: 3, baseline: 0, nofont: None,
            bold: false, italic: false, word_spacing: 0.0, caps: 0, rtl: false, no_kern: false, smooth: true, quality: 0, filter: None,
        };
        let mut st = st;
        if let Some((font, face, missing)) = fonts.font("10px sans-serif") { st.font = font; st.face = face; st.nofont = missing; }
        Canvas2D { surface, w, h, sw, sh, scale, path: PathBuilder::new(), st: st.clone(), stack: vec![], gradients: HashMap::new(), dirty: true, unsup: vec![], patterns: HashMap::new(), paths: vec![], opaque: false }
    }
    /// The canvas as when it was made: `reset()`, or its width or height set.
    fn reset(&mut self, fonts: &Fonts) {
        let fresh = Canvas2D::new(1, 1, 1.0, fonts, None);
        let c = self.surface.canvas();
        c.restore_to_count(1);
        c.reset_matrix();
        c.clear(sk::Color::TRANSPARENT);
        if self.scale != 1.0 { c.scale((self.scale, self.scale)); }
        self.st = fresh.st;
        (self.stack, self.path, self.paths, self.dirty) = (vec![], PathBuilder::new(), vec![], true);
    }
    /// The context's transform, in the page's pixels.
    pub fn transform(&mut self) -> String {
        let m = Matrix::concat(&Matrix::scale((1.0 / self.scale, 1.0 / self.scale)), &self.surface.canvas().local_to_device_as_3x3());
        [m.scale_x(), m.skew_y(), m.skew_x(), m.scale_y(), m.translate_x(), m.translate_y()].map(|v| (v as f64).to_string()).join(",")
    }
    /// `isPointInPath` and `isPointInStroke`: the point is in the canvas's own pixels, the path under the transform.
    pub fn hit(&mut self, x: f32, y: f32, evenodd: bool, stroke: bool) -> bool {
        let Some(inv) = self.surface.canvas().local_to_device_as_3x3().invert() else { return false };
        let p = inv.map_point((x * self.scale, y * self.scale));
        let mut path = self.path.snapshot();
        path.set_fill_type(if evenodd { PathFillType::EvenOdd } else { PathFillType::Winding });
        if stroke {
            let mut out = PathBuilder::new();
            if !sk::path_utils::fill_path_with_paint(&path, &self.paint(true), &mut out, None, None) { return false; }
            return out.detach().contains(p);
        }
        path.contains(p)
    }
    /// The canvas as an image file, as a `data:` URL (PNG, or JPEG when asked).
    pub fn file(&mut self, kind: &str, quality: f64) -> String {
        let (w, h) = (self.w as u32, self.h as u32);
        let Some(mut img) = image::RgbaImage::from_raw(w, h, self.page_pixels()) else { return "data:,".into() };
        let mut bytes = std::io::Cursor::new(Vec::new());
        let jpeg = kind == "image/jpeg";
        let done = if jpeg {
            // Chromium's own encoder (libjpeg-turbo behind Skia) as Blink sets it: no alpha in a JPEG, so the picture
            // goes on black, and the colours are kept at half the size except at quality 1
            use sk::jpeg_encoder::{AlphaOption, Downsample, Options};
            let q = if (0.0..=1.0).contains(&quality) { (quality * 100.0 + 0.5) as u32 } else { 92 };
            let options = Options { quality: q, downsample: if q == 100 { Downsample::No } else { Downsample::BothDirections }, alpha_option: AlphaOption::BlendOnBlack, ..Default::default() };
            let info = ImageInfo::new((w as i32, h as i32), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
            sk::Pixmap::new(&info, &mut img, (w * 4) as usize).is_some_and(|p| sk::jpeg_encoder::encode(&p, &mut bytes, &options))
        } else { img.write_to(&mut bytes, image::ImageFormat::Png).is_ok() };
        if !done { return "data:,".into(); }
        format!("data:image/{};base64,{}", if jpeg { "jpeg" } else { "png" }, base64(&bytes.into_inner()))
    }

    /// The canvas as unpremultiplied RGBA8, `sw` by `sh`.
    pub fn pixels(&mut self) -> Vec<u8> {
        let info = ImageInfo::new((self.sw, self.sh), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
        let mut buf = vec![0u8; (self.sw * self.sh * 4) as usize];
        self.surface.read_pixels(&info, &mut buf, (self.sw * 4) as usize, (0, 0));
        buf
    }
    /// The canvas as unpremultiplied RGBA8 at the size the page asked for, as a texture upload wants it.
    pub fn page_pixels(&mut self) -> Vec<u8> {
        if self.scale == 1.0 { return self.pixels(); }
        let mut buf = vec![0u8; (self.w * self.h * 4) as usize];
        let (w, h) = (self.w, self.h);
        self.rect_pixels(0, 0, w, h, &mut buf, false);
        buf
    }
    /// Reads (`put` false) or writes a rectangle of unpremultiplied RGBA8, as getImageData and putImageData do.
    pub fn rect_pixels(&mut self, x: i32, y: i32, w: i32, h: i32, data: &mut [u8], put: bool) {
        let info = ImageInfo::new((w, h), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
        let linear = sk::SamplingOptions::new(sk::FilterMode::Linear, sk::MipmapMode::None);
        let k = self.scale;
        if put {
            if k == 1.0 { self.surface.write_pixels_from_pixmap(&sk::Pixmap::new(&info, data, (w * 4) as usize).unwrap(), (x, y)); }
            else if let Some(img) = sk::images::raster_from_data(&info, sk::Data::new_copy(data), (w * 4) as usize) {
                // scaled first, then written straight into the pixels: putImageData ignores the transform and the clip
                let (tw, th) = (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1));
                let tinfo = ImageInfo::new((tw, th), sk::ColorType::RGBA8888, sk::AlphaType::Unpremul, None);
                if let Some(mut tmp) = surfaces::raster(&ImageInfo::new_n32_premul((tw, th), None), None, None) {
                    let mut p = Paint::default();
                    p.set_blend_mode(BlendMode::Src);
                    tmp.canvas().draw_image_rect_with_sampling_options(&img, None, Rect::from_xywh(0.0, 0.0, tw as f32, th as f32), linear, &p);
                    let mut small = vec![0u8; (tw * th * 4) as usize];
                    tmp.read_pixels(&tinfo, &mut small, (tw * 4) as usize, (0, 0));
                    self.surface.write_pixels_from_pixmap(&sk::Pixmap::new(&tinfo, &mut small, (tw * 4) as usize).unwrap(), ((x as f32 * k).round() as i32, (y as f32 * k).round() as i32));
                }
            }
            self.dirty = true;
        } else if k == 1.0 { self.surface.read_pixels(&info, data, (w * 4) as usize, (x, y)); }
        else if let Some(mut tmp) = surfaces::raster(&ImageInfo::new_n32_premul((w, h), None), None, None) {
            let img = self.surface.image_snapshot();
            let mut p = Paint::default();
            p.set_blend_mode(BlendMode::Src);
            tmp.canvas().draw_image_rect_with_sampling_options(&img, Some((&Rect::from_xywh(x as f32 * k, y as f32 * k, w as f32 * k, h as f32 * k), sk::canvas::SrcRectConstraint::Fast)), Rect::from_xywh(0.0, 0.0, w as f32, h as f32), linear, &p);
            tmp.read_pixels(&info, data, (w * 4) as usize, (0, 0));
        }
    }
    /// How far below the point a text is drawn at its alphabetic baseline is, for the `textBaseline` set.
    fn baseline(&self, l: &Lines) -> f32 {
        match self.st.baseline { 1 => l.em_ascent, 2 => (l.em_ascent - l.em_descent) / 2.0, 3 => -l.em_descent, 4 => l.ascent * 0.8, 5 => -l.descent, _ => 0.0 }
    }
    /// What `measureText` gives: width, the ink's left, right, ascent and descent, the font's ascent and descent,
    /// and the hanging, alphabetic and ideographic baselines.
    pub fn measure(&self, text: &str, fonts: &Fonts) -> String {
        let t = fonts.shape(&self.st, text);
        let l = lines(&self.st.font);
        let (by, dx) = (self.baseline(&l), self.anchor(t.width));
        [t.width, dx - t.ink.left, t.ink.right - dx, -t.ink.top - by, t.ink.bottom + by, l.ascent - by, l.descent + by, l.ascent * 0.8 - by, -by, -l.descent - by].map(|v| (v as f64).to_string()).join(",")
    }
    pub fn image(&mut self) -> sk::Image { self.surface.image_snapshot() }
    /// How far from the point a text of this width begins, for `textAlign` (start and end turn with `direction`).
    fn anchor(&self, width: f32) -> f32 {
        match self.st.align { 1 => width / 2.0, 2 => width, 3 if self.st.rtl => width, 4 if !self.st.rtl => width, _ => 0.0 }
    }

    fn shader(&self, s: &Style) -> Option<Shader> {
        if let Style::Pattern(id) = s {
            let p = self.patterns.get(id)?;
            let mut m = p.matrix;
            m.pre_scale((1.0 / p.scale, 1.0 / p.scale), None);
            // (a pattern is not taken through its mipmaps at the default quality, as a picture is)
            return p.img.to_shader(Some(p.tile), self.sampling(false, false), &m);
        }
        let Style::Gradient(id) = s else { return None };
        let g = self.gradients.get(id)?;
        let mut stops = g.stops.clone();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.is_empty() { return Some(sk::shaders::color(sk::Color::TRANSPARENT)); }
        let colors: Vec<Color4f> = stops.iter().map(|s| s.1).collect();
        let pos: Vec<f32> = stops.iter().map(|s| s.0).collect();
        let colors = gradient_shader::GradientShaderColors::ColorsInSpace(&colors, None);
        let k = &g.kind;
        match k[0] as u8 {
            0 => Shader::linear_gradient(((k[1], k[2]), (k[3], k[4])), colors, Some(&pos[..]), TileMode::Clamp, None, None),
            1 => Shader::two_point_conical_gradient((k[1], k[2]), k[3], (k[4], k[5]), k[6], colors, Some(&pos[..]), TileMode::Clamp, None, None),
            _ => Shader::sweep_gradient((k[2], k[3]), colors, Some(&pos[..]), TileMode::Clamp, None, None, Some(&Matrix::rotate_deg_pivot(k[1].to_degrees(), (k[2], k[3])))),
        }
    }
    fn paint(&self, stroke: bool) -> Paint {
        let s = &self.st;
        let mut p = Paint::default();
        p.set_anti_alias(true);
        p.set_blend_mode(s.blend);
        let style = if stroke { &s.stroke } else { &s.fill };
        match style {
            Style::Color(c) => { p.set_color4f(Color4f::new(c.r, c.g, c.b, c.a * s.alpha), None); }
            Style::Gradient(_) | Style::Pattern(_) => { p.set_shader(self.shader(style)); p.set_alpha_f(s.alpha); }
        }
        if stroke {
            p.set_style(PaintStyle::Stroke);
            p.set_stroke_width(s.line_width);
            p.set_stroke_cap(s.cap);
            p.set_stroke_join(s.join);
            p.set_stroke_miter(s.miter);
            if !s.dash.is_empty() { p.set_path_effect(sk::PathEffect::dash(&s.dash, s.dash_offset)); }
        }
        p
    }
    /// How a picture is sampled: the nearest pixel without `imageSmoothingEnabled`, else by `imageSmoothingQuality`
    /// (an image or a video is taken through its mipmaps at any quality; `up` is whether it is being enlarged).
    fn sampling(&self, mips: bool, up: bool) -> sk::SamplingOptions {
        if !self.st.smooth { return sk::SamplingOptions::new(sk::FilterMode::Nearest, sk::MipmapMode::None); }
        if self.st.quality == 2 && up { return sk::SamplingOptions::from(sk::CubicResampler::mitchell()); }
        sk::SamplingOptions::new(sk::FilterMode::Linear, if mips || self.st.quality > 0 { sk::MipmapMode::Linear } else { sk::MipmapMode::None })
    }
    /// `held` holds all that `f` draws, before a line's width, in the context's units.
    fn draw(&mut self, stroke: bool, held: Rect, f: impl Fn(&sk::Canvas, &Paint)) { let p = self.paint(stroke); self.put(p, false, held, f) }
    /// Draws with `p`, and first its shadow if there is one. As in Chromium, the shadow is the same drawing with its
    /// colour replaced by the shadow colour (keeping the drawing's own alpha, so a gradient's fade stays) and its
    /// coverage blurred, moved by the offset. Blur and offset are in device pixels. A picture's shadow, a filtered
    /// drawing and the operations that reach past the drawing go through a layer of their own, no larger than the
    /// drawing and what its filter adds around it (else a blur goes over the whole canvas).
    fn put(&mut self, mut p: Paint, picture: bool, held: Rect, f: impl Fn(&sk::Canvas, &Paint)) {
        let s = &self.st;
        let blend = s.blend;
        let shadow = blend != BlendMode::Src && s.shadow_color.a > 0.0 && (s.shadow_blur > 0.0 || s.shadow_offset != (0.0, 0.0));
        let (sigma, dx, dy) = (s.shadow_blur / 2.0 * self.scale, s.shadow_offset.0 * self.scale, s.shadow_offset.1 * self.scale);
        let (color, filter, layers) = (s.shadow_color, s.filter.clone(), everywhere(blend) || s.filter.is_some() || (shadow && picture));
        let c = self.surface.canvas();
        if layers {
            // the pixels the drawing can touch; None when that is not known, or when all of the canvas changes
            let m = c.local_to_device_as_3x3();
            // (a stroke reaches half its width, more at a pointed corner or a square end)
            let line = if p.style() == PaintStyle::Fill { 0.0 } else { p.stroke_width() / 2.0 * p.stroke_miter().max(1.5) };
            let drawn = (!everywhere(blend)).then(|| m.map_rect(held.with_outset((line, line))).0)
                .filter(|r| r.is_finite() && [r.left, r.top, r.right, r.bottom].iter().all(|v| v.abs() < 1e6))
                .map(|r| sk::IRect::new(r.left.floor() as i32 - 2, r.top.floor() as i32 - 2, r.right.ceil() as i32 + 2, r.bottom.ceil() as i32 + 2));
            p.set_blend_mode(BlendMode::SrcOver);
            // a layer in the canvas's own pixels, put on it with the operation asked for
            let layer = |filter: Option<sk::ImageFilter>| {
                let mut lp = Paint::default();
                lp.set_blend_mode(blend);
                c.save();
                c.reset_matrix();
                if let Some((image, at)) = drawn.and_then(|r| apart(c, &m, r, filter.as_ref(), |c| f(c, &p))) {
                    lp.set_image_filter(filter);
                    if let Some(image) = image { c.draw_image(image, at, Some(&lp)); }
                } else {
                    lp.set_image_filter(filter);
                    c.save_layer(&sk::canvas::SaveLayerRec::default().paint(&lp));
                    c.set_matrix(&m.into());
                    f(c, &p);
                    c.restore();
                }
                c.restore();
            };
            if shadow { layer(sk::image_filters::drop_shadow_only((dx, dy), (sigma, sigma), color, None, filter.clone(), None)); }
            layer(filter);
        } else {
            if shadow {
                let mut sp = p.clone();
                if s.shadow_blur > 0.0 { sp.set_mask_filter(sk::MaskFilter::blur(sk::BlurStyle::Normal, sigma, false)); }
                sp.set_color_filter(sk::color_filters::blend_with_color_space(color, None, BlendMode::SrcIn));
                let m = c.local_to_device_as_3x3();
                c.save();
                c.set_matrix(&Matrix::concat(&Matrix::translate((dx, dy)), &m).into());
                f(c, &sp);
                c.restore();
            }
            f(c, &p);
        }
        self.dirty = true;
    }
    /// drawImage: the part `s` of a picture into the box `d`.
    fn picture(&mut self, img: &sk::Image, s: Rect, d: Rect, mips: bool) {
        // a negative width or height names the same rectangle from its other side: nothing is mirrored
        let (mut s, mut d) = (s.sorted(), d.sorted());
        // what reaches past the picture is not drawn: the box asked for loses the same share of itself
        let mut inside = s;
        if !inside.intersect(Rect::from_iwh(img.width(), img.height())) || s.width() == 0.0 || s.height() == 0.0 { return; }
        let (kx, ky) = (d.width() / s.width(), d.height() / s.height());
        d = Rect::from_ltrb(d.left + (inside.left - s.left) * kx, d.top + (inside.top - s.top) * ky, d.right - (s.right - inside.right) * kx, d.bottom - (s.bottom - inside.bottom) * ky);
        s = inside;
        let m = self.surface.canvas().local_to_device_as_3x3();
        let up = d.width().abs() * m.scale_x().hypot(m.skew_y()) > s.width().abs();
        let sampling = self.sampling(mips, up);
        let mut p = Paint::default();
        // Chromium does not smooth the edges of a picture put down upright: the pixels whose centre it covers
        p.set_anti_alias(!m.rect_stays_rect());
        p.set_blend_mode(self.st.blend);
        p.set_alpha_f(self.st.alpha);
        // a picture enlarged upright at quality "low": Chromium's raster canvas weighs its four pixels in sixteenths
        let upright = m.rect_stays_rect() && m.scale_x() > 0.0 && m.scale_y() > 0.0;
        let to = m.map_rect(d).0;
        if upright && self.st.smooth && self.st.quality == 0 && (to.width() > s.width() + 0.01 || to.height() > s.height() + 0.01) {
            if let Some((big, at)) = enlarge(img, s, to, (self.sw, self.sh)) {
                let Some(inv) = m.invert() else { return };
                let (at, nearest) = (inv.map_rect(at).0, sk::SamplingOptions::new(sk::FilterMode::Nearest, sk::MipmapMode::None));
                return self.put(p, true, at, |c, p| { c.draw_image_rect_with_sampling_options(&big, None, at, nearest, p); });
            }
        }
        self.put(p, true, d, |c, p| { c.draw_image_rect_with_sampling_options(img, Some((&s, sk::canvas::SrcRectConstraint::Strict)), d, sampling, p); });
    }
    /// The path is kept in the coordinates of the current transform: when the transform changes, the points move with it.
    fn retransform(&mut self, old: Matrix) {
        if self.path.is_empty() { return; }
        let new = self.surface.canvas().local_to_device_as_3x3();
        if let Some(inv) = new.invert() { self.path.transform(&Matrix::concat(&inv, &old)); }
    }
    fn arc(&mut self, x: f32, y: f32, rx: f32, ry: f32, rot: f32, start: f32, end: f32, ccw: bool) {
        let tau = std::f32::consts::TAU;
        let mut sweep = end - start;
        // (against its direction by a whole number of turns is a full turn, as in Chromium)
        if !ccw { if sweep >= tau { sweep = tau } else if sweep < 0.0 { sweep = tau - (-sweep) % tau } } else if sweep <= -tau { sweep = -tau } else if sweep > 0.0 { sweep = -(tau - sweep % tau) }
        let oval = Rect::from_ltrb(-rx, -ry, rx, ry);
        let mut arc = PathBuilder::new();
        let (s, w) = (start.to_degrees(), sweep.to_degrees());
        // two halves: one arc of a full turn has no start for Skia
        arc.arc_to(oval, s, w / 2.0, true);
        arc.arc_to(oval, s + w / 2.0, w / 2.0, false);
        let mut m = Matrix::translate((x, y));
        m.pre_rotate(rot.to_degrees(), None);
        let arc = arc.detach().with_transform(&m);
        self.path.add_path_with_transform(&arc, &Matrix::new_identity(), if self.path.is_empty() { sk::path::AddPathMode::Append } else { sk::path::AddPathMode::Extend });
    }

    /// Plays `n` numbers of commands. `strs` are the strings the commands point into.
    pub fn run(&mut self, buf: &[f64], strs: &[String], fonts: &Fonts, others: &mut HashMap<u32, Canvas2D>, media: &mut crate::media::Media) {
        let mut i = 0;
        let f = |k: usize| buf[k] as f32;
        while i < buf.len() {
            let op = buf[i] as u32;
            let a = i + 1;
            let old = self.surface.canvas().local_to_device_as_3x3();
            // Chromium does nothing with a path call one of whose numbers is not finite
            if let Some(&k) = [(11u32, 2usize), (12, 2), (13, 6), (14, 4), (15, 5), (16, 4), (18, 7), (19, 5), (20, 5)].iter().find(|x| x.0 == op).map(|x| &x.1) {
                if !buf[a..a + k].iter().all(|v| v.is_finite()) {
                    i = a + match op { 15 => 6, 18 => 8, _ => k };
                    continue;
                }
            }
            let n = match op {
                1 => { self.surface.canvas().save(); self.stack.push(self.st.clone()); 0 }
                2 => { if let Some(s) = self.stack.pop() { self.st = s; self.surface.canvas().restore(); self.retransform(old); } 0 }
                3 => { self.surface.canvas().translate((f(a), f(a + 1))); self.retransform(old); 2 }
                4 => { self.surface.canvas().rotate(f(a).to_degrees(), None); self.retransform(old); 1 }
                5 => { self.surface.canvas().scale((f(a), f(a + 1))); self.retransform(old); 2 }
                6 | 7 => {
                    let m = Matrix::new_all(f(a), f(a + 2), f(a + 4), f(a + 1), f(a + 3), f(a + 5), 0.0, 0.0, 1.0);
                    if op == 6 { self.surface.canvas().concat(&m); } else { self.surface.canvas().set_matrix(&Matrix::concat(&Matrix::scale((self.scale, self.scale)), &m).into()); }
                    self.retransform(old);
                    6
                }
                10 => { self.path = PathBuilder::new(); 0 }
                11 => { self.path.move_to((f(a), f(a + 1))); 2 }
                12 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } else { self.path.line_to((f(a), f(a + 1))); } 2 }
                13 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } self.path.cubic_to((f(a), f(a + 1)), (f(a + 2), f(a + 3)), (f(a + 4), f(a + 5))); 6 }
                14 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } self.path.quad_to((f(a), f(a + 1)), (f(a + 2), f(a + 3))); 4 }
                15 => { self.arc(f(a), f(a + 1), f(a + 2), f(a + 2), 0.0, f(a + 3), f(a + 4), buf[a + 5] != 0.0); 6 }
                16 => { self.path.add_rect(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), None, None); self.path.move_to((f(a), f(a + 1))); 4 }
                17 => { self.path.close(); 0 }
                18 => { self.arc(f(a), f(a + 1), f(a + 2), f(a + 3), f(a + 4), f(a + 5), f(a + 6), buf[a + 7] != 0.0); 8 }
                19 => { if self.path.is_empty() { self.path.move_to((f(a), f(a + 1))); } self.path.arc_to_tangent((f(a), f(a + 1)), (f(a + 2), f(a + 3)), f(a + 4)); 5 }
                20 => { self.path.add_rrect(RRect::new_rect_xy(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), f(a + 4), f(a + 4)), None, None); 5 }
                30 | 31 => {
                    let mut path = self.path.snapshot();
                    if op == 30 { path.set_fill_type(if buf[a] != 0.0 { PathFillType::EvenOdd } else { PathFillType::Winding }); }
                    // Chromium strokes nothing for a path that is one point (`moveTo` and `lineTo` the same place)
                    let b = path.bounds();
                    if op == 30 || b.width() > 0.0 || b.height() > 0.0 { self.draw(op == 31, *b, |c, p| { c.draw_path(&path, p); }); }
                    if op == 30 { 1 } else { 0 }
                }
                32 => {
                    let mut path = self.path.snapshot();
                    path.set_fill_type(if buf[a] != 0.0 { PathFillType::EvenOdd } else { PathFillType::Winding });
                    self.surface.canvas().clip_path(&path, None, true);
                    1
                }
                33 | 34 => { let r = Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)); self.draw(op == 34, r, |c, p| { c.draw_rect(r, p); }); 4 }
                35 => {
                    let mut p = Paint::default();
                    // a canvas made without alpha is cleared to black
                    if self.opaque { p.set_color(sk::Color::BLACK); } else { p.set_blend_mode(BlendMode::Clear); }
                    self.surface.canvas().draw_rect(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), &p);
                    self.dirty = true;
                    4
                }
                40 => { if let Some(c) = color(&strs[buf[a] as usize]) { self.st.fill = Style::Color(c); } 1 }
                41 => { self.st.fill = Style::Gradient(buf[a] as u32); 1 }
                42 => { if let Some(c) = color(&strs[buf[a] as usize]) { self.st.stroke = Style::Color(c); } 1 }
                43 => { self.st.stroke = Style::Gradient(buf[a] as u32); 1 }
                44 => { self.st.line_width = f(a); 1 }
                45 => { self.st.cap = [sk::PaintCap::Butt, sk::PaintCap::Round, sk::PaintCap::Square][buf[a] as usize % 3]; 1 }
                46 => { self.st.join = [sk::PaintJoin::Miter, sk::PaintJoin::Round, sk::PaintJoin::Bevel][buf[a] as usize % 3]; 1 }
                47 => { self.st.miter = f(a); 1 }
                48 => {
                    let k = buf[a] as usize;
                    let mut d: Vec<f32> = (0..k).map(|j| f(a + 1 + j)).collect();
                    if d.len() % 2 == 1 { d.extend(d.clone()); }
                    self.st.dash = d;
                    1 + k
                }
                49 => { self.st.dash_offset = f(a); 1 }
                50 => { self.st.alpha = f(a).clamp(0.0, 1.0); 1 }
                51 => { match blend(&strs[buf[a] as usize]) { Some(b) => self.st.blend = b, None => self.unsup.push(format!("globalCompositeOperation {}", strs[buf[a] as usize])) } 1 }
                52 => { if let Some(c) = color(&strs[buf[a] as usize]) { self.st.shadow_color = c; } 1 }
                53 => { self.st.shadow_blur = f(a); 1 }
                54 => { self.st.shadow_offset = (f(a), f(a + 1)); 2 }
                55 => {
                    let css = &strs[buf[a] as usize];
                    if let Some((font, face, missing)) = fonts.font(css) {
                        self.st.font = font; self.st.face = face; self.st.nofont = missing;
                        let words: Vec<&str> = css.split_whitespace().take_while(|w| !w.split('/').next().unwrap().ends_with("px")).collect();
                        self.st.bold = words.iter().any(|w| *w == "bold" || w.parse::<i32>().is_ok_and(|w| w >= 600));
                        self.st.italic = words.iter().any(|w| *w == "italic" || *w == "oblique");
                        // the shorthand sets fontVariantCaps too
                        self.st.caps = words.contains(&"small-caps") as u8;
                    }
                    1
                }
                56 => { self.st.align = buf[a] as u8; 1 }
                57 => { self.st.baseline = buf[a] as u8; 1 }
                58 => { self.st.spacing = f(a); 1 }
                60 => { self.gradients.insert(buf[a] as u32, Gradient { kind: [0.0, f(a + 1), f(a + 2), f(a + 3), f(a + 4), 0.0, 0.0], stops: vec![] }); 5 }
                61 => { self.gradients.insert(buf[a] as u32, Gradient { kind: [1.0, f(a + 1), f(a + 2), f(a + 3), f(a + 4), f(a + 5), f(a + 6)], stops: vec![] }); 7 }
                62 => { self.gradients.insert(buf[a] as u32, Gradient { kind: [2.0, f(a + 1), f(a + 2), f(a + 3), 0.0, 0.0, 0.0], stops: vec![] }); 4 }
                63 => { let c = color(&strs[buf[a + 2] as usize]).unwrap_or(Color4f::new(0.0, 0.0, 0.0, 1.0)); if let Some(g) = self.gradients.get_mut(&(buf[a] as u32)) { g.stops.push((f(a + 1), c)); } 3 }
                70 | 71 => {
                    let text = &strs[buf[a] as usize];
                    let t = fonts.shape(&self.st, text);
                    let by = self.baseline(&lines(&self.st.font));
                    // a text wider than its `maxWidth` is squeezed to it
                    let squeeze = if f(a + 3) > 0.0 && t.width > f(a + 3) { f(a + 3) / t.width } else { 1.0 };
                    let x = f(a + 1) - squeeze * self.anchor(t.width);
                    let y = f(a + 2) + by;
                    if let Some(fam) = &self.st.nofont { let mut m = MISSING_FONTS.lock().unwrap(); let what = format!("font: no font file for the canvas font {fam}"); if !m.contains(&what) { m.push(what); } }
                    // (some room for a bold that is made, and for what a slant adds)
                    let more = 2.0 + 0.3 * self.st.font.size();
                    let ink = t.ink.with_outset((more, more));
                    let held = Rect::from_ltrb(x + ink.left * squeeze, y + ink.top, x + ink.right * squeeze, y + ink.bottom);
                    self.draw(op == 71, held, |c, p| {
                        // the glyphs are moved, not the canvas: a gradient or a pattern stays where the canvas has it
                        c.save();
                        c.scale((squeeze, 1.0));
                        for (font, glyphs, at) in &t.runs { c.draw_glyphs_at(glyphs, at.as_slice(), (x / squeeze, y), font, p); }
                        c.restore();
                    });
                    4
                }
                8 => { self.reset(fonts); 0 }
                9 => { self.opaque = true; self.surface.canvas().clear(sk::Color::BLACK); 0 }
                21 => {
                    let r: [sk::Vector; 4] = std::array::from_fn(|j| (f(a + 4 + 2 * j), f(a + 5 + 2 * j)).into());
                    self.path.add_rrect(RRect::new_rect_radii(Rect::from_xywh(f(a), f(a + 1), f(a + 2), f(a + 3)), &r), None, None);
                    self.path.move_to((f(a), f(a + 1)));
                    12
                }
                22 => { if let Some(path) = sk::Path::from_svg(&strs[buf[a] as usize]) { self.path.add_path_with_transform(&path, &Matrix::new_identity(), sk::path::AddPathMode::Append); } 1 }
                23 => { self.paths.push(std::mem::replace(&mut self.path, PathBuilder::new())); 0 }
                24 => { if let Some(p) = self.paths.pop() { self.path = p; } 0 }
                59 => {
                    let text = &strs[buf[a] as usize];
                    match filter(text, self.scale) { Ok(v) => self.st.filter = v, Err(true) => {}, Err(false) => self.unsup.push("canvas context.filter with url()".into()) }
                    1
                }
                64 => {
                    let (id, src) = (buf[a] as u32, buf[a + 2] as u32);
                    let (img, scale) = if buf[a + 1] != 0.0 {
                        match others.get_mut(&src) { Some(o) => (Some(o.image()), o.scale), None => (Some(self.surface.image_snapshot()), self.scale) }
                    } else { (media.source(src).and_then(|p| p.image()), 1.0) };
                    let tile = |r: f64| if r != 0.0 { TileMode::Repeat } else { TileMode::Decal };
                    if let Some(img) = img { self.patterns.insert(id, Pattern { img, scale, tile: (tile(buf[a + 3]), tile(buf[a + 4])), matrix: Matrix::new_identity() }); }
                    5
                }
                65 => { let m = Matrix::new_all(f(a + 1), f(a + 3), f(a + 5), f(a + 2), f(a + 4), f(a + 6), 0.0, 0.0, 1.0); if let Some(p) = self.patterns.get_mut(&(buf[a] as u32)) { p.matrix = m; } 7 }
                66 => { self.st.fill = Style::Pattern(buf[a] as u32); 1 }
                67 => { self.st.stroke = Style::Pattern(buf[a] as u32); 1 }
                68 => { self.st.smooth = buf[a] != 0.0; self.st.quality = buf[a + 1] as u8; 2 }
                72 => { self.st.word_spacing = f(a); 1 }
                73 => { self.st.caps = buf[a] as u8; 1 }
                74 => { self.st.rtl = buf[a] != 0.0; 1 }
                75 => { self.st.no_kern = buf[a] != 0.0; 1 }
                80 => {
                    let (img, k) = match others.get_mut(&(buf[a] as u32)) { Some(src) => (src.image(), src.scale), None => (self.surface.image_snapshot(), self.scale) };
                    let (s, d) = (Rect::from_xywh(f(a + 1) * k, f(a + 2) * k, f(a + 3) * k, f(a + 4) * k), Rect::from_xywh(f(a + 5), f(a + 6), f(a + 7), f(a + 8)));
                    self.picture(&img, s, d, false);
                    9
                }
                81 => {
                    if let Some(img) = media.source(buf[a] as u32).and_then(|p| p.image()) {
                        let (s, d) = (Rect::from_xywh(f(a + 1), f(a + 2), f(a + 3), f(a + 4)), Rect::from_xywh(f(a + 5), f(a + 6), f(a + 7), f(a + 8)));
                        self.picture(&img, s, d, true);
                    }
                    9
                }
                _ => panic!("canvas2d: unknown op {op}"),
            };
            i = a + n;
        }
    }
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 { out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); }
    }
    out
}
