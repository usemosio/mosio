//! What mnext would draw differently from Chromium without anyone noticing. Every item found here ends the render
//! with an error instead (see `--allow`): a page that uses a float gets no video, not a video with the text in the
//! wrong place. The list comes from rendering one small page per feature in both engines.
use blitz_dom::{BaseDocument, NodeData};
use rustc_hash::FxHashMap;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use style::properties::ComputedValues;
use style::servo_arc::Arc;
use style::properties::{LonghandId, PropertyDeclarationId, PropertyId};

fn longhand(name: &str) -> Option<LonghandId> {
    match PropertyId::parse_enabled_for_all_content(name).ok()?.as_shorthand() { Err(PropertyDeclarationId::Longhand(l)) => Some(l), _ => None }
}

/// A computed value that is fine, and what to call the feature when it is anything else.
const RULES: &[(&str, &[&str], &str)] = &[
    // Chromium moves the element along the path, also when only a script writes it
    ("column-count", &["auto"], "css: columns"),
    ("column-width", &["auto"], "css: columns"),
    ("paint-order", &["normal"], "css: paint-order"),
    // drawn as if they were not there, found by a page per row of Blitz's own status list
    ("contain", &["none", "layout", "paint", "layout paint", "content"], "css: contain: size or style"),
    ("content-visibility", &["visible", "auto"], "css: content-visibility"),
    ("overflow-clip-margin", &["0px"], "css: overflow-clip-margin"),
    ("font-variant-alternates", &["normal"], "css: font-variant-alternates"),
    ("font-size-adjust", &["none"], "css: font-size-adjust"),
    ("text-overflow", &["clip", "ellipsis"], "css: text-overflow with a string"),
    ("text-wrap-style", &["auto", "stable", "balance", "pretty"], "css: text-wrap"),
    ("text-justify", &["auto"], "css: text-justify"),
    ("list-style-image", &["none"], "css: list-style-image"),
    ("empty-cells", &["show"], "css: empty-cells"),
    ("list-style-type", &["disc", "circle", "square", "decimal", "none", "decimal-leading-zero", "lower-alpha", "upper-alpha", "lower-latin", "upper-latin", "lower-roman", "upper-roman", "lower-greek", "disclosure-open", "disclosure-closed"], "css: list-style-type"),
];
/// Elements Chromium draws with something of its own.
const ELEMENTS: &[(&str, &str)] = &[("iframe", "element: iframe"), ("object", "element: object"), ("embed", "element: embed"), ("input", "element: form control (input)"), ("select", "element: form control (select)"),
    ("textarea", "element: form control (textarea)"), ("marquee", "element: marquee")];

/// A `background` with a layer that gives a size (`/ cover`) with no position before it: not CSS, no browser takes it.
fn size_without_position(decl: &str) -> bool {
    let (mut depth, mut before, mut word) = (0, String::new(), String::new());
    for c in decl.split_once(':').map_or("", |d| d.1).chars() {
        match c {
            '(' => depth += 1,
            ')' => { depth -= 1; if depth == 0 && !["calc(", "min(", "max(", "clamp(", "var("].iter().any(|f| word.starts_with(f)) { word.clear(); word.push_str("url"); continue; } }
            '/' if depth == 0 => {
                let last = if word.is_empty() { &before } else { &word };
                return !(matches!(last.as_str(), "left" | "right" | "top" | "bottom" | "center") || last.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.')) || last.contains('('));
            }
            ' ' | ',' if depth == 0 => { if !word.is_empty() { before = std::mem::take(&mut word); } if c == ',' { before.clear(); } continue; }
            _ => {}
        }
        word.push(c);
    }
    false
}

/// CSS the parser rejected that changes nothing in a rendered frame, or that Chromium rejects as well.
fn harmless(decl: &str) -> bool {
    let name = decl.trim().split(':').next().unwrap_or("").trim().to_ascii_lowercase();
    const NO_EFFECT: &[&str] = &["cursor", "pointer-events", "user-select", "-webkit-user-select", "touch-action", "scroll-behavior", "will-change", "-webkit-font-smoothing", "-moz-osx-font-smoothing",
        "text-rendering", "hanging-punctuation", "-webkit-tap-highlight-color", "appearance", "-webkit-appearance", "-webkit-overflow-scrolling", "-webkit-text-size-adjust", "text-size-adjust", "resize", "caret-color", "accent-color",
        "print-color-adjust", "-webkit-print-color-adjust", "color-adjust", "overflow-anchor", "-webkit-touch-callout", "-webkit-user-drag", "-webkit-user-modify", "-webkit-margin-end", "-webkit-margin-start", "-webkit-padding-end", "-webkit-padding-start", "zoom", "scrollbar-width", "scrollbar-color", "scrollbar-gutter", "overscroll-behavior", "contain", "content-visibility", "color-scheme", "font-display", "font-smooth", "speak", "orphans", "widows", "page-break-inside", "break-inside",
        "-webkit-backface-visibility", "backface-visibility", "-webkit-transform", "-webkit-transition", "-webkit-animation", "-webkit-box-sizing", "-webkit-border-radius", "-webkit-box-shadow", "-webkit-mask", "-webkit-mask-image", "-webkit-backdrop-filter", "-webkit-filter", "-webkit-clip-path"];
    (name == "background" && size_without_position(decl)) || name.starts_with("-moz-") || name.starts_with("-ms-") || name.starts_with("-o-") || name.starts_with("-khtml-") || name.starts_with("scroll-") || name.starts_with("overscroll-") || NO_EFFECT.contains(&name.as_str())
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
        if let Some(t) = crate::fonts::manager().new_from_data(skia_safe::Data::new_copy(bytes), None) { self.faces.push((name.map(str::to_lowercase).unwrap_or_else(|| t.family_name().to_lowercase()), t)); }
    }
    /// Takes the font files the page's @font-face rules have brought since the last call.
    pub fn take(&mut self) {
        let fetched: Vec<blitz_dom::util::PageFont> = { let f = blitz_dom::util::PAGE_FONTS.lock().unwrap(); f[self.seen..].to_vec() };
        self.seen += fetched.len();
        for f in fetched { self.add(Some(&f.family), &f.bytes); }
    }
}

/// What of `subgrid` is not done: one inside another, line names in or around it, items aligned by their baselines,
/// subgridded rows next to more than one column of its own, and another `direction` than the parent's.
fn subgrid_beyond(doc: &BaseDocument, id: blitz_dom::NodeId) -> bool {
    let value = |id: blitz_dom::NodeId, p: &str| doc.get_node(id).and_then(|n| n.primary_styles()).zip(longhand(p))
        .map(|(c, l)| c.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
    let subgrid = |id, p| value(id, p).starts_with("subgrid");
    let Some(n) = doc.get_node(id) else { return false };
    let Some(parent) = n.parent.filter(|p| doc.get_node(*p).is_some_and(|p| p.primary_styles().is_some()) && value(*p, "display").contains("grid")) else { return false };
    let (columns, rows) = (subgrid(id, "grid-template-columns"), subgrid(id, "grid-template-rows"));
    if !(columns || rows) { return false; }
    let several = |p: &str| { let v = value(id, p); v != "none" && (v.contains(' ') || v.starts_with("repeat(")) };
    let named = |id, p: &str| value(id, p).split(' ').any(|w| !matches!(w, "auto" | "span") && w.starts_with(|c: char| c.is_alphabetic()));
    let lines = ["grid-row-start", "grid-row-end", "grid-column-start", "grid-column-end"];
    let baseline = |id| ["align-items", "align-self"].iter().any(|p| value(id, p).contains("baseline"));
    subgrid(parent, "grid-template-columns") || subgrid(parent, "grid-template-rows")
        || ["grid-template-columns", "grid-template-rows"].iter().any(|p| { let v = value(id, p); v.starts_with("subgrid") && v != "subgrid" })
        || rows && !columns && (several("grid-template-columns") || value(id, "grid-auto-flow").contains("column"))
        || baseline(id) || baseline(parent) || value(id, "direction") != value(parent, "direction")
        || n.children.iter().any(|c| lines.iter().any(|p| named(*c, p)) || baseline(*c))
}

/// Whether a vertical box is what is drawn of them: letters one under another (`text-orientation: upright`) in one
/// column that the box fits, of one font without measures for vertical text, with nothing else in the box.
fn upright_text(doc: &BaseDocument, n: &blitz_dom::Node, cv: &ComputedValues) -> bool {
    let words = n.text_content();
    if words.trim().is_empty() && n.children.is_empty() { return true; }
    let Some((width, _)) = n.element_data().and_then(|e| e.inline_layout_data.as_ref()).and_then(|l| l.upright) else { return false };
    let l = n.final_layout();
    let value = |p: &str| longhand(p).map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
    n.children.iter().all(|c| doc.get_node(*c).is_some_and(|c| matches!(c.data, blitz_dom::NodeData::Text(_) | blitz_dom::NodeData::Comment { .. })))
        && n.before().is_none() && n.after().is_none()
        && !value("display").starts_with("inline")
        && (l.size.width - l.padding.left - l.padding.right - l.border.left - l.border.right - width).abs() <= 1.0
        // what turns with the text, joins its letters or stands beside them
        && words.chars().all(|c| c == ' ' || c.is_alphanumeric() && (c as u32) < 0x250 || c.is_ascii_punctuation() || c == '\u{b7}')
        && (!words.trim().contains(' ') || value("text-wrap-mode") == "nowrap") && value("white-space-collapse") == "collapse"
        && value("text-decoration-line") == "none" && value("text-overflow") == "clip" && value("text-indent") == "0px" && value("direction") == "ltr"
        && matches!(value("text-align").as_str(), "start" | "left") && value("text-emphasis-style") != "filled" && matches!(value("word-spacing").as_str(), "0px" | "normal")
}

/// Whether the lines of a vertical box are drawn: turned a quarter, letters of scripts that lie down in such a line,
/// all of one size, in one column where the columns go from left to right.
fn turned_text(doc: &BaseDocument, n: &blitz_dom::Node, cv: &ComputedValues) -> bool {
    let value = |cv: &ComputedValues, p: &str| longhand(p).map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
    if value(cv, "display").contains("table") || n.element_data().is_some_and(|e| e.list_item_data.is_some()) { return false; }
    let Some(lines) = n.element_data().and_then(|e| e.inline_layout_data.as_ref()) else { return true };
    if value(cv, "writing-mode") != "vertical-rl" && lines.layout.len() > 1 { return false; }
    // (the letters that stand upright among them)
    let lies = |c: char| (c as u32) < 0x1100 && !matches!(c, '§' | '©' | '®' | '±' | '¼'..='¾' | '×' | '÷') && !('\u{590}'..='\u{8ff}').contains(&c)
        || matches!(c, '\u{2000}'..='\u{200d}' | '\u{2010}'..='\u{2015}' | '\u{2018}'..='\u{201f}' | '•' | '…' | '€' | '→' | '←' | '\u{2060}' | '\u{fffc}');
    if !lines.text.chars().all(lies) || value(cv, "direction") != "ltr" { return false; }
    let size = cv.get_font().font_size.computed_size().px();
    fn all<'a>(doc: &'a BaseDocument, n: &'a blitz_dom::Node, good: &dyn Fn(&blitz_dom::Node, &ComputedValues) -> Option<bool>) -> bool {
        n.children.iter().filter_map(|c| doc.get_node(*c)).all(|c| {
            let Some(cv) = c.primary_styles() else { return true };
            if !c.is_element() || c.is_out_of_flow() { return true; }
            good(c, &cv).unwrap_or_else(|| all(doc, c, good))
        })
    }
    value(cv, "text-decoration-line") == "none" && n.before().is_none() && n.after().is_none() && all(doc, n, &|c, cv| {
        let display = value(cv, "display");
        let same = (cv.get_font().font_size.computed_size().px() - size).abs() < 0.01 && value(cv, "alignment-baseline") == "baseline" && matches!(value(cv, "baseline-shift").as_str(), "0px" | "0%" | "baseline") && value(cv, "text-decoration-line") == "none";
        if display == "none" || display == "contents" { return None; }
        if !display.starts_with("inline") { return Some(true); }
        // (a box in the line that is as high as its text stands as the text does)
        if !same || matches!(c.element_data().map(|e| &*e.name.local), Some("img" | "svg" | "canvas" | "video" | "input" | "button")) { return Some(false); }
        if display == "inline" { None } else { Some(display == "inline-block" && c.flags.is_inline_root() && ["left", "right"].iter().all(|s| value(cv, &format!("padding-{s}")) == "0px" && value(cv, &format!("margin-{s}")) == "0px" && value(cv, &format!("border-{s}-width")) == "0px")) }
    })
}

/// Whether `will-change` names something that moves the box (`translate`, `rotate` and `scale` count as `transform`).
fn moves(cv: &ComputedValues) -> bool { cv.get_box().will_change.bits.contains(style::values::specified::box_::WillChangeBits::TRANSFORM) }

/// Whether nothing hangs on the element that is looked at with it: a `::before` or `::after`, the style of another
/// pseudo-element, a list marker.
fn plain(n: &blitz_dom::Node, el: &blitz_dom::node::ElementData) -> bool {
    el.list_item_data.is_none() && n.before().is_none() && n.after().is_none() && n.try_stylo_element_data().and_then(|d| d.get()).is_none_or(|d| d.styles.pseudos.is_empty())
}

#[derive(Default)]
pub struct Checker { tline: Option<LonghandId>, owidth: Option<LonghandId>, rules: Vec<(LonghandId, &'static [&'static str], &'static str)>, display: Option<LonghandId>, family: Option<LonghandId>,
    pub found: BTreeSet<String>, text_ok: HashMap<(String, char), bool>, pub ms: f64,
    /// the raster scale of each `will-change: transform` layer that was drawn the last time
    drawn_at: HashMap<blitz_dom::NodeId, (f64, f64)>,
    /// whether the last scan met a box with `will-change: transform`: without one there is no layer to look for
    hinted: bool,
    /// What the last scans learnt about each element and text, good for as long as its computed values are the same
    /// ones (an element the style engine does not restyle keeps them, and they never change in place).
    styled: FxHashMap<blitz_dom::NodeId, Styled>, texts: FxHashMap<blitz_dom::NodeId, Text>, sheets: HashMap<String, Rc<Sheet>>, scans: u32,
    /// what the page's <style> elements hold, in their order, as of the last whole scan
    on_page: Vec<Rc<Sheet>>,
    /// the next scan looks at everything again (see `moved`)
    whole: bool,
    /// a checker that looks at everything in every scan, for tests/quick.sh
    #[cfg(feature = "check-both")] both: Option<Box<Checker>>, #[cfg(feature = "check-both")] looked: u32 }

/// What an element's computed values alone say: which of the other checks it needs, and whether the checks that
/// read nothing else found nothing (`clean`), so they need not be made again.
#[derive(Clone)]
struct Styled { cv: Arc<ComputedValues>, at: u32, clean: bool,
    /// No check at all found anything, and nothing but its computed values, its own attributes
    /// can change that: such an element is passed over until one of these does.
    quiet: bool,
    subgrid: bool, display: Rc<str>, will_change: bool, hyphens: bool, offset: Option<Rc<str>>, svg_css: bool, non_scaling: bool, clip_url: Option<Rc<str>>, line_clamp: bool, url_filter: bool, vertical: bool }
/// A text that had all its glyphs, in this style, with this many font files in the page.
struct Text { cv: Arc<ComputedValues>, at: u32, faces: usize, text: String }
/// What a <style> sheet's text holds: a container style query, and the selectors that hide content.
struct Sheet { style_query: bool, hidden: Vec<String> }
impl Checker {
    pub fn new() -> Self {
        Checker { rules: RULES.iter().filter_map(|(p, ok, m)| Some((longhand(p)?, *ok, *m))).collect(), tline: longhand("text-decoration-line"), owidth: longhand("outline-width"), display: longhand("display"), family: longhand("font-family"), whole: true,
            ..Default::default() }
    }
    /// Which `will-change: transform` layers are drawn now, and at what scale each was rasterized: the one it had when
    /// it was first drawn, at least 1:1. Chromium keeps it for as long as the layer is drawn, whatever its transform
    /// does, and makes a new one after `display: none`, `visibility: hidden` or `opacity: 0`.
    /// Every frame of the page has to go through here (one that is only passed over has no scan before it).
    pub fn layers(&mut self, doc: &mut BaseDocument) {
        let (mut now, mut layers) = (HashMap::new(), HashMap::new());
        if let Some(root) = doc.try_root_element() { self.layer(doc, root.id, [1.0, 0.0, 0.0, 1.0], false, &mut now, &mut layers); }
        self.drawn_at = now;
        doc.raster_layers = layers;
    }
    /// The same right after a `scan`, which has seen whether there is any such layer.
    pub fn scanned_layers(&mut self, doc: &mut BaseDocument) {
        if self.hinted { return self.layers(doc); }
        self.drawn_at.clear();
        doc.raster_layers.clear();
    }
    /// Returns whether something in here cannot be drawn into a picture of its own.
    fn layer(&mut self, doc: &BaseDocument, id: blitz_dom::NodeId, parent: [f64; 4], hinted: bool, now: &mut HashMap<blitz_dom::NodeId, (f64, f64)>, layers: &mut HashMap<blitz_dom::NodeId, (f64, f64)>) -> bool {
        use style::values::specified::box_::WillChangeBits as W;
        let Some(n) = doc.get_node(id) else { return false };
        if n.element_data().is_none() { return false; }
        let Some(cv) = n.primary_styles() else { return false };
        if cv.get_box().display.is_none() { return false; }
        let will = cv.get_box().will_change.bits;
        let effects = cv.get_effects();
        if effects.opacity == 0.0 && !will.contains(W::OPACITY) { return false; }
        // the linear part of the transform to the screen (a move changes no scale)
        let [a, b, c, d, ..] = n.transform().as_ref().map_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], |t| t.as_coeffs());
        let at = [parent[0] * a + parent[2] * b, parent[1] * a + parent[3] * b, parent[0] * c + parent[2] * d, parent[1] * c + parent[3] * d];
        if (at[0] * at[3] - at[1] * at[2]).abs() < 1e-12 { return false; }
        let ops = &cv.get_box().transform.0;
        // a box that Chromium composites on its own gets its own picture, at the scale of the moment it starts
        let own = will.contains(W::TRANSFORM) || hinted && (will.intersects(W::OPACITY) || ops.iter().any(|o| style::values::generics::transform::ToMatrix::is_3d(o)));
        let mut bad = !effects.backdrop_filter.0.is_empty()
            || ops.iter().any(|o| { use style::values::generics::transform::TransformOperation as T; matches!(o, T::RotateX(..) | T::RotateY(..) | T::Rotate3D(..) | T::Matrix3D(..) | T::Perspective(..)) });
        let inside = hinted || will.contains(W::TRANSFORM);
        for c in n.before().iter().chain(&n.children).chain(n.after().iter()) {
            bad |= self.layer(doc, *c, at, inside, now, layers);
        }
        if own && cv.get_inherited_box().visibility == style::computed_values::visibility::T::Visible {
            let (sx, sy) = (at[0].hypot(at[1]), at[2].hypot(at[3]));
            let r = *self.drawn_at.get(&id).unwrap_or(&(sx.max(1.0), sy.max(1.0)));
            now.insert(id, r);
            if !bad { layers.insert(id, r); }
            else if sx > 1.5 * r.0 || sy > 1.5 * r.1 {
                let what = n.element_data().map(|e| e.name.local.to_string()).unwrap_or_default();
                self.found.insert(format!("css: will-change: transform with a backdrop-filter or 3D transform in it, scaled up after it was first drawn (<{what}>)"));
            }
        }
        bad
    }
    /// An attribute of this element was set or taken away. (What that changes in the style of any element shows in the
    /// computed values, and an element whose findings hang on the attributes of another one is never `quiet`.)
    pub fn attribute(&mut self, id: blitz_dom::NodeId) { if let Some(k) = self.styled.get_mut(&id) { k.quiet = false; } }
    /// An element came, went or moved, or the text of a <style> is another: the next scan looks at everything.
    pub fn moved(&mut self) { self.whole = true; }
    /// Looks at the elements that are shown: at all of them the first time and after `moved`, else at those that can
    /// give another answer than the last time. The findings are those of a look at all of them.
    pub fn scan(&mut self, doc: &BaseDocument, fonts: &PageFonts) {
        let t = std::time::Instant::now();
        let earlier = std::mem::take(&mut self.found);
        self.look(doc, fonts);
        self.ms += t.elapsed().as_secs_f64() * 1e3;
        #[cfg(feature = "check-both")] self.compare(doc, fonts);
        self.found.extend(earlier);
    }
    /// The same scan by a checker that passes nothing over. A difference stops the render, whatever is allowed.
    #[cfg(feature = "check-both")]
    fn compare(&mut self, doc: &BaseDocument, fonts: &PageFonts) {
        let both = self.both.get_or_insert_with(|| Box::new(Checker::new()));
        both.found.clear();
        both.whole = true;
        both.look(doc, fonts);
        if (&both.found, both.hinted) != (&self.found, self.hinted) {
            eprintln!("mnext: scan {}: the scans differ: whole {:?} {}, quick {:?} {}", self.scans, both.found, both.hinted, self.found, self.hinted);
            std::process::exit(9);
        }
        eprintln!("mnext: scan {}: the same {} findings, {} of {} elements looked at", self.scans, self.found.len(), self.looked, both.looked);
    }
    fn look(&mut self, doc: &BaseDocument, fonts: &PageFonts) {
        self.scans += 1;
        let scans = self.scans;
        self.hinted = false;
        let whole = std::mem::take(&mut self.whole);
        #[cfg(feature = "check-both")] { self.looked = 0; }
        // how many elements and texts there are to remember
        let (mut elements, mut texts) = (0, 0);
        let mut stack = vec![doc.root_node().id];
        while let Some(id) = stack.pop() {
            let Some(n) = doc.get_node(id) else { continue };
            match &n.data {
                NodeData::Element(el) => {
                    let hides = |css: &str| css.contains("content-visibility") && css.split_whitespace().collect::<String>().contains("content-visibility:hidden");
                    let Some(cv) = n.primary_styles() else { self.styled.remove(&id); stack.extend(n.children.iter().copied()); continue };
                    let cv: &Arc<ComputedValues> = &cv;
                    elements += 1;
                    if !whole {
                        if let Some(k) = self.styled.get_mut(&id).filter(|k| k.quiet && Arc::ptr_eq(&k.cv, cv) && plain(n, el)) {
                            k.at = scans;
                            self.hinted |= k.will_change;
                            if &*k.display != "none" { stack.extend(n.children.iter().copied()); }
                            continue;
                        }
                    }
                    #[cfg(feature = "check-both")] { self.looked += 1; }
                    let get = |l: LonghandId| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l));
                    let known = self.styled.get_mut(&id).filter(|k| Arc::ptr_eq(&k.cv, cv)).map(|k| { k.at = scans; k.clone() });
                    let mut now = known.unwrap_or_else(|| {
                        let tag = el.name.local.as_ref() as &str;
                        let value = |p: &str| longhand(p).map(get).unwrap_or_default();
                        let display: Rc<str> = self.display.map(get).unwrap_or_default().into();
                        Styled { cv: cv.clone(), at: scans, clean: false, quiet: false,
                            subgrid: display.contains("grid") && ["grid-template-columns", "grid-template-rows"].iter().any(|p| value(p).starts_with("subgrid")),
                            display,
                            will_change: moves(cv),
                            vertical: cv.writing_mode.is_vertical(),
                            // a language Chromium has a dictionary for and this has not, and lines that are not filled one after another
                            hyphens: value("hyphens") == "auto" && match blitz_dom::hyphens_auto(&cv.get_font()._x_lang.0) {
                                Err(()) => true,
                                Ok(known) => known && (value("text-wrap-style") == "balance" || value("text-wrap-style") == "pretty" || value("direction") == "rtl"),
                            },
                            offset: longhand("offset-path").map(get).filter(|v| v != "none").map(Rc::from),
                            svg_css: el.name.ns == blitz_dom::ns!(svg) && tag != "svg" && ["transform", "translate", "rotate", "scale", "filter", "mix-blend-mode", "clip-path", "mask-image"].iter()
                                .any(|p| longhand(p).map(get).is_some_and(|v| v != "none" && v != "normal")),
                            non_scaling: el.name.ns == blitz_dom::ns!(svg) && value("vector-effect") == "non-scaling-stroke",
                            clip_url: if el.name.ns == blitz_dom::ns!(svg) { None } else { value("clip-path").split_once("url(").and_then(|c| c.1.split_once('#')).map(|c| c.1.split(['"', ')']).next().unwrap_or("").into()) },
                            line_clamp: longhand("line-clamp").map(get).is_some_and(|v| v != "none"),
                            url_filter: (el.name.ns != blitz_dom::ns!(svg) || tag == "svg") && ["filter", "backdrop-filter"].iter().any(|p| value(p).contains("url(")),
                        }
                    });
                    let display: &str = &now.display.clone();
                    if display == "none" { now.quiet = true; self.styled.insert(id, now); continue; }
                    // what this element alone gives, to know whether it gives anything
                    let others = std::mem::take(&mut self.found);
                    // the checks that read nothing but the computed values (and the element's name): made again only
                    // when those are others, or when they found something the last time
                    let mut style_found: Vec<String> = vec![];
                    // (an inline element with an effect is judged by how it was laid out, which its computed values do not tell)
                    let mut laid_out = false;
                    let tag = el.name.local.as_ref() as &str;
                    // the HyperFrames runtime redraws such a video or picture through a shader of its own
                    if el.attrs().iter().any(|a| &*a.name.local == "data-color-grading") {
                        self.found.insert(format!("data-color-grading on <{tag}> (the picture is not graded)"));
                    }
                    let whose = || match el.attr(blitz_dom::local_name!("id")) { Some(i) => format!("<{tag} id=\"{i}\">"), None => format!("<{tag}>") };
                    // what is in a layer Chromium made for `will-change: transform` is looked at in `layers`
                    self.hinted |= now.will_change || n.before().iter().chain(n.after().iter()).any(|p| doc.get_node(*p).and_then(|p| p.primary_styles()).is_some_and(|c| moves(&c)));
                    // `offset-path` moves a box in the plane along a path, a basic shape or a ray; not the other kinds of it
                    if now.offset.as_deref().is_some_and(|v| (v.contains("contain") || v.contains("shape(")
                            || ["content-box", "padding-box", "fill-box", "stroke-box", "view-box"].iter().any(|b| v.contains(b))
                            || v == "border-box" && n.layout_parent.get().and_then(|p| doc.get_node(p)).is_some_and(|p| p.primary_styles().is_some_and(|s| {
                                let b = s.get_border(); b.border_top_left_radius.0.width.0.to_length().is_none_or(|l| l.px() != 0.0) }))
                            || longhand("transform").map(get).is_some_and(|t| t.contains("3d(") || t.contains("rotateX") || t.contains("rotateY") || t.contains("perspective")))) {
                        self.found.insert(format!("css: offset-path with another box than border-box, round corners of it, `contain`, shape() or a 3D transform on {}", whose()));
                    }
                    // Chromium rasterizes a filtered drawing that is turned in 3D at a size of its own choosing, often far
                    // under the size it is shown at (thin lines come out as smears there, sharp here)
                    if el.name.ns == blitz_dom::ns!(svg) && tag != "svg" && el.attr(blitz_dom::local_name!("filter")).is_some_and(|v| v.starts_with("url("))
                        && std::iter::successors(Some(n), |n| n.parent.and_then(|p| doc.get_node(p))).any(|a| a.primary_styles().is_some_and(|s| {
                            let t = s.computed_value_to_string(PropertyDeclarationId::Longhand(LonghandId::Transform));
                            ["rotateX(", "rotateY(", "rotate3d(", "matrix3d("].iter().any(|f| t.contains(f)) })) {
                        self.found.insert("svg: a filter in a drawing turned in 3D".into());
                    }
                    // Inside an <svg> the drawing is the SVG renderer's. It is handed the painting properties, a 2D
                    // transform, and `clip-path` and `mask` that name an element; nothing else of CSS. It reads a `filter`
                    // attribute or a `filter` in the element's own `style` itself.
                    if now.svg_css {
                        for p in ["transform", "translate", "rotate", "scale", "filter", "mix-blend-mode", "clip-path", "mask-image"] {
                            let Some(v) = longhand(p).map(get).filter(|v| v != "none" && v != "normal") else { continue };
                            let own_filter = || el.attr(blitz_dom::local_name!("style")).is_some_and(|s| s.split(';').any(|d| d.split_once(':').is_some_and(|d| d.0.trim() == "filter")))
                                || el.attrs().iter().find(|a| &*a.name.local == "filter").and_then(|a| a.value.split_once('#')).is_some_and(|a| v.contains(&format!("#{}", a.1.trim_end_matches([')', '"', '\'', ' ']))));
                            let drawn = match p {
                                "filter" => own_filter() || v.starts_with("url(") && v.matches('(').count() == 1 && v.ends_with(')'),
                                "transform" => !["3d(", "rotateX", "rotateY", "perspective"].iter().any(|f| v.contains(f)) || v.starts_with("translate3d(") && v.ends_with(", 0px)"),
                                "translate" => v.split(' ').nth(2).is_none(),
                                "rotate" => !v.contains(' '),
                                "scale" => v.split(' ').nth(2).is_none(),
                                "clip-path" => v.starts_with("url(") && !v.contains(", ") || v.starts_with("inset(") && !v.contains("round") && !v.contains("calc("),
                                "mask-image" => v.starts_with("url(") && !v.contains(", "),
                                "mix-blend-mode" => true,
                                _ => false,
                            };
                            if !drawn { self.found.insert(format!("css: {p} set by CSS on an element inside <svg> (not drawn)")); }
                        }
                    }
                    // `<foreignObject>` is HTML in a drawing, and the SVG renderer draws none of it
                    if tag == "foreignObject" && n.children.iter().any(|c| doc.get_node(*c).is_some_and(|c| match &c.data { NodeData::Element(_) => true, NodeData::Text(t) => !t.content.trim().is_empty(), _ => false })) {
                        self.found.insert("svg: <foreignObject> (what is in it is not drawn)".into());
                    }
                    // the SVG renderer does not put a light where `primitiveUnits="objectBoundingBox"` says
                    if matches!(tag, "fePointLight" | "feSpotLight") && n.parent.and_then(|p| doc.get_node(p)).and_then(|p| p.parent).and_then(|f| doc.get_node(f)).and_then(|f| f.data.downcast_element())
                        .is_some_and(|f| f.attrs().iter().any(|a| &*a.name.local == "primitiveUnits" && a.value == "objectBoundingBox")) {
                        self.found.insert("svg: a light in a filter with primitiveUnits=objectBoundingBox".into());
                    }
                    // the SVG renderer cuts an arc into curves and puts a middle marker between them, and places the
                    // markers of a path of several pieces elsewhere than Chromium does
                    if el.name.ns == blitz_dom::ns!(svg) && tag == "path" {
                        let attr = |a: &str| el.attrs().iter().find(|x| &*x.name.local == a).map(|x| x.value.to_string()).unwrap_or_default();
                        let (mid, ends) = (attr("marker-mid"), attr("marker-start") + &attr("marker-end"));
                        let d = attr("d");
                        let pieces = d.matches(['M', 'm']).count() > 1 || d.split(['Z', 'z']).skip(1).any(|r| !r.trim().is_empty());
                        if mid.starts_with("url(") && d.contains(['A', 'a']) || (mid + &ends).contains("url(") && pieces {
                            self.found.insert("svg: markers on a path with an arc or several pieces".into());
                        }
                    }
                    // A stroke that keeps its width is made thinner by how much the drawing is scaled, which is not
                    // worked out where a group is stretched one way, skewed or has a viewport of its own (the groups
                    // around it are not in its own style, so this is asked every time)
                    if now.non_scaling && n.svg_drawn_scale().is_none() && !n.non_scaling_marked() {
                        self.found.insert("svg: non-scaling-stroke under a scaled element".into());
                    }
                    // the SVG renderer has no custom properties: `var()` in an attribute, or anywhere in what a `<use>`
                    // copies from a hidden sprite, is read by Chromium and not by it
                    if el.name.ns == blitz_dom::ns!(svg) {
                        // (on an element of the drawing itself the computed value is written for a paint or a font)
                        let mut found = el.attrs().iter().any(|a| &*a.name.local != "style" && !a.name.local.starts_with("data-") && a.value.contains("var(")
                            && !blitz_dom::node::SVG_VAR_ATTRS.contains(&&*a.name.local));
                        if tag == "use" {
                            // (it gets a copy of its own where it hands over other values than those where that is defined)
                            found |= matches!(doc.svg_use(n.id), blitz_dom::node::SvgUse::Unread);
                        }
                        if found { self.found.insert(format!("svg: var() where the SVG renderer reads it, on {}", whose())); }
                    }
                    if let Some(id) = now.clip_url.as_deref() {
                        if let Err(why) = blitz_paint::url_clip_path(doc, id, 1.0, 1.0) { self.found.insert(format!("css: clip-path: url(#{id}) with {why}, on {}", whose())); }
                    }
                    // `filter: url(#id)` on a CSS box: its `<filter>` may change without the element's style (asked every time)
                    if now.url_filter {
                        let l = n.final_layout().size;
                        let inline = display == "inline" && !matches!(tag, "img" | "svg" | "video" | "canvas");
                        let backdrop = cv.get_effects().backdrop_filter.0.iter().any(|f| matches!(f, style::values::generics::effects::Filter::Url(_)));
                        let why = if backdrop { Some("as a backdrop-filter") } else if inline { Some("on inline text") } else {
                            blitz_paint::convert_element_filters(doc, &cv.get_effects().filter.0, kurbo::Rect::new(0.0, 0.0, l.width as f64, l.height as f64), &blitz_dom::CopyStyleGetters::clone_color(&**cv), 1.0).err() };
                        if let Some(why) = why { self.found.insert(format!("css: filter: url() {why} ({})", whose())); }
                    }
                    if let Some((_, m)) = ELEMENTS.iter().find(|e| e.0 == tag) { self.found.insert(m.to_string()); }
                    // `content` of a `::marker` is drawn where it is text
                    if let Some(m) = el.list_item_data.as_deref().and_then(|i| i.style.as_deref()) {
                        let content = longhand("content").map(|l| m.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                        if content.contains("url(") || content.contains("gradient(") { self.found.insert(format!("css: a picture as the content of ::marker ({})", whose())); }
                    }
                    // Chromium sets a `<legend>` into its fieldset's top border and stacks `<rt>` over its ruby base
                    if el.name.ns == blitz_dom::ns!(html) && matches!(&*el.name.local, "legend" | "rt") {
                        self.found.insert(format!("css: a fieldset's <legend> or ruby annotations ({})", whose()));
                    }
                    // `subgrid` is laid out in the plain cases (see `taffy::compute::grid::subgrid`)
                    if now.subgrid && subgrid_beyond(doc, id) {
                        self.found.insert(format!("css: a subgrid inside a subgrid, with line names, baseline alignment or columns of its own ({})", whose()));
                    }
                    // `::first-letter` is not drawn: only a rule that changes what the letter looks like is refused
                    for (pseudo, name) in [(style::selector_parser::PseudoElement::FirstLetter, "::first-letter"), (style::selector_parser::PseudoElement::FirstLine, "::first-line")] {
                    if let Some(letter) = n.try_stylo_element_data().and_then(|d| d.get()).and_then(|d| d.styles.pseudos.get(&pseudo).cloned()) {
                        let of = |c: &style::properties::ComputedValues, p: &str| longhand(p).map(|l| c.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                        let text = ["color", "font-size", "font-weight", "font-style", "font-family", "text-transform", "letter-spacing", "line-height"];
                        let boxed = [("float", "none"), ("padding-left", "0px"), ("padding-right", "0px"), ("margin-left", "0px"), ("margin-right", "0px"), ("background-color", "rgba(0, 0, 0, 0)"), ("background-image", "none")];
                        // drawn (see `first_letter` in blitz-dom) where the letter is in the block's own text and no `::before` is in the way
                        let made = pseudo == style::selector_parser::PseudoElement::FirstLetter && el.first_letter.is_some();
                        if !made && n.text_content().chars().any(|c| !c.is_whitespace()) && (text.iter().any(|p| of(&letter, p) != of(&cv, p)) || boxed.iter().any(|(p, initial)| of(&letter, p) != *initial && !of(&letter, p).is_empty())) {
                            self.found.insert(format!("css: {name} on {}", whose()));
                        }
                    }
                    }
                    // `content-visibility: hidden` leaves the contents out in Chromium and is not done here. The style
                    // engine does not know the property, so the text of the page's own style is read for it.
                    if el.attr(blitz_dom::local_name!("style")).is_some_and(|s| s.split(';').any(|d| d.trim_start().starts_with("line-clamp"))) { self.found.insert(format!("css: line-clamp ({})", whose())); }
                    if el.attr(blitz_dom::local_name!("style")).is_some_and(hides) { self.found.insert(format!("css: content-visibility: hidden ({})", whose())); }
                    // Chromium puts a picture given in `content` into the box; only strings and counters are written here
                    if let Some(content) = longhand("content") {
                        let data = n.try_stylo_element_data().and_then(|s| s.get());
                        let pseudos = data.as_ref().into_iter().flat_map(|d| d.styles.pseudos.as_array()[..2].iter().flatten());
                        for style in (!now.clean).then_some(&**cv).into_iter().chain(pseudos.map(|p| &**p)) {
                            let v = style.computed_value_to_string(PropertyDeclarationId::Longhand(content));
                            if v.starts_with("url(") || v.contains("-gradient(") {
                                self.found.insert(format!("css: an image in `content` ({})", whose()));
                            }
                        }
                    }
                    // a box in the line (a picture, an inline block) is cut off whole where it is in the ellipsis' way
                    if now.line_clamp {
                        let atomic = |c: &blitz_dom::NodeId| doc.get_node(*c).is_some_and(|c| c.element_data().is_some_and(|e| matches!(&*e.name.local, "img" | "svg" | "video" | "canvas")
                            || c.primary_styles().zip(longhand("display")).is_some_and(|(s, l)| s.computed_value_to_string(PropertyDeclarationId::Longhand(l)).starts_with("inline-"))));
                        if n.children.iter().any(atomic) {
                            self.found.insert(format!("css: line-clamp around a box in the line ({})", whose()));
                        }
                    }
                    if now.vertical && !(if cv.writing_mode.is_upright() { upright_text(doc, n, cv) } else { turned_text(doc, n, cv) }) { self.found.insert(format!("css: writing-mode with text of several sizes, upright or underlined letters, or a table, on {}", whose())); }
                    // What is beside the rows and cells of a table gets a cell of its own there, which is not done; nor is the
                    // table round cells that stand next to each other in a block
                    let (inside, loose) = match display {
                        "table" | "inline-table" => (&["table-row-group", "table-header-group", "table-footer-group", "table-row", "table-cell", "table-caption", "table-column", "table-column-group"][..], false),
                        "table-row-group" | "table-header-group" | "table-footer-group" => (&["table-row", "table-cell"][..], true),
                        "table-row" => (&["table-cell"][..], true),
                        _ => (&[][..], false),
                    };
                    if !inside.is_empty() {
                        let (mut parts, mut others) = (false, loose);
                        for c in n.children.iter().filter_map(|c| doc.get_node(*c)) {
                            if let NodeData::Text(t) = &c.data { if !t.content.trim().is_empty() { others |= !loose; parts |= loose; } continue; }
                            let Some(cv) = c.primary_styles() else { continue };
                            let d = cv.computed_value_to_string(PropertyDeclarationId::Longhand(LonghandId::Display));
                            if d == "none" || d == "contents" || c.is_out_of_flow() { continue; }
                            if inside.contains(&&*d) != loose { parts = true } else { others = true }
                        }
                        if parts && others { self.found.insert(format!("css: text or a block beside the cells of a table ({})", whose())); }
                    }
                    // Chromium breaks words by itself where it has a dictionary for the language (none for Indonesian)
                    if now.hyphens { self.found.insert(format!("css: hyphens on {}", whose())); }
                    if !now.clean {
                        // An inline element with a z-index, a filter or a blend mode is drawn on its own at its place in the
                        // order; one that a block in it cuts in parts is not put together again
                        let cut = || display == "inline" && n.is_non_atomic_inline() && n.is_or_contains_block();
                        if display == "inline" && longhand("position").map(get).is_some_and(|v| v == "relative")
                            && longhand("z-index").map(get).is_some_and(|v| v != "auto") {
                            laid_out = true;
                            if cut() { style_found.push(format!("css: z-index on a positioned inline element with a block in it ({})", whose())); }
                        }
                        // An inline element is no box of the layout: its `opacity` is put on its text and on the boxes in it
                        // one by one, and what makes one picture of all of them is not done
                        if display == "inline" && el.name.ns == blitz_dom::ns!(html) && !n.children.is_empty()
                            && !matches!(tag, "img" | "video" | "canvas" | "iframe" | "object" | "input" | "button" | "select" | "textarea" | "progress" | "meter") {
                            let nothing = ["blur(0px)", "opacity(1)", "brightness(1)", "contrast(1)", "saturate(1)", "grayscale(0)", "sepia(0)", "invert(0)", "hue-rotate(0deg)"];
                            let broken = n.inline_fragment_boxes().is_some_and(|f| f.len() > 1);
                            for p in ["mix-blend-mode", "filter", "clip-path", "mask-image"] {
                                let set = longhand(p).map(get).is_some_and(|v| !matches!(v.as_str(), "none" | "normal") && !v.contains("url(#")
                                    && !(p == "filter" && v.split(' ').all(|f| nothing.contains(&f))));
                                laid_out |= set;
                                if set && (p == "mask-image" && broken || cut()) { style_found.push(format!("css: {p} on an inline element ({})", whose())); }
                            }
                        }
                        // the reflection of a box is drawn, masked by a gradient; a picture is not loaded for it
                        let reflect = &cv.get_svg()._webkit_box_reflect;
                        if reflect.side != style::values::generics::box_::BoxReflectSide::None && (display == "inline" || display.starts_with("table") || el.name.ns == blitz_dom::ns!(svg) && tag != "svg"
                            || !matches!(reflect.image, style::values::generics::image::GenericImage::None | style::values::generics::image::GenericImage::Gradient(_))) {
                            style_found.push(format!("css: -webkit-box-reflect on an inline element or part of a table, or with a picture ({})", whose()));
                        }
                        // `box-decoration-break: clone` is laid out for lines that run one way and are broken once
                        if longhand("box-decoration-break").map(get).is_some_and(|v| v == "clone") && display == "inline" {
                            let is = |p: &str, vs: &[&str]| longhand(p).map(get).is_some_and(|v| vs.contains(&v.as_str()));
                            if is("direction", &["rtl"]) || is("text-align", &["justify"]) || is("text-wrap-style", &["balance", "pretty"]) {
                                style_found.push(format!("css: box-decoration-break: clone in justified, balanced or right-to-left text ({})", whose()));
                            }
                        }
                        // Rows and row groups are not boxes here: their `opacity` and translation are put on the cells, and
                        // nothing else that would change how one looks
                        if matches!(display, "table-row" | "table-row-group" | "table-header-group" | "table-footer-group") {
                            let moved_only = longhand("transform").map(get).is_none_or(|v| v == "none" || v.starts_with("matrix(1, 0, 0, 1,")
                                || v.split_inclusive(')').all(|f| f.trim().starts_with("translate")));
                            if !moved_only || ["rotate", "scale", "filter"].iter().any(|p| longhand(p).map(get).is_some_and(|v| v != "none")) {
                                style_found.push(format!("css: rotate, scale or filter on a table row ({})", whose()));
                            }
                        }
                        // every corner is drawn as the quarter of an ellipse
                        for c in ["top-left", "top-right", "bottom-right", "bottom-left"] {
                            let shaped = longhand(&format!("corner-{c}-shape")).map(get).is_some_and(|v| v != "round" && v != "superellipse(1)");
                            if shaped && longhand(&format!("border-{c}-radius")).map(get).is_some_and(|r| r.split(' ').any(|x| x != "0px" && x != "0%")) {
                                style_found.push(format!("css: corner-shape on {}", whose()));
                            }
                        }
                        // `-webkit-line-clamp` clamps a `display: -webkit-box` only, which is read as `flow-root`
                        if longhand("line-clamp").map(get).is_some_and(|v| v != "none") && display != "flow-root" {
                            style_found.push(format!("css: line-clamp without display: -webkit-box ({})", whose()));
                        }
                        // the ellipsis is put at the right end of a line, not at the left of a right-to-left one
                        if longhand("direction").map(get).is_some_and(|v| v == "rtl") && longhand("text-overflow").map(get).is_some_and(|v| v.contains("ellipsis")) && longhand("overflow-x").map(get).is_some_and(|v| v != "visible") {
                            style_found.push(format!("css: text-overflow: ellipsis in right-to-left text ({})", whose()));
                        }
                        for (l, ok, m) in &self.rules {
                            let v = get(*l);
                            if m.ends_with("counters") && v.split(' ').step_by(2).all(|name| name == "list-item" || name == "none") { continue; }
                            // inherited or without effect unless the element has the thing they style
                            if m.ends_with("list-style-type") && !display.contains("list-item") { continue; }
                            // a string as the marker is drawn as it is written
                            if m.ends_with("list-style-type") && v.starts_with('"') { continue; }
                            if m.ends_with("text-decoration-style") && self.tline.map(get).is_none_or(|l| l == "none") { continue; }
                            // paint-order is drawn for text, and by the SVG renderer for fill and stroke (not for markers)
                            if m.ends_with("paint-order") && (el.name.ns == blitz_dom::ns!(svg) && !v.starts_with("markers") || !matches!(tag, "svg" | "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "tspan" | "use")) { continue; }
                            if m.ends_with("outline-style") && self.owidth.map(get).is_none_or(|w| w == "0px") { continue; }
                            if !v.split(", ").all(|p| ok.contains(&p)) { style_found.push(format!("{m} on {}", whose())); }
                        }
                    }
                    now.clean = style_found.is_empty() && !laid_out;
                    self.found.extend(style_found);
                    // (the last ones ask other elements, the text or the layout)
                    now.quiet = self.found.is_empty() && !(laid_out || now.offset.is_some() || now.non_scaling || now.clip_url.is_some() || now.url_filter || now.subgrid || now.line_clamp || now.vertical || !inside.is_empty()
                        || matches!(tag, "use" | "foreignObject" | "fePointLight" | "feSpotLight") || el.attr(blitz_dom::local_name!("filter")).is_some());
                    let own = std::mem::replace(&mut self.found, others);
                    self.found.extend(own);
                    self.styled.insert(id, now);
                    stack.extend(n.children.iter().copied());
                }
                NodeData::Text(t) => {
                    if t.content.trim().is_empty() { continue; }
                    let Some(cv) = n.parent.and_then(|p| doc.get_node(p)).and_then(|p| p.primary_styles()) else { continue };
                    let cv: &Arc<ComputedValues> = &cv;
                    // a tab depends on what else is on the line, so it is looked at every time (at no cost without one)
                    if n.parent.and_then(|p| doc.get_node(p)).and_then(|p| blitz_dom::util::leading_tabs(n, p)).is_some_and(|t| t.1) { self.found.insert("text: a tab after other text on its line, in text that keeps its white space".into()); }
                    if let Some(k) = self.texts.get_mut(&id).filter(|k| Arc::ptr_eq(&k.cv, cv) && k.faces == fonts.faces.len() && k.text == t.content) { k.at = scans; texts += 1; continue; }
                    let family = self.family.map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                    let names: Vec<String> = family.split(',').map(|x| x.trim().trim_matches('"').trim_matches('\'').to_lowercase()).collect();
                    // the files of the families that are named, then the machine's fallbacks ("*")
                    let mut faces: Vec<&skia_safe::Typeface> = fonts.faces.iter().filter(|f| names.contains(&f.0)).map(|f| &f.1).collect();
                    if faces.is_empty() { self.found.insert(format!("font: no font file in the page for font-family {family}")); continue; }
                    faces.extend(fonts.faces.iter().filter(|f| f.0 == "*").map(|f| &f.1));
                    let itself = names.first().is_some_and(|n| n == "monospace") && (cv.get_font().font_weight.value() >= 600.0 || cv.get_font().font_style != style::values::computed::font::FontStyle::NORMAL);
                    if itself {
                        faces.extend(fonts.faces.iter().filter(|f| f.0 == blitz_dom::util::MONOSPACE_ITSELF).map(|f| &f.1));
                    }
                    let mut all = true;
                    for c in t.content.chars().filter(|c| !c.is_whitespace() && !c.is_control() && !matches!(*c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe0f}' | '\u{feff}')) {
                        let ok = *self.text_ok.entry((if itself { format!("{family} itself") } else { family.clone() }, c)).or_insert_with(|| faces.iter().any(|f| f.unichar_to_glyph(c as i32) != 0));
                        if !ok { self.found.insert(format!("font: no glyph for {c} (U+{:04X}) in font-family {family}", c as u32)); all = false; }
                        // Where `monospace` is the first family, Chromium takes a sign from the bold or italic file
                        // fontconfig has for that name: the SVG renderer does not
                        else if itself && n.parent.and_then(|p| doc.get_node(p)).and_then(|p| p.element_data()).is_some_and(|e| e.name.ns == blitz_dom::ns!(svg)) && matches!(c as u32, 0x2070..=0x2bff)
                            && !fonts.faces.iter().any(|f| f.0 == "monospace" && f.1.unichar_to_glyph(c as i32) != 0) {
                            self.found.insert(format!("font: {c} (U+{:04X}) in bold or italic monospace text of a drawing, not in its fonts", c as u32)); all = false;
                        }
                    }
                    if all { texts += 1; self.texts.insert(id, Text { cv: cv.clone(), at: scans, faces: fonts.faces.len(), text: t.content.clone() }); }
                }
                _ => stack.extend(n.children.iter().copied()),
            }
        }
        if blitz_dom::util::CLONE_BESIDE_FLOAT.load(std::sync::atomic::Ordering::Relaxed) { self.found.insert("css: box-decoration-break: clone in lines beside a float".into()); }
        // the <style> sheets, which are in the <head> the walk above does not go into
        if whole {
            self.on_page.clear();
            for id in doc.query_selector_all("style").unwrap_or_default() {
                let Some(css) = doc.get_node(id).map(|n| n.text_content()) else { continue };
                // the text is read once; which of its selectors match is asked every time
                self.on_page.push(self.sheets.entry(css).or_insert_with_key(|css| Rc::new(Sheet {
                    // a `@container style(..)` query is never true here, without a word from the parser
                    style_query: css.split("@container").skip(1).any(|r| r.split('{').next().is_some_and(|q| q.contains("style("))),
                    hidden: css.split('}').filter(|rule| rule.split_whitespace().collect::<String>().contains("content-visibility:hidden"))
                        .map(|rule| rule.split('{').rev().nth(1).unwrap_or("").trim().to_string()).collect(),
                })).clone());
            }
        }
        for sheet in &self.on_page {
            if sheet.style_query { self.found.insert("css: @container style(..)".into()); }
            for selector in &sheet.hidden {
                if !matches!(doc.query_selector_all(selector), Ok(v) if v.is_empty()) { self.found.insert(format!("css: content-visibility: hidden ({selector})")); }
            }
        }
        // what is no longer on the page is forgotten
        if self.styled.len() != elements { self.styled.retain(|_, k| k.at == scans); }
        if self.texts.len() != texts { self.texts.retain(|_, k| k.at == scans); }
    }
}
