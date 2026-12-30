//! mnext: renders a Mosio/HyperFrames scene without a browser. V8 runs the page's scripts against a DOM that lives in a
//! Blitz document (Stylo, Taffy, Parley), Skia draws it, raw frames go to FFmpeg.
//!   mnext <scene.html> --project <dir> --lib <dir> --size WxH --fps N --frames N [--font f]... [--out f.mp4] [--crf N]
mod canvas2d;
mod check;
#[cfg(not(any(target_os = "macos", windows)))]
mod fonts;
#[cfg(any(target_os = "macos", windows))]
#[path = "fonts_system.rs"]
mod fonts;
mod guard;
mod media;
mod gl;
mod gpu;
mod fold;
mod project;
mod sound;
mod still;
mod yuv;
use anyrender::ImageRenderer;
use blitz_dom::node::{ImageData, RasterImageData, SpecialElementData};
use std::collections::HashMap;
use blitz_dom::{Attribute, BaseDocument, DocumentConfig, FontContext, LocalName, NodeData, NodeId, QualName, ns};
use blitz_html::HtmlDocument;
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ColorScheme, Viewport};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;
use style::properties::{PropertyDeclarationId, PropertyId};

#[derive(Clone)]
struct Files { project: PathBuf, lib: PathBuf, /* what it asked for and did not get */ missing: Arc<std::sync::Mutex<Vec<String>>>, /* how many files were asked for */ asked: Arc<std::sync::atomic::AtomicUsize> }
impl Files {
    fn path(&self, p: &str) -> PathBuf {
        match p.strip_prefix("/_lib/") { Some(r) => self.lib.join(r), None => self.project.join(p.trim_start_matches('/')) }
    }
    /// The engine's own scene primitives are built into Mosio, not installed: a scene loads them without listing
    /// them in "libraries". `mosio.min.js` here is the pinned engine's file.
    fn read(&self, p: &str) -> std::io::Result<Vec<u8>> {
        if p == "/_lib/mosio/mosio.min.js" { return Ok(include_bytes!("mosio.min.js").to_vec()); }
        std::fs::read(self.path(p))
    }
}
impl NetProvider for Files {
    fn fetch(&self, _doc: usize, req: Request, handler: Box<dyn NetHandler>) {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if req.url.scheme() == "data" {
            return match data_url::DataUrl::process(req.url.as_str()).ok().and_then(|d| d.decode_to_vec().ok()) {
                Some((b, _)) => handler.bytes(req.url.to_string(), Bytes::from(b)),
                None => { self.missing.lock().unwrap().push("missing file: a data: URL that cannot be read".into()); handler.error(req.url.to_string(), "bad data URL".into()) }
            };
        }
        if req.url.host_str() != Some("mosio.local") {
            self.missing.lock().unwrap().push(format!("network: {} is not in the project", req.url));
            return handler.error(req.url.to_string(), "not in the project".into());
        }
        // a reference into the page itself (`url(#id)` of a filter) is not a file of the project
        if req.url.path() == "/scenes/s.html" { return handler.error(req.url.to_string(), "the page itself".into()); }
        match self.read(req.url.path()) {
            Ok(b) => {
                if req.url.path().ends_with(".css") { note_timed(&b); }
                handler.bytes(req.url.to_string(), Bytes::from(b))
            }
            Err(e) => { self.missing.lock().unwrap().push(format!("missing file: {}", req.url.path())); handler.error(req.url.to_string(), e.to_string()) }
        }
    }
}

/// What `querySelectorAll` gave, by selector and by the node asked, until something in the document changes that can
/// change it. The page's own scripts ask the same few selectors in every frame, and so does media.js.
#[derive(Default)]
struct Queries(HashMap<String, HashMap<u64, String>>);

impl Queries {
    /// Whether a selector's result hangs on the elements, their order and their attributes alone. What text, the state
    /// of a control or a language can change is not kept, nor a selector with escapes (an attribute's name may hide in it).
    fn keeps(selector: &str) -> bool {
        const PURE: [&str; 14] = ["not(", "is(", "where(", "has(", "root", "first-child", "last-child", "only-child", "nth-child(", "nth-last-child(", "first-of-type", "last-of-type", "only-of-type", "nth-of-type("];
        !selector.contains('\\') && selector.split(':').skip(1).all(|r| PURE.iter().any(|p| r.strip_prefix(p).is_some_and(|r| p.ends_with('(') || !r.starts_with(|c: char| c == '-' || c == '_' || c.is_alphanumeric()))))
    }
    /// The numbers of the elements under `scope` that match, as the shim takes them.
    fn all(&mut self, doc: &BaseDocument, scope: NodeId, selector: &str) -> Option<&String> {
        let known = self.0.get(selector).is_some_and(|m| m.contains_key(&scope.as_u64()));
        if !known {
            let found = doc.query_selector_all_in(scope, selector).ok()?;
            let text = found.iter().map(|x| x.as_u64().to_string()).collect::<Vec<_>>().join(",");
            if self.0.len() > 2000 { self.0.clear(); }
            // (one that is not kept is asked again the next time)
            self.0.entry(selector.to_string()).or_default().insert(scope.as_u64(), text);
        }
        self.0.get(selector)?.get(&scope.as_u64())
    }
    /// Forgets the results that are not to be kept.
    fn tidy(&mut self, selector: &str) { if !Self::keeps(selector) { self.0.remove(selector); } }
    /// An element came, went or moved.
    fn moved(&mut self) { self.0.clear(); }
    /// An attribute was set or taken away: it can only change the selectors that name it, and `.a` and `#a`.
    fn attribute(&mut self, name: &str) {
        if name.eq_ignore_ascii_case("class") || name.eq_ignore_ascii_case("id") { return self.0.clear(); }
        if self.0.is_empty() { return; }
        let name = name.to_ascii_lowercase();
        self.0.retain(|s, _| !s.to_ascii_lowercase().contains(&name));
    }
}

struct State { queries: Queries, css_waiting: Vec<(String, String)>, gpu: Option<gpu::Gpu>, real_gpu: bool, baselined: bool, check: check::Checker, page_fonts: check::PageFonts, allow: Vec<String>, media: media::Media, files: Files, media_ms: f64, skia_with_webgl: bool, gr: Option<gl::SkiaGl>, canvas_scale: f32, scale: f64, layers: bool, gl_dir: PathBuf, driver: Option<gl::Driver>, gls: HashMap<u32, gl::Gl>, gl_nodes: HashMap<u32, u64>, canvases: HashMap<u32, canvas2d::Canvas2D>, canvas_nodes: HashMap<u32, u64>, fonts: canvas2d::Fonts, canvas_ms: f64, doc: BaseDocument, containers: Vec<(u64, u32, u32)>, w: u32, h: u32, dirty: bool, redraw: bool, resolves: u32, resolve_ms: f64, unsup: Vec<String>, calls: u64 }
static mut ST: *mut State = std::ptr::null_mut();
fn st() -> &'static mut State { unsafe { &mut *ST } }

fn nid(s: &str) -> NodeId { NodeId::from_u64(s.parse().unwrap()) }
fn qual(name: &str, svg: bool) -> QualName { QualName::new(None, if svg { ns!(svg) } else { ns!(html) }, LocalName::from(name)) }
fn attr_name(name: &str) -> QualName { QualName::new(None, ns!(), LocalName::from(name)) }

impl State {
    fn fresh(&mut self) {
        if !self.dirty { return; }
        let t = Instant::now();
        // Style reads container sizes from the layout before it, so when a container's size comes out different from
        // the one its queries were answered with, style and layout run once more.
        let mut before = self.files.asked.load(std::sync::atomic::Ordering::Relaxed);
        for _ in 0..3 {
            self.doc.resolve_at_frame_time();
            self.resolves += 1;
            let sizes = self.container_sizes();
            if sizes == self.containers { break; }
            self.containers = sizes;
            self.doc.restyle_all();
        }
        // A file the styles ask for (a background or mask image) is fetched while they are resolved and handed to
        // the document only at the start of the next resolve: without one more, a page that stands still never
        // gets its picture.
        for _ in 0..4 {
            let now = self.files.asked.load(std::sync::atomic::Ordering::Relaxed);
            if now == before { break; }
            before = now;
            self.doc.resolve_at_frame_time();
            self.resolves += 1;
        }
        self.resolve_ms += t.elapsed().as_secs_f64() * 1e3;
        self.dirty = false;
        // (a script that asks for a box settles the page: what it changed still has to be drawn)
        self.redraw = true;
        // what a transition starts from: the page as it was the first time anything read its styles
        if !self.baselined { self.baselined = true; self.page_fonts.take(); self.check.scan(&self.doc, &self.page_fonts); }
    }
    fn container_sizes(&self) -> Vec<(u64, u32, u32)> {
        let mut out = vec![];
        let mut stack = vec![self.doc.root_element().id];
        while let Some(id) = stack.pop() {
            let Some(n) = self.doc.get_node(id) else { continue };
            if !n.is_element() { continue; }
            if n.primary_styles().is_some_and(|cv| !cv.get_box().container_type.is_normal()) {
                let l = n.unrounded_layout();
                out.push((id.as_u64(), l.size.width.to_bits(), l.size.height.to_bits()));
            }
            stack.extend(n.children.iter().copied());
        }
        out
    }
    /// Puts what the page drew on its canvases since the last call into the document, as the canvases' images.
    fn show_canvases(&mut self) {
        self.use_skia();
        for (cid, c) in self.canvases.iter_mut() {
            let Some(&node) = self.canvas_nodes.get(cid) else { continue };
            if !c.dirty { continue; }
            c.dirty = false;
            self.unsup.append(&mut c.unsup);
            let Some(el) = self.doc.get_node_mut(NodeId::from_u64(node)).and_then(|n| n.element_data_mut()) else { continue };
            el.special_data = SpecialElementData::Image(Box::new(ImageData::Raster(RasterImageData::new(c.sw as u32, c.sh as u32, Arc::new(c.pixels())))));
            self.dirty = true;
        }
        if let Some(g) = self.gpu.as_mut() {
            let shown: Vec<(u32, u64, u32, u32)> = g.canvases.iter().filter(|c| c.1.dirty).map(|(k, c)| (*k, c.node, c.w, c.h)).collect();
            for (ctx, node, w, h) in shown {
                let Some(px) = g.pixels(ctx) else { continue };
                let Some(el) = self.doc.get_node_mut(NodeId::from_u64(node)).and_then(|n| n.element_data_mut()) else { continue };
                el.special_data = SpecialElementData::Image(Box::new(ImageData::Raster(RasterImageData::new(w, h, Arc::new(px)))));
                self.dirty = true;
            }
            self.unsup.append(&mut g.take_errors());
        }
        let Some(d) = self.driver.as_mut() else { return };
        for (cid, g) in self.gls.iter_mut() {
            let Some(&node) = self.gl_nodes.get(cid) else { continue };
            if !g.dirty { continue; }
            g.dirty = false;
            let t = Instant::now();
            let (px, premultiplied) = (g.pixels(d, true), g.premultiplied());
            self.canvas_ms += t.elapsed().as_secs_f64() * 1e3;
            let Some(el) = self.doc.get_node_mut(NodeId::from_u64(node)).and_then(|n| n.element_data_mut()) else { continue };
            el.special_data = SpecialElementData::Image(Box::new(ImageData::Raster(RasterImageData { premultiplied, ..RasterImageData::new(g.w as u32, g.h as u32, Arc::new(px)) })));
            self.dirty = true;
        }
    }
    /// With Skia on the graphics card, its context has to be the current one before Skia draws or reads.
    fn use_skia(&mut self) { if let (Some(d), Some(g)) = (self.driver.as_mut(), self.gr.as_ref()) { d.use_skia(g); } }
    fn c2d(&mut self, cmd: &str, cid: u32, node: f64, w: i32, h: i32, buf: &[f64], strs: &str) -> String {
        let t = Instant::now();
        self.use_skia();
        self.fonts.take_page_fonts();
        let out = match cmd {
            "run" => {
                let moved = node >= 0.0 && self.canvas_nodes.insert(cid, node as u64) != Some(node as u64);
                let mut c = match self.canvases.remove(&cid) { Some(c) if c.w == w.max(1) && c.h == h.max(1) => c, _ => canvas2d::Canvas2D::new(w, h, self.canvas_scale, &self.fonts, self.gr.as_mut().map(|g| &mut g.ctx)) };
                let strs: Vec<String> = serde_json::from_str(strs).unwrap();
                c.run(buf, &strs, &self.fonts, &mut self.canvases, &mut self.media);
                c.dirty |= moved;
                self.canvases.insert(cid, c);
                String::new()
            }
            "measure" => self.canvases.get(&cid).map(|c| c.measure(strs, &self.fonts)).unwrap_or("0,0,0,0,0,0,0,0,0,0".into()),
            _ => panic!("c2d: {cmd}"),
        };
        self.canvas_ms += t.elapsed().as_secs_f64() * 1e3;
        out
    }
    fn apply(&mut self, ops: &str) {
        if ops.is_empty() { return; }
        let ops: Value = serde_json::from_str(ops).unwrap();
        let mut srcs = vec![];
        let mut m = self.doc.mutate();
        for c in ops.as_array().unwrap() {
            let id = NodeId::from_u64(c[0].as_u64().unwrap());
            let name = c[1].as_str().unwrap();
            if name != "#node" { self.queries.attribute(name); }
            match (name, c[2].as_str()) {
                ("#node", Some(v)) => m.set_node_text(id, v),
                (_, Some(v)) => { m.set_attribute(id, attr_name(name), v); if name == "src" || name == "srcset" { srcs.push(id); } }
                (_, None) => m.clear_attribute(id, attr_name(name)),
            }
        }
        drop(m);
        for id in srcs { self.show_img(id); }
        self.dirty = true;
    }
    /// The file a page's URL names.
    fn file(&self, src: &str) -> PathBuf {
        let src = src.strip_prefix("http://mosio.local").unwrap_or(src);
        let src = src.split(['?', '#']).next().unwrap_or(src);
        self.files.path(&module_path("/scenes/s.html", src))
    }
    /// The file of an image's URL: a `data:` one is written to a file of its own.
    fn image_file(&self, src: &str) -> PathBuf {
        match src.starts_with("data:").then(|| data_url::DataUrl::process(src).ok().and_then(|d| d.decode_to_vec().ok())).flatten() {
            Some((bytes, _)) => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new(); bytes.hash(&mut h);
                let p = std::env::temp_dir().join(format!("mnext-data-{:016x}", h.finish()));
                if !p.exists() { let _ = std::fs::write(&p, &bytes); }
                p
            }
            None => self.file(src),
        }
    }
    /// An <img> whose `src` or `srcset` the script set: Blitz loads the images of the document it parsed, not these.
    fn show_img(&mut self, id: NodeId) {
        if !self.doc.get_node(id).and_then(|n| n.element_data()).is_some_and(|e| &*e.name.local == "img") { return; }
        let Some((src, density)) = self.doc.image_source(id) else { return };
        self.show_picture(id, &src, density);
    }
    fn show_picture(&mut self, id: NodeId, src: &str, density: f32) {
        let path = self.image_file(src);
        let Some(i) = self.media.pic(&path) else { return };
        let p = &self.media.pics[i];
        let data = SpecialElementData::Image(Box::new(ImageData::Raster(RasterImageData::new(p.w, p.h, p.rgba.clone()))));
        if let Some(el) = self.doc.get_node_mut(id).and_then(|n| n.element_data_mut()) { el.special_data = data; el.image_density = density; }
        self.dirty = true;
    }
    /// Animated pictures at frame `f`. Chromium under Mosio paints the loaded page at one frame's time and frame n at
    /// 10 s and n + 1 frames: so a picture that was there from the start is 10 s into its animation at the first frame,
    /// and one first painted later starts then. What is seen at frame 0 is taken to have been there from the start
    /// (GSAP's `from` has hidden its targets by then, as it has when Chromium paints the loaded page).
    fn animate(&mut self, f: u32, fps: u32) {
        if !blitz_dom::util::has_animations() { return; }
        // (settling the style must not hide from the frame loop that the page changed)
        let changed = self.dirty;
        self.fresh();
        self.dirty |= changed;
        let now = 10_000_000 + (f as i64 + 1) * 1_000_000 / fps as i64;
        if self.doc.animate_images(now, if f == 0 { 1_000_000 / fps as i64 } else { now }) { self.dirty = true; }
    }
    /// The frame a video is at, put on the node that shows it.
    fn show_video(&mut self, vid: u32, node: i64) {
        let Some(v) = self.media.videos.get_mut(&vid) else { return };
        if node < 0 || v.cur < 0 || v.shown == (node, v.cur) { return; }
        v.shown = (node, v.cur);
        let (w, h) = (v.pic.w, v.pic.h);
        let data = SpecialElementData::Image(Box::new(ImageData::Raster(RasterImageData::new(w, h, v.pic.rgba.clone()))));
        if let Some(n) = self.doc.get_node_mut(NodeId::from_u64(node as u64)) {
            // the first frame gives a <video> its own size, which the layout before it did not have (or had from its poster)
            let mut sized = true;
            if let Some(el) = n.element_data_mut() { sized = el.raster_image_data().is_some_and(|r| (r.width, r.height) == (w, h)); el.special_data = data; }
            if !sized { n.relayout(); }
        }
        self.dirty = true;
    }
    /// Moves the clock of CSS animations and transitions to the time of a frame. It only goes forward.
    fn at(&mut self, t: f64) {
        // to the nearest nanosecond, not down: as seconds it is then the same number Chromium has
        let now = blitz_traits::time::Timestamp::from_duration(std::time::Duration::from_nanos((t.max(0.0) * 1e9).round() as u64));
        if now > self.doc.frame_time() { self.doc.set_frame_time(now); }
        if self.doc.is_animating() { self.dirty = true; }
    }
    /// The clock at the end of a frame's script. An animation or transition a frame starts is taken to have begun at the
    /// frame before, which is Mosio's rule in Chromium: so the style is settled before the clock moves.
    fn step(&mut self, t: f64) {
        // settling the style must not hide from the frame loop that the page changed
        let changed = self.dirty;
        if TIMED.load(std::sync::atomic::Ordering::Relaxed) { self.fresh(); }
        self.at(t);
        self.dirty |= changed;
    }
    /// Looks at the page as it is now for what would be drawn differently from Chromium.
    fn inspect(&mut self) {
        self.fresh();
        self.page_fonts.take();
        self.check.scan(&self.doc, &self.page_fonts);
        self.check.scanned_layers(&mut self.doc);
    }
    /// Everything found so far that the user did not allow, sorted.
    fn blocking(&mut self) -> Vec<String> {
        for e in blitz_dom::util::CSS_ERRORS.lock().unwrap().drain(..) {
            if std::env::var("MNEXT_LOG").is_ok() { eprintln!("[css] {e}"); }
            let (e, sel) = match e.split_once('\u{1}') { Some((e, s)) => (e.to_string(), Some(s.to_string())), None => (e, None) };
            let Some(m) = check::css_error(&e) else { continue };
            match sel { Some(sel) => self.css_waiting.push((m, sel)), None => self.unsup.push(m) }
        }
        // a declaration that was not understood counts once an element matches its rule: a framework's style
        // sheet is mostly rules for things the page does not have
        let doc = &self.doc;
        let mut hit = Vec::new();
        self.css_waiting.retain(|(m, sel)| {
            let plain = ["::before", "::after", ":before", ":after", "::marker", "::placeholder", "::first-line", "::first-letter"].iter().fold(sel.clone(), |s, p| s.replace(p, ""));
            let matched = plain.split(',').any(|one| { let one = one.trim(); one.is_empty() || !matches!(doc.query_selector_all(one), Ok(v) if v.is_empty()) });
            if matched { hit.push(m.clone()); }
            !matched
        });
        self.unsup.append(&mut hit);
        self.unsup.append(&mut self.files.missing.lock().unwrap());
        self.unsup.extend(MISSING_SCRIPTS.with(|m| std::mem::take(&mut *m.borrow_mut())));
        self.unsup.extend(REJECTED.with(|r| r.borrow_mut().drain(..).map(|x| format!("script error: unhandled promise rejection: {}", x.1)).collect::<Vec<_>>()));
        self.unsup.extend(std::mem::take(&mut self.check.found));
        self.unsup.append(&mut canvas2d::MISSING_FONTS.lock().unwrap());
        for e in blitz_dom::util::SVG_ERRORS.lock().unwrap().drain(..) { let what = format!("svg: an inline <svg> that cannot be read, and so is not drawn ({e})"); if !self.unsup.contains(&what) { self.unsup.push(what); } }
        self.unsup.extend(blitz_dom::util::IMAGE_ERRORS.lock().unwrap().drain(..));
        self.unsup.sort(); self.unsup.dedup();
        if self.allow.iter().any(|a| a == "all") { return vec![]; }
        self.unsup.iter().filter(|u| !self.allow.iter().any(|a| u.starts_with(a.as_str()))).cloned().collect()
    }
    /// `id` comes, goes or moves: a text node changes no selector's result that is kept.
    fn queries_moved(&mut self, id: NodeId) {
        if !self.doc.get_node(id).is_some_and(|n| matches!(n.data, NodeData::Text(_))) { self.queries.moved(); }
    }
    fn place(&mut self, id: NodeId, at: &str) {
        let (p, before) = at.split_once(',').unwrap();
        let (p, before): (NodeId, i64) = (nid(p), before.parse().unwrap());
        self.queries_moved(id);
        let mut m = self.doc.mutate();
        if before >= 0 { m.insert_nodes_before(NodeId::from_u64(before as u64), &[id]) } else { m.append_children(p, &[id]) }
        drop(m);
        self.dirty = true;
    }
    fn info(&self, id: NodeId) -> String {
        let n = self.doc.get_node(id).unwrap();
        match &n.data {
            NodeData::Element(e) => {
                let attrs: serde_json::Map<String, Value> = e.attrs().iter().map(|a| (a.name.local.to_string(), Value::String(a.value.clone()))).collect();
                let kids: Vec<u64> = n.children.iter().copied().filter(|k| matches!(self.doc.get_node(*k).map(|x| &x.data), Some(NodeData::Element(_) | NodeData::Text(_)))).map(|k| k.as_u64()).collect();
                // mnext: what a <template> holds is a fragment of its own, `content`
                json!({ "t": 1, "content": e.template_contents.map(|k| k.as_u64()), "tag": e.name.local.to_string(), "svg": e.name.ns == ns!(svg), "attrs": attrs, "kids": kids, "p": n.parent.filter(|p| self.doc.get_node(*p).is_some_and(|x| x.is_element())).map(|p| p.as_u64()) }).to_string()
            }
            NodeData::Text(t) => json!({ "t": 3, "text": t.content, "p": n.parent.map(|p| p.as_u64()) }).to_string(),
            _ => json!({ "t": 8 }).to_string(),
        }
    }
    fn computed(&mut self, id: NodeId, prop: &str) -> String {
        self.fresh();
        let Some(n) = self.doc.get_node(id) else { return String::new() };
        let Some(cv) = n.primary_styles() else { return String::new() };
        if let Some(name) = prop.strip_prefix("--") {
            return cv.computed_value_to_string(PropertyDeclarationId::Custom(&style::Atom::from(name)));
        }
        // a shorthand of two longhands, which Chromium gives as the pair
        if matches!(prop, "background-position" | "mask-position") {
            let one = |p: &str| {
                let Ok(PropertyId::NonCustom(nc)) = PropertyId::parse_enabled_for_all_content(p) else { return String::new() };
                nc.as_longhand().map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).unwrap_or_default()
            };
            let (x, y) = (one(&format!("{prop}-x")), one(&format!("{prop}-y")));
            if !x.is_empty() && !y.is_empty() {
                return x.split(", ").zip(y.split(", ")).map(|(x, y)| format!("{x} {y}")).collect::<Vec<_>>().join(", ");
            }
        }
        if matches!(prop, "width" | "height") {
            let l = n.final_layout();
            let (w, h) = (l.size.width - l.padding.left - l.padding.right - l.border.left - l.border.right, l.size.height - l.padding.top - l.padding.bottom - l.border.top - l.border.bottom);
            let border_box = cv.computed_value_to_string(PropertyDeclarationId::Longhand(style::properties::LonghandId::BoxSizing)) == "border-box";
            let v = match (prop, border_box) { ("width", true) => l.size.width, ("width", false) => w, (_, true) => l.size.height, _ => h };
            return format!("{}px", v);
        }
        // a percentage in a transform is of the element's own box: getComputedStyle gives it in px (GSAP reads the
        // matrix, and `translate(-50%, -50%)` came out as a shift of 50px)
        // a grid's track lists are read as the sizes the tracks came out, as in Chromium (a tween starts from them)
        if matches!(prop, "grid-template-columns" | "grid-template-rows") {
            return self.doc.resolved_style_value(id, prop);
        }
        if matches!(prop, "transform" | "transform-origin" | "perspective-origin" | "translate") {
            // the box before it is rounded to whole pixels, in Chromium's 1/64 px: a shrink-to-fit box 71.67px wide
            // has its origin at 35.8359px there, not at 36px
            let l = n.unrounded_layout();
            let unit = |v: f32| (v * 64.0).ceil() / 64.0;
            let (w, h) = (unit(l.size.width), unit(l.size.height));
            if prop == "perspective-origin" {
                let o = &cv.get_box().perspective_origin;
                let px = |v: &style::values::computed::LengthPercentage, of: f32| v.resolve(style::values::computed::Length::new(of)).px();
                return format!("{}px {}px", px(&o.horizontal, w), px(&o.vertical, h));
            }
            if prop == "transform-origin" {
                let o = &cv.get_box().transform_origin;
                let px = |v: &style::values::computed::LengthPercentage, of: f32| v.resolve(style::values::computed::Length::new(of)).px();
                return format!("{}px {}px{}", six(px(&o.horizontal, w)), six(px(&o.vertical, h)), if o.depth.px() != 0.0 { format!(" {}px", o.depth.px()) } else { String::new() });
            }
            let Ok(PropertyId::NonCustom(nc)) = PropertyId::parse_enabled_for_all_content(prop) else { return String::new() };
            let Some(lh) = nc.as_longhand() else { return String::new() };
            let text = cv.computed_value_to_string(PropertyDeclarationId::Longhand(lh));
            if !text.contains('%') { return text; }
            let pct = |arg: &str, of: f32| -> String { let a = arg.trim(); match a.strip_suffix('%').and_then(|v| v.parse::<f32>().ok()) { Some(v) => format!("{}px", v / 100.0 * of), None => a.to_string() } };
            if prop == "translate" {
                let p: Vec<&str> = text.split_whitespace().collect();
                return p.iter().enumerate().map(|(i, a)| pct(a, if i == 0 { w } else { h })).collect::<Vec<_>>().join(" ");
            }
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some(open) = rest.find('(') {
                let name_start = rest[..open].rfind(|c: char| !(c.is_ascii_alphanumeric())).map_or(0, |i| i + 1);
                let Some(close) = rest[open..].find(')') else { break };
                let (name, args) = (&rest[name_start..open], &rest[open + 1..open + close]);
                out.push_str(&rest[..open + 1]);
                let parts: Vec<&str> = args.split(',').collect();
                let fixed: Vec<String> = match name {
                    "translate" | "translate3d" => parts.iter().enumerate().map(|(i, a)| match i { 0 => pct(a, w), 1 => pct(a, h), _ => a.trim().to_string() }).collect(),
                    "translateX" => parts.iter().map(|a| pct(a, w)).collect(),
                    "translateY" => parts.iter().map(|a| pct(a, h)).collect(),
                    _ => parts.iter().map(|a| a.trim().to_string()).collect(),
                };
                out.push_str(&fixed.join(", "));
                out.push(')');
                rest = &rest[open + close + 1..];
            }
            out.push_str(rest);
            return out;
        }
        let Ok(pid) = PropertyId::parse_enabled_for_all_content(prop) else { return String::new() };
        match pid.as_shorthand() {
            Err(PropertyDeclarationId::Longhand(l)) => cv.computed_value_to_string(PropertyDeclarationId::Longhand(l)),
            Ok(sh) => {
                let v: Vec<String> = sh.longhands().map(|l| cv.computed_value_to_string(PropertyDeclarationId::Longhand(l))).collect();
                if v.windows(2).all(|p| p[0] == p[1]) { v.into_iter().next().unwrap_or_default() } else { v.join(" ") }
            }
            _ => String::new(),
        }
    }
    /// The corners of an element's box on screen where a transform on the way up leaves the plane (as the painter
    /// projects them: `three_d` in blitz-paint); None where every one is flat
    fn corners_3d(&self, id: NodeId, corners: [(f64, f64); 4]) -> Option<[(f64, f64); 4]> {
        use style::computed_values::transform_style::T as Keep;
        let mut p = corners.map(|(x, y)| [x, y, 0.0, 1.0]);
        let (mut at, mut deep) = (Some(id), false);
        while let Some(n) = at.and_then(|i| self.doc.get_node(i)) {
            at = n.parent;
            let Some(styles) = n.primary_styles() else { continue };
            let parent = n.parent.and_then(|i| self.doc.get_node(i));
            let above = parent.and_then(|p| p.primary_styles());
            let keeps = above.as_ref().is_some_and(|s| s.get_box().transform_style == Keep::Preserve3d);
            let above_box = above.as_ref().zip(parent).map(|(s, p)| (s.get_box(), p.final_layout()));
            if let (Some((m, out_of_plane, z_shift)), Some(o)) = (blitz_dom::resolve_transform_4x4(styles.get_box(), n.final_layout(), above_box), self.doc.get_client_bounding_rect(n.id)) {
                deep |= out_of_plane || (keeps && z_shift);
                let l = n.final_layout().location;
                let (lx, ly) = (l.x as f64, l.y as f64);
                p = p.map(|[x, y, z, w]| {
                    let v = [x - o.x * w, y - o.y * w, z, w];
                    let mut q = [0.0; 4];
                    for (c, q) in q.iter_mut().enumerate() { *q = (0..4).map(|r| v[r] * m[r * 4 + c]).sum(); }
                    [q[0] + (o.x - lx) * q[3], q[1] + (o.y - ly) * q[3], q[2], q[3]]
                });
            }
            if !keeps { p = p.map(|[x, y, _, w]| [x, y, 0.0, w]); }
        }
        deep.then(|| p.map(|[x, y, _, w]| (x / w, y / w)))
    }
    /// `getBoundingClientRect()`: the box round what the element's own 2D transform and those above it make of its
    /// border box, as [x, y, width, height]
    fn screen_rect(&self, id: NodeId) -> Option<(f64, f64, f64, f64)> {
        let r = self.doc.get_client_bounding_rect(id)?;
        let mut p = [(r.x, r.y), (r.x + r.width, r.y), (r.x, r.y + r.height), (r.x + r.width, r.y + r.height)];
        if let Some(q) = self.corners_3d(id, p) {
            return Some(round_box(q));
        }
        let mut at = Some(id);
        while let Some(n) = at.and_then(|i| self.doc.get_node(i)) {
            if let (Some(t), Some(o)) = (n.transform().as_deref().copied(), self.doc.get_client_bounding_rect(n.id)) {
                let c = t.as_coeffs();
                p = p.map(|(x, y)| { let (x, y) = (x - o.x, y - o.y); (o.x + c[0] * x + c[2] * y + c[4], o.y + c[1] * x + c[3] * y + c[5]) });
            }
            at = n.parent;
        }
        Some(round_box(p))
    }
    fn host(&mut self, cmd: &str, a: &str, b: &str) -> String {
        let id = || nid(a);
        match cmd {
            "info" => self.info(id()),
            "root" => self.doc.root_element().id.as_u64().to_string(),
            "win" => format!("{},{}", self.w, self.h),
            // the length of an SVG path, all its pieces together, and the point at a distance along it
            "fontsin" => { self.doc.release_fonts(); self.dirty = true; String::new() }
            "pathlen" => skia_safe::Path::from_svg(a).map(|p| { let mut m = skia_safe::PathMeasure::new(&p, false, Some(PATH_RES)); let mut len = 0.0; loop { len += m.length(); if !m.next_contour() { break; } } len.to_string() }).unwrap_or("0".into()),
            "pathpoint" => skia_safe::Path::from_svg(a).and_then(|p| {
                let mut m = skia_safe::PathMeasure::new(&p, false, Some(PATH_RES));
                let mut at: f32 = b.parse().unwrap_or(0.0);
                loop {
                    let len = m.length();
                    if at <= len { return m.pos_tan(at.max(0.0)).map(|(pt, _)| format!("{},{}", pt.x, pt.y)); }
                    let end = m.pos_tan(len);
                    if !m.next_contour() { return end.map(|(pt, _)| format!("{},{}", pt.x, pt.y)); }
                    at -= len;
                }
            }).unwrap_or("0,0".into()),
            // the box of an SVG path's geometry: left, top, right, bottom
            "pathbox" => skia_safe::Path::from_svg(a).map(|p| { let b = p.compute_tight_bounds(); format!("{},{},{},{}", b.left, b.top, b.right, b.bottom) }).unwrap_or("0,0,0,0".into()),
            "svglength" => { self.fresh(); self.doc.svg_text_length(id()).unwrap_or(0.0).to_string() }
            "svgbbox" => { self.fresh(); self.doc.svg_bbox(id()).map(|b| format!("{},{},{},{}", b[0], b[1], b[2], b[3])).unwrap_or("0,0,0,0".into()) }
            "isprop" => (PropertyId::parse_enabled_for_all_content(a).is_ok() as u8).to_string(),
            // whether a value a script gives a property is one the engine takes. A browser leaves the style as it
            // was when it is not (GSAP writes `inset(10% 0 0 4.2 round 5px)` half way between two shapes).
            "cssok" => {
                if b.contains(['{', '}', ';']) { return "1".into(); }
                let before = blitz_dom::util::CSS_ERRORS.lock().unwrap().len();
                let _ = self.doc.make_stylesheet(format!("mnext-probe{{{a}:{b}}}"), style::stylesheets::Origin::Author);
                let mut errs = blitz_dom::util::CSS_ERRORS.lock().unwrap();
                let bad = errs.len() > before;
                errs.truncate(before);
                if bad { note(format!("a script gave `{a}` a value that is not understood, and it was left as it was: {}", b.chars().take(60).collect::<String>())); }
                (!bad as u8).to_string()
            }
            "cs" => self.computed(id(), b),
            "rect" => { self.fresh(); self.screen_rect(id()).map(|r| format!("{},{},{},{}", r.0, r.1, r.2, r.3)).unwrap_or("0,0,0,0".into()) }
            "box" => { self.fresh(); let l = self.doc.get_node(id()).unwrap().final_layout(); format!("{},{},{},{}", l.location.x, l.location.y, l.size.width, l.size.height) }
            "text" => self.doc.get_node(id()).map(|n| n.text_content()).unwrap_or_default(),
            // a copy of a node of a <template>, with nodes of its own, so that it can be searched before it is put in
            "clone" => { self.queries.moved(); let mut m = self.doc.mutate(); m.deep_clone_node(id()).as_u64().to_string() }
            "settext" => {
                if !self.doc.get_node(id()).is_some_and(|n| n.children.iter().all(|k| self.doc.get_node(*k).is_some_and(|k| matches!(k.data, NodeData::Text(_))))) { self.queries.moved(); }
                let mut m = self.doc.mutate();
                m.remove_and_drop_all_children(id());
                // an element emptied of its text keeps an empty text node (the page does not see it): without one the
                // line that was there stays drawn
                let t = if b.is_empty() { let t = m.create_text_node(""); m.append_children(id(), &[t]); None } else { let t = m.create_text_node(b); m.append_children(id(), &[t]); Some(t) };
                drop(m);
                self.dirty = true;
                t.map(|t| t.as_u64().to_string()).unwrap_or_default()
            }
            "qsa" => {
                let out = match self.queries.all(&self.doc, id(), b) { Some(v) => v.clone(), None => { self.unsup.push(format!("selector {b}")); String::new() } };
                self.queries.tidy(b);
                out
            }
            // the element itself is tested; one that is not in the document matches nothing
            "matches" => {
                let (mut top, root) = (id(), self.doc.root_node().id);
                while let Some(p) = self.doc.get_node(top).and_then(|n| n.parent) { top = p; }
                ((top == root && self.doc.matches_selector(id(), b).unwrap_or(false)) as u8).to_string()
            }
            "new" => {
                let j: Value = serde_json::from_str(b).unwrap();
                let attrs = j["attrs"].as_object().unwrap().iter().map(|(k, v)| Attribute { name: attr_name(k), value: v.as_str().unwrap().to_string() }).collect();
                let mut m = self.doc.mutate();
                let n = m.create_element(qual(j["tag"].as_str().unwrap(), j["svg"].as_bool().unwrap_or(false)), attrs);
                drop(m);
                if j["attrs"]["src"].is_string() || j["attrs"]["srcset"].is_string() { self.show_img(n); }
                self.place(n, a);
                n.as_u64().to_string()
            }
            "newtext" => { let mut m = self.doc.mutate(); let n = m.create_text_node(b); drop(m); self.place(n, a); n.as_u64().to_string() }
            "move" => { self.queries_moved(id()); let mut m = self.doc.mutate(); m.remove_node(id()); drop(m); self.place(id(), b); String::new() }
            "scroll" => { self.fresh(); let (x, y) = b.split_once(',').map(|(x, y)| (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0))).unwrap_or((0.0, 0.0)); /* Chromium keeps a scroll offset in whole pixels at this scale */ self.doc.scroll_to(id(), f64::round(x), f64::round(y), blitz_dom::ScrollBehavior::Instant); self.dirty = true; String::new() }
            "scrolled" => { self.doc.get_node(id()).map(|n| { let o = n.scroll_offset(); format!("{},{}", o.x, o.y) }).unwrap_or("0,0".into()) }
            "remove" => { self.queries_moved(id()); let mut m = self.doc.mutate(); m.remove_node(id()); drop(m); self.dirty = true; String::new() }
            "imgsrc" => self.doc.image_source(id()).map(|(src, d)| format!("{d}\n{src}")).unwrap_or_default(),
            "unsup" => { self.unsup.push(a.to_string()); String::new() }
            "log" => { if a != "log" || std::env::var("MNEXT_LOG").is_ok() { eprintln!("[page {a}] {b}"); } String::new() }
            _ => panic!("host: {cmd}"),
        }
    }
}

fn host(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let mut s = |i| args.get(i).to_rust_string_lossy(scope);
    let (cmd, a, b, ops) = (s(0), s(1), s(2), s(3));
    let st = st();
    st.calls += 1;
    st.apply(&ops);
    let out = st.host(&cmd, &a, &b);
    let v = v8::String::new(scope, &out).unwrap();
    rv.set(v.into());
}

/// What media.js asks: an image's or a video's size, and to bring a video to its frame.
fn mediacall(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let st = st();
    let t = Instant::now();
    let cmd = args.get(0).to_rust_string_lossy(scope);
    let s = |i, scope: &mut v8::HandleScope| args.get(i).to_rust_string_lossy(scope);
    let n = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(-1.0);
    if cmd == "bytes" {
        // a file of the project, for fetch(); what is missing or outside the project is recorded by Files
        let p = st.file(&s(1, scope));
        if let Ok(b) = std::fs::read(&p) { let store = v8::ArrayBuffer::new_backing_store_from_vec(b).make_shared(); rv.set(v8::ArrayBuffer::with_backing_store(scope, &store).into()); }
        return;
    }
    let out = match cmd.as_str() {
        "img" => {
            let src = s(1, scope);
            let p = st.image_file(&src);
            st.media.pic(&p).map(|i| format!("{},{},{}", st.media.pics[i].w, st.media.pics[i].h, i)).unwrap_or_default() }
        "video" => { let p = st.file(&s(1, scope)); st.media.probe(&p).map(|(w, h, d, sound)| format!("{w},{h},{d},{}", sound as u8)).unwrap_or_default() }
        "seek" => {
            let (vid, node, p, at) = (n(1, scope) as u32, n(2, scope) as i64, st.file(&s(3, scope)), n(4, scope));
            if st.media.video(vid, &p, at).is_none() { st.unsup.push(format!("video {} cannot be decoded", p.display())); }
            st.show_video(vid, node);
            String::new()
        }
        "show" => { st.show_video(n(1, scope) as u32, n(2, scope) as i64); String::new() }
        "poster" => {
            let (node, src) = (NodeId::from_u64(n(1, scope) as u64), s(2, scope));
            st.show_picture(node, &src, 1.0);
            if let Some(node) = st.doc.get_node_mut(node) { node.relayout(); }
            String::new()
        }
        "unsup" => { st.unsup.push(s(1, scope)); String::new() }
        "note" => { note(s(1, scope)); String::new() }
        c => panic!("media: {c}"),
    };
    st.media_ms += t.elapsed().as_secs_f64() * 1e3;
    let v = v8::String::new(scope, &out).unwrap();
    rv.set(v.into());
}

fn c2d(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let cmd = args.get(0).to_rust_string_lossy(scope);
    let st = st();
    let out = match cmd.as_str() {
        "unsup" => { st.unsup.push(args.get(1).to_rust_string_lossy(scope)); String::new() }
        "get" | "put" => {
            let num = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(0.0) as i32;
            let (cid, x, y, w, h) = (num(1, scope) as u32, num(2, scope), num(3, scope), num(4, scope), num(5, scope));
            let arr = v8::Local::<v8::ArrayBufferView>::try_from(args.get(6)).unwrap();
            let mut data = vec![0u8; (w * h * 4) as usize];
            if cmd == "put" { arr.copy_contents(&mut data); }
            st.use_skia();
            if let Some(c) = st.canvases.get_mut(&cid) { c.rect_pixels(x, y, w, h, &mut data, cmd == "put"); }
            if cmd == "get" {
                let store = arr.buffer(scope).unwrap().get_backing_store();
                // SAFETY: the view is w*h*4 bytes of this store, made by the caller for this read
                unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), (store.data().unwrap().as_ptr() as *mut u8).add(arr.byte_offset()), data.len().min(arr.byte_length())) };
            }
            String::new()
        }
"color" => canvas2d::canonical(&args.get(1).to_rust_string_lossy(scope)),
        "matrix" | "url" | "inpath" => {
            let num = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(0.0);
            let cid = num(1, scope) as u32;
            st.use_skia();
            let kind = args.get(2).to_rust_string_lossy(scope);
            let (x, y, evenodd, stroke) = (num(2, scope) as f32, num(3, scope) as f32, args.get(4).boolean_value(scope), args.get(5).boolean_value(scope));
            let quality = num(3, scope);
            st.canvases.get_mut(&cid).map(|c| match cmd.as_str() {
                "matrix" => c.transform(),
                "url" => c.file(&kind, quality),
                _ => (c.hit(x, y, evenodd, stroke) as u8).to_string(),
            }).unwrap_or_default()
        }
        "measure" => { let (cid, text) = (args.get(1).number_value(scope).unwrap() as u32, args.get(2).to_rust_string_lossy(scope)); st.c2d("measure", cid, -1.0, 0, 0, &[], &text) }
        _ => {
            let num = |i, scope: &mut v8::HandleScope| args.get(i).number_value(scope).unwrap_or(-1.0);
            let (cid, node, w, h, n) = (num(1, scope) as u32, num(2, scope), num(3, scope) as i32, num(4, scope) as i32, num(6, scope) as usize);
            let arr = v8::Local::<v8::ArrayBufferView>::try_from(args.get(5)).unwrap();
            let mut buf = vec![0f64; n];
            // SAFETY: a Vec<f64> of n numbers is n * 8 initialized bytes
            arr.copy_contents(unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, n * 8) });
            let strs = args.get(7).to_rust_string_lossy(scope);
            st.c2d("run", cid, node, w, h, &buf, &strs)
        }
    };
    let v = v8::String::new(scope, &out).unwrap();
    rv.set(v.into());
}

/// `__gl(op, context, ...arguments)`: one WebGL call.
fn glcall(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let op = args.get(0).to_rust_string_lossy(scope);
    let cid = args.get(1).number_value(scope).unwrap_or(0.0) as u32;
    let t = Instant::now();
    let mut a = Vec::with_capacity(args.length() as usize);
    for i in 2..args.length() {
        let v = args.get(i);
        a.push(if v.is_number() { gl::Arg::Num(v.number_value(scope).unwrap()) } else if v.is_boolean() { gl::Arg::Num(v.is_true() as u8 as f64) } else if v.is_string() { gl::Arg::Str(v.to_rust_string_lossy(scope)) }
            else if let Ok(view) = v8::Local::<v8::ArrayBufferView>::try_from(v) {
                let (len, off) = (view.byte_length(), view.byte_offset());
                let store = view.buffer(scope).map(|b| b.get_backing_store());
                // the pointer stays good for the call: the page's array holds the store
                match store.as_ref().and_then(|s| s.data()) { Some(p) if len > 0 => gl::Arg::Bytes(unsafe { (p.as_ptr() as *mut u8).add(off) }, len), _ => gl::Arg::Null }
            } else if let Ok(b) = v8::Local::<v8::ArrayBuffer>::try_from(v) {
                let store = b.get_backing_store();
                match store.data() { Some(p) if b.byte_length() > 0 => gl::Arg::Bytes(p.as_ptr() as *mut u8, b.byte_length()), _ => gl::Arg::Null }
            } else { gl::Arg::Null });
    }
    if std::env::var_os("MNEXT_GL_TRACE").is_some() {
        eprintln!("gl {op} {}", a.iter().map(|x| match x { gl::Arg::Num(n) => n.to_string(), gl::Arg::Str(s) => format!("{:?}", &s[..s.len().min(40)]), gl::Arg::Bytes(_, l) => format!("<{l} bytes>"), gl::Arg::Null => "null".into() }).collect::<Vec<_>>().join(" "));
    }
    let num = |i: usize| match a.get(i) { Some(gl::Arg::Num(n)) => *n, _ => 0.0 };
    let State { gl_dir, driver, gls, gl_nodes, canvases, unsup, canvas_ms, gr, skia_with_webgl, media, .. } = st();
    let ret = match op.as_str() {
        "unsup" => { if let Some(gl::Arg::Str(s)) = a.first() { unsup.push(s.clone()); } gl::Ret::None }
        "new" => {
            if driver.is_none() { match gl::Driver::load(gl_dir) { Ok(d) => *driver = Some(d), Err(e) => { rv.set(v8::String::new(scope, &e).unwrap().into()); return; } } }
            // the page draws on the card: Skia joins it there, the device being open already
            if *skia_with_webgl && gr.is_none() && driver.as_ref().unwrap().gpu { *gr = driver.as_mut().unwrap().skia().ok(); }
            match gl::Gl::new(driver.as_mut().unwrap(), cid, num(0) as u32, num(2) as i32, num(3) as i32, num(4) != 0.0, num(5) != 0.0, num(6) != 0.0, num(7) != 0.0, num(8) != 0.0) {
                Ok(g) => { gls.insert(cid, g); if num(1) >= 0.0 { gl_nodes.insert(cid, num(1) as u64); } gl::Ret::Str(String::new()) }
                Err(e) => gl::Ret::Str(e),
            }
        }
        _ => match (gls.get_mut(&cid), driver.as_mut()) {
            (Some(g), _) if op == "node" => { if num(0) >= 0.0 { gl_nodes.insert(cid, num(0) as u64); g.dirty = true; } gl::Ret::None }
            (Some(g), Some(d)) if op == "resize" => { g.resize(d, num(0) as i32, num(1) as i32); g.dirty = true; gl::Ret::None }
            (Some(g), Some(d)) => match {
                // a 2D canvas as a texture: with Skia on the card its pixels are read under Skia's context, before this one takes over
                let mut pre = None;
                if let (Some(gr), Some(gl::Arg::Str(_)), Some(gl::Arg::Num(c))) = (gr.as_ref(), a.get(8), a.get(9).filter(|c| matches!(c, gl::Arg::Num(c) if *c < 1e6))) { d.use_skia(gr); pre = canvases.get_mut(&(*c as u32)).map(|c| (c.w, c.h, c.page_pixels())); }
                g.call(d, &op, &a, &mut |c| if pre.is_some() { pre.take() } else if c >= 1_000_000 { media.source(c).map(|p| (p.w as i32, p.h as i32, p.rgba.to_vec())) } else { canvases.get_mut(&c).map(|c| (c.w, c.h, c.page_pixels())) })
            } {
                gl::Ret::Str(s) if s.starts_with('\u{1}') => { unsup.push(format!("webgl.{op}")); gl::Ret::None }
                r => r,
            },
            _ => gl::Ret::None,
        },
    };
    *canvas_ms += t.elapsed().as_secs_f64() * 1e3;
    match ret {
        gl::Ret::None => {}
        gl::Ret::Num(n) => rv.set(v8::Number::new(scope, n).into()),
        gl::Ret::Str(s) => rv.set(v8::String::new(scope, &s).unwrap().into()),
    }
}

/// `__gpu(op, description, bytes)`: one WebGPU call.
fn gpucall(scope: &mut v8::HandleScope, args: v8::FunctionCallbackArguments, mut rv: v8::ReturnValue) {
    let op = args.get(0).to_rust_string_lossy(scope);
    let v: Value = serde_json::from_str(&args.get(1).to_rust_string_lossy(scope)).unwrap_or(Value::Null);
    let st = st();
    if op == "unsup" { st.unsup.push(v["m"].as_str().unwrap_or("webgpu").to_string()); return; }
    if op == "init" {
        if st.gpu.is_none() { match gpu::Gpu::new(&st.gl_dir, st.real_gpu) { Ok(g) => st.gpu = Some(g), Err(e) => { rv.set(v8::String::new(scope, &e).unwrap().into()); return; } } }
        rv.set(v8::String::new(scope, &st.gpu.as_ref().unwrap().info).unwrap().into());
        return;
    }
    let Some(g) = st.gpu.as_mut() else { return };
    let a = args.get(2);
    // the pointer stays good for the call: the page's array holds the store
    let store = if let Ok(view) = v8::Local::<v8::ArrayBufferView>::try_from(a) { view.buffer(scope).map(|b| (b.get_backing_store(), view.byte_offset(), view.byte_length())) }
        else if let Ok(b) = v8::Local::<v8::ArrayBuffer>::try_from(a) { Some((b.get_backing_store(), 0, b.byte_length())) } else { None };
    // SAFETY: the range is inside the backing store, which `store` keeps alive
    let bytes: Option<&[u8]> = store.as_ref().and_then(|(s, off, len)| s.data().filter(|_| *len > 0).map(|p| unsafe { std::slice::from_raw_parts((p.as_ptr() as *const u8).add(*off), *len) }));
    if std::env::var_os("MNEXT_GPU_TRACE").is_some() { eprintln!("gpu {op} {} {}", v.to_string().chars().take(300).collect::<String>(), bytes.map(|b| if b.len() <= 16 { format!("{b:?}") } else { format!("<{} bytes>", b.len()) }).unwrap_or_default()); }
    let r = if op == "externalImage" {
        match st.media.source(v["source"].as_u64().unwrap_or(0) as u32) { Some(p) => { let (w, h, px) = (p.w, p.h, p.rgba.clone()); g.external_image(&v, w, h, &px) } None => st.unsup.push("webgpu: copyExternalImageToTexture from an image that is not loaded".into()) }
        gpu::Ret::None
    } else { g.call(&op, &v, bytes) };
    st.unsup.append(&mut g.take_errors());
    match r {
        gpu::Ret::None => {}
        gpu::Ret::Str(s) => rv.set(v8::String::new(scope, &s).unwrap().into()),
        gpu::Ret::Bytes(b) => { let store = v8::ArrayBuffer::new_backing_store_from_vec(b).make_shared(); rv.set(v8::ArrayBuffer::with_backing_store(scope, &store).into()); }
    }
}

thread_local! {
    /// The modules loaded so far: (identity hash, path, module).
    static MODS: std::cell::RefCell<Vec<(i32, String, v8::Global<v8::Module>)>> = const { std::cell::RefCell::new(Vec::new()) };
    static MOD_FILES: std::cell::RefCell<Option<Arc<Files>>> = const { std::cell::RefCell::new(None) };
}
/// `spec` as imported from the file at `base`, as a path from the project root.
fn module_path(base: &str, spec: &str) -> String {
    let mut parts: Vec<&str> = if spec.starts_with('/') { vec![] } else { let mut p: Vec<&str> = base.split('/').filter(|x| !x.is_empty()).collect(); p.pop(); p };
    for x in spec.split('/') { match x { "" | "." => {}, ".." => { parts.pop(); }, x => parts.push(x) } }
    format!("/{}", parts.join("/"))
}
thread_local! { /// The page's import map: what a bare name, or a prefix ending in a slash, stands for.
    static IMPORTS: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(vec![]) }; }
fn mapped(spec: &str) -> String {
    IMPORTS.with(|m| { let m = m.borrow();
        if let Some(x) = m.iter().find(|x| x.0 == spec) { return x.1.clone(); }
        m.iter().filter(|x| x.0.ends_with('/') && spec.starts_with(&x.0)).max_by_key(|x| x.0.len()).map(|x| format!("{}{}", x.1, &spec[x.0.len()..])).unwrap_or(spec.to_string()) })
}
/// Set when the page's HTML or a style sheet names an animation or a transition. Those start when a style changes,
/// so a worker that begins in the middle of the video first goes through the frames before its own.
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
static TIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// A page with `will-change`: how a frame looks depends on the frames before it (the raster scale of a layer).
static HISTORY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn note_history(text: &str) { if text.contains("will-change") || text.contains("willChange") { HISTORY.store(true, std::sync::atomic::Ordering::Relaxed); } }
/// What the workers that take pieces of a video share: the number of the next piece and, for a page whose pieces are
/// checked where they meet, what the first frame of each piece looked like to the worker that jumped to it and to the
/// one that came to it from the frame before.
struct Pieces { next: &'static AtomicU64, bad: &'static AtomicU64, seams: &'static [AtomicU64] }
static PIECES: std::sync::OnceLock<Pieces> = std::sync::OnceLock::new();
impl Pieces {
    /// In memory that a forked process shares with this one or, with a file, any process that opens it.
    #[cfg(unix)]
    fn shared(frames: u32, file: Option<&std::path::Path>) -> Pieces {
        use std::os::fd::AsRawFd;
        let n = 2 + 2 * frames as usize;
        let file = file.map(|f| { let f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(f).unwrap(); f.set_len(n as u64 * 8).unwrap(); f });
        let (kind, fd) = match &file { Some(f) => (libc::MAP_SHARED, f.as_raw_fd()), None => (libc::MAP_SHARED | libc::MAP_ANONYMOUS, -1) };
        // SAFETY: a fresh mapping of that many words, aligned to a page, zeros to begin with, never taken away
        let all = unsafe {
            let p = libc::mmap(std::ptr::null_mut(), n * 8, libc::PROT_READ | libc::PROT_WRITE, kind, fd, 0);
            assert!(p != libc::MAP_FAILED);
            std::slice::from_raw_parts(p as *const AtomicU64, n)
        };
        Pieces { next: &all[0], bad: &all[1], seams: &all[2..] }
    }
    /// Windows: this process's own memory, which is enough for its one worker (see `workers` in `main`).
    #[cfg(windows)]
    fn shared(frames: u32, file: Option<&std::path::Path>) -> Pieces {
        assert!(file.is_none(), "MNEXT_PIECES: processes do not share memory on Windows yet");
        let all: &'static [AtomicU64] = Box::leak((0..2 + 2 * frames as usize).map(|_| AtomicU64::new(0)).collect::<Box<[_]>>());
        Pieces { next: &all[0], bad: &all[1], seams: &all[2..] }
    }
    fn take(&self, len: u32, frames: u32) -> Option<(u32, u32, u32)> {
        let i = self.next.fetch_add(1, SeqCst) as u32;
        (i < frames.div_ceil(len)).then(|| (i, i * len, ((i + 1) * len).min(frames)))
    }
    /// Frame `f`, the first of a piece, as drawn after a jump or after the frame before it.
    fn seam(&self, f: u32, jumped: bool, pixels: &[u8]) {
        let mut h = 0xcbf29ce484222325u64;
        for c in pixels.chunks_exact(8) { h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x517cc1b727220a95); }
        let (h, at) = (h | 1, 2 * f as usize);
        self.seams[at + jumped as usize].store(h, SeqCst);
        let other = self.seams[at + !jumped as usize].load(SeqCst);
        if other != 0 && other != h { self.bad.store(1, SeqCst); }
    }
}
/// Set for a second go at a page whose frames turned out to depend on the ones before: every worker goes through all of
/// them up to its share.
fn straight() -> bool { std::env::var_os("MNEXT_STRAIGHT").is_some() }

/// The machine's fonts, where Chromium would use them: for the generic families, for emoji, and for the letters of
/// other scripts that the page's text has. fontconfig is asked, as Chromium asks it, so the answer is the machine's
/// and a page that leans on it is drawn the same only next to a Chromium on the same machine. Returns the files
/// under the names the checker knows them by ("sans-serif", ..., and "*" for a fallback). Without fontconfig, or
/// with `MNEXT_SYSTEM_FONTS=0`, nothing is added and such text stays a finding.
fn system_fonts(ctx: &mut FontContext, html: &str) -> Vec<(String, Vec<u8>)> {
    use blitz_dom::fontique::{FontInfoOverride, FontWeight, GenericFamily, Script};
    let mut out = vec![];
    if std::env::var("MNEXT_SYSTEM_FONTS").is_ok_and(|v| v == "0") { return out; }
    // the file fontconfig answers a pattern with, and whether that face is a bold one
    let fc = |pattern: &str| -> Option<(bool, Vec<u8>)> {
        let text = fonts::matched("%{weight}\n%{file}", pattern)?;
        let (weight, path) = text.split_once('\n')?;
        if path.trim().is_empty() { return None; }
        Some((weight.trim().parse::<f32>().unwrap_or(80.0) >= 180.0, std::fs::read(path.trim()).ok()?))
    };
    // Every font goes in under a name of its own, so a page's @font-face of the same family cannot stand in for it.
    let mut names = vec![];
    // Chromium's standard fonts on Linux are these names, which fontconfig answers with what the machine has
    for (generic, css, asked) in [(GenericFamily::SansSerif, "sans-serif", "Arial"), (GenericFamily::Serif, "serif", "Times New Roman"), (GenericFamily::Monospace, "monospace", "Courier New"), (GenericFamily::SystemUi, "system-ui", "system-ui")] {
        let name = format!("mnext {css}");
        let mut seen: Vec<Vec<u8>> = vec![];
        for style in ["", ":bold", ":italic", ":bold:italic"] {
            let Some((_, bytes)) = fc(&format!("{asked}{style}")) else { continue };
            if seen.contains(&bytes) { continue; }
            // the regular file first: the checker reads a family's letters from it, canvas text takes all four
            out.push((css.to_string(), bytes.clone()));
            seen.push(bytes.clone());
            ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some(&name), ..Default::default() }));
        }
        // and the family's other weights, which Chromium has too (a 600 takes the semibold file when there is one)
        let family = fonts::matched("%{family[0]}", asked).unwrap_or_default();
        if !family.trim().is_empty() {
            for path in fonts::listed("%{file}\n", &format!(":family={}", family.trim())).unwrap_or_default().lines().take(40) {
                let Ok(bytes) = std::fs::read(path.trim()) else { continue };
                if seen.contains(&bytes) { continue; }
                seen.push(bytes.clone());
                ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some(&name), ..Default::default() }));
            }
        }
        // by name, because a generic family always has the machine's own list after ours (see GENERIC_NAMES)
        if let Some(id) = ctx.collection.family_id(&name) {
            ctx.collection.set_generic_families(generic, std::iter::once(id));
            names.push((generic, name));
        }
    }
    let _ = blitz_dom::util::GENERIC_NAMES.set(names);
    // Where `monospace` comes first in the list, Chromium asks fontconfig for that name itself too, after the list and
    // before a font for the character alone: in the regular style that adds nothing, in bold or italic it is this file
    for style in [":bold", ":italic", ":bold:italic"] {
        let Some((_, bytes)) = fc(&format!("monospace{style}")) else { continue };
        if out.iter().any(|f| f.1 == bytes) { continue; }
        // (under its own name: no other text falls back to it, nor does canvas text)
        out.push((blitz_dom::util::MONOSPACE_ITSELF.into(), bytes.clone()));
        ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some(blitz_dom::util::MONOSPACE_ITSELF), ..Default::default() }));
    }
    // Emoji: clusters shown as emoji take this font first (see vendor/parley); fontconfig's own list follows it.
    #[cfg(not(target_os = "macos"))]
    let emoji = fc("emoji");
    // (macOS: that file is near 200 MB, so only for a page that writes or spells out a character that could be one)
    #[cfg(target_os = "macos")]
    let emoji = if html.contains("&#") || html.contains("\\u") || html.chars().any(|c| c as u32 >= 0x2030) { fc("emoji") } else { None };
    if let Some((_, bytes)) = emoji {
        out.push(("*".into(), bytes.clone()));
        let ids: Vec<_> = ctx.collection.register_fonts(bytes.into(), Some(FontInfoOverride { family_name: Some("mnext emoji"), ..Default::default() })).into_iter().map(|f| f.0).collect();
        ctx.collection.set_generic_families(GenericFamily::Emoji, ids.into_iter());
    }
    // A letter or sign none of the page's fonts has: Chromium asks fontconfig for a font that has that character,
    // takes the one file it answers, and thickens or slants it itself when the text is bold or italic and the
    // file is not. So each such file is a family of its own here, marked regular so that bold text thickens it.
    let mut files: Vec<(Vec<u8>, Vec<blitz_dom::fontique::FamilyId>)> = vec![];
    let mut fallback = |ctx: &mut FontContext, out: &mut Vec<(String, Vec<u8>)>, c: char| -> Vec<blitz_dom::fontique::FamilyId> {
        let Some((bold, bytes)) = fc(&format!(":charset={:x}:scalable=true", c as u32)) else { return vec![] };
        if let Some(f) = files.iter().find(|f| f.0 == bytes) { return f.1.clone(); }
        out.push(("*".into(), bytes.clone()));
        let name = format!("mnext fallback {}", files.len());
        let weight = if bold { None } else { Some(FontWeight::new(390.0)) };
        let ids: Vec<_> = ctx.collection.register_fonts(bytes.clone().into(), Some(FontInfoOverride { family_name: Some(&name), weight, ..Default::default() })).into_iter().map(|f| f.0).collect();
        files.push((bytes, ids.clone()));
        ids
    };
    // signs shown as text (arrows, check marks, stars) take the script of the letters around them
    let mut signs: Vec<blitz_dom::fontique::FamilyId> = vec![];
    let mut asked: Vec<char> = vec![];
    // (also those a script or an entity spells out: "\u2713", "\u{2713}", "&#10003;", "&#x2713;")
    let spelled = |mark: &str, radix: u32| {
        html.split(mark).skip(1).filter_map(move |rest| {
            let digits: String = rest.trim_start_matches('{').chars().take(5).take_while(|c| c.is_digit(radix)).collect();
            u32::from_str_radix(&digits, radix).ok().and_then(char::from_u32)
        }).collect::<Vec<_>>()
    };
    let named: Vec<char> = [("&larr;", '\u{2190}'), ("&uarr;", '\u{2191}'), ("&rarr;", '\u{2192}'), ("&darr;", '\u{2193}'), ("&harr;", '\u{2194}'), ("&rArr;", '\u{21d2}'), ("&check;", '\u{2713}'), ("&cross;", '\u{2717}'), ("&starf;", '\u{2605}'), ("&star;", '\u{2606}')]
        .iter().filter(|e| html.contains(e.0)).map(|e| e.1).collect();
    let written = [spelled("\\u", 16), spelled("&#x", 16), spelled("&#", 10), named].concat();
    for c in html.chars().chain(written).filter(|c| matches!(*c as u32, 0x2070..=0x2bff | 0x3000..=0x303f | 0x1f000..=0x1faff)) {
        // Chromium asks for each sign's font by itself. These are drawn by the emoji font (Unicode's
        // Emoji_Presentation and the keycap mark): the file fontconfig has for one must not take other signs.
        if asked.contains(&c) || asked.len() > 200 || matches!(c as u32, 0x20e3 | 0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe | 0x2614..=0x2615 | 0x2648..=0x2653
            | 0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd | 0x2705 | 0x270a..=0x270b
            | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55 | 0x1f1e6..=0x1f1ff | 0x1f300..=0x1faff) { continue; }
        asked.push(c);
        for id in fallback(ctx, &mut out, c) { if !signs.contains(&id) { signs.push(id); } }
    }
    // the scripts of the page's own text, each with the font fontconfig gives for its first letter
    let script = |c: char| -> Option<&'static [u8; 4]> {
        Some(match c as u32 {
            0x0370..=0x03ff | 0x1f00..=0x1fff => b"Grek", 0x0400..=0x052f => b"Cyrl", 0x0590..=0x05ff => b"Hebr",
            0x0600..=0x06ff | 0x0750..=0x077f | 0xfb50..=0xfdff | 0xfe70..=0xfeff => b"Arab", 0x0900..=0x097f => b"Deva", 0x0e00..=0x0e7f => b"Thai",
            0x3040..=0x309f => b"Hira", 0x30a0..=0x30ff => b"Kana", 0x1100..=0x11ff | 0x3130..=0x318f | 0xac00..=0xd7af => b"Hang",
            0x2e80..=0x2fdf | 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x2ffff => b"Hani",
            _ => return None,
        })
    };
    let mut done: Vec<&[u8; 4]> = vec![];
    for c in html.chars() {
        let Some(tag) = script(c) else { continue };
        if done.contains(&tag) { continue; }
        done.push(tag);
        let mut ids = fallback(ctx, &mut out, c);
        for id in &signs { if !ids.contains(id) { ids.push(*id); } }
        ctx.collection.set_fallbacks(Script::from_bytes(*tag), ids.into_iter());
    }
    for tag in [b"Latn", b"Zyyy", b"Zinh", b"Zzzz"] {
        let key = Script::from_bytes(*tag);
        let mut ids = signs.clone();
        for id in ctx.collection.fallback_families(key).collect::<Vec<_>>() { if !ids.contains(&id) { ids.push(id); } }
        ctx.collection.set_fallbacks(key, ids.into_iter());
    }
    out
}

/// Whether a script names a CSS property that begins with `word`. A longer name that only ends so is another thing:
/// GSAP's own `_animationCycle` is in every copy of it a page brings along.
fn names(script: &str, word: &str) -> bool {
    script.match_indices(word).any(|(i, _)| !script[..i].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$'))
}
fn note_timed(text: &[u8]) { let t = String::from_utf8_lossy(text); note_history(&t); if t.contains("@keyframes") || t.contains("transition") || t.contains("animation") { TIMED.store(true, std::sync::atomic::Ordering::Relaxed); } }
/// What the result says without stopping the render.
static NOTES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
fn note(n: String) { let mut l = NOTES.lock().unwrap(); if !l.contains(&n) { l.push(n); } }
thread_local! { static MISSING_SCRIPTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) }; }
thread_local! { /// Promises rejected with nothing handling them: (the promise, what it was rejected with).
    static REJECTED: std::cell::RefCell<Vec<(i32, String)>> = const { std::cell::RefCell::new(vec![]) }; }
extern "C" fn on_reject(msg: v8::PromiseRejectMessage) {
    // SAFETY: called by V8 inside a context
    let scope = &mut unsafe { v8::CallbackScope::new(&msg) };
    let id = msg.get_promise().get_identity_hash().get();
    match msg.get_event() {
        v8::PromiseRejectEvent::PromiseRejectWithNoHandler => { let v = msg.get_value().map(|v| v.to_rust_string_lossy(scope)).unwrap_or_default(); REJECTED.with(|r| r.borrow_mut().push((id, v.chars().take(160).collect()))); }
        v8::PromiseRejectEvent::PromiseHandlerAddedAfterReject => REJECTED.with(|r| r.borrow_mut().retain(|x| x.0 != id)),
        _ => {}
    }
}
/// Ends a render that would not look the way Chromium draws the page: says why, leaves no file.
fn refuse(what: &[String], out: Option<&str>) -> ! {
    eprintln!("mnext: not rendered. This page uses what mnext does not draw the way Chromium does:");
    for w in what { eprintln!("  - {w}"); }
    eprintln!("Render it with Chromium, or pass --allow <start of a line above>[,...] (or --allow all) to render it anyway.");
    if let Some(o) = out { let _ = std::fs::remove_file(o); }
    println!("{}", json!({ "rendered": false, "unsupported": what }));
    std::process::exit(3)
}
fn module<'s>(scope: &mut v8::HandleScope<'s>, path: &str, src: Option<&str>) -> Option<v8::Local<'s, v8::Module>> {
    if let Some(m) = MODS.with(|m| m.borrow().iter().find(|x| x.1 == path).map(|x| x.2.clone())) { return Some(v8::Local::new(scope, m)); }
    let text = match src { Some(s) => s.to_string(), None => MOD_FILES.with(|f| f.borrow().as_ref().unwrap().read(path)).ok().map(|b| String::from_utf8_lossy(&b).into_owned())? };
    let code = v8::String::new(scope, &text)?;
    let name = v8::String::new(scope, path)?;
    let origin = v8::ScriptOrigin::new(scope, name.into(), 0, 0, false, 0, None, false, false, true, None);
    let mut source = v8::script_compiler::Source::new(code, Some(&origin));
    let m = v8::script_compiler::compile_module(scope, &mut source)?;
    MODS.with(|x| x.borrow_mut().push((m.get_identity_hash().get(), path.to_string(), v8::Global::new(scope, m))));
    Some(m)
}
fn resolve<'a>(context: v8::Local<'a, v8::Context>, spec: v8::Local<'a, v8::String>, _attrs: v8::Local<'a, v8::FixedArray>, referrer: v8::Local<'a, v8::Module>) -> Option<v8::Local<'a, v8::Module>> {
    // SAFETY: called by V8 inside a context, as CallbackScope requires
    let scope = &mut unsafe { v8::CallbackScope::new(context) };
    let spec = spec.to_rust_string_lossy(scope);
    let h = referrer.get_identity_hash().get();
    let base = MODS.with(|m| m.borrow().iter().find(|x| x.0 == h).map(|x| x.1.clone())).unwrap_or_default();
    // an import map's targets are read against the page, not against the module that imports
    let to = mapped(&spec);
    let path = module_path(if to != spec { "/scenes/s.html" } else { &base }, &to);
    let m = module(scope, &path, None);
    if m.is_none() { eprintln!("[module {path}, imported by {base}: not found, or it does not compile]"); st().unsup.push(format!("script error: module {path} not found, or it does not compile")); }
    m
}
/// Runs a `<script type=module>`.
fn run_module(scope: &mut v8::HandleScope, src: &str, path: &str) {
    let tc = &mut v8::TryCatch::new(scope);
    let ok = module(tc, path, Some(src)).filter(|m| m.instantiate_module(tc, resolve) == Some(true)).map(|m| {
        let _ = m.evaluate(tc);
        tc.perform_microtask_checkpoint();
        if m.get_status() != v8::ModuleStatus::Errored { return true; }
        let e = m.get_exception();
        let key = v8::String::new(tc, "stack").unwrap();
        let stack = e.to_object(tc).and_then(|o| o.get(tc, key.into())).filter(|v| v.is_string()).unwrap_or(e).to_rust_string_lossy(tc);
        eprintln!("[script error in {path}] {stack}");
        st().unsup.push(format!("script error in {path}: {}", stack.lines().next().unwrap_or("").chars().take(160).collect::<String>()));
        false
    });
    if ok != Some(true) {
        if ok.is_none() { let e = tc.exception().map(|e| e.to_rust_string_lossy(tc)).unwrap_or_default(); eprintln!("[module {path}] {e}"); }
        st().unsup.push(format!("script error in {path}"));
    }
}

fn run(scope: &mut v8::HandleScope, src: &str, name: &str) -> String {
    let code = v8::String::new(scope, src).unwrap();
    let tc = &mut v8::TryCatch::new(scope);
    let r = v8::Script::compile(tc, code, None).and_then(|s| s.run(tc));
    match r {
        Some(v) => v.to_rust_string_lossy(tc),
        None => {
            let e = tc.exception().unwrap();
            let stack = tc.stack_trace().map(|s| s.to_rust_string_lossy(tc)).unwrap_or_else(|| e.to_rust_string_lossy(tc));
            eprintln!("[script error in {name}] {stack}");
            st().unsup.push(format!("script error in {name}: {}", e.to_rust_string_lossy(tc).lines().next().unwrap_or("").chars().take(160).collect::<String>()));
            String::new()
        }
    }
}

/// The page's scripts in the order they run (modules after the others): (name, source, is a module).
/// the box round four points, as [x, y, width, height]
fn round_box(p: [(f64, f64); 4]) -> (f64, f64, f64, f64) {
    let (x, y) = (p.iter().map(|p| p.0).fold(f64::MAX, f64::min), p.iter().map(|p| p.1).fold(f64::MAX, f64::min));
    (x, y, p.iter().map(|p| p.0).fold(f64::MIN, f64::max) - x, p.iter().map(|p| p.1).fold(f64::MIN, f64::max) - y)
}

fn scripts(html: &str, files: &Files) -> Vec<(String, String, bool)> {
    let mut out = vec![];
    let mut rest = html;
    while let Some(i) = rest.find("<script") {
        let open_end = i + rest[i..].find('>').unwrap();
        let tag = &rest[i..open_end];
        let close = open_end + rest[open_end..].find("</script>").unwrap();
        let attr = |k: &str| tag.find(&format!("{k}=\"")).map(|p| tag[p + k.len() + 2..].split('"').next().unwrap().to_string());
        let ty = attr("type").unwrap_or_default();
        if ty == "importmap" {
            if let Ok(j) = serde_json::from_str::<Value>(&rest[open_end + 1..close]) {
                for (k, v) in j["imports"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { IMPORTS.with(|m| m.borrow_mut().push((k.clone(), v.to_string()))); } }
            }
        }
        if ty.is_empty() || ty == "text/javascript" || ty == "module" {
            let m = ty == "module";
            match attr("src") {
                Some(src) => match files.read(&module_path("/scenes/s.html", &src)).map(|b| String::from_utf8_lossy(&b).into_owned()) { Ok(s) => out.push((if m { module_path("/scenes/s.html", &src) } else { src }, s, m)), Err(e) => { eprintln!("script {src}: {e}"); MISSING_SCRIPTS.with(|m| m.borrow_mut().push(format!("missing file: {src}"))); } },
                None => out.push((if m { format!("/scenes/s.html#{}", out.len()) } else { "inline".into() }, rest[open_end + 1..close].to_string(), m)),
            }
        }
        rest = &rest[close + 9..];
    }
    out.sort_by_key(|s| s.2);
    out
}

/// How finely a path is cut into lines for measuring: at 1 a curve comes out up to 0.15% shorter than in Chromium,
/// and GSAP then leaves dots of a dash at the start of a line that is not drawn yet.
const PATH_RES: f32 = 64.0;

/// The default speed, made lighter: a fifth less encoding time for files about a fifth larger and
/// the same picture (measured on 187 pages). Other speeds are the caller's choice and stay as given.
pub fn light_x264(speed: &str) -> Vec<String> {
    if speed == "faster" { vec!["-x264-params".into(), "trellis=0:subme=1:ref=1:b-adapt=0:me=dia:deadzone-inter=11:deadzone-intra=6".into()] } else { vec![] }
}

fn main() {
    // Skia picks its code for newer processors (AVX2, AVX-512) only when told to; without this it draws with SSE2.
    skia_safe::graphics::init();
    // Windows gives the main thread 1 MB of stack, an eighth of what Linux and macOS give. V8 and the layout of
    // deeply nested pages need more, so all of it runs on a thread that has it.
    #[cfg(windows)]
    if std::thread::current().name() != Some("mnext") {
        // ffprobe is looked for beside the ffmpeg that FFMPEG names, by a name without `.exe`
        if let (Ok(f), Err(_)) = (std::env::var("FFMPEG"), std::env::var("FFPROBE")) {
            // SAFETY: no other thread is there yet
            if let Some(dir) = f.strip_suffix("ffmpeg.exe") { unsafe { std::env::set_var("FFPROBE", format!("{dir}ffprobe.exe")) }; }
        }
        let run = std::thread::Builder::new().name("mnext".into()).stack_size(64 << 20).spawn(main).unwrap();
        // a panic has been printed by its thread; the exit code is the one it gives on the other systems
        std::process::exit(if run.join().is_ok() { 0 } else { 101 });
    }
    let args: Vec<String> = std::env::args().collect();
    // `mnext project <dir> ...`: a whole Mosio project (src/project.rs)
    if args.get(1).map(String::as_str) == Some("project") { project::run(&args[2..]); }
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let all = |k: &str| args.iter().enumerate().filter(|(_, a)| *a == k).map(|(i, _)| args[i + 1].clone()).collect::<Vec<_>>();
    let size = opt("--size").unwrap_or("1280x720".into());
    let (w, h) = size.split_once('x').map(|(a, b)| (a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap())).unwrap();
    let flag = |k: &str| args.iter().any(|a| a == k);
    // --draft: draw at half size and scale up, with a quicker encode. --scale S: the size to draw at alone.
    let draft = flag("--draft");
    let scale: f64 = opt("--scale").map(|v| v.parse().unwrap()).unwrap_or(if draft { 0.5 } else { 1.0 });
    // --gpu: WebGL on the machine's graphics card (through ANGLE on its Vulkan driver) in place of the processor, and
    // on a page that uses WebGL Skia too. A page without WebGL stays on the processor: opening the device costs more
    // than the card saves at this size.
    let gpu = flag("--gpu");
    if gpu { unsafe { std::env::set_var("MNEXT_GL_DEVICE", "gpu") }; }
    // --skia-gl: Skia draws through ANGLE from the start, whatever the page uses (worth it for large frames)
    let skia_gl = flag("--skia-gl");
    let fps: u32 = opt("--fps").map(|v| v.parse().unwrap()).unwrap_or(30);
    let frames: u32 = opt("--frames").map(|v| v.parse().unwrap()).unwrap_or(60);
    let files = Arc::new(Files { project: opt("--project").unwrap().into(), lib: opt("--lib").unwrap().into(), missing: Default::default(), asked: Default::default() });
    let html = std::fs::read_to_string(&args[1]).unwrap();
    { let mut styles = String::new(); let mut rest = html.as_str(); while let Some(i) = rest.find("<style") { let j = rest[i..].find("</style>").map(|j| i + j).unwrap_or(rest.len()); styles.push_str(&rest[i..j]); rest = &rest[j..]; }
      if html.contains("style=") { styles.push_str(&html); } note_timed(styles.as_bytes()); note_history(&html); }

    let t_open = Instant::now();
    let mut font_ctx = FontContext::new();
    let font_files: Vec<Vec<u8>> = all("--font").iter().map(|f| std::fs::read(f).unwrap()).collect();
    for f in &font_files { font_ctx.collection.register_fonts(f.clone().into(), None); }
    let system = system_fonts(&mut font_ctx, &html);
    let cfg = DocumentConfig {
        viewport: Some(Viewport::new(w, h, 1.0, ColorScheme::Light)),
        base_url: Some("http://mosio.local/scenes/s.html".into()),
        net_provider: Some(files.clone()),
        font_ctx: Some(font_ctx),
        ..Default::default()
    };
    let mut doc = HtmlDocument::from_html(&html, cfg).into_inner();
    doc.hold_fonts = true;
    // ANGLE's libraries (libEGL.so, libGLESv2.so, libvk_swiftshader.so, vk_swiftshader_icd.json), as in a Chromium install
    let gl_dir: PathBuf = opt("--gl").or(std::env::var("MNEXT_GL").ok()).map(Into::into).unwrap_or_else(|| std::env::current_exe().unwrap().parent().unwrap().join("gl"));
    MOD_FILES.with(|f| *f.borrow_mut() = Some(files.clone()));
    let state = Box::leak(Box::new(State { queries: Default::default(), css_waiting: Vec::new(), gpu: None, real_gpu: gpu, baselined: false, check: check::Checker::new(), page_fonts: Default::default(), allow: opt("--allow").map(|a| a.split(',').map(|x| x.trim().to_string()).collect()).unwrap_or_default(), media: Default::default(), files: (*files).clone(), media_ms: 0.0, skia_with_webgl: gpu, gr: None, canvas_scale: scale as f32, scale, layers: !flag("--no-layers"), gl_dir, driver: None, gls: HashMap::new(), gl_nodes: HashMap::new(), canvases: HashMap::new(), canvas_nodes: HashMap::new(), fonts: canvas2d::Fonts::new(&font_files, &system), canvas_ms: 0.0, doc, containers: vec![], w, h, dirty: true, redraw: true, resolves: 0, resolve_ms: 0.0, unsup: vec![], calls: 0 }));
    for f in &font_files { state.page_fonts.add(None, f); }
    for (name, bytes) in &system { state.page_fonts.add(Some(name), bytes); }
    unsafe { ST = state };
    if skia_gl {
        let st = st();
        match gl::Driver::load(&st.gl_dir).and_then(|mut d| { let g = d.skia()?; Ok((d, g)) }) {
            Ok((d, g)) => { st.driver = Some(d); st.gr = Some(g); }
            Err(e) => st.unsup.push(format!("--skia-gl: {e}")),
        }
    }
    st().fresh();
    let doc_ms = t_open.elapsed().as_secs_f64() * 1e3;

    // ICU's data: without it Intl formats nothing and Intl.Segmenter crashes
    v8::icu::set_common_data_73(deno_core_icudata::ICU_DATA).unwrap();
    v8::V8::set_flags_from_string("--single-threaded");
    v8::V8::initialize_platform(v8::new_single_threaded_default_platform(false).make_shared());
    v8::V8::initialize();
    let isolate = &mut v8::Isolate::new(Default::default());
    isolate.set_promise_reject_callback(on_reject);
    let hs = &mut v8::HandleScope::new(isolate);
    let context = v8::Context::new(hs, Default::default());
    let scope = &mut v8::ContextScope::new(hs, context);
    let f = v8::Function::new(scope, host).unwrap();
    let key = v8::String::new(scope, "__host").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    let f = v8::Function::new(scope, c2d).unwrap();
    let key = v8::String::new(scope, "__c2d").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    // --seed N: the project's seed, for Math.random as Mosio seeds it. --no-webgpu: no navigator.gpu, which is what a
    // page gets from Mosio's Chromium unless the project asks for a renderer that has it.
    run(scope, &format!("globalThis.__seed={}", opt("--seed").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1)), "seed");
    run(scope, include_str!("shim.js"), "shim");
    run(scope, include_str!("canvas2d.js"), "canvas2d");
    let f = v8::Function::new(scope, glcall).unwrap();
    let key = v8::String::new(scope, "__gl").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    run(scope, concat!("globalThis.__glconsts=", include_str!("glconsts.json")), "glconsts");
    run(scope, include_str!("webgl.js"), "webgl");
    let f = v8::Function::new(scope, gpucall).unwrap();
    let key = v8::String::new(scope, "__gpu").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    if !flag("--no-webgpu") { run(scope, include_str!("webgpu.js"), "webgpu"); }
    let f = v8::Function::new(scope, mediacall).unwrap();
    let key = v8::String::new(scope, "__media").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    run(scope, include_str!("media.js"), "media");
    // (media.js gives elements their listeners, over the shim's)
    run(scope, "{ const add = Element.prototype.addEventListener; Element.prototype.addEventListener = function (t, ...r) { __unfired(t); return add.call(this, t, ...r); }; }", "events");
    let f = v8::Function::new(scope, mediacall).unwrap();
    let key = v8::String::new(scope, "__host2").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    run(scope, include_str!("browser.js"), "browser");
    let t_js = Instant::now();
    run(scope, "__idGlobals()", "ids");
    // mnext: the page's scripts see the fallback fonts; the web fonts come in after `DOMContentLoaded` (see `__faces`)
    for (name, src, module) in scripts(&html, &files) { if !name.starts_with("/_lib/") { note_history(&src); } if !name.starts_with("/_lib/") && (names(&src, "transition") || names(&src, "animation") || src.contains(".animate(")) { TIMED.store(true, std::sync::atomic::Ordering::Relaxed); } if module { run_module(scope, &src, &name); } else { run(scope, &src, &name); } }
    // (which brings the web fonts in, after `DOMContentLoaded`)
    run(scope, "__fireLoad()", "load");
    let ops = run(scope, "__flush()", "flush");
    st().apply(&ops);
    st().show_canvases();
    let script_ms = t_js.elapsed().as_secs_f64() * 1e3;
    if let Some(js) = opt("--eval") { println!("{}", run(scope, &js, "eval")); st().inspect(); eprintln!("{:?}", st().blocking()); return; }

    let enc_args = (opt("--preset").unwrap_or(if draft { "veryfast" } else { "faster" }.into()), opt("--crf").unwrap_or(if draft { "23" } else { "18" }.into()));
    let out = opt("--out");
    // --workers auto: one process per core where the processor draws; one where the graphics card does, since
    // every process would open the page and a device of its own. At least 15 frames each.
    let workers: u32 = match opt("--workers").as_deref() {
        Some("auto") => if st().driver.as_ref().is_some_and(|d| d.gpu) { 1 } else { (std::thread::available_parallelism().map(|n| n.get() as u32).unwrap_or(1)).min(frames / 15) },
        Some(v) => v.parse().unwrap(),
        None => 1,
    }.min(frames).max(1);
    // Windows cannot copy a process that has the page open (there is no fork), which is how several workers start
    // below. Several workers there need a model that spawns processes, each opening the page itself and sharing its
    // progress through a named file mapping. That is not there yet: one worker, in this process, draws every frame.
    #[cfg(windows)]
    let workers = {
        if workers > 1 && opt("--workers").as_deref() != Some("auto") { eprintln!("mnext: several workers are not available on Windows yet; rendering with one"); }
        1u32
    };
    // --encoder x264 (default) | nvenc | auto: the card's H.264 encoder where FFmpeg has it and it starts. It takes
    // about a second to start and was no quicker than x264 at 720p, so nothing turns it on by itself.
    // Asked once; the workers are told through the environment.
    if std::env::var("MNEXT_ENC").is_err() {
        let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
        let want = opt("--encoder").unwrap_or("x264".into());
        let works = || Command::new(&ffmpeg).args(["-v", "error", "-f", "lavfi", "-i", "color=black:s=256x256:r=30", "-frames:v", "2", "-c:v", "h264_nvenc", "-f", "null", "-"]).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        let enc = match want.as_str() { "x264" => "x264", "nvenc" => "nvenc", "auto" => if (cfg!(windows) || std::path::Path::new("/dev/nvidiactl").exists()) && works() { "nvenc" } else { "x264" }, e => panic!("--encoder {e}: x264, nvenc or auto") };
        unsafe { std::env::set_var("MNEXT_ENC", enc) };
    }
    // Before any frame is drawn or encoded: the page at a few moments, and whether it can be rendered at all.
    // --check stops there and only reports.
    // (macOS: a worker does it too, so that its page has been through the same frames as with one worker)
    if opt("--range").is_none() || cfg!(target_os = "macos") {
        let at: Vec<u32> = if flag("--check") { let mut v: Vec<u32> = (0..=8).map(|i| (frames - 1) * i / 8).collect(); v.dedup(); v } else { vec![0] };
        for f in at {
            let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
            let st = st();
            st.apply(&ops);
            st.step(f as f64 / fps as f64);
            st.animate(f, fps);
            st.show_canvases();
            st.inspect();
        }
        // a video decoder started here would be shared by every worker (the videos stay: the page holds their ids)
        st().media.videos.values_mut().for_each(|v| v.close());
        let blocking = st().blocking();
        if !blocking.is_empty() { refuse(&blocking, out.as_deref()); }
        if flag("--check") { println!("{}", json!({ "rendered": false, "unsupported": st().blocking(), "checked_frames": 9.min(frames) })); return; }
    }
    let t_all = Instant::now();
    let mut stats = json!({});
    if let Ok(p) = std::env::var("MNEXT_PIECES") {
        // a worker of another mnext that shares the video out in pieces (a page with WebGL, which each opens itself)
        let (len, file) = p.split_once(':').unwrap();
        let (len, out) = (len.parse().unwrap(), out.clone().unwrap());
        let all = PIECES.get_or_init(|| {
            let all = Pieces::shared(frames, Some(file.as_ref()));
            // (as below: a page without WebGL takes pieces with no look at where they meet)
            if cfg!(target_os = "macos") && st().driver.is_none() && st().gpu.is_none() { Pieces { seams: &[], ..all } } else { all }
        });
        stats = frames_range(scope, &mut || all.take(len, frames).map(|(i, lo, hi)| (lo, hi, Some(format!("{out}.seg{i}.mp4")))), w, h, fps, &enc_args);
    } else if workers == 1 {
        let (lo, hi) = opt("--range").map(|r| { let (a, b) = r.split_once(':').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) }).unwrap_or((0, frames));
        let mut one = Some((lo, hi, out.clone()));
        stats = frames_range(scope, &mut || one.take(), w, h, fps, &enc_args);
    } else {
        // One opened page, one copy of the process per core. V8 marks its memory MADV_DONTFORK, so a child would not
        // have the heap: turn that off for every mapping first.
        // (MADV_DONTFORK is Linux's alone)
        #[cfg(target_os = "linux")]
        for l in std::fs::read_to_string("/proc/self/maps").unwrap().lines() {
            let (x, y) = l.split(' ').next().unwrap().split_once('-').unwrap();
            let (x, y) = (usize::from_str_radix(x, 16).unwrap(), usize::from_str_radix(y, 16).unwrap());
            unsafe { libc::madvise(x as *mut libc::c_void, y - x, libc::MADV_DOFORK) };
        }
        let out = out.clone().expect("--workers needs --out");
        let seg = |k: u32| format!("{out}.seg{k}.mp4");
        #[cfg(unix)]
        let mut pids = vec![];
        let mut children = vec![];
        // ANGLE has threads of its own, which a copy of the process would not have: with WebGL every worker opens the page itself.
        let no_gl = st().driver.is_none() && st().gpu.is_none();
        // macOS: its frameworks do not work in a copy of a process (CoreText's list of fonts crashes there), so every
        // worker opens the page itself there too.
        let fork = no_gl && !cfg!(any(target_os = "macos", windows));
        // The frames a page really draws often sit together (a still page after its entrance draws none), so a
        // worker with an equal share of the frames had nearly all the drawing. Workers take pieces instead, the next
        // one when done, each no longer than the encoder's key frame interval. A page with CSS animations or
        // transitions keeps one share per worker: what comes before a piece is run again up to it, which would cost
        // every worker the whole video.
        // A page that draws on canvases can go on from what it drew before, so without WebGL it keeps one share per
        // worker too. A page with WebGL takes pieces: most of its time is drawing. Where one of its pieces ends, the
        // worker draws the next frame too, and that has to be the picture the worker of the next piece began with.
        // Where it is not, all of it is done again without jumps.
        let timed = TIMED.load(std::sync::atomic::Ordering::Relaxed) || HISTORY.load(std::sync::atomic::Ordering::Relaxed) || blitz_dom::util::has_animations();
        let canvas = !st().canvases.is_empty() || !st().canvas_nodes.is_empty();
        let pieces = !timed && !straight() && if no_gl { !canvas } else { !gpu && st().gpu.is_none() };
        // (MNEXT_PIECE: another length, to try a page with many pieces)
        let len = std::env::var("MNEXT_PIECE").ok().and_then(|v| v.parse().ok()).unwrap_or(2 * fps).min(frames.div_ceil(workers)).max(1);
        let ranges: Vec<(u32, u32)> = if pieces {
            (0..frames.div_ceil(len)).map(|i| (i * len, ((i + 1) * len).min(frames))).collect()
        } else {
            (0..workers).map(|k| (frames * k / workers, frames * (k + 1) / workers)).collect()
        };
        let table = format!("{out}.pieces");
        if !fork && pieces { std::fs::write(&table, []).unwrap(); }
        let shared = Pieces::shared(frames, (!fork && pieces).then(|| table.as_ref()));
        // (a page without WebGL takes pieces with no look at where they meet)
        let plain = Pieces { next: shared.next, bad: shared.bad, seams: &[] };
        let all = PIECES.get_or_init(|| if fork { plain } else { shared });
        for k in 0..workers {
            let (lo, hi) = (frames * k / workers, frames * (k + 1) / workers);
            if !fork {
                let mut a: Vec<String> = vec![];
                let mut i = 1;
                while i < args.len() { if args[i] == "--workers" || args[i] == "--out" { i += 2; } else { a.push(args[i].clone()); i += 1; } }
                children.push((k, Command::new(std::env::current_exe().unwrap()).args(a).args(["--range", &format!("{lo}:{hi}"), "--out", &if pieces { out.clone() } else { seg(k) }]).envs(pieces.then(|| ("MNEXT_PIECES", format!("{len}:{table}")))).stdout(Stdio::piped()).spawn().unwrap()));
                continue;
            }
            #[cfg(unix)]
            let pid = unsafe { libc::fork() };
            #[cfg(unix)]
            if pid == 0 {
                let mut own = Some((k, lo, hi));
                let mut next = || (if pieces { all.take(len, frames) } else { own.take() }).map(|(i, lo, hi)| (lo, hi, Some(seg(i))));
                let r = frames_range(scope, &mut next, w, h, fps, &enc_args);
                std::fs::write(format!("{}.json", seg(k)), r.to_string()).unwrap();
                unsafe { libc::_exit(0) };
            }
            #[cfg(unix)]
            pids.push(pid);
        }
        let mut failed = 0;
        for (k, c) in children { let o = c.wait_with_output().unwrap(); if !o.status.success() { failed += 1; } std::fs::write(format!("{}.json", seg(k)), o.stdout).unwrap(); }
        #[cfg(unix)]
        for pid in pids { let mut st = 0; unsafe { libc::waitpid(pid, &mut st, 0) }; if st != 0 { failed += 1; } }
        let _ = std::fs::remove_file(&table);
        if all.bad.load(SeqCst) != 0 {
            for k in 0..ranges.len().max(workers as usize) as u32 { let _ = std::fs::remove_file(seg(k)); let _ = std::fs::remove_file(format!("{}.json", seg(k))); }
            eprintln!("mnext: a frame of this page depends on the ones before it: rendering again without jumps");
            let again = Command::new(std::env::current_exe().unwrap()).args(&args[1..]).env("MNEXT_STRAIGHT", "1").status().unwrap();
            std::process::exit(again.code().unwrap_or(4));
        }
        let list = format!("{out}.txt");
        // a piece whose frames are all a transition's has no file
        let edges = std::env::var("MNEXT_EDGES").ok().and_then(|e| { let mut p = e.splitn(3, ':'); Some((p.next()?.parse::<u32>().ok()?, p.next()?.parse::<u32>().ok()?)) }).unwrap_or((0, frames));
        let segs: Vec<u32> = (0..ranges.len()).filter(|&i| ranges[i].0.max(edges.0) < ranges[i].1.min(edges.1)).map(|i| i as u32).collect();
        std::fs::write(&list, segs.iter().map(|&k| format!("file '{}'\n", std::path::Path::new(&seg(k)).file_name().unwrap().to_string_lossy())).collect::<String>()).unwrap();
        let ok = Command::new(std::env::var("FFMPEG").unwrap_or("ffmpeg".into())).args(["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", &list, "-c", "copy", &out]).status().unwrap().success();
        let parts: Vec<Value> = (0..workers).filter_map(|k| serde_json::from_slice(&std::fs::read(format!("{}.json", seg(k))).ok()?).ok()).collect();
        for k in 0..ranges.len().max(workers as usize) as u32 { let _ = std::fs::remove_file(seg(k)); let _ = std::fs::remove_file(format!("{}.json", seg(k))); }
        let _ = std::fs::remove_file(&list);
        let sum = |key: &str| parts.iter().map(|p| p[key].as_f64().unwrap_or(0.0)).sum::<f64>();
        let seen: Vec<Value> = parts.iter().flat_map(|p| p["guard"].as_array().cloned().unwrap_or_default()).collect();
        for p in &parts { for u in p["notes"].as_array().into_iter().flatten() { if let Some(u) = u.as_str() { note(u.to_string()); } } }
        for p in &parts { for u in p["unsupported"].as_array().into_iter().flatten() { if let Some(u) = u.as_str() { st().unsup.push(u.to_string()); } } }
        stats = json!({ "workers": workers, "failed_workers": failed, "joined": ok, "drawn": sum("drawn"), "media_ms": sum("media_ms"), "preroll_ms": sum("preroll_ms"), "script_ms": sum("script_ms"), "resolve_ms": sum("resolve_ms"), "paint_ms": sum("paint_ms"), "encode_ms": sum("encode_ms"), "canvas_ms": sum("canvas_ms"), "own_page_per_worker": !fork, "pieces": if pieces { ranges.len() } else { 0 }, "rendered_again": straight(), "held_frames": sum("held_frames"), "part_frames": sum("part_frames"), "part_bad": sum("part_bad"), "guard": seen, "workers_drawn": parts.iter().map(|p| p["drawn"].clone()).collect::<Vec<_>>(), "workers_ms": parts.iter().map(|p| p["busy_ms"].clone()).collect::<Vec<_>>() });
    }
    let st = st();
    let blocking = st.blocking();
    stats["frames"] = json!(frames); stats["open_doc_ms"] = json!(doc_ms); stats["open_script_ms"] = json!(script_ms);
    stats["frames_wall_ms"] = json!(t_all.elapsed().as_secs_f64() * 1e3); stats["total_ms"] = json!(t_open.elapsed().as_secs_f64() * 1e3);
    stats["encoder"] = json!(std::env::var("MNEXT_ENC").unwrap_or_default()); stats["webgl"] = json!(match st.driver.as_ref() { Some(d) if d.gpu => "gpu", Some(d) if d.renderer.contains("llvmpipe") => "lavapipe", Some(d) if d.renderer.is_empty() || d.renderer.contains("SwiftShader") => "swiftshader", Some(d) => d.renderer.as_str(), None => "none" }); stats["skia"] = json!(if st.gr.is_some() { "gl" } else { "cpu" }); stats["host_calls"] = json!(st.calls); stats["unsupported"] = json!(st.unsup); stats["check_ms"] = json!(st.check.ms);
    // a worker of another mnext reports; the one the user started decides
    if !blocking.is_empty() && opt("--range").is_none() { refuse(&blocking, out.as_deref()); }
    if stats["failed_workers"].as_u64().unwrap_or(0) > 0 || stats["joined"].as_bool() == Some(false) {
        eprintln!("mnext: not rendered: a worker stopped before its frames were done, or the parts could not be joined.");
        if let Some(o) = out.as_deref() { let _ = std::fs::remove_file(o); }
        stats["rendered"] = json!(false);
        println!("{stats}");
        std::process::exit(4);
    }
    // the project's sound under the pictures (src/sound.rs)
    let clips = all("--audio");
    if let (Some(o), false, true) = (out.as_deref(), clips.is_empty(), opt("--range").is_none()) {
        match sound::add(o, &clips, frames as u64, fps, opt("--loudness").as_deref() == Some("measure")) {
            Ok(report) => for (k, v) in report { stats[k] = v; },
            Err(why) => refuse(&[format!("sound: {why}")], Some(o)),
        }
    }
    stats["notes"] = json!(*NOTES.lock().unwrap());
    stats["rendered"] = json!(out.is_some());
    println!("{stats}");
}

/// Where a frame is drawn: in memory by the processor, or on a texture of the graphics card and read back.
enum Target { Cpu(anyrender_skia::SkiaImageRenderer, Vec<u8>), Gpu { frame: skia_safe::Surface, still: skia_safe::Surface, cache: anyrender_skia::SkiaSceneCache, w: i32, h: i32 } }
impl Target {
    fn new(w: u32, h: u32) -> Self {
        let st = st();
        st.use_skia();
        if let Some(g) = st.gr.as_mut() {
            let info = skia_safe::ImageInfo::new((w as i32, h as i32), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
            let mut mk = || skia_safe::gpu::surfaces::render_target(&mut g.ctx, skia_safe::gpu::Budgeted::Yes, &info, None, skia_safe::gpu::SurfaceOrigin::TopLeft, None, false, None);
            if let (Some(frame), Some(still)) = (mk(), mk()) { return Target::Gpu { frame, still, cache: Default::default(), w: w as i32, h: h as i32 }; }
            st.unsup.push("skia on the graphics card: no render target".into());
        }
        Target::Cpu(anyrender_skia::SkiaImageRenderer::new(w, h), vec![0u8; (w * h * 4) as usize])
    }
    /// Draws into the kept layer: from nothing with `fresh`, else on top of what it holds.
    fn still(&mut self, fresh: bool, f: impl FnOnce(&mut anyrender_skia::SkiaScenePainter<'_>)) {
        match self {
            Target::Cpu(r, still) => if fresh { r.render(f, still) } else { r.render_over(f, still) },
            Target::Gpu { still, cache, .. } => {
                st().use_skia();
                let c = still.canvas();
                c.restore_to_count(1); c.reset_matrix();
                if fresh { c.clear(skia_safe::Color::TRANSPARENT); }
                f(&mut anyrender_skia::SkiaScenePainter::new(c, cache));
                cache.next_gen();
            }
        }
    }
    /// Draws a frame into `buf`: on top of the kept layer with `over_still`, else from nothing.
    fn frame(&mut self, over_still: bool, buf: &mut [u8], f: impl FnOnce(&mut anyrender_skia::SkiaScenePainter<'_>)) {
        match self {
            Target::Cpu(r, still) => if over_still { buf.copy_from_slice(still); r.render_over(f, buf) } else { r.render(f, buf) },
            Target::Gpu { frame, still, cache, w, h } => {
                st().use_skia();
                let c = frame.canvas();
                c.restore_to_count(1); c.reset_matrix();
                c.clear(skia_safe::Color::TRANSPARENT);
                if over_still { still.draw(c, (0, 0), skia_safe::SamplingOptions::default(), None); }
                f(&mut anyrender_skia::SkiaScenePainter::new(c, cache));
                cache.next_gen();
                let info = skia_safe::ImageInfo::new((*w, *h), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
                frame.read_pixels(&info, buf, (*w * 4) as usize, (0, 0));
            }
        }
    }
}

/// A tiled background or mask is a new pattern, with a new id, every time it is painted, so the same tile looked like
/// another one: the still layer ended at it, and Skia made its pixels again each frame (an SVG of noise is slow).
/// A pattern with the content of one in the last drawing becomes that one. `seen` holds this drawing's patterns only.
fn same_patterns(cmds: &mut [anyrender::recording::RenderCommand], seen: &mut Vec<anyrender::Pattern>) {
    use anyrender::{Paint, recording::RenderCommand as C};
    let last = std::mem::take(seen);
    for cmd in cmds {
        let brush = match cmd { C::Fill(c) => &mut c.brush, C::Stroke(c) => &mut c.brush, C::GlyphRun(c) => &mut c.brush, _ => continue };
        let Paint::Pattern(p) = brush else { continue };
        let like = |o: &&anyrender::Pattern| o.id() == p.id() || (o.tile() == p.tile() && o.scene() == p.scene());
        match seen.iter().find(like) {
            Some(o) => *p = o.clone(),
            None => { if let Some(o) = last.iter().find(like) { *p = o.clone(); } seen.push(p.clone()); }
        }
    }
}

/// Renders the frames lo..hi of every range `ranges` hands out, later ones after earlier ones, and encodes each range
/// with a file into that file. Seeks straight to `lo`: a page's state is a function of its frame.
fn frames_range(scope: &mut v8::HandleScope, ranges: &mut dyn FnMut() -> Option<(u32, u32, Option<String>)>, w: u32, h: u32, fps: u32, enc_args: &(String, String)) -> Value {
    let scale = st().scale;
    // the size drawn at: even, as the encoder wants
    let (rw, rh) = if scale == 1.0 { (w, h) } else { ((((w as f64 * scale) as u32 + 1) & !1).max(2), (((h as f64 * scale) as u32 + 1) & !1).max(2)) };
    let mut target = Target::new(rw, rh);
    let mut buf = vec![0u8; (rw * rh * 4) as usize];
    // the frame as the encoder takes it (src/yuv.rs), and where `buf` has changed since it was made (`None`: anywhere)
    let direct = (rw, rh) == (w, h);
    let (mut planes, mut stale): (Vec<u8>, Option<Vec<kurbo::Rect>>) = (vec![], None);
    // MNEXT_EDGES=H:T:dir (set by `mnext project`): frames before H and from T on are not encoded but kept as they
    // were drawn, one file each in dir, for the transition they are blended in.
    let edges: Option<(u32, u32, String)> = std::env::var("MNEXT_EDGES").ok().and_then(|e| { let mut p = e.splitn(3, ':'); Some((p.next()?.parse().ok()?, p.next()?.parse().ok()?, p.next()?.to_string())) });
    let encoder = |out: &str| {
        Command::new(std::env::var("FFMPEG").unwrap_or("ffmpeg".into()))
            .args(yuv::input_args((rw as u64, rh as u64), (w as u64, h as u64), fps))
            .args(if std::env::var("MNEXT_ENC").is_ok_and(|e| e == "nvenc") {
                // constant quality, eight steps above x264's crf for about the same picture
                let cq = (enc_args.1.parse::<f32>().unwrap_or(18.0) + 8.0).min(51.0).to_string();
                vec!["-c:v".to_string(), "h264_nvenc".into(), "-preset".into(), if matches!(enc_args.0.as_str(), "ultrafast" | "superfast" | "veryfast") { "p1" } else { "p4" }.into(), "-rc".into(), "vbr".into(), "-cq".into(), cq, "-b:v".into(), "0".into(), "-g".into(), (2 * fps).to_string()]
            } else {
                vec!["-c:v".to_string(), "libx264".into(), "-preset".into(), enc_args.0.clone(), "-crf".into(), enc_args.1.clone(), "-threads".into(), "2".into(), "-g".into(), (2 * fps).to_string()].into_iter().chain(light_x264(&enc_args.0)).collect::<Vec<_>>()
            })
            .args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", out])
            .stdin(Stdio::piped()).spawn().unwrap()
    };
    // The still layer: what the page draws first and draws the same way frame after frame (a background, say) is
    // kept as pixels, and only the rest is drawn again. `prev` is the last frame's drawing, `ends` where each of its
    // outermost items ends; `still` holds the first `still_len` commands of it as pixels.
    let (mut prev, mut prev_same): (Vec<anyrender::recording::RenderCommand>, usize) = (vec![], 0);
    let (mut patterns, mut held) = (vec![], 0u32);
    let (mut still_len, mut still_frames, mut still_cmds, mut all_cmds, mut still_built) = (0usize, 0u32, 0usize, 0usize, 0u32);
    // Frames of which only the rectangles that can have changed are drawn (src/still.rs). MNEXT_STILL=0 draws every
    // frame whole; MNEXT_STILL=check also draws it whole and counts the frames where the two differ.
    let how = std::env::var("MNEXT_STILL").unwrap_or_default();
    let (mut side, mut check, mut part_frames, mut part_pixels, mut part_bad) = (vec![], vec![], 0u32, 0.0, 0u32);
    let (mut t_script, mut t_paint, mut t_enc, mut drawn) = (0.0, 0.0, 0.0, 0u32);
    let args: Vec<String> = std::env::args().collect();
    let arg = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let mut guard = arg("--guard").map(|d| guard::Guard::open(std::path::Path::new(&d), arg("--guard-min").and_then(|v| v.parse().ok()).unwrap_or(0.97), arg("--guard-min-part").and_then(|v| v.parse().ok()).unwrap_or(0.8)))
        .and_then(|g| g.map_err(|e| st().unsup.push(format!("guard: {e}"))).ok());
    let resolve0 = st().resolve_ms;
    let busy = Instant::now();
    // how many frames the page has been through, and the encoders that may still be writing
    let (mut done, mut encoders): (u32, std::collections::VecDeque<std::process::Child>) = (0, Default::default());
    let mut t_skip = 0.0;
    let seams = PIECES.get().filter(|p| !p.seams.is_empty());
    let mut next = ranges();
    while let Some((lo, hi, out)) = next.take() {
    let t = Instant::now();
    let history = HISTORY.load(std::sync::atomic::Ordering::Relaxed);
    let jumped = lo != done;
    // The scripts of the frames between always run, in order: what a page keeps from one frame to the next (GSAP's
    // `svgOrigin`, a tween's first values) is then as with one worker. Style and layout are settled for them only where the
    // look depends on it, or when a script asks. WebGL and WebGPU pages still jump: their scripts are their drawing.
    let settle = straight() || history || TIMED.load(std::sync::atomic::Ordering::Relaxed) || blitz_dom::util::has_animations();
    if lo > done && (settle || (st().driver.is_none() && st().gpu.is_none())) {
        for f in done..lo {
            let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
            let st = st();
            st.apply(&ops);
            if !settle { continue; }
            st.step(f as f64 / fps as f64);
            st.animate(f, fps);
            st.fresh();
            if history { st.check.layers(&mut st.doc); }
        }
    }
    t_skip += t.elapsed().as_secs_f64() * 1e3;
    done = hi;
    let mut enc: Option<std::process::Child> = None;
    for f in lo..=hi {
        if f == hi {
            next = ranges();
            // the frame after the piece, to compare; not where this worker goes on with it
            if seams.is_none_or(|p| f as usize * 2 >= p.seams.len()) || next.as_ref().is_some_and(|n| n.0 == hi) { break; }
            done = hi + 1;
        }
        if seams.is_some_and(|p| p.bad.load(SeqCst) != 0) {
            // what the workers make is thrown away (see where they are started)
            for mut e in enc.take().into_iter().chain(encoders.drain(..)) { let _ = e.kill(); let _ = e.wait(); }
            unsafe { libc::_exit(7) }
        }
        let t0 = Instant::now();
        let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
        let st = st();
        st.apply(&ops);
        st.step(f as f64 / fps as f64);
            st.animate(f, fps);
        st.show_canvases();
        t_script += t0.elapsed().as_secs_f64() * 1e3;
        if st.dirty || st.redraw || f == lo {
            st.inspect();
            st.redraw = false;
            let t2 = Instant::now();
            if !st.layers {
                stale = None;
                target.frame(false, &mut buf, |scene| blitz_paint::paint_scene(scene, &mut st.doc, scale, rw, rh, 0, 0));
            } else {
                use anyrender::recording::RenderCommand as C;
                let mut rec = anyrender::Scene::new();
                blitz_paint::paint_scene(&mut rec, &mut st.doc, scale, rw, rh, 0, 0);
                let mut cmds = std::mem::take(&mut rec.commands);
                same_patterns(&mut cmds, &mut patterns);
                fold::layers(&mut cmds, kurbo::Rect::new(0.0, 0.0, rw as f64, rh as f64));
                // the same drawing as the last one: `buf` holds its pixels already
                if drawn > 0 && cmds == prev {
                    held += 1;
                } else {
                // How many commands at the start are the same as in the last frame, cut where nothing but plain clips
                // is open: a clip can be closed after the kept part and opened again for the rest.
                let (mut same, mut open, mut i): (usize, Vec<(usize, bool)>, usize) = (0, vec![], 0);
                while i < cmds.len() && i < prev.len() && cmds[i] == prev[i] {
                    match cmds[i] { C::PushClipLayer(_) => open.push((i, true)), C::PushLayer(_) | C::PushMaskLayer(_) => open.push((i, false)), C::PopLayer => { open.pop(); } _ => {} }
                    i += 1;
                    if open.iter().all(|o| o.1) { same = i; }
                }
                // the clips open at a place in the drawing
                let clips = |cmds: &[C], at: usize| { let mut o = vec![]; for (k, c) in cmds[..at].iter().enumerate() { match c { C::PushClipLayer(_) | C::PushLayer(_) | C::PushMaskLayer(_) => o.push(k), C::PopLayer => { o.pop(); } _ => {} } } o };
                let tol = rec.tolerance;
                // commands a..b drawn as a whole: inside the clips open at a, which are closed again at b
                let part = |cmds: &[C], a: usize, b: usize| {
                    let mut v: Vec<C> = clips(cmds, a).into_iter().map(|k| cmds[k].clone()).collect();
                    v.extend_from_slice(&cmds[a..b]);
                    v.extend(clips(cmds, b).iter().map(|_| C::PopLayer));
                    anyrender::Scene { tolerance: tol, commands: v }
                };
                // kept pixels stay good while this frame starts with what they hold; they grow only to what two frames in a row agree on
                let steady = same.min(prev_same);
                if still_len > same || (still_len == 0 && same > 0) {
                    still_len = same;
                    if still_len > 0 {
                        let head = part(&cmds, 0, still_len);
                        target.still(true, |p| p.replay_bounded(&head));
                        still_built += 1;
                    }
                } else if steady > still_len {
                    let more = part(&cmds, still_len, steady);
                    target.still(false, |p| p.replay_bounded(&more));
                    still_len = steady;
                    still_built += 1;
                }
                all_cmds += cmds.len();
                // only the rectangles that can have changed, on the last frame's pixels (src/still.rs)
                let plan = match &mut target { Target::Cpu(r, _) if drawn > 0 && how != "0" => still::plan(r, &prev, &cmds, rw, rh, still_len), _ => None };
                stale = stale.zip(plan.as_ref()).map(|(mut s, p)| { s.extend_from_slice(&p.rects); s });
                if let (Some(plan), Target::Cpu(r, kept)) = (plan.filter(|p| p.less), &mut target) {
                    still::draw(r, &plan, &cmds, tol, rw, (still_len > 0).then_some(&kept[..]), &mut side, &mut buf);
                    part_frames += 1;
                    part_pixels += plan.rects.iter().map(|r| r.area()).sum::<f64>() / (rw * rh) as f64;
                    if how == "check" {
                        check.resize(buf.len(), 0);
                        let all = anyrender::Scene { tolerance: tol, commands: cmds };
                        anyrender::ImageRenderer::render(r, |p| p.replay_bounded(&all), &mut check[..]);
                        cmds = all.commands;
                        if check != buf {
                            part_bad += 1;
                            let at: Vec<usize> = (0..buf.len() / 4).filter(|i| buf[i * 4..i * 4 + 4] != check[i * 4..i * 4 + 4]).collect();
                            let (xs, ys): (Vec<usize>, Vec<usize>) = at.iter().map(|i| (i % rw as usize, i / rw as usize)).unzip();
                            eprintln!("mnext: still check: frame {f}: {} pixels differ in {:?}..{:?} x {:?}..{:?}; drawn {:?}", at.len(), xs.iter().min(), xs.iter().max(), ys.iter().min(), ys.iter().max(), plan.rects);
                            buf.copy_from_slice(&check);
                        }
                    }
                } else if still_len > 0 {
                    let tail = part(&cmds, still_len, cmds.len());
                    target.frame(true, &mut buf, |p| p.replay_bounded(&tail));
                    still_frames += 1; still_cmds += still_len;
                } else {
                    let all = anyrender::Scene { tolerance: rec.tolerance, commands: cmds };
                    target.frame(false, &mut buf, |p| p.replay_bounded(&all));
                    cmds = all.commands;
                }
                prev = cmds; prev_same = same;
                }
            }
            t_paint += t2.elapsed().as_secs_f64() * 1e3;
            drawn += 1;
        }
        if let Some(p) = seams.filter(|_| f == hi || f == lo && jumped) { p.seam(f, f == lo && jumped, &buf); }
        if f == hi { continue; }
        if let Some(g) = guard.as_mut() { if let Err(e) = g.frame(f, &buf, w, h) { st.unsup.push(e); } }
        let t3 = Instant::now();
        if let Some((_, _, dir)) = edges.as_ref().filter(|e| f < e.0 || f >= e.1) { std::fs::write(format!("{dir}/{f}.bgra"), &buf).unwrap(); continue; }
        if let Some(out) = out.as_deref() {
            if direct {
                match &stale { Some(rects) => yuv::update(&buf, rw as usize, rh as usize, rects, &mut planes), None => yuv::from_bgra(&buf, rw as usize, rh as usize, &mut planes) }
                if how == "check" {
                    yuv::from_bgra(&buf, rw as usize, rh as usize, &mut check);
                    if check != planes { part_bad += 1; eprintln!("mnext: still check: frame {f}: the converted frame differs; changed {stale:?}"); planes.copy_from_slice(&check); }
                }
                stale = Some(vec![]);
            }
            enc.get_or_insert_with(|| encoder(out)).stdin.as_mut().unwrap().write_all(if direct { &planes } else { &buf }).unwrap();
        }
        t_enc += t3.elapsed().as_secs_f64() * 1e3;
    }
    // this range's encoder finishes while the next range is drawn
    let t3 = Instant::now();
    if let Some(mut e) = enc { drop(e.stdin.take()); encoders.push_back(e); }
    while encoders.len() > 1 { encoders.pop_front().unwrap().wait().unwrap(); }
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    }
    let t3 = Instant::now();
    for mut e in encoders { e.wait().unwrap(); }
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    let _ = st().blocking();
    json!({ "preroll_ms": t_skip, "busy_ms": busy.elapsed().as_secs_f64() * 1e3, "guard": guard.map(|g| g.seen).unwrap_or_default(), "notes": *NOTES.lock().unwrap(), "webgpu_ms": st().gpu.as_ref().map(|g| g.ms).unwrap_or(0.0), "unsupported": st().unsup, "check_ms": st().check.ms, "drawn": drawn, "script_ms": t_script, "resolve_ms": st().resolve_ms - resolve0, "paint_ms": t_paint, "encode_ms": t_enc, "canvas_ms": st().canvas_ms, "media_ms": st().media_ms,
        "held_frames": held, "part_frames": part_frames, "part_share": if part_frames > 0 { part_pixels / part_frames as f64 } else { 0.0 }, "part_bad": part_bad, "still_frames": still_frames, "still_built": still_built, "still_share": if all_cmds > 0 { still_cmds as f64 / all_cmds as f64 } else { 0.0 } })
}

/// A number as `getComputedStyle` writes it: six significant digits.
fn six(v: f32) -> f64 {
    let step = 10f64.powi(5 - (v.abs().max(1.0).log10().floor() as i32));
    (v as f64 * step).round() / step
}
