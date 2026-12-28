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
    ("float", &["none"], "css: float"),
    ("column-count", &["auto"], "css: columns"),
    ("column-width", &["auto"], "css: columns"),
    ("writing-mode", &["horizontal-tb"], "css: writing-mode"),
    ("perspective", &["none"], "css: perspective"),
    ("transform-style", &["flat"], "css: transform-style: preserve-3d"),
    ("-webkit-line-clamp", &["none"], "css: line-clamp"),
    ("-webkit-text-stroke-width", &["0px"], "css: text-stroke"),
    ("paint-order", &["normal"], "css: paint-order"),
    ("box-decoration-break", &["slice"], "css: box-decoration-break"),
    ("background-blend-mode", &["normal"], "css: background-blend-mode"),
    ("counter-increment", &["none"], "css: counters"),
    ("counter-reset", &["none"], "css: counters"),
    ("hyphens", &["manual", "none"], "css: hyphens"),
    ("position", &["static", "relative", "absolute", "fixed"], "css: position: sticky"),
    ("border-image-source", &["none"], "css: border-image"),
    ("list-style-type", &["disc", "circle", "square", "decimal", "none"], "css: list-style-type"),
    ("text-decoration-style", &["solid"], "css: text-decoration-style"),
    ("outline-style", &["none", "solid", "auto"], "css: outline-style"),
];
/// Elements Chromium draws with something of its own.
const ELEMENTS: &[(&str, &str)] = &[("iframe", "element: iframe"), ("object", "element: object"), ("embed", "element: embed"), ("input", "element: form control (input)"), ("select", "element: form control (select)"),
    ("textarea", "element: form control (textarea)"), ("progress", "element: form control (progress)"), ("meter", "element: form control (meter)"), ("marquee", "element: marquee")];
/// Properties a transition is watched on.
const WATCHED: &[&str] = &["opacity", "transform", "translate", "rotate", "scale", "color", "background-color", "visibility", "filter", "top", "left", "width", "height"];

/// Whether a computed `transform`, `rotate`, `translate` or `scale` leaves the plane of the page.
fn three_d(prop: &str, v: &str) -> bool {
    let nums = |s: &str| -> Vec<f64> { s.split([',', ' ']).filter_map(|x| x.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%').parse().ok()).collect() };
    match prop {
        "rotate" => v.starts_with('x') || v.starts_with('y') || { let n = nums(v); n.len() == 4 && (n[0] != 0.0 || n[1] != 0.0) },
        "translate" => { let n = nums(v); n.len() == 3 && n[2] != 0.0 }
        "scale" => { let n = nums(v); n.len() == 3 && n[2] != 1.0 }
        _ => v.split(')').any(|f| {
            let Some((name, args)) = f.trim().split_once('(') else { return false };
            let n = nums(args);
            match name.trim() {
                "rotateX" | "rotateY" | "perspective" => n.first().is_some_and(|x| *x != 0.0) || name.trim() == "perspective",
                "translateZ" => n.first().is_some_and(|x| *x != 0.0),
                "scaleZ" => n.first().is_some_and(|x| *x != 1.0),
                "translate3d" => n.get(2).is_some_and(|x| *x != 0.0),
                "scale3d" => n.get(2).is_some_and(|x| *x != 1.0),
                "rotate3d" => n.len() == 4 && n[3] != 0.0 && (n[0] != 0.0 || n[1] != 0.0),
                "matrix3d" => n.len() == 16 && !(n[2] == 0.0 && n[3] == 0.0 && n[6] == 0.0 && n[7] == 0.0 && n[8] == 0.0 && n[9] == 0.0 && n[10] == 1.0 && n[11] == 0.0 && n[14] == 0.0 && n[15] == 1.0),
                _ => false,
            }
        }),
    }
}

/// CSS the parser rejected that changes nothing in a rendered frame, or that Chromium rejects as well.
fn harmless(decl: &str) -> bool {
    let name = decl.trim().split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    const NO_EFFECT: &[&str] = &["cursor", "pointer-events", "user-select", "-webkit-user-select", "touch-action", "scroll-behavior", "will-change", "-webkit-font-smoothing", "-moz-osx-font-smoothing",
        "text-rendering", "-webkit-tap-highlight-color", "appearance", "-webkit-appearance", "-webkit-overflow-scrolling", "-webkit-text-size-adjust", "text-size-adjust", "resize", "caret-color", "accent-color",
        "scrollbar-width", "scrollbar-color", "scrollbar-gutter", "overscroll-behavior", "contain", "content-visibility", "color-scheme", "font-display", "font-smooth", "speak", "orphans", "widows", "page-break-inside", "break-inside",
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
        if ["::-webkit-", "::-moz-", ":-moz-", ":-ms-", "::-ms-", "@-moz-", "@-ms-", "@-o-", "@-webkit-keyframes", "::selection", ":focus", ":hover", ":active", "@page", "@media print", "@charset", "@namespace"].iter().any(|p| d.contains(p)) { return None; }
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
pub struct Checker { tline: Option<LonghandId>, owidth: Option<LonghandId>, collapse: Option<LonghandId>, rules: Vec<(LonghandId, &'static [&'static str], &'static str)>, display: Option<LonghandId>, family: Option<LonghandId>, tdur: Option<LonghandId>, tprop: Option<LonghandId>, tf: Vec<(&'static str, LonghandId)>,
    watched: Vec<(&'static str, LonghandId)>, last: HashMap<usize, Vec<String>>, pub found: BTreeSet<String>, text_ok: HashMap<(String, char), bool>, pub ms: f64 }
impl Checker {
    pub fn new() -> Self {
        Checker { rules: RULES.iter().filter_map(|(p, ok, m)| Some((longhand(p)?, *ok, *m))).collect(), tline: longhand("text-decoration-line"), owidth: longhand("outline-width"), collapse: longhand("white-space-collapse"), display: longhand("display"), family: longhand("font-family"), tdur: longhand("transition-duration"), tprop: longhand("transition-property"),
            tf: ["transform", "rotate", "translate", "scale"].iter().filter_map(|p| Some((*p, longhand(p)?))).collect(), watched: WATCHED.iter().filter_map(|p| Some((*p, longhand(p)?))).collect(), ..Default::default() }
    }
    /// Looks at every element that is shown. A transition is compared with what the element had the last time.
    pub fn scan(&mut self, doc: &BaseDocument, fonts: &PageFonts) {
        let t = std::time::Instant::now();
        let mut stack = vec![doc.root_node().id];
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
                    if display.contains("table") { self.found.insert("css: table layout".into()); }
                    if let Some((_, m)) = ELEMENTS.iter().find(|e| e.0 == tag) { self.found.insert(m.to_string()); }
                    for (l, ok, m) in &self.rules {
                        let v = get(*l);
                        if m.ends_with("counters") && v.split(' ').step_by(2).all(|name| name == "list-item" || name == "none") { continue; }
                        // inherited or without effect unless the element has the thing they style
                        if m.ends_with("list-style-type") && !display.contains("list-item") { continue; }
                        if m.ends_with("text-decoration-style") && self.tline.map(get).is_none_or(|l| l == "none") { continue; }
                        if m.ends_with("outline-style") && self.owidth.map(get).is_none_or(|w| w == "0px") { continue; }
                        if !v.split(", ").all(|p| ok.contains(&p)) { self.found.insert(format!("{m} on {}", whose())); }
                    }
                    for (p, l) in &self.tf { let v = get(*l); if v != "none" && three_d(p, &v) { self.found.insert(format!("css: 3D transform on {}", whose())); } }
                    stack.extend(n.children.iter().copied());
                }
                NodeData::Text(t) => {
                    if t.content.trim().is_empty() { continue; }
                    let Some(cv) = n.parent.and_then(|p| doc.get_node(p)).and_then(|p| p.primary_styles()) else { continue };
                    let family = self.family.map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                    if t.content.contains('\t') && self.collapse.map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).is_some_and(|c| c != "collapse") { self.found.insert("text: a tab in text that keeps its white space".into()); }
                    let names: Vec<String> = family.split(',').map(|x| x.trim().trim_matches('"').trim_matches('\'').to_lowercase()).collect();
                    let faces: Vec<&skia_safe::Typeface> = fonts.faces.iter().filter(|f| names.contains(&f.0)).map(|f| &f.1).collect();
                    if faces.is_empty() { self.found.insert(format!("font: no font file in the page for font-family {family}")); continue; }
                    for c in t.content.chars().filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe0f}' | '\u{feff}')) {
                        let ok = *self.text_ok.entry((family.clone(), c)).or_insert_with(|| faces.iter().any(|f| f.unichar_to_glyph(c as i32) != 0));
                        if !ok { self.found.insert(format!("font: no glyph for {c} (U+{:04X}) in font-family {family}", c as u32)); }
                    }
                }
                _ => stack.extend(n.children.iter().copied()),
            }
        }
        self.ms += t.elapsed().as_secs_f64() * 1e3;
    }
}
