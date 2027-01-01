//! `mnext project <dir> --out f.mp4 [--lib dir] [--workers N|auto [--max-workers N]] [--output name] [--fallback cmd args...]`
//!
//! A whole Mosio project instead of one page: every scene of `mosio.json` is checked first, and only when mnext
//! would draw all of them as Chromium does are they rendered, joined with the project's transitions (the same three
//! blends, on the same frames, as Mosio's own) and given the project's sound. Otherwise nothing is rendered: the
//! findings are printed, and with `--fallback` that command is run in mnext's place (`mosio render <dir> -o f.mp4`),
//! so one command always ends in a video.

use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use crate::stop::{self, command};
use std::process::{Command, Stdio};
use std::time::Instant;

/// Mosio's blend of frame `k` of `n` between the end of one scene and the start of the next (export/stitch.rs).
fn blend(kind: &str, a: &[u8], b: &[u8], w: usize, k: u64, n: u64) -> Vec<u8> {
    let (num, den) = (k + 1, n + 1);
    match kind {
        "wipe-left" => {
            let edge = (w as u64 * (den - num) / den) as usize; // columns from here on show b
            let mut o = a.to_vec();
            for (ro, rb) in o.chunks_exact_mut(w * 4).zip(b.chunks_exact(w * 4)) { ro[edge * 4..].copy_from_slice(&rb[edge * 4..]); }
            o
        }
        "push-left" => {
            let shift = (w as u64 * num / den) as usize;
            let mut o = vec![0u8; a.len()];
            for ((ro, ra), rb) in o.chunks_exact_mut(w * 4).zip(a.chunks_exact(w * 4)).zip(b.chunks_exact(w * 4)) {
                ro[..(w - shift) * 4].copy_from_slice(&ra[shift * 4..]);
                ro[(w - shift) * 4..].copy_from_slice(&rb[..shift * 4]);
            }
            o
        }
        _ => {
            let wt = (num * 256 / den) as u16;
            a.iter().zip(b).map(|(&x, &y)| ((u16::from(x).wrapping_mul(256 - wt).wrapping_add(u16::from(y).wrapping_mul(wt)).wrapping_add(128)) >> 8) as u8).collect()
        }
    }
}

/// How many scenes' processes may keep the page they checked until they render it: each holds its memory that long. The
/// pages of the others are opened again.
#[cfg(target_os = "linux")]
const HELD: usize = 8;

struct Scene { id: String, src: String, frames: u64, head: (u64, String), tail: (u64, String) }

fn last_json(stdout: &[u8]) -> Option<Value> {
    String::from_utf8_lossy(stdout).lines().rev().find_map(|l| serde_json::from_str::<Value>(l).ok())
}

pub fn run(args: &[String]) -> ! {
    let t0 = Instant::now();
    // everything after --fallback is the other renderer's command
    let (args, fallback) = match args.iter().position(|a| a == "--fallback") { Some(i) => (&args[..i], Some(&args[i + 1..])), None => (args, None) };
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1).cloned());
    let flag = |k: &str| args.iter().any(|a| a == k);
    let Some(dir) = args.first().filter(|a| !a.starts_with("--")).cloned() else {
        eprintln!("usage: mnext project <dir> --out f.mp4 [--lib dir] [--workers N|auto [--max-workers N]] [--output name] [--gl-device auto|cpu|gpu] [--check] [--allow ...] [--draft] [--fallback cmd args...]");
        std::process::exit(2)
    };
    // (the checks say nothing of a mistake in it)
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        // SAFETY: no other thread is there yet
        if let Some(d) = opt("--gl-device") { unsafe { std::env::set_var("MNEXT_GL_DEVICE", d) }; }
        if let Err(e) = crate::gl::card::mode() { eprintln!("mnext: {e}"); std::process::exit(2); }
    }
    let out = opt("--out");
    let check_only = flag("--check");
    if out.is_none() && !check_only { eprintln!("mnext project: --out is missing"); std::process::exit(2); }
    // the scenes' processes that keep the page they checked until it is their turn (src/held.rs)
    #[cfg(target_os = "linux")]
    let held = std::cell::RefCell::new(std::collections::HashMap::new());
    // not rendered here: say why, and hand over to the other renderer when there is one
    let give_up = |why: &[String]| -> ! {
        #[cfg(target_os = "linux")]
        crate::held::end(held.take().into_values());
        stop::end();
        eprintln!("mnext: this project is not rendered by mnext:");
        for w in why { eprintln!("  - {w}"); }
        if let (Some(cmd), false) = (fallback.filter(|c| !c.is_empty()), check_only) {
            eprintln!("mnext: running the fallback: {}", cmd.join(" "));
            let t = Instant::now();
            let code = stop::fallback(&cmd[0]).args(&cmd[1..]).status().map(|s| s.code().unwrap_or(1)).unwrap_or_else(|e| { eprintln!("mnext: the fallback did not start: {e}"); 127 });
            println!("{}", json!({ "engine": "fallback", "rendered": code == 0, "unsupported": why, "fallback_ms": t.elapsed().as_secs_f64() * 1e3, "fallback_exit": code }));
            std::process::exit(code)
        }
        println!("{}", json!({ "engine": "none", "rendered": false, "unsupported": why }));
        std::process::exit(3)
    };
    let p: Value = match std::fs::read(Path::new(&dir).join("mosio.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(p) => p,
        None => give_up(&[format!("project: {dir}/mosio.json could not be read")]),
    };
    let mut why: Vec<String> = vec![];
    // what a project can hold that only Mosio's own pipeline does
    for (key, what) in [("tracks", "media tracks"), ("captions", "native captions"), ("renders", "external renderer sources"), ("videos", "more than one video"),
        ("params", "project inputs (__mosio.params)"), ("html_layer", "a layer order"), ("requires", "required capabilities"), ("renderer", "a renderer profile")] {
        let v = &p[key];
        if !(v.is_null() || v.as_array().is_some_and(|a| a.is_empty()) || v.as_object().is_some_and(|o| o.is_empty())) { why.push(format!("project: {what} (`{key}`)")); }
    }
    if Path::new(&dir).join("timing.json").exists() { why.push("project: timing.json".into()); }
    if p["background"].as_str() == Some("transparent") { why.push("project: a transparent background".into()); }
    let fps = p["fps"].as_u64().unwrap_or_else(|| { why.push(format!("project: frame rate {}", p["fps"])); 30 }) as u32;
    let (w, h) = (p["width"].as_u64().unwrap_or(0), p["height"].as_u64().unwrap_or(0));
    if w == 0 || h == 0 || w % 2 == 1 || h % 2 == 1 { why.push(format!("project: size {w}x{h}")); }
    let preset = &p["output"][opt("--output").unwrap_or("default".into())];
    if let (Some(name), true) = (opt("--output"), preset.is_null()) { why.push(format!("project: no output named {name} in mosio.json")); }
    let (crf, speed) = if preset.is_null() { ("18".to_string(), "faster".to_string()) } else {
        if preset["codec"].as_str().unwrap_or("h264") != "h264" || preset["pix_fmt"].as_str().unwrap_or("yuv420p") != "yuv420p" { why.push(format!("project: output {} {}", preset["codec"], preset["pix_fmt"])); }
        (preset["crf"].as_u64().unwrap_or(18).to_string(), preset["preset"].as_str().unwrap_or("faster").to_string())
    };
    let mut scenes: Vec<Scene> = p["scenes"].as_array().into_iter().flatten().filter(|s| s["primary"].as_bool() != Some(false)).map(|s| Scene {
        id: s["id"].as_str().unwrap_or("").into(), src: s["src"].as_str().unwrap_or("").into(), frames: s["frames"].as_u64().unwrap_or(0), head: (0, String::new()), tail: (0, String::new()) }).collect();
    if scenes.is_empty() || scenes.iter().any(|s| s.frames == 0 || s.src.is_empty()) { why.push("project: a scene without a page or frames".into()); }
    for t in p["transitions"].as_array().into_iter().flatten() {
        let (from, to, n) = (t["from"].as_str().unwrap_or(""), t["to"].as_str().unwrap_or(""), t["frames"].as_u64().unwrap_or(0));
        let kind = t["kind"].as_str().unwrap_or("").trim_start_matches("mosio.").to_string();
        let i = scenes.iter().position(|s| s.id == from);
        if !matches!(kind.as_str(), "crossfade" | "wipe-left" | "push-left") || !t["params"].as_object().is_none_or(|o| o.is_empty()) || !t["easing"].is_null() {
            why.push(format!("project: transition {from} to {to} of kind {} with parameters or easing", t["kind"]));
        } else if let Some(i) = i.filter(|i| scenes.get(i + 1).is_some_and(|s| s.id == to) && n > 0) {
            scenes[i].tail = (n, kind.clone());
            scenes[i + 1].head = (n, kind);
        } else {
            why.push(format!("project: transition {from} to {to} is not between two scenes that follow each other"));
        }
    }
    if scenes.iter().any(|s| s.head.0 + s.tail.0 >= s.frames) { why.push("project: a scene that is all transition".into()); }
    if !why.is_empty() { give_up(&why); }

    let exe = std::env::current_exe().unwrap();
    let lib = opt("--lib").or_else(|| std::env::var("MOSIO_HOME").ok().map(|h| format!("{h}/lib"))).unwrap_or_default();
    let fonts: Vec<String> = p["assets"].as_array().into_iter().flatten().filter_map(|a| a.as_str())
        .filter(|a| [".otf", ".ttf", ".woff", ".woff2"].iter().any(|e| a.to_ascii_lowercase().ends_with(e)))
        .map(|a| format!("{dir}/{a}")).filter(|f| Path::new(f).exists()).collect();
    // (`--workers auto --max-workers N`: every scene finds out by itself how many of N are worth it)
    let workers = opt("--workers").unwrap_or("1".into());
    let most = opt("--max-workers").filter(|_| workers == "auto");
    let scene_cmd = |s: &Scene| {
        let mut c = command(&exe);
        c.arg(format!("{dir}/{}", s.src)).args(["--project", &dir, "--size", &format!("{w}x{h}"), "--fps", &fps.to_string(), "--frames", &s.frames.to_string()]);
        if !lib.is_empty() { c.args(["--lib", &lib]); }
        for f in &fonts { c.args(["--font", f]); }
        for k in ["--allow", "--gl", "--gl-device"] { if let Some(v) = opt(k) { c.args([k, &v]); } }
        if let Some(v) = opt("--reads") { c.args(["--reads", &v, "--scene-id", &s.id]); }
        // as Mosio gives a page: a seed made of the project's and the scene's name, and no WebGPU (a project that asks for it is not rendered here)
        let seed = blake3::hash(format!("{}/{}", p["seed"].as_u64().unwrap_or(0), s.id).as_bytes());
        c.args(["--seed", &u32::from_le_bytes(seed.as_bytes()[..4].try_into().unwrap()).to_string(), "--no-webgpu"]);
        c
    };
    // How scene `i` is rendered, with the video and the folder of parts of `stop::begin`. Of several scenes each encodes its
    // own frames, except those a transition blends, which it leaves as drawn (MNEXT_EDGES).
    let asked: u64 = most.as_ref().unwrap_or(&workers).parse().unwrap_or(1).max(1);
    let render_args = |c: &mut Command, i: usize, parts: &str, video: &str| {
        let s = &scenes[i];
        c.args(["--crf", &crf, "--preset", &speed]);
        if flag("--draft") { c.arg("--draft"); }
        let mut n = asked;
        if scenes.len() == 1 {
            c.args(["--out", video]);
        } else {
            let edge_dir = format!("{parts}/{i}");
            let _ = std::fs::create_dir_all(&edge_dir);
            c.args(["--out", &format!("{parts}/{i}.mp4")]).env("MNEXT_EDGES", format!("{}:{}:{edge_dir}", s.head.0, s.frames - s.tail.0));
            // every worker needs a frame of its own to encode
            n = asked.min(s.frames / (s.head.0.max(s.tail.0) + 1)).max(1);
        }
        // (one scene: `auto` without --max-workers goes by the machine)
        if most.is_some() { c.args(["--workers", "auto", "--max-workers", &n.to_string()]); } else if scenes.len() == 1 { c.args(["--workers", &workers]); } else { c.args(["--workers", &n.to_string()]); }
    };
    // Everything is made in a folder of its own, and the video goes from there to `out` when it is whole (src/stop.rs). On
    // Linux it is there before the checks, whose processes go on to render.
    let mut begun = (cfg!(target_os = "linux") && !check_only).then(|| stop::begin(out.as_ref().unwrap()));
    // Every scene is checked before any is rendered. The checks draw on the processor on every machine; meanwhile the
    // first of them that meets WebGL finds out whether the graphics card can be used (src/gl/card.rs, Linux).
    let t_check = Instant::now();
    let once = std::env::temp_dir().join(format!("mnext-gl-{}", std::process::id()));
    let _ = std::fs::remove_file(&once);
    let mut probe = Value::Null;
    let check_cmd = |s: &Scene| { let mut c = scene_cmd(s); c.env("MNEXT_GL_ONCE", &once).env("MNEXT_GL_OWNER", std::process::id().to_string()); c };
    #[cfg(target_os = "linux")]
    if let Some(Ok((parts, video))) = &begun {
        for (i, s) in scenes.iter().enumerate().take(HELD) {
            let mut c = check_cmd(s);
            render_args(&mut c, i, parts, video);
            if let Ok(h) = crate::held::Held::start(c, scenes.len() > 1) { held.borrow_mut().insert(i, h); }
        }
    }
    #[cfg(target_os = "linux")]
    let keeps = |i: usize| held.borrow().contains_key(&i);
    #[cfg(not(target_os = "linux"))]
    let keeps = |_: usize| false;
    let checks: Vec<_> = scenes.iter().enumerate().map(|(i, s)| (!keeps(i)).then(|| check_cmd(s).arg("--check").stderr(Stdio::null()).stdout(Stdio::piped()).spawn())).collect();
    for (i, (s, c)) in scenes.iter().zip(checks).enumerate() {
        let j = match c {
            Some(c) => c.and_then(|c| c.wait_with_output()).ok().and_then(|o| last_json(&o.stdout)),
            #[cfg(target_os = "linux")]
            None => held.borrow_mut().get_mut(&i).and_then(|h| h.found()),
            #[cfg(not(target_os = "linux"))]
            None => { let _ = i; None }
        };
        match j {
            Some(mut j) => {
                for u in j["unsupported"].as_array().into_iter().flatten() { why.push(format!("scene {}: {}", s.id, u.as_str().unwrap_or("?"))); }
                if !j["webgl_probe"].is_null() { probe = j["webgl_probe"].take(); }
            }
            None => why.push(format!("scene {}: the check did not finish", s.id)),
        }
    }
    let _ = std::fs::remove_file(&once);
    #[cfg(not(any(target_os = "macos", windows)))]
    let shown = { crate::gl::card::say(&probe); crate::gl::card::shown(probe.clone()) };
    #[cfg(any(target_os = "macos", windows))]
    let shown = probe.clone();
    let check_ms = t_check.elapsed().as_secs_f64() * 1e3;
    if !why.is_empty() { give_up(&why); }
    if check_only {
        println!("{}", json!({ "engine": "mnext", "rendered": false, "unsupported": [], "scenes": scenes.len(), "check_ms": check_ms, "webgl_probe": shown }));
        std::process::exit(0)
    }
    let out = out.unwrap();
    let total: u64 = scenes.iter().map(|s| s.frames).sum::<u64>() - scenes.iter().map(|s| s.tail.0).sum::<u64>();
    let audio: Vec<String> = p["audio"].as_array().into_iter().flatten().map(|a| format!("{dir}/{},{},{}", a["src"].as_str().unwrap_or(""), a["start_frame"].as_u64().unwrap_or(0), a["gain_db"].as_f64().unwrap_or(0.0))).collect();
    let measure = opt("--loudness").as_deref() == Some("measure");
    // a finding that only shows while rendering (a frame the check did not look at) hands over as well
    let scene_failed = |s: &Scene, o: &std::process::Output| -> ! {
        let j = last_json(&o.stdout).unwrap_or(Value::Null);
        let mut why: Vec<String> = j["unsupported"].as_array().into_iter().flatten().map(|u| format!("scene {}: {}", s.id, u.as_str().unwrap_or("?"))).collect();
        if why.is_empty() { why.push(format!("scene {}: mnext stopped with {}", s.id, o.status)); }
        give_up(&why)
    };
    // A scene, on the graphics card when that was found good. A driver can still fall over in the middle of a video:
    // then the scene is drawn again, on the processor.
    let render = |i: usize, parts: &str, video: &str| {
        let s = &scenes[i];
        let on = |found: Option<&str>| {
            // (a page that is kept was opened on the processor)
            #[cfg(target_os = "linux")]
            {
                let kept = held.borrow_mut().remove(&i).filter(|h| h.waits && found != Some("gpu"));
                if let Some(Ok(o)) = kept.map(|h| h.go(found)) { return o; }
            }
            let mut c = scene_cmd(s);
            render_args(&mut c, i, parts, video);
            if let Some(f) = found { c.env("MNEXT_GL_FOUND", f); }
            #[cfg(not(any(target_os = "macos", windows)))]
            if found == Some("gpu") { crate::gl::card::use_found(&mut c, &probe); }
            c.stderr(Stdio::inherit()).output().unwrap()
        };
        let card = probe["card"].as_bool();
        let o = on(card.map(|c| if c { "gpu" } else { "cpu" }));
        if o.status.success() || card != Some(true) { return o; }
        eprintln!("mnext: scene {} did not finish on the graphics card ({}); drawing it on the processor", s.id, o.status);
        on(Some("cpu"))
    };
    let mut stats = json!({ "engine": "mnext", "scenes": scenes.len(), "frames": total, "check_ms": check_ms, "webgl_probe": shown });
    let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
    let (parts, video) = begun.take().unwrap_or_else(|| stop::begin(&out)).unwrap_or_else(|e| give_up(&[format!("output: {e}")]));
    if scenes.len() == 1 {
        // one scene is the video: rendered straight into the file
        let s = &scenes[0];
        let o = render(0, &parts, &video);
        if !o.status.success() { scene_failed(s, &o); }
        stats["scene_stats"] = json!([last_json(&o.stdout)]);
    } else {
        // Several scenes: the frames their transitions blend are encoded here, and the pieces are joined without encoding
        // anything twice.
        let t = Instant::now();
        let mut scene_stats = vec![];
        // One scene after the other, each split over the workers (scenes side by side, one process each, measured
        // slower: 10.8 s against 9.3 s for six scenes on four cores).
        for (i, s) in scenes.iter().enumerate() {
            let o = render(i, &parts, &video);
            if !o.status.success() { scene_failed(s, &o); }
            scene_stats.push(last_json(&o.stdout));
        }
        stats["scenes_ms"] = json!(t.elapsed().as_secs_f64() * 1e3);
        stats["scene_stats"] = json!(scene_stats);
        let t = Instant::now();
        // the size the frames were drawn at (half with --draft, as in main.rs)
        let (rw, rh) = if flag("--draft") { ((((w as f64 * 0.5) as u64 + 1) & !1).max(2), (((h as f64 * 0.5) as u64 + 1) & !1).max(2)) } else { (w, h) };
        let mut list = String::new();
        for (i, s) in scenes.iter().enumerate() {
            list.push_str(&format!("file '{i}.mp4'\n"));
            if s.tail.0 > 0 && i + 1 < scenes.len() { list.push_str(&format!("file 't{i}.mp4'\n")); }
        }
        // the transitions, all at once: each reads its frames, blends them and feeds an encoder of its own
        let one = |i: usize, s: &Scene| -> bool {
            let mut enc = command(&ffmpeg)
                .args(crate::yuv::input_args((rw, rh), (w, h), fps))
                .args(["-c:v", "libx264", "-preset", &speed, "-crf", &crf, "-threads", "2", "-g", &(2 * fps).to_string()])
                .args(crate::light_x264(&speed))
                .args(["-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", &format!("{parts}/t{i}.mp4")])
                .stdin(Stdio::piped()).spawn().unwrap();
            let mut sink = enc.stdin.take().unwrap();
            let mut ok = true;
            let mut planes = vec![];
            for k in 0..s.tail.0 {
                let (a, b) = (std::fs::read(format!("{parts}/{i}/{}.bgra", s.frames - s.tail.0 + k)), std::fs::read(format!("{parts}/{}/{k}.bgra", i + 1)));
                ok &= match (a, b) {
                    (Ok(a), Ok(b)) if a.len() == b.len() && a.len() as u64 == rw * rh * 4 => {
                        let mixed = blend(&s.tail.1, &a, &b, rw as usize, k, s.tail.0);
                        let frame = if (rw, rh) == (w, h) { crate::yuv::from_bgra(&mixed, rw as usize, rh as usize, &mut planes); &planes } else { &mixed };
                        sink.write_all(frame).is_ok()
                    }
                    _ => false,
                };
            }
            drop(sink);
            enc.wait().is_ok_and(|s| s.success()) && ok
        };
        let failed: Option<String> = std::thread::scope(|sc| {
            let jobs: Vec<_> = scenes.iter().enumerate().filter(|(i, s)| s.tail.0 > 0 && i + 1 < scenes.len()).map(|(i, s)| (i, sc.spawn(move || one(i, s)))).collect();
            jobs.into_iter().filter_map(|(i, j)| (!j.join().unwrap_or(false)).then(|| format!("{} to {}", scenes[i].id, scenes[i + 1].id))).next()
        });
        let _ = std::fs::write(format!("{parts}/list.txt"), &list);
        let ok = failed.is_none() && command(&ffmpeg).args(["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", &format!("{parts}/list.txt"), "-c", "copy", &video]).status().is_ok_and(|s| s.success());
        let got = command(std::env::var("FFPROBE").unwrap_or("ffprobe".into())).args(["-v", "error", "-count_packets", "-select_streams", "v:0", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", &video]).output().ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok());
        if !ok || got != Some(total) {
            eprintln!("mnext: not rendered: the scenes could not be joined ({} of {total} frames{}).", got.unwrap_or(0), failed.map(|f| format!(", transition {f}")).unwrap_or_default());
            stats["rendered"] = json!(false);
            println!("{stats}");
            stop::end();
            std::process::exit(4)
        }
        stats["join_ms"] = json!(t.elapsed().as_secs_f64() * 1e3);
    }
    if !audio.is_empty() {
        match crate::sound::add(&video, &audio, total, fps, measure) {
            Ok(report) => for (k, v) in report { stats[k] = v; },
            Err(e) => give_up(&[format!("sound: {e}")]),
        }
    }
    if let Err(e) = stop::publish() { give_up(&[format!("output: {e}")]) }
    stats["rendered"] = json!(true);
    stats["unsupported"] = json!([]);
    stats["total_ms"] = json!(t0.elapsed().as_secs_f64() * 1e3);
    println!("{stats}");
    std::process::exit(0)
}
