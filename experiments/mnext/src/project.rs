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
    // not rendered here: say why, and hand over to the other renderer when there is one
    let give_up = |why: &[String]| -> ! {
        eprintln!("mnext: this project is not rendered by mnext:");
        for w in why { eprintln!("  - {w}"); }
        if let (Some(cmd), false) = (fallback.filter(|c| !c.is_empty()), check_only) {
            eprintln!("mnext: running the fallback: {}", cmd.join(" "));
            let t = Instant::now();
            let code = Command::new(&cmd[0]).args(&cmd[1..]).status().map(|s| s.code().unwrap_or(1)).unwrap_or_else(|e| { eprintln!("mnext: the fallback did not start: {e}"); 127 });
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
        let mut c = Command::new(&exe);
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
    // Every scene is checked before any is rendered. The checks draw on the processor on every machine; meanwhile the
    // first of them that meets WebGL finds out whether the graphics card can be used (src/gl/card.rs, Linux).
    let t_check = Instant::now();
    let once = std::env::temp_dir().join(format!("mnext-gl-{}", std::process::id()));
    let _ = std::fs::remove_file(&once);
    let mut probe = Value::Null;
    let checks: Vec<_> = scenes.iter().map(|s| scene_cmd(s).arg("--check").env("MNEXT_GL_ONCE", &once).stderr(Stdio::null()).stdout(Stdio::piped()).spawn()).collect();
    for (s, c) in scenes.iter().zip(checks) {
        let o = c.and_then(|c| c.wait_with_output());
        let j = o.as_ref().ok().and_then(|o| last_json(&o.stdout));
        match j {
            Some(mut j) => {
                for u in j["unsupported"].as_array().into_iter().flatten() { why.push(format!("scene {}: {}", s.id, u.as_str().unwrap_or("?"))); }
                if !j["webgl_probe"].is_null() { probe = j["webgl_probe"].take(); }
            }
            None => why.push(format!("scene {}: the check did not finish", s.id)),
        }
    }
    let _ = std::fs::remove_file(&once);
    let check_ms = t_check.elapsed().as_secs_f64() * 1e3;
    if !why.is_empty() { give_up(&why); }
    if check_only {
        println!("{}", json!({ "engine": "mnext", "rendered": false, "unsupported": [], "scenes": scenes.len(), "check_ms": check_ms, "webgl_probe": probe }));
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
        let _ = std::fs::remove_file(&out);
        let _ = std::fs::remove_dir_all(format!("{out}.parts"));
        give_up(&why)
    };
    // A scene, on the graphics card when that was found good. A driver can still fall over in the middle of a video:
    // then the scene is drawn again, on the processor.
    let render = |s: &Scene, with: &dyn Fn(&mut Command)| {
        let on = |found: Option<&str>| {
            let mut c = scene_cmd(s);
            with(&mut c);
            if let Some(f) = found { c.env("MNEXT_GL_FOUND", f); }
            c.stderr(Stdio::inherit()).output().unwrap()
        };
        let card = probe["card"].as_bool();
        let o = on(card.map(|c| if c { "gpu" } else { "cpu" }));
        if o.status.success() || card != Some(true) { return o; }
        eprintln!("mnext: scene {} did not finish on the graphics card ({}); drawing it on the processor", s.id, o.status);
        on(Some("cpu"))
    };
    let mut stats = json!({ "engine": "mnext", "scenes": scenes.len(), "frames": total, "check_ms": check_ms, "webgl_probe": probe });
    let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
    if scenes.len() == 1 {
        // one scene is the video: rendered straight into the file
        let s = &scenes[0];
        let o = render(s, &|c| {
            c.args(["--out", &out, "--workers", &workers, "--crf", &crf, "--preset", &speed]);
            if let Some(n) = &most { c.args(["--max-workers", n]); }
            if flag("--draft") { c.arg("--draft"); }
        });
        if !o.status.success() { scene_failed(s, &o); }
        stats["scene_stats"] = json!([last_json(&o.stdout)]);
    } else {
        // Several scenes: each encodes its own frames, except those a transition blends, which it leaves as drawn
        // (MNEXT_EDGES). The blends are encoded here, and the pieces are joined without encoding anything twice.
        let parts = format!("{out}.parts");
        let _ = std::fs::remove_dir_all(&parts);
        let t = Instant::now();
        let mut scene_stats = vec![];
        let asked: u64 = most.as_ref().unwrap_or(&workers).parse().unwrap_or(1).max(1);
        // One scene after the other, each split over the workers (scenes side by side, one process each, measured
        // slower: 10.8 s against 9.3 s for six scenes on four cores).
        for (i, s) in scenes.iter().enumerate() {
            let edge_dir = format!("{parts}/{i}");
            let _ = std::fs::create_dir_all(&edge_dir);
            // every worker needs a frame of its own to encode
            let n = asked.min(s.frames / (s.head.0.max(s.tail.0) + 1)).max(1);
            let o = render(s, &|c| {
                c.args(["--out", &format!("{parts}/{i}.mp4"), "--crf", &crf, "--preset", &speed]);
                if most.is_some() { c.args(["--workers", "auto", "--max-workers", &n.to_string()]); } else { c.args(["--workers", &n.to_string()]); }
                c.env("MNEXT_EDGES", format!("{}:{}:{edge_dir}", s.head.0, s.frames - s.tail.0));
                if flag("--draft") { c.arg("--draft"); }
            });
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
            let mut enc = Command::new(&ffmpeg)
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
        let ok = failed.is_none() && Command::new(&ffmpeg).args(["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", &format!("{parts}/list.txt"), "-c", "copy", &out]).status().is_ok_and(|s| s.success());
        let _ = std::fs::remove_dir_all(&parts);
        let got = Command::new(std::env::var("FFPROBE").unwrap_or("ffprobe".into())).args(["-v", "error", "-count_packets", "-select_streams", "v:0", "-show_entries", "stream=nb_read_packets", "-of", "csv=p=0", &out]).output().ok()
            .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok());
        if !ok || got != Some(total) {
            eprintln!("mnext: not rendered: the scenes could not be joined ({} of {total} frames{}).", got.unwrap_or(0), failed.map(|f| format!(", transition {f}")).unwrap_or_default());
            let _ = std::fs::remove_file(&out);
            stats["rendered"] = json!(false);
            println!("{stats}");
            std::process::exit(4)
        }
        stats["join_ms"] = json!(t.elapsed().as_secs_f64() * 1e3);
    }
    // what drew the scenes with WebGL, first of all the graphics card: its frames are not the same on every machine
    let drew: Vec<(&str, &Value)> = stats["scene_stats"].as_array().into_iter().flatten().filter_map(|s| Some((s["webgl"].as_str()?, &s["webgl_renderer"]))).collect();
    let (webgl, renderer) = drew.iter().find(|d| d.0 == "gpu").or(drew.iter().find(|d| d.0 != "none")).map_or((json!("none"), Value::Null), |d| (json!(d.0), d.1.clone()));
    stats["webgl"] = webgl;
    stats["webgl_renderer"] = renderer;
    if !audio.is_empty() {
        match crate::sound::add(&out, &audio, total, fps, measure) {
            Ok(report) => for (k, v) in report { stats[k] = v; },
            Err(e) => { let _ = std::fs::remove_file(&out); give_up(&[format!("sound: {e}")]) }
        }
    }
    stats["rendered"] = json!(true);
    stats["unsupported"] = json!([]);
    stats["total_ms"] = json!(t0.elapsed().as_secs_f64() * 1e3);
    println!("{stats}");
    std::process::exit(0)
}
