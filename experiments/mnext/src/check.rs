//! What mnext would draw differently from Chromium without anyone noticing. Every item found here ends the render
//! with an error instead (see `--allow`): a page that uses a float gets no video, not a video with the text in the
//! wrong place. The list comes from rendering one small page per feature in both engines.
use blitz_dom::{BaseDocument, NodeData};
use std::collections::{BTreeSet, HashMap};
use style::properties::{LonghandId, PropertyDeclarationId, PropertyId};

fn longhand(name: &str) -> Option<LonghandId> {
    match PropertyId::parse_enabled_for_all_content(name).ok()?.as_shorthand() { Err(PropertyDeclarationId::Longhand(l)) => Some(l), _ => None }
}

/// A computed value that is fine, and what to call the feature when it is anything else.
const RULES: &[(&str, &[&str], &str)] = &[
    ("column-count", &["auto"], "css: columns"),
    ("column-width", &["auto"], "css: columns"),
    ("writing-mode", &["horizontal-tb"], "css: writing-mode"),
    ("-webkit-line-clamp", &["none"], "css: line-clamp"),
    ("paint-order", &["normal"], "css: paint-order"),
    ("box-decoration-break", &["slice"], "css: box-decoration-break"),
    ("hyphens", &["manual", "none"], "css: hyphens"),
    // drawn as if they were not there, found by a page per row of Blitz's own status list
    ("contain", &["none", "layout", "paint", "layout paint", "content"], "css: contain: size or style"),
    ("content-visibility", &["visible", "auto"], "css: content-visibility"),
    ("overflow-clip-margin", &["0px"], "css: overflow-clip-margin"),
    ("font-variant-alternates", &["normal"], "css: font-variant-alternates"),
    ("font-size-adjust", &["none"], "css: font-size-adjust"),
    ("direction", &["ltr"], "css: direction: rtl"),
    ("unicode-bidi", &["normal", "isolate", "embed"], "css: unicode-bidi"),
    ("text-overflow", &["clip", "ellipsis"], "css: text-overflow with a string"),
    ("text-wrap-style", &["auto", "stable"], "css: text-wrap: balance or pretty"),
    ("text-justify", &["auto"], "css: text-justify"),
    ("list-style-image", &["none"], "css: list-style-image"),
    ("empty-cells", &["show"], "css: empty-cells"),
    ("border-image-source", &["none"], "css: border-image"),
    ("border-image-repeat", &["stretch"], "css: border-image-repeat"),
    ("border-image-outset", &["0"], "css: border-image-outset"),
    ("border-image-width", &["1"], "css: border-image-width"),
    ("list-style-type", &["disc", "circle", "square", "decimal", "none", "decimal-leading-zero", "lower-alpha", "upper-alpha", "lower-latin", "upper-latin", "lower-roman", "upper-roman", "lower-greek", "disclosure-open", "disclosure-closed"], "css: list-style-type"),
];
/// Elements Chromium draws with something of its own.
const ELEMENTS: &[(&str, &str)] = &[("iframe", "element: iframe"), ("object", "element: object"), ("embed", "element: embed"), ("input", "element: form control (input)"), ("select", "element: form control (select)"),
    ("textarea", "element: form control (textarea)"), ("progress", "element: form control (progress)"), ("meter", "element: form control (meter)"), ("marquee", "element: marquee"), ("q", "element: q (its quote marks)")];

/// CSS the parser rejected that changes nothing in a rendered frame, or that Chromium rejects as well.
fn harmless(decl: &str) -> bool {
    let name = decl.trim().split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    const NO_EFFECT: &[&str] = &["cursor", "pointer-events", "user-select", "-webkit-user-select", "touch-action", "scroll-behavior", "will-change", "-webkit-font-smoothing", "-moz-osx-font-smoothing",
        "text-rendering", "-webkit-tap-highlight-color", "appearance", "-webkit-appearance", "-webkit-overflow-scrolling", "-webkit-text-size-adjust", "text-size-adjust", "resize", "caret-color", "accent-color",
        "print-color-adjust", "-webkit-print-color-adjust", "color-adjust", "overflow-anchor", "-webkit-touch-callout", "-webkit-user-drag", "-webkit-user-modify", "-webkit-margin-end", "-webkit-margin-start", "-webkit-padding-end", "-webkit-padding-start", "zoom", "scrollbar-width", "scrollbar-color", "scrollbar-gutter", "overscroll-behavior", "contain", "content-visibility", "color-scheme", "font-display", "font-smooth", "speak", "orphans", "widows", "page-break-inside", "break-inside",
        "-webkit-backface-visibility", "backface-visibility", "-webkit-transform", "-webkit-transition", "-webkit-animation", "-webkit-box-sizing", "-webkit-border-radius", "-webkit-box-shadow", "-webkit-mask", "-webkit-mask-image", "-webkit-backdrop-filter", "-webkit-filter", "-webkit-clip-path"];
    name.starts_with("-moz-") || name.starts_with("-ms-") || name.starts_with("-o-") || name.starts_with("-khtml-") || name.starts_with("scroll-") || name.starts_with("overscroll-") || NO_EFFECT.contains(&name.as_str())
}
/// One line of Stylo's parse errors as something to tell the user, or None where it does not matter.
pub fn css_error(e: &str) -> Option<String> {
    let quoted = || e.split('\'').nth(1).unwrap_or("").trim().trim_end_matches(';').to_string();
    if e.starts_with("Unsupported property declaration") { let d = quoted(); return (!harmless(&d)).then(|| format!("css: not understood: {}", d.chars().take(80).collect::<String>())); }
    if e.starts_with("Unsupported @font-face descriptor") || e.starts_with("Unsupported @counter-style") || e.starts_with("Unsupported @font-feature-values") || e.starts_with("Unsupported @font-palette-values") { return None; }
    if e.starts_with("Invalid rule") || e.starts_with("Unsupported rule") || e.starts_with("Invalid selector") || e.contains("selector") {
        let d = quoted();
        // parts of form controls and scroll bars, and other engines' names: nothing a frame shows
        if ["::-webkit-", ":-webkit-", "::-moz-", ":-moz-", ":-ms-", "::-ms-", "@-moz-", "@-ms-", "@-o-", "@-webkit-keyframes", "::selection", ":focus", ":hover", ":active", "@page", "@media print", "@charset", "@namespace"].iter().any(|p| d.contains(p)) { return None; }
        return Some(format!("css: rule not understood: {}", d.chars().take(80).collect::<String>()));
    }
    if e.starts_with("Unsupported keyframe property declaration") || e.starts_with("Invalid keyframe") { return Some("css: animation (@keyframes)".into()); }
    if e.starts_with("Invalid media rule") || e.starts_with("Invalid @") || e.starts_with("Unsupported @") { return Some(format!("css: {}", e.chars().take(100).collect::<String>())); }
    Some(format!("css: {}", e.chars().take(100).collect::<String>()))
}

/// The fonts the page brought: the only ones both engines are sure to use the same way.
#[derive(Default)]
pub struct PageFonts { faces: Vec<(String, skia_safe::Typeface)>, seen: usize }
impl PageFonts {
    /// A font file, under the name in its @font-face rule or, with none, its own.
    pub fn add(&mut self, name: Option<&str>, bytes: &[u8]) {
        if let Some(t) = skia_safe::FontMgr::new().new_from_data(skia_safe::Data::new_copy(bytes), None) { self.faces.push((name.map(str::to_lowercase).unwrap_or_else(|| t.family_name().to_lowercase()), t)); }
    }
    /// Takes the font files the page's @font-face rules have brought since the last call.
    pub fn take(&mut self) {
        let fetched: Vec<(String, Vec<u8>)> = { let f = blitz_dom::util::PAGE_FONTS.lock().unwrap(); f[self.seen..].to_vec() };
        self.seen += fetched.len();
        for (name, bytes) in fetched { self.add(Some(&name), &bytes); }
    }
}

#[derive(Default)]
pub struct Checker { tline: Option<LonghandId>, owidth: Option<LonghandId>, rules: Vec<(LonghandId, &'static [&'static str], &'static str)>, display: Option<LonghandId>, family: Option<LonghandId>,
    pub found: BTreeSet<String>, text_ok: HashMap<(String, char), bool>, pub ms: f64 }
impl Checker {
    pub fn new() -> Self {
        Checker { rules: RULES.iter().filter_map(|(p, ok, m)| Some((longhand(p)?, *ok, *m))).collect(), tline: longhand("text-decoration-line"), owidth: longhand("outline-width"), display: longhand("display"), family: longhand("font-family"),
            ..Default::default() }
    }
    /// Looks at every element that is shown. A transition is compared with what the element had the last time.
    pub fn scan(&mut self, doc: &BaseDocument, fonts: &PageFonts) {
        let t = std::time::Instant::now();
        let mut stack = vec![doc.root_node().id];
        // per table with collapsed borders: the border of its cells, the borders of its other parts, and whether
        // a box has sides that differ or a cell differs from the others
        let mut tables: HashMap<blitz_dom::NodeId, (Option<String>, Vec<String>, bool)> = HashMap::new();
        while let Some(id) = stack.pop() {
            let Some(n) = doc.get_node(id) else { continue };
            match &n.data {
                NodeData::Element(el) => {
                    let Some(cv) = n.primary_styles() else { stack.extend(n.children.iter().copied()); continue };
                    let get = |l: LonghandId| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l));
                    let display = self.display.map(get).unwrap_or_default();
                    if display == "none" { continue; }
                    let tag = el.name.local.as_ref() as &str;
                    let whose = || match el.attr(blitz_dom::local_name!("id")) { Some(i) => format!("<{tag} id=\"{i}\">"), None => format!("<{tag}>") };
                    // Text in a positioned inline element is drawn over the positioned boxes of its block, which is
                    // where `z-index: auto` puts it. Any other z-index is an order that is not kept.
                    if display == "inline" && longhand("position").map(get).is_some_and(|v| v == "relative")
                        && longhand("z-index").map(get).is_some_and(|v| v != "auto") {
                        self.found.insert(format!("css: z-index on a positioned inline element ({})", whose()));
                    }
                    // Inside an <svg> the drawing is the SVG renderer's, which is handed the painting properties and
                    // nothing else of CSS: a transform has to be the `transform` attribute there.
                    if el.name.ns == blitz_dom::ns!(svg) && tag != "svg" {
                        for p in ["transform", "translate", "rotate", "scale", "filter", "mix-blend-mode", "clip-path", "mask-image"] {
                            // the `transform` attribute is in the computed style too: with the attribute there, only a
                            // `transform` in the element's own `style` is known to be CSS
                            if p == "transform" && el.attr(blitz_dom::local_name!("transform")).is_some()
                                && !el.attr(blitz_dom::local_name!("style")).is_some_and(|st| st.split(';').any(|d| d.trim_start().starts_with("transform:") || d.trim_start().starts_with("transform "))) { continue; }
                            if longhand(p).map(get).is_some_and(|v| v != "none" && v != "normal") { self.found.insert(format!("css: {p} set by CSS on an element inside <svg> (the attribute is drawn, the property is not)")); }
                        }
                    }
                    if display == "table-caption" { self.found.insert("css: a table caption".into()); }
                    // Collapsed borders are drawn as one grid in the border of the first cell: every cell has to have
                    // that border on its four sides, and the table, its rows and groups none or the same.
                    if display.contains("table") && longhand("border-collapse").map(get).is_some_and(|v| v == "collapse") {
                        let side = |s: &str| { let st = longhand(&format!("border-{s}-style")).map(get).unwrap_or_default(); if st == "none" || st == "hidden" { "none".to_string() } else { format!("{} {st} {}", longhand(&format!("border-{s}-width")).map(get).unwrap_or_default(), longhand(&format!("border-{s}-color")).map(get).unwrap_or_default()) } };
                        let sides = ["top", "right", "bottom", "left"].map(side);
                        let same = sides.iter().all(|x| *x == sides[0]);
                        let mut table = Some(id);
                        if !(display == "table" || display == "inline-table") {
                            table = n.parent;
                            while let Some(t) = table.and_then(|t| doc.get_node(t)) {
                                let d = t.primary_styles().map(|c| self.display.map(|l| c.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default()).unwrap_or_default();
                                if d == "table" || d == "inline-table" { break; }
                                table = t.parent;
                            }
                        }
                        let entry = tables.entry(table.unwrap_or(id)).or_insert((None, vec![], false));
                        if !same { entry.2 = true; }
                        if display == "table-cell" { if entry.0.as_ref().is_some_and(|c| *c != sides[0]) { entry.2 = true; } entry.0 = Some(sides[0].clone()); } else if sides[0] != "none" { entry.1.push(sides[0].clone()); }
                    }
                    if let Some((_, m)) = ELEMENTS.iter().find(|e| e.0 == tag) { self.found.insert(m.to_string()); }
                    for (l, ok, m) in &self.rules {
                        let v = get(*l);
                        // balancing changes nothing in one line, and inherits to boxes that hold no text
                        if m.ends_with("balance or pretty") && n.element_data().and_then(|e| e.inline_layout_data.as_ref()).is_none_or(|t| t.layout.lines().count() < 2) { continue; }
                        // a block's own direction is drawn; an inline element's is not
                        if m.ends_with("direction: rtl") && !display.starts_with("inline") { continue; }
                        if m.ends_with("counters") && v.split(' ').step_by(2).all(|name| name == "list-item" || name == "none") { continue; }
                        // inherited or without effect unless the element has the thing they style
                        if m.ends_with("list-style-type") && !display.contains("list-item") { continue; }
                        if m.ends_with("text-decoration-style") && self.tline.map(get).is_none_or(|l| l == "none") { continue; }
                        // paint-order is drawn for text; in SVG it is not looked at
                        if m.ends_with("paint-order") && !matches!(tag, "svg" | "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "tspan" | "use") { continue; }
                        // a gradient as the border's image is drawn; a picture is not
                        if m.ends_with("border-image") && v.contains("gradient(") { continue; }
                        if m.ends_with("outline-style") && self.owidth.map(get).is_none_or(|w| w == "0px") { continue; }
                        if !v.split(", ").all(|p| ok.contains(&p)) { self.found.insert(format!("{m} on {}", whose())); }
                    }
                    stack.extend(n.children.iter().copied());
                }
                NodeData::Text(t) => {
                    if t.content.trim().is_empty() { continue; }
                    let Some(cv) = n.parent.and_then(|p| doc.get_node(p)).and_then(|p| p.primary_styles()) else { continue };
                    let family = self.family.map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                    if n.parent.and_then(|p| doc.get_node(p)).and_then(|p| blitz_dom::util::leading_tabs(n, p)).is_some_and(|t| t.1) { self.found.insert("text: a tab after other text on its line, in text that keeps its white space".into()); }
                    let names: Vec<String> = family.split(',').map(|x| x.trim().trim_matches('"').trim_matches('\'').to_lowercase()).collect();
                    // the files of the families that are named, then the machine's fallbacks ("*")
                    let mut faces: Vec<&skia_safe::Typeface> = fonts.faces.iter().filter(|f| names.contains(&f.0)).map(|f| &f.1).collect();
                    if faces.is_empty() { self.found.insert(format!("font: no font file in the page for font-family {family}")); continue; }
                    faces.extend(fonts.faces.iter().filter(|f| f.0 == "*").map(|f| &f.1));
                    for c in t.content.chars().filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe0f}' | '\u{feff}')) {
                        let ok = *self.text_ok.entry((family.clone(), c)).or_insert_with(|| faces.iter().any(|f| f.unichar_to_glyph(c as i32) != 0));
                        if !ok { self.found.insert(format!("font: no glyph for {c} (U+{:04X}) in font-family {family}", c as u32)); }
                    }
                }
                _ => stack.extend(n.children.iter().copied()),
            }
        }
        if tables.values().any(|(cell, others, mixed)| *mixed || others.iter().any(|o| Some(o) != cell.as_ref())) {
            self.found.insert("css: a table with collapsed borders that are not the same on every cell".into());
        }
        self.ms += t.elapsed().as_secs_f64() * 1e3;
    }
}
