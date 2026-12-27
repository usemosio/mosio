//! mnext: renders a Mosio/HyperFrames scene without a browser. V8 runs the page's scripts against a DOM that lives in a
//! Blitz document (Stylo, Taffy, Parley), Skia draws it, raw frames go to FFmpeg.
//!   mnext <scene.html> --project <dir> --lib <dir> --size WxH --fps N --frames N [--font f]... [--out f.mp4] [--crf N]
use anyrender::ImageRenderer;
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

struct Files { project: PathBuf, lib: PathBuf }
impl Files {
    fn path(&self, p: &str) -> PathBuf {
        match p.strip_prefix("/_lib/") { Some(r) => self.lib.join(r), None => self.project.join(p.trim_start_matches('/')) }
    }
}
impl NetProvider for Files {
    fn fetch(&self, _doc: usize, req: Request, handler: Box<dyn NetHandler>) {
        match std::fs::read(self.path(req.url.path())) {
            Ok(b) => handler.bytes(req.url.to_string(), Bytes::from(b)),
            Err(e) => handler.error(req.url.to_string(), e.to_string()),
        }
    }
}

struct State { doc: BaseDocument, containers: Vec<(u64, u32, u32)>, w: u32, h: u32, dirty: bool, resolves: u32, resolve_ms: f64, unsup: Vec<String>, calls: u64 }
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
        for _ in 0..3 {
            self.doc.resolve_at_frame_time();
            self.resolves += 1;
            let sizes = self.container_sizes();
            if sizes == self.containers { break; }
            self.containers = sizes;
            self.doc.restyle_all();
        }
        self.resolve_ms += t.elapsed().as_secs_f64() * 1e3;
        self.dirty = false;
    }
    fn container_sizes(&self) -> Vec<(u64, u32, u32)> {
        let mut out = vec![];
        let mut stack = vec![self.doc.root_element().id];
        while let Some(id) = stack.pop() {
            let Some(n) = self.doc.get_node(id) else { continue };
            if !n.is_element() { continue; }
            if n.primary_styles().is_some_and(|cv| !cv.get_box().container_type.is_normal()) {
                let l = n.final_layout();
                out.push((id.as_u64(), l.size.width.to_bits(), l.size.height.to_bits()));
            }
            stack.extend(n.children.iter().copied());
        }
        out
    }
    fn apply(&mut self, ops: &str) {
        if ops.is_empty() { return; }
        let ops: Value = serde_json::from_str(ops).unwrap();
        let mut m = self.doc.mutate();
        for c in ops.as_array().unwrap() {
            let id = NodeId::from_u64(c[0].as_u64().unwrap());
            let name = c[1].as_str().unwrap();
            match (name, c[2].as_str()) {
                ("#node", Some(v)) => m.set_node_text(id, v),
                (_, Some(v)) => m.set_attribute(id, attr_name(name), v),
                (_, None) => m.clear_attribute(id, attr_name(name)),
            }
        }
        drop(m);
        self.dirty = true;
    }
    fn place(&mut self, id: NodeId, at: &str) {
        let (p, before) = at.split_once(',').unwrap();
        let (p, before): (NodeId, i64) = (nid(p), before.parse().unwrap());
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
                json!({ "t": 1, "tag": e.name.local.to_string(), "svg": e.name.ns == ns!(svg), "attrs": attrs, "kids": kids, "p": n.parent.filter(|p| self.doc.get_node(*p).is_some_and(|x| x.is_element())).map(|p| p.as_u64()) }).to_string()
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
        if matches!(prop, "width" | "height") {
            let l = n.final_layout();
            let (w, h) = (l.size.width - l.padding.left - l.padding.right - l.border.left - l.border.right, l.size.height - l.padding.top - l.padding.bottom - l.border.top - l.border.bottom);
            let border_box = cv.computed_value_to_string(PropertyDeclarationId::Longhand(style::properties::LonghandId::BoxSizing)) == "border-box";
            let v = match (prop, border_box) { ("width", true) => l.size.width, ("width", false) => w, (_, true) => l.size.height, _ => h };
            return format!("{}px", v);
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
    fn host(&mut self, cmd: &str, a: &str, b: &str) -> String {
        let id = || nid(a);
        match cmd {
            "info" => self.info(id()),
            "root" => self.doc.root_element().id.as_u64().to_string(),
            "win" => format!("{},{}", self.w, self.h),
            "isprop" => (PropertyId::parse_enabled_for_all_content(a).is_ok() as u8).to_string(),
            "cs" => self.computed(id(), b),
            "rect" => { self.fresh(); self.doc.get_client_bounding_rect(id()).map(|r| format!("{},{},{},{}", r.x, r.y, r.width, r.height)).unwrap_or("0,0,0,0".into()) }
            "box" => { self.fresh(); let l = self.doc.get_node(id()).unwrap().final_layout(); format!("{},{},{},{}", l.location.x, l.location.y, l.size.width, l.size.height) }
            "text" => self.doc.get_node(id()).map(|n| n.text_content()).unwrap_or_default(),
            "settext" => {
                let mut m = self.doc.mutate();
                m.remove_and_drop_all_children(id());
                let t = if b.is_empty() { None } else { let t = m.create_text_node(b); m.append_children(id(), &[t]); Some(t) };
                drop(m);
                self.dirty = true;
                t.map(|t| t.as_u64().to_string()).unwrap_or_default()
            }
            "qsa" => match self.doc.query_selector_all_in(id(), b) { Ok(v) => v.iter().map(|x| x.as_u64().to_string()).collect::<Vec<_>>().join(","), Err(_) => { self.unsup.push(format!("selector {b}")); String::new() } },
            "matches" => (self.doc.query_selector_all(b).map(|v| v.contains(&id())).unwrap_or(false) as u8).to_string(),
            "new" => {
                let j: Value = serde_json::from_str(b).unwrap();
                let attrs = j["attrs"].as_object().unwrap().iter().map(|(k, v)| Attribute { name: attr_name(k), value: v.as_str().unwrap().to_string() }).collect();
                let mut m = self.doc.mutate();
                let n = m.create_element(qual(j["tag"].as_str().unwrap(), j["svg"].as_bool().unwrap_or(false)), attrs);
                drop(m);
                self.place(n, a);
                n.as_u64().to_string()
            }
            "newtext" => { let mut m = self.doc.mutate(); let n = m.create_text_node(b); drop(m); self.place(n, a); n.as_u64().to_string() }
            "move" => { let mut m = self.doc.mutate(); m.remove_node(id()); drop(m); self.place(id(), b); String::new() }
            "remove" => { let mut m = self.doc.mutate(); m.remove_node(id()); drop(m); self.dirty = true; String::new() }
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
            st().unsup.push(format!("script error in {name}"));
            String::new()
        }
    }
}

/// The page's scripts in document order: (name, source).
fn scripts(html: &str, files: &Files) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut rest = html;
    while let Some(i) = rest.find("<script") {
        let open_end = i + rest[i..].find('>').unwrap();
        let tag = &rest[i..open_end];
        let close = open_end + rest[open_end..].find("</script>").unwrap();
        let attr = |k: &str| tag.find(&format!("{k}=\"")).map(|p| tag[p + k.len() + 2..].split('"').next().unwrap().to_string());
        let ty = attr("type").unwrap_or_default();
        if ty.is_empty() || ty == "text/javascript" || ty == "module" {
            if ty == "module" { st().unsup.push("<script type=module>".into()); }
            match attr("src") {
                Some(src) => match std::fs::read_to_string(files.path(&src)) { Ok(s) => out.push((src, s)), Err(e) => eprintln!("script {src}: {e}") },
                None => out.push(("inline".into(), rest[open_end + 1..close].to_string())),
            }
        }
        rest = &rest[close + 9..];
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let all = |k: &str| args.iter().enumerate().filter(|(_, a)| *a == k).map(|(i, _)| args[i + 1].clone()).collect::<Vec<_>>();
    let size = opt("--size").unwrap_or("1280x720".into());
    let (w, h) = size.split_once('x').map(|(a, b)| (a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap())).unwrap();
    let fps: u32 = opt("--fps").map(|v| v.parse().unwrap()).unwrap_or(30);
    let frames: u32 = opt("--frames").map(|v| v.parse().unwrap()).unwrap_or(60);
    let files = Arc::new(Files { project: opt("--project").unwrap().into(), lib: opt("--lib").unwrap().into() });
    let html = std::fs::read_to_string(&args[1]).unwrap();

    let t_open = Instant::now();
    let mut font_ctx = FontContext::new();
    for f in all("--font") { font_ctx.collection.register_fonts(std::fs::read(&f).unwrap().into(), None); }
    let cfg = DocumentConfig {
        viewport: Some(Viewport::new(w, h, 1.0, ColorScheme::Light)),
        base_url: Some("http://mosio.local/scenes/s.html".into()),
        net_provider: Some(files.clone()),
        font_ctx: Some(font_ctx),
        ..Default::default()
    };
    let doc = HtmlDocument::from_html(&html, cfg).into_inner();
    let state = Box::leak(Box::new(State { doc, containers: vec![], w, h, dirty: true, resolves: 0, resolve_ms: 0.0, unsup: vec![], calls: 0 }));
    unsafe { ST = state };
    st().fresh();
    let doc_ms = t_open.elapsed().as_secs_f64() * 1e3;

    v8::V8::set_flags_from_string("--single-threaded");
    v8::V8::initialize_platform(v8::new_single_threaded_default_platform(false).make_shared());
    v8::V8::initialize();
    let isolate = &mut v8::Isolate::new(Default::default());
    let hs = &mut v8::HandleScope::new(isolate);
    let context = v8::Context::new(hs, Default::default());
    let scope = &mut v8::ContextScope::new(hs, context);
    let f = v8::Function::new(scope, host).unwrap();
    let key = v8::String::new(scope, "__host").unwrap();
    context.global(scope).set(scope, key.into(), f.into());
    run(scope, include_str!("shim.js"), "shim");
    let t_js = Instant::now();
    for (name, src) in scripts(&html, &files) { run(scope, &src, &name); }
    let ops = run(scope, "__flush()", "flush");
    st().apply(&ops);
    let script_ms = t_js.elapsed().as_secs_f64() * 1e3;
    if let Some(js) = opt("--eval") { println!("{}", run(scope, &js, "eval")); return; }

    let enc_args = (opt("--preset").unwrap_or("faster".into()), opt("--crf").unwrap_or("18".into()));
    let out = opt("--out");
    let workers: u32 = opt("--workers").map(|v| v.parse().unwrap()).unwrap_or(1).min(frames).max(1);
    let t_all = Instant::now();
    let mut stats = json!({});
    if workers == 1 {
        stats = frames_range(scope, 0, frames, w, h, fps, out.as_deref(), &enc_args);
    } else {
        // One opened page, one copy of the process per core. V8 marks its memory MADV_DONTFORK, so a child would not
        // have the heap: turn that off for every mapping first.
        for l in std::fs::read_to_string("/proc/self/maps").unwrap().lines() {
            let (x, y) = l.split(' ').next().unwrap().split_once('-').unwrap();
            let (x, y) = (usize::from_str_radix(x, 16).unwrap(), usize::from_str_radix(y, 16).unwrap());
            unsafe { libc::madvise(x as *mut libc::c_void, y - x, libc::MADV_DOFORK) };
        }
        let out = out.clone().expect("--workers needs --out");
        let seg = |k: u32| format!("{out}.seg{k}.mp4");
        let mut pids = vec![];
        for k in 0..workers {
            let (lo, hi) = (frames * k / workers, frames * (k + 1) / workers);
            let pid = unsafe { libc::fork() };
            if pid == 0 {
                let r = frames_range(scope, lo, hi, w, h, fps, Some(&seg(k)), &enc_args);
                std::fs::write(format!("{}.json", seg(k)), r.to_string()).unwrap();
                unsafe { libc::_exit(0) };
            }
            pids.push(pid);
        }
        let mut failed = 0;
        for pid in pids { let mut st = 0; unsafe { libc::waitpid(pid, &mut st, 0) }; if st != 0 { failed += 1; } }
        let list = format!("{out}.txt");
        std::fs::write(&list, (0..workers).map(|k| format!("file '{}'\n", std::path::Path::new(&seg(k)).file_name().unwrap().to_string_lossy())).collect::<String>()).unwrap();
        let ok = Command::new(std::env::var("FFMPEG").unwrap_or("ffmpeg".into())).args(["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", &list, "-c", "copy", &out]).status().unwrap().success();
        let parts: Vec<Value> = (0..workers).filter_map(|k| serde_json::from_slice(&std::fs::read(format!("{}.json", seg(k))).ok()?).ok()).collect();
        for k in 0..workers { let _ = std::fs::remove_file(seg(k)); let _ = std::fs::remove_file(format!("{}.json", seg(k))); }
        let _ = std::fs::remove_file(&list);
        let sum = |key: &str| parts.iter().map(|p| p[key].as_f64().unwrap_or(0.0)).sum::<f64>();
        stats = json!({ "workers": workers, "failed_workers": failed, "joined": ok, "drawn": sum("drawn"), "script_ms": sum("script_ms"), "resolve_ms": sum("resolve_ms"), "paint_ms": sum("paint_ms"), "encode_ms": sum("encode_ms") });
    }
    let st = st();
    st.unsup.sort(); st.unsup.dedup();
    stats["frames"] = json!(frames); stats["open_doc_ms"] = json!(doc_ms); stats["open_script_ms"] = json!(script_ms);
    stats["frames_wall_ms"] = json!(t_all.elapsed().as_secs_f64() * 1e3); stats["total_ms"] = json!(t_open.elapsed().as_secs_f64() * 1e3);
    stats["host_calls"] = json!(st.calls); stats["unsupported"] = json!(st.unsup);
    println!("{stats}");
}

/// Renders frames lo..hi and, with `out`, encodes them. Seeks straight to `lo`: a page's state is a function of its frame.
fn frames_range(scope: &mut v8::HandleScope, lo: u32, hi: u32, w: u32, h: u32, fps: u32, out: Option<&str>, enc_args: &(String, String)) -> Value {
    let mut renderer = anyrender_skia::SkiaImageRenderer::new(w, h);
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let mut enc = out.map(|out| {
        Command::new(std::env::var("FFMPEG").unwrap_or("ffmpeg".into()))
            .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-framerate", &fps.to_string(), "-i", "-"])
            .args(["-vf", "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p", "-c:v", "libx264", "-preset", &enc_args.0, "-crf", &enc_args.1, "-threads", "2", "-g", &(2 * fps).to_string()])
            .args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", out])
            .stdin(Stdio::piped()).spawn().unwrap()
    });
    let (mut t_script, mut t_paint, mut t_enc, mut drawn) = (0.0, 0.0, 0.0, 0u32);
    let resolve0 = st().resolve_ms;
    for f in lo..hi {
        let t0 = Instant::now();
        let ops = run(scope, &format!("__frame({f},{fps})"), "frame");
        let st = st();
        st.apply(&ops);
        t_script += t0.elapsed().as_secs_f64() * 1e3;
        if st.dirty || f == lo {
            st.fresh();
            let t2 = Instant::now();
            renderer.render(|scene| blitz_paint::paint_scene(scene, &mut st.doc, 1.0, w, h, 0, 0), &mut buf);
            t_paint += t2.elapsed().as_secs_f64() * 1e3;
            drawn += 1;
        }
        let t3 = Instant::now();
        if let Some(e) = enc.as_mut() { e.stdin.as_mut().unwrap().write_all(&buf).unwrap(); }
        t_enc += t3.elapsed().as_secs_f64() * 1e3;
    }
    let t3 = Instant::now();
    if let Some(mut e) = enc { drop(e.stdin.take()); e.wait().unwrap(); }
    t_enc += t3.elapsed().as_secs_f64() * 1e3;
    json!({ "drawn": drawn, "script_ms": t_script, "resolve_ms": st().resolve_ms - resolve0, "paint_ms": t_paint, "encode_ms": t_enc })
}
