//! The open page: its document, its canvases and pictures, and what its scripts ask of them.
use crate::files::Files;
use crate::queries::Queries;
use crate::report::note;
use crate::scripts::{MISSING_SCRIPTS, REJECTED, module_path};
use crate::workers::{TIMED, canvas_bit, hash};
use crate::{canvas2d, check, gl, gpu, media};
use blitz_dom::node::{ImageData, RasterImageData, SpecialElementData};
use blitz_dom::{Attribute, BaseDocument, LocalName, NodeData, NodeId, QualName, ns};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use style::properties::{PropertyDeclarationId, PropertyId};

#[path = "markup.rs"]
mod markup;

pub(crate) struct State { pub(crate) queries: Queries, pub(crate) css_waiting: Vec<(String, String)>, pub(crate) gpu: Option<gpu::Gpu>, pub(crate) real_gpu: bool, pub(crate) baselined: bool, pub(crate) check: check::Checker, pub(crate) page_fonts: check::PageFonts, pub(crate) allow: Vec<String>, pub(crate) media: media::Media, pub(crate) files: Files, pub(crate) media_ms: f64, pub(crate) skia_with_webgl: bool, pub(crate) gr: Option<gl::SkiaGl>, pub(crate) canvas_scale: f32, pub(crate) scale: f64, pub(crate) layers: bool, pub(crate) gl_dir: PathBuf, pub(crate) driver: Option<gl::Driver>, pub(crate) gls: HashMap<u32, gl::Gl>, pub(crate) gl_nodes: HashMap<u32, u64>, pub(crate) canvases: HashMap<u32, canvas2d::Canvas2D>, pub(crate) canvas_nodes: HashMap<u32, u64>, pub(crate) fonts: canvas2d::Fonts, pub(crate) canvas_ms: f64, /* the frame is gone past and not shown */ pub(crate) passing: bool, pub(crate) doc: BaseDocument, pub(crate) containers: Vec<(u64, u32, u32)>, pub(crate) w: u32, pub(crate) h: u32, pub(crate) dirty: bool, pub(crate) redraw: bool, pub(crate) resolves: u32, pub(crate) resolve_ms: f64, pub(crate) unsup: Vec<String>, pub(crate) calls: u64 }
pub(crate) static mut ST: *mut State = std::ptr::null_mut();
/// The page's state. `main` sets it once, before the first script runs; a call before that is a bug and stops loudly.
pub(crate) fn st() -> &'static mut State { unsafe { ST.as_mut() }.expect("the page state is set before it is used") }

fn nid(s: &str) -> NodeId { NodeId::from_u64(s.parse().unwrap()) }
fn qual(name: &str, svg: bool) -> QualName { QualName::new(None, if svg { ns!(svg) } else { ns!(html) }, LocalName::from(name)) }
fn attr_name(name: &str) -> QualName { QualName::new(None, ns!(), LocalName::from(name)) }

impl State {
    pub(crate) fn fresh(&mut self) {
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
    pub(crate) fn show_canvases(&mut self) {
        self.use_skia();
        for (cid, c) in self.canvases.iter_mut() {
            let Some(&node) = self.canvas_nodes.get(cid) else { continue };
            c.catch_up(&self.fonts);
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
            el.special_data = SpecialElementData::Image(Box::new(ImageData::Raster(RasterImageData { premultiplied, ..RasterImageData::new(g.bw as u32, g.bh as u32, Arc::new(px)) })));
            self.dirty = true;
        }
    }
    /// The WebGL canvases, in the order the page made them: the hash of what each shows.
    pub(crate) fn canvas_looks(&mut self) -> Vec<u64> {
        let Some(d) = self.driver.as_mut() else { return vec![] };
        let mut all: Vec<_> = self.gls.iter_mut().collect();
        all.sort_by_key(|g| *g.0);
        all.into_iter().map(|(_, g)| hash(&g.pixels(d, true))).collect()
    }
    /// The ones that drawings are missing from (`Gl::lacks`), a bit each in the same order; with a frame's drawing, only
    /// those that are to be seen in it.
    pub(crate) fn canvases_lacking(&self, seen_in: Option<&[anyrender::recording::RenderCommand]>) -> u64 {
        if !self.gls.values().any(gl::Gl::lacks) { return 0; }
        let mut all: Vec<_> = self.gls.iter().collect();
        all.sort_by_key(|g| *g.0);
        let seen = |cid: &u32| {
            let Some(cmds) = seen_in else { return true };
            let el = self.gl_nodes.get(cid).and_then(|n| self.doc.get_node(NodeId::from_u64(*n))).and_then(|n| n.element_data());
            let Some(picture) = el.and_then(|e| e.raster_image_data()).map(|i| i.data.id()) else { return false };
            use anyrender::{Paint, recording::RenderCommand as C};
            cmds.iter().any(|c| matches!(c, C::Fill(anyrender::recording::FillCommand { brush: Paint::Image(i), .. }) if i.image.data.id() == picture))
        };
        all.iter().enumerate().filter(|(_, (cid, g))| g.lacks() && seen(cid)).fold(0, |bits, (k, _)| bits | canvas_bit(k))
    }
    /// The WebGL canvases drawn into since this was last asked, the picture of each with `by` by `by` pixels as one, and
    /// with `sized` how large it is shown: pixels of the video to one of the canvas (0 where it is not to be seen).
    pub(crate) fn canvases_drawn(&mut self, by: i32, sized: bool) -> Vec<(u32, gl::small::Look, f64)> {
        let drawn: Vec<u32> = self.gls.iter_mut().filter_map(|(cid, g)| g.touched().then_some(*cid)).collect();
        if drawn.is_empty() { return vec![]; }
        let mut rec = anyrender::Scene::new();
        if sized {
            self.fresh();
            let zoom = self.scale / self.doc.viewport().scale_f64();
            blitz_paint::paint_scene(&mut rec, &mut self.doc, zoom, (self.w as f64 * self.scale) as u32, (self.h as f64 * self.scale) as u32, 0, 0);
        }
        let mut all = vec![];
        for cid in drawn {
            let Some(picture) = self.gl_nodes.get(&cid).and_then(|n| self.doc.get_node(NodeId::from_u64(*n))).and_then(|n| n.element_data()).and_then(|e| e.raster_image_data()).map(|i| i.data.id()) else { continue };
            use anyrender::{Paint, recording::RenderCommand as C};
            let shown = rec.commands.iter().filter_map(|c| match c {
                C::Fill(f) => match &f.brush { Paint::Image(i) if i.image.data.id() == picture => Some(f.transform * f.brush_transform.unwrap_or_default()), _ => None },
                _ => None,
            }).map(|t| { let [a, b, c, d, ..] = t.as_coeffs(); a.hypot(b).max(c.hypot(d)) }).fold(0.0, f64::max);
            let g = self.gls.get_mut(&cid).unwrap();
            let px = g.pixels(self.driver.as_mut().unwrap(), true);
            all.push((cid, gl::small::Look::of(&px, g.bw as usize, g.bh as usize, by as usize), shown));
        }
        all
    }
    /// With Skia on the graphics card, its context has to be the current one before Skia draws or reads.
    pub(crate) fn use_skia(&mut self) { if let (Some(d), Some(g)) = (self.driver.as_mut(), self.gr.as_ref()) { d.use_skia(g); } }
    /// Plays what waits on the 2D canvases (canvas2d/held.rs).
    fn catch_up(&mut self) { for c in self.canvases.values_mut() { c.catch_up(&self.fonts); } }
    pub(crate) fn c2d(&mut self, cmd: &str, cid: u32, node: f64, w: i32, h: i32, buf: &[f64], strs: &str) -> String {
        let t = Instant::now();
        self.use_skia();
        // (calls that wait are played with the fonts there were)
        if self.fonts.more() { self.catch_up(); self.fonts.take_page_fonts(); }
        let out = match cmd {
            "run" => {
                let moved = node >= 0.0 && self.canvas_nodes.insert(cid, node as u64) != Some(node as u64);
                let reads = canvas2d::reads(buf);
                if reads { for (_, c) in self.canvases.iter_mut().filter(|c| *c.0 != cid) { c.catch_up(&self.fonts); } }
                let mut c = match self.canvases.remove(&cid) { Some(c) if c.w == w.max(1) && c.h == h.max(1) => c, old => { if let Some(mut c) = old { c.drop_held(&self.fonts); } canvas2d::Canvas2D::new(w, h, self.canvas_scale, &self.fonts, self.gr.as_mut().map(|g| &mut g.ctx)) } };
                let strs: Vec<String> = serde_json::from_str(strs).unwrap();
                if self.passing && self.gr.is_none() { c.hold(buf, strs, &self.fonts, &mut self.canvases, &mut self.media); } else {
                    c.catch_up(&self.fonts);
                    c.run(buf, &strs, &self.fonts, &mut self.canvases, &mut self.media);
                }
                c.dirty |= moved;
                self.canvases.insert(cid, c);
                String::new()
            }
            "measure" => self.canvases.get_mut(&cid).map(|c| { c.catch_up(&self.fonts); c.measure(strs, &self.fonts) }).unwrap_or("0,0,0,0,0,0,0,0,0,0".into()),
            _ => panic!("c2d: {cmd}"),
        };
        self.canvas_ms += t.elapsed().as_secs_f64() * 1e3;
        out
    }
    pub(crate) fn apply(&mut self, ops: &str) {
        if ops.is_empty() { return; }
        let ops: Value = serde_json::from_str(ops).unwrap();
        let (mut srcs, mut texts) = (vec![], vec![]);
        let mut m = self.doc.mutate();
        for c in ops.as_array().unwrap() {
            let id = NodeId::from_u64(c[0].as_u64().unwrap());
            let name = c[1].as_str().unwrap();
            if name != "#node" { self.queries.attribute(name); self.check.attribute(id); } else { texts.push(id); }
            match (name, c[2].as_str()) {
                ("#node", Some(v)) => m.set_node_text(id, v),
                (_, Some(v)) => { m.set_attribute(id, attr_name(name), v); if name == "src" || name == "srcset" { srcs.push(id); } }
                (_, None) => m.clear_attribute(id, attr_name(name)),
            }
        }
        drop(m);
        for id in srcs { self.show_img(id); }
        for id in texts { if self.in_style(id) { self.check.moved(); } }
        self.dirty = true;
    }
    /// The file a page's URL names.
    pub(crate) fn file(&self, src: &str) -> PathBuf {
        let src = src.strip_prefix("http://mosio.local").unwrap_or(src);
        let src = src.split(['?', '#']).next().unwrap_or(src);
        self.files.path(&module_path("/scenes/s.html", src))
    }
    /// The file of an image's URL: a `data:` one is written to a file of its own.
    pub(crate) fn image_file(&self, src: &str) -> PathBuf {
        match src.starts_with("data:").then(|| data_url::DataUrl::process(src).ok().and_then(|d| d.decode_to_vec().ok())).flatten() {
            Some((bytes, _)) => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new(); bytes.hash(&mut h);
                let p = std::env::temp_dir().join(format!("mnext-data-{:016x}", h.finish()));
                // whole or not there: another worker can be about to read it
                if !p.exists() {
                    let own = p.with_extension(std::process::id().to_string());
                    if std::fs::write(&own, &bytes).is_err() || std::fs::rename(&own, &p).is_err() { let _ = std::fs::remove_file(&own); }
                }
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
    pub(crate) fn show_picture(&mut self, id: NodeId, src: &str, density: f32) {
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
    pub(crate) fn animate(&mut self, f: u32, fps: u32) {
        if !blitz_dom::util::has_animations() { return; }
        // (settling the style must not hide from the frame loop that the page changed)
        let changed = self.dirty;
        self.fresh();
        self.dirty |= changed;
        let now = 10_000_000 + (f as i64 + 1) * 1_000_000 / fps as i64;
        if self.doc.animate_images(now, if f == 0 { 1_000_000 / fps as i64 } else { now }) { self.dirty = true; }
    }
    /// The frame a video is at, put on the node that shows it.
    pub(crate) fn show_video(&mut self, vid: u32, node: i64) {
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
    pub(crate) fn step(&mut self, t: f64) {
        // settling the style must not hide from the frame loop that the page changed
        let changed = self.dirty;
        if TIMED.load(std::sync::atomic::Ordering::Relaxed) { self.fresh(); }
        self.at(t);
        self.dirty |= changed;
    }
    /// Looks at the page as it is now for what would be drawn differently from Chromium.
    pub(crate) fn inspect(&mut self) {
        self.fresh();
        self.page_fonts.take();
        self.check.scan(&self.doc, &self.page_fonts);
        self.check.scanned_layers(&mut self.doc);
    }
    /// Everything found so far that the user did not allow, sorted.
    pub(crate) fn blocking(&mut self) -> Vec<String> {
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
    fn is_style(&self, id: NodeId) -> bool { self.doc.get_node(id).and_then(|n| n.element_data()).is_some_and(|e| &*e.name.local == "style") }
    /// Whether `id` is the text of a <style>.
    fn in_style(&self, id: NodeId) -> bool { self.doc.get_node(id).and_then(|n| n.parent).is_some_and(|p| self.is_style(p)) }
    /// `id` came or moved, or is about to go: a text node changes no selector's result that is kept, and for the checks
    /// only what a <style> says.
    fn moved(&mut self, id: NodeId) {
        let text = self.doc.get_node(id).is_some_and(|n| matches!(n.data, NodeData::Text(_)));
        if !text { self.queries.moved(); }
        if !text || self.in_style(id) { self.check.moved(); }
    }
    fn place(&mut self, id: NodeId, at: &str) {
        let (p, before) = at.split_once(',').unwrap();
        let (p, before): (NodeId, i64) = (nid(p), before.parse().unwrap());
        let mut m = self.doc.mutate();
        if before >= 0 { m.insert_nodes_before(NodeId::from_u64(before as u64), &[id]) } else { m.append_children(p, &[id]) }
        drop(m);
        self.moved(id);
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
            // (as layout made it, not as it is rounded to the pixels it is drawn in)
            let l = n.unrounded_layout();
            let (w, h) = (l.size.width - l.padding.left - l.padding.right - l.border.left - l.border.right, l.size.height - l.padding.top - l.padding.bottom - l.border.top - l.border.bottom);
            let border_box = cv.computed_value_to_string(PropertyDeclarationId::Longhand(style::properties::LonghandId::BoxSizing)) == "border-box";
            let v = match (prop, border_box) { ("width", true) => l.size.width, ("width", false) => w, (_, true) => l.size.height, _ => h };
            // six digits, as CSS writes a length
            let v = (v as f64 * 64.0).floor() / 64.0;
            let digits = 6 - (v.abs().max(1.0).log10().floor() as i32 + 1);
            let k = 10f64.powi(digits.max(0));
            return format!("{}px", (v * k).round() / k);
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
        // (a node's transform moves it in pixels of the picture)
        let px = self.doc.viewport().scale_f64();
        let mut at = Some(id);
        while let Some(n) = at.and_then(|i| self.doc.get_node(i)) {
            if let (Some(t), Some(o)) = (n.transform().as_deref().copied(), self.doc.get_client_bounding_rect(n.id)) {
                let c = t.as_coeffs();
                p = p.map(|(x, y)| { let (x, y) = (x - o.x, y - o.y); (o.x + c[0] * x + c[2] * y + c[4] / px, o.y + c[1] * x + c[3] * y + c[5] / px) });
            }
            at = n.parent;
        }
        Some(round_box(p))
    }
    pub(crate) fn host(&mut self, cmd: &str, a: &str, b: &str) -> String {
        let id = || nid(a);
        match cmd {
            "info" => self.info(id()),
            "markup" => markup::read(a, b),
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
            "box" => { self.fresh(); let l = self.doc.get_node(id()).unwrap().unrounded_layout(); format!("{},{},{},{},{},{}", l.location.x, l.location.y, l.size.width, l.size.height, l.border.left + l.border.right, l.border.top + l.border.bottom) }
            "text" => self.doc.get_node(id()).map(|n| n.text_content()).unwrap_or_default(),
            // a copy of a node of a <template>, with nodes of its own, so that it can be searched before it is put in
            "clone" => { self.queries.moved(); let mut m = self.doc.mutate(); m.deep_clone_node(id()).as_u64().to_string() }
            "settext" => {
                if !self.doc.get_node(id()).is_some_and(|n| n.children.iter().all(|k| self.doc.get_node(*k).is_some_and(|k| matches!(k.data, NodeData::Text(_))))) { self.queries.moved(); self.check.moved(); }
                if self.is_style(id()) { self.check.moved(); }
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
            "move" => { self.moved(id()); let mut m = self.doc.mutate(); m.remove_node(id()); drop(m); self.place(id(), b); String::new() }
            "scroll" => { self.fresh(); let (x, y) = b.split_once(',').map(|(x, y)| (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0))).unwrap_or((0.0, 0.0)); /* Chromium keeps a scroll offset in whole pixels of the picture */ let k = self.doc.viewport().scale_f64(); self.doc.scroll_to(id(), (x * k).round() / k, (y * k).round() / k, blitz_dom::ScrollBehavior::Instant); self.dirty = true; String::new() }
            "scrolled" => { self.doc.get_node(id()).map(|n| { let o = n.scroll_offset(); format!("{},{}", o.x, o.y) }).unwrap_or("0,0".into()) }
            "remove" => { self.moved(id()); let mut m = self.doc.mutate(); m.remove_node(id()); drop(m); self.dirty = true; String::new() }
            "imgsrc" => self.doc.image_source(id()).map(|(src, d)| format!("{d}\n{src}")).unwrap_or_default(),
            "unsup" => { self.unsup.push(a.to_string()); String::new() }
            "log" => { if a != "log" || std::env::var("MNEXT_LOG").is_ok() { eprintln!("[page {a}] {b}"); } String::new() }
            _ => panic!("host: {cmd}"),
        }
    }
}

/// How finely a path is cut into lines for measuring: at 1 a curve comes out up to 0.15% shorter than in Chromium,
/// and GSAP then leaves dots of a dash at the start of a line that is not drawn yet.
const PATH_RES: f32 = 64.0;

/// the box round four points, as [x, y, width, height]
fn round_box(p: [(f64, f64); 4]) -> (f64, f64, f64, f64) {
    let (x, y) = (p.iter().map(|p| p.0).fold(f64::MAX, f64::min), p.iter().map(|p| p.1).fold(f64::MAX, f64::min));
    (x, y, p.iter().map(|p| p.0).fold(f64::MIN, f64::max) - x, p.iter().map(|p| p.1).fold(f64::MIN, f64::max) - y)
}

/// A number as `getComputedStyle` writes it: six significant digits.
fn six(v: f32) -> f64 {
    let step = 10f64.powi(5 - (v.abs().max(1.0).log10().floor() as i32));
    (v as f64 * step).round() / step
}
