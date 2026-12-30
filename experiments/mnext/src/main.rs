//! mnext: renders a Mosio/HyperFrames scene without a browser. V8 runs the page's scripts against a DOM that lives in a
//! Blitz document (Stylo, Taffy, Parley), Skia draws it, raw frames go to FFmpeg.
//!   mnext <scene.html> --project <dir> --lib <dir> --size WxH --fps N --frames N [--font f]... [--out f.mp4] [--crf N]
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
mod workers;
mod yuv;
use blitz_dom::{DocumentConfig, FontContext};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use files::Files;
use frames::frames_range;
use machine_fonts::system_fonts;
use ops::{c2d, glcall, gpucall, host, mediacall};
use page::{ST, State, st};
use report::{NOTES, note, refuse};
use scripts::{MOD_FILES, names, on_reject, run, run_module, scripts};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Instant;
use workers::{HISTORY, PIECES, Pieces, TIMED, note_history, note_timed, straight};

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
    // ANGLE's libraries (libEGL.so, libGLESv2.so, libvk_swiftshader.so, vk_swiftshader_icd.json; macOS and Windows: libEGL and libGLESv2), from an ANGLE build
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
