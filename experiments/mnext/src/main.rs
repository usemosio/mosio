//! mnext: renders a Mosio/HyperFrames scene without a browser. V8 runs the page's scripts against a DOM that lives in a
//! Blitz document (Stylo, Taffy, Parley), Skia draws it, raw frames go to FFmpeg.
//!   mnext <scene.html> --project <dir> --lib <dir> --size WxH --fps N --frames N [--font f]... [--out f.mp4] [--crf N]
mod auto;
mod canvas2d;
mod check;
mod files;
mod fold;
#[cfg(not(any(target_os = "macos", windows)))]
mod fonts;
#[cfg(any(target_os = "macos", windows))]
#[path = "fonts_system.rs"]
mod fonts;
mod frames;
mod gl;
mod gpu;
mod guard;
#[cfg(target_os = "linux")]
mod held;
#[cfg(windows)]
mod job;
mod join;
mod machine;
mod machine_fonts;
mod media;
mod ops;
mod page;
mod project;
mod queries;
mod report;
mod scripts;
mod sound;
mod still;
mod stop;
mod workers;
mod yuv;
use auto::{Auto, Kind};
use blitz_dom::{DocumentConfig, FontContext};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use files::Files;
use frames::frames_range;
use machine_fonts::system_fonts;
use ops::{c2d, glcall, gpucall, host, mediacall};
use page::{ST, State, st};
use report::{NOTES, refuse};
use scripts::{MOD_FILES, names, on_reject, run, run_module, scripts};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Instant;
use workers::{HISTORY, Pieces, TIMED, Table, note_history, note_timed, remove, set_pieces, straight};

/// The default speed, made lighter: a fifth less encoding time for files about a fifth larger and
/// the same picture (measured on 187 pages). Other speeds are the caller's choice and stay as given.
pub fn light_x264(speed: &str) -> Vec<String> {
    if speed == "faster" { vec!["-x264-params".into(), "trellis=0:subme=1:ref=1:b-adapt=0:me=dia:deadzone-inter=11:deadzone-intra=6".into()] } else { vec![] }
}

/// Draws nothing, but takes the page through frames `at` and looks for what would not be drawn as Chromium draws it.
fn look(scope: &mut v8::HandleScope, at: &[u32], fps: u32) {
    for &f in at {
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
}

/// The same for a check, which shows nobody what is drawn: what a WebGL page only draws into the canvas itself is left out
/// after the first frame (`skim` in src/gl.rs). Where a script turns out to read it, this process begins again and draws
/// all of it.
#[cfg(target_os = "linux")]
fn glance(scope: &mut v8::HandleScope, at: &[u32], fps: u32) {
    use std::os::unix::process::CommandExt;
    const ALL: &str = "MNEXT_CHECK_DRAWS";
    look(scope, &at[..1], fps);
    if let Some(d) = st().driver.as_mut() { d.skim = std::env::var_os(ALL).is_none(); }
    look(scope, &at[1..], fps);
    if !st().driver.as_ref().is_some_and(|d| d.skim && d.missed) { return; }
    gl::card::again();
    let e = std::process::Command::new(std::env::current_exe().unwrap()).args(std::env::args_os().skip(1)).arg("--check").env(ALL, "1").exec();
    panic!("the check of the page cannot begin again: {e}");
}

/// Whether this process can be copied, its page with it: it is alone in itself (a copy has only the thread that made it,
/// and whatever the others held stays held) and has nothing open on a graphics card. macOS: its frameworks do not work in
/// a copy of a process (CoreText's list of fonts crashes there), and Windows has no fork. To be asked right before.
fn copies() -> bool { cfg!(target_os = "linux") && machine::threads() == 1 && st().gpu.is_none() && st().driver.as_ref().is_none_or(|d| !d.gpu) }

/// What was found out about the machine's graphics card, where this process asked; `all` of it for `mnext project`.
fn webgl_probe(all: bool) -> serde_json::Value {
    #[cfg(not(any(target_os = "macos", windows)))]
    return { let v = json!(gl::card::verdict()); if all { v } else { gl::card::shown(v) } };
    #[cfg(any(target_os = "macos", windows))]
    { let _ = all; json!(null) }
}

fn main() {
    #[cfg(not(any(target_os = "macos", windows)))]
    if std::env::args().nth(1).as_deref() == Some("gl-probe") { gl::card::child(&PathBuf::from(std::env::args_os().nth(2).unwrap())); }
    #[cfg(not(any(target_os = "macos", windows)))]
    if std::env::args().nth(1).as_deref() == Some("gl-find") { gl::card::find(&PathBuf::from(std::env::args_os().nth(2).unwrap())); }
    #[cfg(not(any(target_os = "macos", windows)))]
    if std::env::args().nth(1).as_deref() == Some("gl-keep") { gl::nvidia::keep(std::env::args().nth(2).unwrap().parse().unwrap(), &PathBuf::from(std::env::args_os().nth(3).unwrap())); }
    // (this process is to check its page and keep it: src/held.rs)
    #[cfg(target_os = "linux")]
    let waits = held::asked();
    #[cfg(not(target_os = "linux"))]
    let waits: Option<()> = None;
    // Skia picks its code for newer processors (AVX2, AVX-512) only when told to; without this it draws with SSE2.
    skia_safe::graphics::init();
    // Windows gives the main thread 1 MB of stack, an eighth of what Linux and macOS give. V8 and the layout of
    // deeply nested pages need more, so all of it runs on a thread that has it.
    #[cfg(windows)]
    if std::thread::current().name() != Some("mnext") {
        job::end_together();
        // ffprobe is looked for beside the ffmpeg that FFMPEG names, by a name without `.exe`
        if let (Ok(f), Err(_)) = (std::env::var("FFMPEG"), std::env::var("FFPROBE")) {
            // SAFETY: no other thread is there yet
            if let Some(dir) = f.strip_suffix("ffmpeg.exe") { unsafe { std::env::set_var("FFPROBE", format!("{dir}ffprobe.exe")) }; }
        }
        let run = std::thread::Builder::new().name("mnext".into()).stack_size(64 << 20).spawn(main).unwrap();
        // a panic has been printed by its thread; the exit code is the one it gives on the other systems
        std::process::exit(if run.join().is_ok() { 0 } else { 101 });
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    stop::follow_parent();
    let args: Vec<String> = std::env::args().collect();
    // --gl-adapter (src/gl/adapter.rs), but not one of the command after --fallback
    let own = args.split(|a| a == "--fallback").next().unwrap();
    let adapter = gl::adapter::option(own);
    // `mnext gl-info [--gl <dir>] [--gl-device auto|cpu|gpu] [--gl-adapter <text>]`: what WebGL is drawn with here (src/gl/info.rs)
    if args.get(1).map(String::as_str) == Some("gl-info") {
        // SAFETY: no other thread is there yet
        if let Some(d) = own.iter().position(|a| a == "--gl-device").and_then(|i| own.get(i + 1)) { unsafe { std::env::set_var("MNEXT_GL_DEVICE", d) }; }
        let dir = gl::dir(own.iter().position(|a| a == "--gl").and_then(|i| own.get(i + 1).cloned()));
        println!("{}", adapter.map_or_else(|e| gl::info::failed(&e), |()| gl::info::info(&dir)));
        return;
    }
    if let Err(e) = adapter {
        eprintln!("mnext: {e}");
        println!("{}", json!({ "rendered": false, "unsupported": [e] }));
        std::process::exit(2);
    }
    // `mnext project <dir> ...`: a whole Mosio project (src/project.rs)
    if args.get(1).map(String::as_str) == Some("project") { project::run(&args[2..]); }
    let opt = |k: &str| args.iter().position(|a| a == k).map(|i| args[i + 1].clone());
    let all = |k: &str| args.iter().enumerate().filter(|(_, a)| *a == k).map(|(i, _)| args[i + 1].clone()).collect::<Vec<_>>();
    let size = opt("--size").unwrap_or("1280x720".into());
    let (w, h) = size.split_once('x').map(|(a, b)| (a.parse::<u32>().unwrap(), b.parse::<u32>().unwrap())).unwrap();
    let flag = |k: &str| args.iter().any(|a| a == k);
    // where the video is made; a scene of `mnext project` makes it where that says (src/stop.rs)
    let out = match opt("--out") {
        Some(o) if stop::first() && opt("--range").is_none() && !flag("--check") => Some(stop::begin(&o).unwrap_or_else(|e| stop::no_output(&e)).1),
        o => o,
    };
    // --draft: draw at half size and scale up, with a quicker encode. --scale S: the size to draw at alone.
    let draft = flag("--draft");
    let scale: f64 = opt("--scale").map(|v| v.parse().unwrap()).unwrap_or(if draft { 0.5 } else { 1.0 });
    // --gpu: WebGL on the machine's graphics card (through ANGLE on its Vulkan driver) in place of the processor, and
    // on a page that uses WebGL Skia too. A page without WebGL stays on the processor: opening the device costs more
    // than the card saves at this size.
    // --gl-device auto|cpu|gpu (or MNEXT_GL_DEVICE): `gpu` is --gpu, `cpu` never the card, and `auto`, the default, on
    // Linux the card where there is one that passes a test (src/gl/card.rs), else the processor.
    let device = if flag("--gpu") { Some("gpu".into()) } else { opt("--gl-device") };
    let gpu = device.as_deref() == Some("gpu");
    if let Some(d) = &device { unsafe { std::env::set_var("MNEXT_GL_DEVICE", d) }; }
    #[cfg(not(any(target_os = "macos", windows)))]
    let skia_with_webgl = {
        if let Err(e) = gl::card::mode() { eprintln!("mnext: {e}"); std::process::exit(2); }
        if flag("--check") || waits.is_some() { gl::card::later(); }
        gpu || gl::card::mode() == Ok("auto")
    };
    #[cfg(any(target_os = "macos", windows))]
    let skia_with_webgl = gpu;
    // --skia-gl: Skia draws through ANGLE from the start, whatever the page uses (worth it for large frames)
    let skia_gl = flag("--skia-gl");
    let fps: u32 = opt("--fps").map(|v| v.parse().unwrap()).unwrap_or(30);
    let frames: u32 = opt("--frames").map(|v| v.parse().unwrap()).unwrap_or(60);
    // --reads FILE --scene-id ID: the scene's list in Mosio's file of reads; a scene it does not name reads nothing
    let reads: Option<Vec<String>> = opt("--reads").map(|f| {
        let all: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap_or_else(|e| panic!("--reads {f}: {e}"))).unwrap_or_else(|e| panic!("--reads {f}: {e}"));
        let id = opt("--scene-id").unwrap_or_default();
        match all.get(&id) { Some(serde_json::Value::Null) => None, Some(l) => Some(l.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect()), None => Some(vec![]) }
    }).unwrap_or(None);
    let files = Arc::new(Files { reads, project: opt("--project").unwrap().into(), lib: opt("--lib").unwrap().into(), missing: Default::default(), asked: Default::default() });
    let html = std::fs::read_to_string(&args[1]).unwrap();
    { let mut styles = String::new(); let mut rest = html.as_str(); while let Some(i) = rest.find("<style") { let j = rest[i..].find("</style>").map(|j| i + j).unwrap_or(rest.len()); styles.push_str(&rest[i..j]); rest = &rest[j..]; }
      if html.contains("style=") { styles.push_str(&html); } note_timed(styles.as_bytes()); note_history(&html); }

    // The Linux driver of WebGL starts no threads (gl-driver/README.md). That is right where several workers share the
    // cores; a video that one process draws, or begins with (auto), gets as many as there are. The workers are told
    // through the environment. (`auto` has as many as it may: each is a copy of this process, which one thread allows.)
    let most = || opt("--max-workers").map(|v| v.parse().unwrap()).unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get() as u32).min(frames / 15));
    let several = opt("--workers").is_some_and(|v| if v == "auto" { most() } else { v.parse().unwrap() } > 1);
    // So does a check, also before a render with several.
    if cfg!(target_os = "linux") && (!several || waits.is_some()) && opt("--range").is_none() && std::env::var_os("MNEXT_GL_THREADS").is_none() {
        // SAFETY: no other thread exists yet
        unsafe { std::env::set_var("MNEXT_GL_THREADS", std::thread::available_parallelism().map_or(1, |n| n.get()).to_string()) };
    }

    let mut t_open = Instant::now();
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
    // ANGLE's libraries (libEGL.so, libGLESv2.so, libvk_swiftshader.so, vk_swiftshader_icd.json; macOS and Windows: libEGL and libGLESv2), from an ANGLE build
    let gl_dir: PathBuf = gl::dir(opt("--gl"));
    MOD_FILES.with(|f| *f.borrow_mut() = Some(files.clone()));
    let state = Box::leak(Box::new(State { queries: Default::default(), css_waiting: Vec::new(), gpu: None, real_gpu: gpu, baselined: false, check: check::Checker::new(), page_fonts: Default::default(), allow: opt("--allow").map(|a| a.split(',').map(|x| x.trim().to_string()).collect()).unwrap_or_default(), media: Default::default(), files: (*files).clone(), media_ms: 0.0, skia_with_webgl, gr: None, canvas_scale: scale as f32, scale, layers: !flag("--no-layers"), gl_dir, driver: None, gls: HashMap::new(), gl_nodes: HashMap::new(), canvases: HashMap::new(), canvas_nodes: HashMap::new(), fonts: canvas2d::Fonts::new(&font_files, &system), canvas_ms: 0.0, webgl_ms: (0.0, 0.0), doc, containers: vec![], w, h, dirty: true, redraw: true, resolves: 0, resolve_ms: 0.0, unsup: vec![], calls: 0 }));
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
    // --encoder x264 (default) | nvenc | auto: the card's H.264 encoder where FFmpeg has it and it starts. It takes
    // about a second to start and was no quicker than x264 at 720p, so nothing turns it on by itself.
    // Asked once; the workers are told through the environment.
    if std::env::var("MNEXT_ENC").is_err() {
        let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
        let want = opt("--encoder").unwrap_or("x264".into());
        let works = || stop::command(&ffmpeg).args(["-v", "error", "-f", "lavfi", "-i", "color=black:s=256x256:r=30", "-frames:v", "2", "-c:v", "h264_nvenc", "-f", "null", "-"]).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        let enc = match want.as_str() { "x264" => "x264", "nvenc" => "nvenc", "auto" => if (cfg!(windows) || std::path::Path::new("/dev/nvidiactl").exists()) && works() { "nvenc" } else { "x264" }, e => panic!("--encoder {e}: x264, nvenc or auto") };
        unsafe { std::env::set_var("MNEXT_ENC", enc) };
    }
    // Before any frame is drawn or encoded: the page at a few moments, and whether it can be rendered at all.
    // --check stops there and only reports.
    // (macOS and Windows: a worker does it too, so that its page has been through the same frames as with one worker)
    if opt("--range").is_none() || cfg!(any(target_os = "macos", windows)) {
        let checks = flag("--check") || waits.is_some();
        let at: Vec<u32> = if checks { let mut v: Vec<u32> = (0..=8).map(|i| (frames - 1) * i / 8).collect(); v.dedup(); v } else { vec![0] };
        let found = || { let bad = st().blocking(); json!({ "rendered": false, "unsupported": bad, "checked_frames": 9.min(frames), "webgl": st().driver.as_ref().map_or("none", |d| d.drew().0), "webgl_probe": if bad.is_empty() { webgl_probe(true) } else { json!(null) } }) };
        // (a page that is kept stays at the first of them: a copy goes through the others)
        #[cfg(target_os = "linux")]
        if let Some(waits) = waits {
            if st().driver.is_some() || !copies() { glance(scope, &at, fps); println!("{}", found()); return; }
            look(scope, &at[..1], fps);
            let t = Instant::now();
            let Some((all, copy)) = held::in_copy(|| { look(scope, &at[1..], fps); found() }) else { eprintln!("mnext: the check of the page did not finish"); std::process::exit(1) };
            waits.wait(held::found(all, webgl_probe(true)), copy);
            // (opening the page took none of this)
            t_open += t.elapsed();
        } else if flag("--check") { glance(scope, &at, fps); } else { look(scope, &at, fps); }
        #[cfg(not(target_os = "linux"))]
        look(scope, &at, fps);
        let blocking = st().blocking();
        if !blocking.is_empty() { refuse(&blocking, out.as_deref()); }
        if flag("--check") { println!("{}", found()); return; }
    }
    // --workers N, or auto: where a worker is a copy of this process, one per core with at least 15 frames each, or
    // --max-workers N of them; where it opens the page itself, up to that many, when they are found to be worth it
    // (src/auto.rs); and one where the graphics card draws WebGL, since every process would open a device of its own
    // (more with MNEXT_GL_CARD_WORKERS=1, see src/gl.rs).
    // (`copies`: on macOS and Windows every worker opens the page itself)
    let threads = machine::threads();
    #[cfg_attr(windows, allow(unused_mut))]
    let mut fork = copies();
    let (workers, max): (u32, u32) = match opt("--workers").as_deref() {
        Some("auto") if opt("--range").is_none() => {
            let most = most();
            if st().driver.as_ref().is_some_and(|d| d.gpu) && !gl::several() { (1, 1) } else if fork { (most, 1) } else { (1, most) }
        }
        Some(v) => (v.parse().unwrap(), 1),
        None => (1, 1),
    };
    let workers = workers.min(frames).max(1);
    // The frames a page really draws often sit together (a still page after its entrance draws none), so a worker with
    // an equal share of the frames had nearly all the drawing. Workers take pieces instead, the next one when done, each
    // no longer than the encoder's key frame interval. A page with CSS animations or transitions keeps one share per
    // worker: what comes before a piece is run again up to it, which would cost every worker the whole video.
    // A page that draws on canvases can go on from what it drew before, so without WebGL it keeps one share per
    // worker too. A page with WebGL takes pieces: most of its time is drawing. Where one of its pieces ends, the
    // worker draws the next frame too, and that has to be the picture the worker of the next piece began with.
    // Where it is not, all of it is done again without jumps.
    // (a page without WebGL takes pieces with no look at where they meet)
    let kind = move || {
        let (st, no_gl) = (st(), st().driver.is_none() && st().gpu.is_none());
        let timed = TIMED.load(std::sync::atomic::Ordering::Relaxed) || HISTORY.load(std::sync::atomic::Ordering::Relaxed) || blitz_dom::util::has_animations();
        let canvas = !st.canvases.is_empty() || !st.canvas_nodes.is_empty();
        Kind { pieces: !timed && !straight() && if no_gl { !canvas } else { (gl::several() || !gpu && !(cfg!(target_os = "linux") && st.driver.as_ref().is_some_and(|d| d.gpu))) && st.gpu.is_none() }, look: !no_gl }
    };
    // (MNEXT_PIECE: another length, to try a page with many pieces)
    let piece = |workers: u32| std::env::var("MNEXT_PIECE").ok().and_then(|v| v.parse().ok()).unwrap_or(2 * fps).min(frames.div_ceil(workers)).max(1);
    let open_ms = t_open.elapsed().as_secs_f64() * 1e3;
    let t_all = Instant::now();
    let mut stats;
    if let Ok(p) = std::env::var("MNEXT_PIECES") {
        // a worker of another mnext that shares the video out in pieces (a page with WebGL, which each opens itself)
        let (len, file) = p.split_once(':').unwrap();
        let (len, out) = (len.parse().unwrap(), out.clone().unwrap());
        let table = Table::open(frames, file.as_ref()).unwrap_or_else(|e| panic!("{file}: {e}"));
        let all = set_pieces(Some(Pieces::of(table, kind().look || cfg!(target_os = "linux")))).unwrap();
        stats = frames_range(scope, &mut || all.take(len, frames).map(|(i, lo, hi)| (lo, hi, Some(format!("{out}.seg{i}.mp4")))), &mut |_| None, w, h, fps, &enc_args);
    } else if let (2.., false, Some(out)) = (max, straight(), out.as_deref()) {
        let auto = std::cell::RefCell::new(Auto::new(out, frames, piece(max), max, open_ms, Box::new(kind)));
        let mut own = Some((0, frames, out.to_string()));
        let mut next = || own.take().or_else(|| auto.borrow().next()).map(|(lo, hi, out)| (lo, hi, Some(out)));
        let own = frames_range(scope, &mut next, &mut |s| auto.borrow_mut().cut(s), w, h, fps, &enc_args);
        // (met by this process itself: the others end with it)
        let blocking = st().blocking();
        if cfg!(target_os = "linux") && !blocking.is_empty() && !workers::pieces().is_some_and(|p| p.bad()) { refuse(&blocking, Some(out)); }
        stats = auto.into_inner().end(own);
    } else if workers == 1 {
        let (lo, hi) = opt("--range").map(|r| { let (a, b) = r.split_once(':').unwrap(); (a.parse().unwrap(), b.parse().unwrap()) }).unwrap_or((0, frames));
        let mut one = Some((lo, hi, out.clone()));
        stats = frames_range(scope, &mut || one.take(), &mut |_| None, w, h, fps, &enc_args);
    } else {
        // One opened page, one copy of the process per core.
        let out = out.clone().expect("--workers needs --out");
        let seg = |k: u32| format!("{out}.seg{k}.mp4");
        #[cfg(target_os = "linux")]
        let mut pids: Vec<libc::pid_t> = vec![];
        let mut children = vec![];
        let Kind { pieces, look } = kind();
        let len = piece(workers);
        let ranges: Vec<(u32, u32)> = if pieces {
            (0..frames.div_ceil(len)).map(|i| (i * len, ((i + 1) * len).min(frames))).collect()
        } else {
            (0..workers).map(|k| (frames * k / workers, frames * (k + 1) / workers)).collect()
        };
        let share = |k: u32| (frames * k / workers, frames * (k + 1) / workers);
        #[cfg(target_os = "linux")]
        if fork {
            let all = set_pieces(Some(Pieces::forked(frames, look))).unwrap();
            let this = std::process::id();
            stop::copyable();
            for k in 0..workers {
                if !copies() {
                    // (nothing between two copies starts a thread; if something did, nobody is to go on from half a copy)
                    fork = false;
                    for p in pids.drain(..) { unsafe { libc::kill(p, libc::SIGKILL); libc::waitpid(p, std::ptr::null_mut(), 0); } }
                    set_pieces(None);
                    break;
                }
                let pid = unsafe { libc::fork() };
                if pid == 0 {
                    if !stop::tie(this, libc::SIGKILL) { unsafe { libc::_exit(1) } }
                    let mut own = Some((k, share(k)));
                    let mut next = || (if pieces { all.take(len, frames) } else { own.take().map(|(k, (lo, hi))| (k, lo, hi)) }).map(|(i, lo, hi)| (lo, hi, Some(seg(i))));
                    let mut r = frames_range(scope, &mut next, &mut |_| None, w, h, fps, &enc_args);
                    gl::report(&mut r, crate::st().driver.as_ref().map(gl::Driver::drew));
                    std::fs::write(format!("{}.json", seg(k)), r.to_string()).unwrap();
                    unsafe { libc::_exit(if crate::st().blocking().is_empty() { 0 } else { join::REFUSED }) };
                }
                pids.push(pid);
            }
        }
        // a page that each worker opens itself
        let table = format!("{out}.pieces");
        let shared = (!fork && pieces).then(|| Table::create(frames, table.as_ref()).unwrap_or_else(|e| panic!("{table}: {e}")));
        if !fork { for k in 0..workers { children.push(join::worker(share(k), &if pieces { out.clone() } else { seg(k) }, pieces.then(|| format!("{len}:{table}")))); } }
        #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
        let (mut reports, mut failed) = join::reports(children);
        #[cfg(target_os = "linux")]
        while !pids.is_empty() {
            let mut st = 0;
            let pid = unsafe { libc::waitpid(-1, &mut st, 0) };
            if pid < 0 { if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted { continue } else { break } }
            let Some(i) = pids.iter().position(|p| *p == pid) else { continue };
            pids.remove(i);
            // without its frames there is no video: the others need not go on
            if st != 0 && failed == 0 { failed = 1; for p in &pids { unsafe { libc::kill(*p, libc::SIGKILL) }; } }
        }
        #[cfg(target_os = "linux")]
        for k in if fork { 0..workers } else { 0..0 } {
            let file = format!("{}.json", seg(k));
            reports.extend(std::fs::read(&file).ok().and_then(|r| serde_json::from_slice(&r).ok()));
            remove(&file);
        }
        // (where a worker is missing, pieces that do not fit together say nothing)
        let bad = match (&shared, workers::pieces()) { (Some(t), _) => if failed > 0 { t.bad() } else { t.wrong() }, (_, Some(p)) => if failed > 0 { p.bad() } else { p.wrong() }, _ => false };
        // (Windows does not take away a file that is still mapped)
        drop(shared);
        if !fork && pieces { remove(&table); }
        let parts: Vec<join::Part> = ranges.iter().zip(0..).map(|(r, k)| (r.0, r.1, seg(k))).collect();
        if bad { join::start_over(&parts, &out); }
        stats = join::join(&out, frames, &parts, &reports, failed);
        stats["workers"] = json!(workers); stats["own_page_per_worker"] = json!(!fork); stats["pieces"] = json!(if pieces { parts.len() } else { 0 });
    }
    let st = st();
    let blocking = st.blocking();
    // (the workers that opened the page themselves have said how long that took)
    stats["open_ms"] = json!(open_ms + stats["open_ms"].as_f64().unwrap_or(0.0)); stats["time"] = join::split(&stats);
    stats["frames"] = json!(frames); stats["cores"] = json!(machine::cores()); stats["threads"] = json!(threads); stats["open_doc_ms"] = json!(doc_ms); stats["open_script_ms"] = json!(script_ms);
    stats["frames_wall_ms"] = json!(t_all.elapsed().as_secs_f64() * 1e3); stats["total_ms"] = json!(t_open.elapsed().as_secs_f64() * 1e3);
    stats["encoder"] = json!(std::env::var("MNEXT_ENC").unwrap_or_default()); gl::report(&mut stats, st.driver.as_ref().map(gl::Driver::drew)); stats["webgl_probe"] = webgl_probe(false); stats["skia"] = json!(if st.gr.is_some() { "gl" } else { "cpu" }); stats["host_calls"] = json!(st.calls); stats["unsupported"] = json!(st.unsup); stats["check_ms"] = json!(st.check.ms);
    // a worker of another mnext reports; the one the user started decides
    if !blocking.is_empty() && opt("--range").is_none() { refuse(&blocking, out.as_deref()); }
    if stats["failed_workers"].as_u64().unwrap_or(0) > 0 || stats["joined"].as_bool() == Some(false) {
        if let Some(o) = out.as_deref() { let _ = std::fs::remove_file(o); }
        join::not_rendered(stats);
    }
    // the project's sound under the pictures (src/sound.rs)
    let clips = all("--audio");
    if let (Some(o), false, true) = (out.as_deref(), clips.is_empty(), opt("--range").is_none()) {
        match sound::add(o, &clips, frames as u64, fps, opt("--loudness").as_deref() == Some("measure")) {
            Ok(report) => for (k, v) in report { stats[k] = v; },
            Err(why) => refuse(&[format!("sound: {why}")], Some(o)),
        }
    }
    st.media.videos.values_mut().for_each(|v| v.close());
    if let Err(e) = stop::publish() { stop::no_output(&e); }
    stats["notes"] = json!(*NOTES.lock().unwrap());
    stats["rendered"] = json!(out.is_some());
    println!("{stats}");
    // (a worker: the one that started it stops the others and says why)
    if cfg!(target_os = "linux") && !blocking.is_empty() { std::process::exit(join::REFUSED); }
}
