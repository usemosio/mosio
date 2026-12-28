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
    // Chromium moves the element along the path, also when only a script writes it
    ("offset-path", &["none"], "css: offset-path"),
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
    ("text-wrap-style", &["auto", "stable", "balance"], "css: text-wrap: pretty"),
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
    ("textarea", "element: form control (textarea)"), ("marquee", "element: marquee")];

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
        let fetched: Vec<blitz_dom::util::PageFont> = { let f = blitz_dom::util::PAGE_FONTS.lock().unwrap(); f[self.seen..].to_vec() };
        self.seen += fetched.len();
        for f in fetched { self.add(Some(&f.family), &f.bytes); }
    }
}

type Quad = [[f64; 3]; 4];

/// The stretch of the line where two planes meet that lies inside `a`: where `a`'s edges cross `b`'s plane, as
/// distances along `line`. Nothing unless `a` has corners more than a pixel to each side of that plane.
fn cut(a: &Quad, b: &Quad, line: [f64; 3]) -> Option<(f64, f64)> {
    let sub = |p: [f64; 3], q: [f64; 3]| [p[0] - q[0], p[1] - q[1], p[2] - q[2]];
    let dot = |p: [f64; 3], q: [f64; 3]| p[0] * q[0] + p[1] * q[1] + p[2] * q[2];
    let n = cross(sub(b[1], b[0]), sub(b[2], b[0]));
    let len = dot(n, n).sqrt();
    if len == 0.0 { return None; }
    let d = a.map(|p| dot(sub(p, b[0]), n) / len);
    if !(d.iter().any(|v| *v > 1.0) && d.iter().any(|v| *v < -1.0)) { return None; }
    let mut at = vec![];
    for i in 0..4 {
        let j = (i + 1) % 4;
        if (d[i] > 0.0) != (d[j] > 0.0) { let t = d[i] / (d[i] - d[j]); at.push(dot([0, 1, 2].map(|k| a[i][k] + t * (a[j][k] - a[i][k])), line)); }
    }
    Some((at.iter().copied().fold(f64::MAX, f64::min), at.iter().copied().fold(f64::MIN, f64::max)))
}
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }

/// Chromium cuts planes of a `preserve-3d` scene where they go through each other; here each is drawn whole, the
/// nearer middle last. True where two boxes that paint something do go through each other.
fn planes_cross(doc: &BaseDocument) -> bool {
    use style::computed_values::transform_style::T as TransformStyle;
    let preserves = |n: &blitz_dom::Node| n.primary_styles().is_some_and(|s| s.get_box().transform_style == TransformStyle::Preserve3d && s.get_effects().opacity == 1.0);
    // a box with nothing of its own to show cannot be seen to cut or be cut
    let paints = |n: &blitz_dom::Node| n.primary_styles().is_some_and(|s| {
        let (bg, b) = (s.get_background(), s.get_border());
        s.get_effects().opacity > 0.0
            && (bg.background_color != style::values::computed::Color::TRANSPARENT_BLACK
                || bg.background_image.0.iter().any(|i| !matches!(i, style::values::computed::Image::None))
                || (!b.border_top_style.none_or_hidden() && b.border_top_width.0.to_f32_px() > 0.0)
                || n.element_data().is_some_and(|e| matches!(&*e.name.local, "img" | "video" | "canvas" | "svg"))
                || n.children.iter().any(|c| doc.get_node(*c).is_some_and(|c| matches!(&c.data, NodeData::Text(t) if !t.content.trim().is_empty()))))
    });
    let mut roots = vec![doc.root_node().id];
    while let Some(id) = roots.pop() {
        let Some(n) = doc.get_node(id) else { continue };
        roots.extend(n.children.iter().copied());
        if !preserves(n) || n.parent.and_then(|p| doc.get_node(p)).is_some_and(preserves) { continue; }
        // every plane of the scene, its corners taken up through the matrices to the root of the scene
        let mut quads: Vec<Quad> = vec![];
        let mut under: Vec<(blitz_dom::NodeId, Vec<[f64; 16]>)> = vec![(id, vec![])];
        while let Some((id, up)) = under.pop() {
            let Some(n) = doc.get_node(id) else { continue };
            if paints(n) {
                let size = n.final_layout().size;
                let (w, h) = (size.width as f64, size.height as f64);
                if w > 0.0 && h > 0.0 {
                    quads.push([(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|(x, y)| {
                        let p = up.iter().rev().fold([x, y, 0.0, 1.0], |p, m| [0, 1, 2, 3].map(|k| p[0] * m[k] + p[1] * m[4 + k] + p[2] * m[8 + k] + p[3] * m[12 + k]));
                        [p[0] / p[3], p[1] / p[3], p[2] / p[3]]
                    }));
                }
            }
            if !preserves(n) { continue; }
            for c in n.children.iter().filter_map(|c| doc.get_node(*c)) {
                let Some(s) = c.primary_styles() else { continue };
                let Some((m, _, _)) = blitz_dom::resolve_transform_4x4(s.get_box(), c.final_layout(), None) else { continue };
                let mut up = up.clone();
                up.push(m);
                under.push((c.id, up));
            }
        }
        for (i, a) in quads.iter().enumerate().take(200) {
            for b in quads.iter().take(200).skip(i + 1) {
                let edge = |q: &Quad, k: usize| [0, 1, 2].map(|j| q[k][j] - q[0][j]);
                let line = cross(cross(edge(a, 1), edge(a, 3)), cross(edge(b, 1), edge(b, 3)));
                let len = (line[0] * line[0] + line[1] * line[1] + line[2] * line[2]).sqrt();
                if len == 0.0 { continue; }
                let line = line.map(|v| v / len);
                if cut(a, b, line).zip(cut(b, a, line)).is_some_and(|(x, y)| x.1.min(y.1) - x.0.max(y.0) > 2.0) { return true; }
            }
        }
    }
    false
}

/// Whether something in the flow comes after the block that `id`'s line is in, and so moves when that line grows.
fn followed(doc: &BaseDocument, id: blitz_dom::NodeId) -> bool {
    use style::values::computed::PositionProperty as Position;
    let mut at = id;
    while let Some(parent) = doc.get_node(at).and_then(|n| n.parent).and_then(|p| doc.get_node(p)) {
        let Some(style) = doc.get_node(at).and_then(|n| n.primary_styles()) else { return false };
        if matches!(style.get_box().position, Position::Absolute | Position::Fixed) { return false; }
        if !style.get_box().display.is_inline_flow()
            && parent.children.iter().skip_while(|c| **c != at).skip(1).filter_map(|c| doc.get_node(*c)).any(|n| n.element_data().is_some()
                && n.primary_styles().is_some_and(|s| !s.get_box().display.is_none() && !matches!(s.get_box().position, Position::Absolute | Position::Fixed))
                && n.final_layout().size.height > 0.0) { return true; }
        at = parent.id;
    }
    false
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
                    let hides = |css: &str| css.split_whitespace().collect::<String>().contains("content-visibility:hidden");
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
                    // Inside an <svg> the drawing is the SVG renderer's. It is handed the painting properties, a 2D
                    // transform, and `clip-path` and `mask` that name an element; nothing else of CSS. It reads a `filter`
                    // attribute or a `filter` in the element's own `style` itself.
                    if el.name.ns == blitz_dom::ns!(svg) && tag != "svg" {
                        for p in ["transform", "translate", "rotate", "scale", "filter", "mix-blend-mode", "clip-path", "mask-image"] {
                            let Some(v) = longhand(p).map(get).filter(|v| v != "none" && v != "normal") else { continue };
                            let own_filter = || el.attr(blitz_dom::local_name!("style")).is_some_and(|s| s.split(';').any(|d| d.split_once(':').is_some_and(|d| d.0.trim() == "filter")))
                                || el.attrs().iter().find(|a| &*a.name.local == "filter").and_then(|a| a.value.split_once('#')).is_some_and(|a| v.contains(&format!("#{}", a.1.trim_end_matches([')', '"', '\'', ' ']))));
                            let drawn = match p {
                                "filter" => own_filter(),
                                "transform" => !["3d(", "rotateX", "rotateY", "perspective"].iter().any(|f| v.contains(f)) || v.starts_with("translate3d(") && v.ends_with(", 0px)"),
                                "translate" => v.split(' ').nth(2).is_none(),
                                "rotate" => !v.contains(' '),
                                "scale" => v.split(' ').nth(2).is_none(),
                                "clip-path" | "mask-image" => v.starts_with("url(") && !v.contains(", "),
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
                    // a `<use>` hands its custom properties to what it draws, the SVG renderer does not
                    if el.name.ns == blitz_dom::ns!(svg) && tag == "use" && el.attr(blitz_dom::local_name!("style")).is_some_and(|s| s.split(';').any(|d| d.trim_start().starts_with("--"))) {
                        self.found.insert("svg: custom properties on a <use>".into());
                    }
                    // A stroke that keeps its width is made thinner by how much the drawing is scaled, which is not
                    // worked out for a scale of its own group
                    if el.name.ns == blitz_dom::ns!(svg) && longhand("vector-effect").map(get).is_some_and(|v| v == "non-scaling-stroke") {
                        let mut at = Some(id);
                        while let Some(a) = at.and_then(|a| doc.get_node(a)).filter(|a| a.data.downcast_element().is_some_and(|e| e.name.ns == blitz_dom::ns!(svg) && &*e.name.local != "svg")) {
                            let value = |p: &str| a.primary_styles().and_then(|c| longhand(p).map(|l| c.computed_value_to_string(PropertyDeclarationId::Longhand(l)))).unwrap_or_default();
                            let t = value("transform");
                            let sized = t.contains("scale") || t.contains("skew") || t.split("matrix(").skip(1).any(|m| {
                                let v: Vec<f64> = m.split(')').next().unwrap_or("").split(',').filter_map(|x| x.trim().parse().ok()).collect();
                                v.len() == 6 && ((v[0].hypot(v[1]) - 1.0).abs() > 1e-3 || (v[2].hypot(v[3]) - 1.0).abs() > 1e-3)
                            });
                            if sized || !matches!(value("scale").as_str(), "" | "none" | "1") { self.found.insert("svg: non-scaling-stroke under a scaled element".into()); }
                            at = a.parent;
                        }
                    }
                    // the SVG renderer has no custom properties: `var()` in an attribute, or anywhere in what a `<use>`
                    // copies from a hidden sprite, is read by Chromium and not by it
                    if el.name.ns == blitz_dom::ns!(svg) {
                        let var = |e: &blitz_dom::ElementData, style: bool| e.attrs().iter().any(|a| (style || &*a.name.local != "style") && !a.name.local.starts_with("data-") && a.value.contains("var("));
                        let mut found = var(el, false);
                        if tag == "use" {
                            let target = el.attrs().iter().find(|a| &*a.name.local == "href").and_then(|a| a.value.strip_prefix('#')).and_then(|i| doc.query_selector_all(&format!("[id=\"{i}\"]")).ok()).and_then(|v| v.first().copied());
                            let mut under: Vec<_> = target.into_iter().collect();
                            while let Some(c) = under.pop().and_then(|c| doc.get_node(c)) {
                                if c.element_data().is_some_and(|e| var(e, c.primary_styles().is_none())) { found = true; }
                                under.extend(c.children.iter().copied());
                            }
                        }
                        if found { self.found.insert(format!("svg: var() where the SVG renderer reads it, on {}", whose())); }
                    }
                    if el.name.ns != blitz_dom::ns!(svg) {
                        let clip = longhand("clip-path").map(get).unwrap_or_default();
                        if let Some(id) = clip.split_once("url(").and_then(|c| c.1.split_once('#')).map(|c| c.1.split(['"', ')']).next().unwrap_or("")) {
                            if let Err(why) = blitz_paint::url_clip_path(doc, id, 1.0, 1.0) { self.found.insert(format!("css: clip-path: url(#{id}) with {why}, on {}", whose())); }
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
                    // ::before / ::after with `open-quote` and the like get no marks here, and do not count the
                    // nesting that picks the marks of a <q> further in
                    for p in [n.before(), n.after()].into_iter().flatten().filter_map(|p| doc.get_node(p)) {
                        if let (Some(c), Some(l)) = (p.primary_styles(), longhand("content")) {
                            if c.computed_value_to_string(PropertyDeclarationId::Longhand(l)).split(' ').any(|w| w.ends_with("-quote")) { self.found.insert("css: content: open-quote / close-quote".into()); }
                        }
                    }
                    // a <q>'s marks are the UA sheet's: the page's own `quotes` is not looked at
                    if tag == "q" && longhand("quotes").map(get).is_some_and(|v| v != "auto") { self.found.insert("css: quotes on <q>".into()); }
                    if let Some((_, m)) = ELEMENTS.iter().find(|e| e.0 == tag) { self.found.insert(m.to_string()); }
                    // `::marker` is drawn with its own color, and outside the item with its own font
                    if let Some(item) = el.list_item_data.as_deref() {
                        if let Some(m) = &item.style {
                            let content = longhand("content").map(|l| m.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                            if content != "normal" { self.found.insert(format!("css: content on ::marker of {}", whose())); }
                            if matches!(item.position, blitz_dom::node::ListItemLayoutPosition::Inside) && matches!(item.marker, blitz_dom::node::Marker::String(_)) {
                                self.found.insert(format!("css: ::marker styled inside the item ({})", whose()));
                            }
                        }
                    }
                    // Taffy has no `subgrid`: such a grid makes tracks of its own, which do not line up with its parent's
                    if display.contains("grid") && ["grid-template-rows", "grid-template-columns"].iter().any(|p| longhand(p).map(get).is_some_and(|v| v.starts_with("subgrid"))) {
                        self.found.insert(format!("css: subgrid on {}", whose()));
                    }
                    // Rows and row groups are not boxes here: their `opacity` and translation are put on the cells, and
                    // nothing else that would change how one looks
                    if matches!(display.as_str(), "table-row" | "table-row-group" | "table-header-group" | "table-footer-group") {
                        let moved_only = longhand("transform").map(get).is_none_or(|v| v == "none" || v.starts_with("matrix(1, 0, 0, 1,")
                            || v.split_inclusive(')').all(|f| f.trim().starts_with("translate")));
                        if !moved_only || ["rotate", "scale", "filter"].iter().any(|p| longhand(p).map(get).is_some_and(|v| v != "none")) {
                            self.found.insert(format!("css: rotate, scale or filter on a table row ({})", whose()));
                        }
                    }
                    // `::first-letter` is not drawn: only a rule that changes what the letter looks like is refused
                    for (pseudo, name) in [(style::selector_parser::PseudoElement::FirstLetter, "::first-letter"), (style::selector_parser::PseudoElement::FirstLine, "::first-line")] {
                    if let Some(letter) = n.try_stylo_element_data().and_then(|d| d.get()).and_then(|d| d.styles.pseudos.get(&pseudo).cloned()) {
                        let of = |c: &style::properties::ComputedValues, p: &str| longhand(p).map(|l| c.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default();
                        let text = ["color", "font-size", "font-weight", "font-style", "font-family", "text-transform", "letter-spacing", "line-height"];
                        let boxed = [("float", "none"), ("padding-left", "0px"), ("padding-right", "0px"), ("margin-left", "0px"), ("margin-right", "0px"), ("background-color", "rgba(0, 0, 0, 0)"), ("background-image", "none")];
                        if n.text_content().chars().any(|c| !c.is_whitespace()) && (text.iter().any(|p| of(&letter, p) != of(&cv, p)) || boxed.iter().any(|(p, initial)| of(&letter, p) != *initial && !of(&letter, p).is_empty())) {
                            self.found.insert(format!("css: {name} on {}", whose()));
                        }
                    }
                    }
                    // Chromium makes a line with a `sub` or `super` box and `line-height: normal` a px or two taller
                    // than it is made here, which shows where something comes after that line in the flow
                    if longhand("baseline-shift").map(get).is_some_and(|v| v == "sub" || v == "super")
                        && longhand("line-height").map(get).is_some_and(|v| v == "normal") && followed(doc, id) {
                        self.found.insert(format!("css: vertical-align: sub or super with line-height: normal before other content, on {}", whose()));
                    }
                    // every corner is drawn as the quarter of an ellipse
                    for c in ["top-left", "top-right", "bottom-right", "bottom-left"] {
                        let shaped = longhand(&format!("corner-{c}-shape")).map(get).is_some_and(|v| v != "round" && v != "superellipse(1)");
                        if shaped && longhand(&format!("border-{c}-radius")).map(get).is_some_and(|r| r.split(' ').any(|x| x != "0px" && x != "0%")) {
                            self.found.insert(format!("css: corner-shape on {}", whose()));
                        }
                    }
                    // `content-visibility: hidden` leaves the contents out in Chromium and is not done here. The style
                    // engine does not know the property, so the text of the page's own style is read for it.
                    if el.attr(blitz_dom::local_name!("style")).is_some_and(hides) { self.found.insert(format!("css: content-visibility: hidden ({})", whose())); }
                    // Chromium puts a picture given in `content` into the box; only strings and counters are written here
                    if let Some(content) = longhand("content") {
                        let data = n.try_stylo_element_data().and_then(|s| s.get());
                        let pseudos = data.as_ref().into_iter().flat_map(|d| d.styles.pseudos.as_array()[..2].iter().flatten());
                        for style in std::iter::once(&*cv).map(|v| &**v).chain(pseudos.map(|p| &**p)) {
                            let v = style.computed_value_to_string(PropertyDeclarationId::Longhand(content));
                            if v.starts_with("url(") || v.contains("-gradient(") {
                                self.found.insert(format!("css: an image in `content` ({})", whose()));
                            }
                        }
                    }
                    // Chromium picks a picture's file from `srcset`, <picture> and `image-set()` (and a `w` candidate
                    // also sets its natural size); only `src` is loaded here
                    if tag == "img" {
                        let src = el.attr(blitz_dom::local_name!("src")).unwrap_or("");
                        let other = |set: &str| set.split(',').map(|c| c.split_whitespace().collect::<Vec<_>>())
                            .any(|c| c.first().is_some_and(|url| *url != src) || c.get(1).is_some_and(|d| d.ends_with('w')));
                        let picture = n.parent.and_then(|p| doc.get_node(p)).filter(|p| p.data.downcast_element().is_some_and(|e| &*e.name.local == "picture"));
                        let sources = picture.iter().flat_map(|p| p.children.iter()).filter_map(|c| doc.get_node(*c)?.data.downcast_element())
                            .filter(|e| &*e.name.local == "source").filter_map(|e| e.attrs().iter().find(|a| &*a.name.local == "srcset"));
                        if el.attrs().iter().find(|a| &*a.name.local == "srcset").is_some_and(|a| other(&a.value)) || { let mut s = sources; s.any(|a| other(&a.value)) } {
                            self.found.insert(format!("image: a file chosen by srcset or <picture> on {}", whose()));
                        }
                    }
                    if longhand("background-image").map(get).is_some_and(|v| v.contains("image-set(")) { self.found.insert(format!("css: image-set() on {}", whose())); }
                    for (l, ok, m) in &self.rules {
                        let v = get(*l);
                        // a block's own direction is drawn; an inline element's is not
                        if m.ends_with("direction: rtl") && !display.starts_with("inline") { continue; }
                        if m.ends_with("counters") && v.split(' ').step_by(2).all(|name| name == "list-item" || name == "none") { continue; }
                        // inherited or without effect unless the element has the thing they style
                        if m.ends_with("list-style-type") && !display.contains("list-item") { continue; }
                        if m.ends_with("text-decoration-style") && self.tline.map(get).is_none_or(|l| l == "none") { continue; }
                        // paint-order is drawn for text, and by the SVG renderer for fill and stroke (not for markers)
                        if m.ends_with("paint-order") && (el.name.ns == blitz_dom::ns!(svg) && !v.starts_with("markers") || !matches!(tag, "svg" | "g" | "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon" | "text" | "tspan" | "use")) { continue; }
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
        // the <style> sheets, which are in the <head> the walk above does not go into
        for id in doc.query_selector_all("style").unwrap_or_default() {
            let Some(css) = doc.get_node(id).map(|n| n.text_content()) else { continue };
            for rule in css.split('}') {
                if !rule.split_whitespace().collect::<String>().contains("content-visibility:hidden") { continue; }
                let selector = rule.split('{').rev().nth(1).unwrap_or("").trim();
                if !matches!(doc.query_selector_all(selector), Ok(v) if v.is_empty()) { self.found.insert(format!("css: content-visibility: hidden ({selector})")); }
            }
        }
        if planes_cross(doc) { self.found.insert("css: planes in a preserve-3d scene that cut through each other".into()); }
        if tables.values().any(|(cell, others, mixed)| *mixed || others.iter().any(|o| Some(o) != cell.as_ref())) {
            self.found.insert("css: a table with collapsed borders that are not the same on every cell".into());
        }
        self.ms += t.elapsed().as_secs_f64() * 1e3;
    }
}
