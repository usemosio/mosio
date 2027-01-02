//! Text on a canvas: the fonts it can use, and shaping as Chromium's canvas does it.
use super::State;
use skia_safe::{self as sk, Data, Font, Rect, Typeface};

/// Canvas text asked for in a family no font file was given for: Chromium would take a font of the machine.
pub static MISSING_FONTS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// A font file: its family in lower case (a generic name or "*" for one of the machine's fonts), weight, whether it
/// is italic, and the same file for shaping.
struct Face { family: String, /* one weight, or the range an @font-face rule gives */ weight: (i32, i32), italic: bool, system: bool, /* from an @font-face rule */ declared: bool, tf: Typeface, shaper: Option<harfrust::font::Font> }
pub struct Fonts { faces: Vec<Face>, /* the @font-face files taken so far */ seen: usize }

/// Text shaped as Chromium's canvas does it: runs of glyphs, each in the font that has its letters, with their
/// places from the start of the text on the baseline; the advance of all of it; and the box of its ink.
pub struct Shaped { pub(super) runs: Vec<(Font, Vec<sk::GlyphId>, Vec<sk::Point>)>, pub(super) width: f32, pub(super) ink: Rect }

/// A font's lines, as `measureText` reports them and `textBaseline` uses them.
pub(super) struct Lines { pub(super) ascent: f32, pub(super) descent: f32, pub(super) em_ascent: f32, pub(super) em_descent: f32 }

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
    /// Whether `take_page_fonts` would take any.
    pub fn more(&self) -> bool { blitz_dom::util::PAGE_FONTS.lock().unwrap().len() > self.seen }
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
    pub(super) fn font(&self, css: &str) -> Option<(Font, usize, Option<String>)> {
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
    pub(super) fn shape(&self, st: &State, text: &str) -> Shaped {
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
pub(super) fn lines(font: &Font) -> Lines {
    let (_, m) = font.metrics();
    let (ascent, descent) = ((-m.ascent).round(), m.descent.round());
    let os2 = font.typeface().copy_table_data(u32::from_be_bytes(*b"OS/2"));
    let typo = os2.as_ref().map(|d| d.as_bytes()).filter(|b| b.len() >= 72).map(|b| (i16::from_be_bytes([b[68], b[69]]) as f32, -(i16::from_be_bytes([b[70], b[71]]) as f32)));
    let (a, d) = typo.filter(|t| t.0 + t.1 > 0.0).unwrap_or((ascent, descent));
    let em_ascent = if a + d > 0.0 { (a * font.size() / (a + d) * 64.0).round() / 64.0 } else { font.size() };
    Lines { ascent, descent, em_ascent, em_descent: font.size() - em_ascent }
}
