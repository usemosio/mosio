//! `mnext project <dir> --out f.mp4 [--lib dir] [--workers N|auto [--max-workers N]] [--output name] [--scale S] [--crf N] [--preset P]
//! [--units dir] [--fallback cmd args...]`
//!
//! A whole Mosio project instead of one page: every scene of `mosio.json` is checked first, and only when mnext
//! would draw all of them as Chromium does are they rendered, joined with the project's transitions (the same three
//! blends, on the same frames, as Mosio's own) and given the project's sound. Otherwise nothing is rendered: the
//! findings are printed, and with `--fallback` that command is run in mnext's place (`mosio render <dir> -o f.mp4`),
//! so one command always ends in a video.
//!
//! `--scale S` makes the video S times the size of the project, as an output's `scale` does in Mosio (here it is only done
//! when it is asked for); only sizes that come out whole and even are made. `--crf` and `--preset` win over the output's, and a
//! `--draft` is encoded with `ultrafast` whatever the output names.
//!
//! `--units DIR` is how `mosio render` keeps what did not change. DIR/have.json names pieces of an earlier render, which
//! are taken as they are: {"scenes": {id: video}, "transitions": {id of the first scene: video}, "sound": file}. Of a
//! scene that is there the frames a new transition blends lie in DIR/<id>/<frame>.bgra. When the video is whole, the
//! pieces that were made go to the same places: DIR/<id>/video.mp4 and <frame>.bgra, DIR/<id>/next.mp4, DIR/sound.m4a.
//! What the project itself holds is looked at every time; who names a piece vouches that nothing it was made of changed.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use crate::stop::{self, command};
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::thread::JoinHandle;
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

/// The size of a video `scale` times as large as `size`: whole and even, or none.
fn scaled(size: (u64, u64), scale: f64) -> Option<(u64, u64)> {
    let of = |n: u64| { let v = n as f64 * scale; (v.round() >= 2.0 && (v - v.round()).abs() < 1e-6 && v.round() as u64 % 2 == 0).then_some(v.round() as u64) };
    Some((of(size.0)?, of(size.1)?))
}

/// A process that has opened the page of a scene, checks it, and renders it when it is told to.
struct Open { child: Child, said: BufReader<ChildStdout>, errors: JoinHandle<Vec<u8>>, renders: bool }
impl Open {
    fn of(c: &mut Command) -> Open {
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let (said, mut e) = (BufReader::new(child.stdout.take().unwrap()), child.stderr.take().unwrap());
        // (read while it runs, and shown only when it renders, as with the other checks)
        let errors = std::thread::spawn(move || { let mut all = vec![]; let _ = e.read_to_end(&mut all); all });
        Open { child, said, errors, renders: false }
    }
    /// What the check found.
    fn checked(&mut self) -> Option<Value> {
        let v = self.said.by_ref().lines().map_while(Result::ok).find_map(|l| serde_json::from_str::<Value>(&l).ok())?;
        self.renders = v["renders"] == true;
        Some(v)
    }
    fn stop(mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
    /// `left`: for one that does not render, which may go on to try the canvases.
    fn go(mut self, left: &mut Vec<Child>) -> Option<Open> {
        if !self.renders { left.push(self.child); return None; }
        drop(self.child.stdin.take());
        Some(self)
    }
    fn end(mut self) -> Output {
        let mut stdout = vec![];
        let _ = self.said.read_to_end(&mut stdout);
        let status = self.child.wait().unwrap();
        let stderr = self.errors.join().unwrap();
        let _ = std::io::stderr().write_all(&stderr);
        Output { status, stdout, stderr }
    }
}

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
        eprintln!("usage: mnext project <dir> --out f.mp4 [--lib dir] [--workers N|auto [--max-workers N]] [--output name] [--scale S] [--crf N] [--preset P] [--units dir] [--check] [--allow ...] [--draft] [--fallback cmd args...]");
        std::process::exit(2)
    };
    let out = opt("--out");
    let check_only = flag("--check");
    if out.is_none() && !check_only { eprintln!("mnext project: --out is missing"); std::process::exit(2); }
    // not rendered here: say why, and hand over to the other renderer when there is one
    let give_up = |why: &[String]| -> ! {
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
    let (crf, speed) = (opt("--crf").unwrap_or(crf), opt("--preset").unwrap_or(if flag("--draft") { "ultrafast".into() } else { speed }));
    let scale = opt("--scale").filter(|s| s.parse() != Ok(1.0));
    // the size of the video
    let (vw, vh) = match &scale {
        None => (w, h),
        Some(s) => scaled((w, h), s.parse().unwrap_or(0.0)).unwrap_or_else(|| { why.push(format!("project: size {w}x{h} at scale {s}")); (w, h) }),
    };
    if scale.is_some() && flag("--draft") { why.push("project: --scale with --draft".into()); }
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
        if let Some(s) = &scale { c.args(["--scale", s, "--as-drawn"]); }
        for k in ["--allow", "--gl"] { if let Some(v) = opt(k) { c.args([k, &v]); } }
        if let Some(v) = opt("--reads") { c.args(["--reads", &v, "--scene-id", &s.id]); }
        // as Mosio gives a page: a seed made of the project's and the scene's name, and no WebGPU (a project that asks for it is not rendered here)
        let seed = blake3::hash(format!("{}/{}", p["seed"].as_u64().unwrap_or(0), s.id).as_bytes());
        c.args(["--seed", &u32::from_le_bytes(seed.as_bytes()[..4].try_into().unwrap()).to_string(), "--no-webgpu"]);
        c
    };
    // the pieces of an earlier render (`--units`)
    let units = opt("--units");
    let have: Value = match &units {
        Some(d) => std::fs::read(format!("{d}/have.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| give_up(&[format!("units: {d}/have.json could not be read")])),
        None => Value::Null,
    };
    let given = |kind: &str, s: &Scene| have[kind][&s.id].as_str();
    // A video that is drawn smaller by a whole number has its WebGL canvases tried at that size: the check of a scene leaves
    // in a file which of them can be drawn so, and the render of the scene reads that (src/gl/small.rs).
    let drawn_at = scale.as_ref().and_then(|s| s.parse().ok()).unwrap_or(if flag("--draft") { 0.5 } else { 1.0 });
    let times = crate::gl::small::times(drawn_at).filter(|_| !check_only);
    let small = |c: &mut Command, parts: &str, i: usize| { if let Some(k) = times { c.args(["--gl-small", &format!("{k}:{parts}/{i}.small")]); } };
    // the process that renders scene `i`
    let asked: u64 = most.as_ref().unwrap_or(&workers).parse().unwrap_or(1).max(1);
    let render_in = |parts: &str, i: usize, s: &Scene| {
        let mut c = scene_cmd(s);
        c.args(["--out", &format!("{parts}/{i}.mp4"), "--crf", &crf, "--preset", &speed]);
        let mut n = asked;
        if scenes.len() > 1 {
            let edge_dir = format!("{parts}/{i}");
            let _ = std::fs::create_dir_all(&edge_dir);
            // every worker needs a frame of its own to encode
            n = asked.min(s.frames / (s.head.0.max(s.tail.0) + 1)).max(1);
            c.env("MNEXT_EDGES", format!("{}:{}:{edge_dir}", s.head.0, s.frames - s.tail.0));
        }
        if most.is_some() { c.args(["--workers", "auto", "--max-workers", &n.to_string()]); } else { c.args(["--workers", &n.to_string()]); }
        if flag("--draft") { c.arg("--draft"); }
        small(&mut c, parts, i);
        c
    };
    // every scene that is to be rendered is checked before any is
    let t_check = Instant::now();
    let to_draw: Vec<&Scene> = scenes.iter().filter(|s| given("scenes", s).is_none()).collect();
    // The process that is to render the first has a copy of itself check it, and goes on from the page it has open when all
    // have passed: a page of a long video takes seconds to open. (Linux: src/copy.rs)
    let begin = || stop::begin(out.as_deref().unwrap()).unwrap_or_else(|e| give_up(&[format!("output: {e}")]));
    // (and where canvases are tried the folder is there for what the checks leave)
    let made = ((cfg!(target_os = "linux") || times.is_some()) && !check_only && !to_draw.is_empty()).then(begin);
    let mut open = made.as_ref().filter(|_| cfg!(target_os = "linux")).map(|(parts, _)| {
        let i = scenes.iter().position(|s| std::ptr::eq(s, to_draw[0])).unwrap();
        Open::of(render_in(parts, i, to_draw[0]).arg("--check-too"))
    });
    let checks: Vec<_> = to_draw.iter().skip(open.is_some() as usize).map(|s| {
        let mut c = scene_cmd(s);
        if let Some((parts, _)) = &made { small(&mut c, parts, scenes.iter().position(|x| std::ptr::eq(x, *s)).unwrap()); }
        c.arg("--check").stderr(Stdio::null()).stdout(Stdio::piped()).spawn()
    }).collect();
    let first = open.as_mut().map(Open::checked);
    // (read to the end of what it says, which is not the end of the process where it tries canvases after: src/gl/small.rs)
    let mut trying = vec![];
    let others = checks.into_iter().map(|c| c.ok().and_then(|mut c| {
        let mut said = vec![];
        let read = c.stdout.take()?.read_to_end(&mut said);
        trying.push(c);
        read.ok().and_then(|_| last_json(&said))
    }));
    for (s, j) in to_draw.iter().zip(first.into_iter().chain(others)) {
        match j {
            Some(j) => for u in j["unsupported"].as_array().into_iter().flatten() { why.push(format!("scene {}: {}", s.id, u.as_str().unwrap_or("?"))); },
            None => why.push(format!("scene {}: the check did not finish", s.id)),
        }
    }
    let check_ms = t_check.elapsed().as_secs_f64() * 1e3;
    if !why.is_empty() {
        if let Some(o) = open { o.stop(); }
        give_up(&why);
    }
    // (one that could not be copied has only checked)
    let mut open = open.and_then(|o| o.go(&mut trying));
    if check_only {
        println!("{}", json!({ "engine": "mnext", "rendered": false, "unsupported": [], "scenes": scenes.len(), "check_ms": check_ms }));
        std::process::exit(0)
    }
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
    let mut stats = json!({ "engine": "mnext", "scenes": scenes.len(), "frames": total, "size": [vw, vh], "check_ms": check_ms });
    let ffmpeg = std::env::var("FFMPEG").unwrap_or("ffmpeg".into());
    let (w, h) = (vw, vh);
    // everything is made in a folder of its own, and the video goes from there to `out` when it is whole (src/stop.rs)
    let (parts, video) = made.unwrap_or_else(begin);
    let render = |i: usize, s: &Scene| render_in(&parts, i, s);
    // The sound beside all of it: most of its time is one thread that measures the loudness, and the scenes leave that much
    // of the machine free (each has a part where only one process works). When a scene is given up it is waited for.
    let made_sound = format!("{parts}/sound.m4a");
    let given_sound = have["sound"].as_str().filter(|_| !audio.is_empty());
    let sound = (!audio.is_empty() && given_sound.is_none()).then(|| {
        let (to, clips) = (made_sound.clone(), audio.clone());
        std::thread::spawn(move || crate::sound::track(&to, &clips, total, fps, measure))
    });
    // Each scene encodes its own frames, except those a transition blends, which it leaves as drawn (MNEXT_EDGES). The
    // blends are encoded here, and the pieces are joined without encoding anything twice.
    let t = Instant::now();
    let mut scene_stats = vec![];
    // the size the frames were drawn at (half with --draft, as in main.rs)
    let (rw, rh) = if flag("--draft") { ((((w as f64 * 0.5) as u64 + 1) & !1).max(2), (((h as f64 * 0.5) as u64 + 1) & !1).max(2)) } else { (w, h) };
    // the pieces of scene `i`, given or made here: its video, its transition to the next, and where its frames for one lie
    let video_of = |i: usize| given("scenes", &scenes[i]).map_or_else(|| format!("{parts}/{i}.mp4"), String::from);
    let next_of = |i: usize| given("transitions", &scenes[i]).map_or_else(|| format!("{parts}/t{i}.mp4"), String::from);
    let edges_of = |i: usize| match &units { Some(d) if given("scenes", &scenes[i]).is_some() => format!("{d}/{}", scenes[i].id), _ => format!("{parts}/{i}") };
    let blended = |i: usize| scenes[i].tail.0 > 0 && i + 1 < scenes.len();
    // a transition: it reads its frames, blends them and feeds an encoder of its own
    let one = &|i: usize| -> bool {
        let s = &scenes[i];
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
            let (a, b) = (std::fs::read(format!("{}/{}.bgra", edges_of(i), s.frames - s.tail.0 + k)), std::fs::read(format!("{}/{k}.bgra", edges_of(i + 1))));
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
    // One scene after the other, each split over the workers (scenes side by side, one process each, measured
    // slower: 10.8 s against 9.3 s for six scenes on four cores). A transition begins when both its scenes are drawn,
    // beside those that follow.
    let (failed, t) = std::thread::scope(|sc| {
        let mut blends = vec![];
        for (i, s) in scenes.iter().enumerate() {
            if given("scenes", s).is_some() {
                scene_stats.push(json!({ "reused": true }));
            } else {
                let o = match open.take_if(|_| std::ptr::eq(s, to_draw[0])) {
                    Some(o) => o.end(),
                    None => render(i, s).stderr(Stdio::inherit()).output().unwrap(),
                };
                if !o.status.success() { scene_failed(s, &o); }
                let mut said = json!(last_json(&o.stdout));
                if let Some(t) = std::fs::read(format!("{parts}/{i}.small")).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()).filter(Value::is_object) { said["small"] = t; }
                scene_stats.push(said);
            }
            if let Some(a) = i.checked_sub(1).filter(|a| blended(*a) && given("transitions", &scenes[*a]).is_none()) {
                blends.push((a, sc.spawn(move || one(a))));
            }
        }
        stats["scenes_ms"] = json!(t.elapsed().as_secs_f64() * 1e3);
        stats["scene_stats"] = json!(scene_stats);
        let t = Instant::now();
        (blends.into_iter().filter_map(|(i, j)| (!j.join().unwrap_or(false)).then(|| format!("{} to {}", scenes[i].id, scenes[i + 1].id))).next(), t)
    });
    match sound.map(|s| s.join().unwrap_or_else(|_| Err("the mix broke off".into()))) {
        Some(Ok(report)) => for (k, v) in report { stats[k] = v; },
        Some(Err(e)) => give_up(&[format!("sound: {e}")]),
        None if given_sound.is_some() => stats["audio_tracks"] = json!(audio.len()),
        None => {}
    }
    // all pieces and the sound into the video, copied as they are
    let sound = given_sound.or((!audio.is_empty()).then_some(made_sound.as_str()));
    let ok = failed.is_none() && if let (1, None) = (scenes.len(), sound) {
        // one scene without sound is the video (never the given file itself: what is done to the video would be done to that)
        let whole = || std::io::copy(&mut std::fs::File::open(video_of(0))?, &mut std::fs::File::create(&video)?).map(|_| ());
        (given("scenes", &scenes[0]).is_none() && std::fs::hard_link(video_of(0), &video).is_ok()) || whole().is_ok()
    } else {
        let mut list = String::new();
        for i in 0..scenes.len() {
            for file in [Some(video_of(i)), blended(i).then(|| next_of(i))].into_iter().flatten() {
                let file = std::path::absolute(&file).map_or(file, |f| f.to_string_lossy().into_owned());
                list.push_str(&format!("file '{}'\n", file.replace('\'', "'\\''")));
            }
        }
        let _ = std::fs::write(format!("{parts}/list.txt"), &list);
        let mut c = command(&ffmpeg);
        c.args(["-v", "error", "-nostdin", "-y", "-f", "concat", "-safe", "0", "-protocol_whitelist", "file", "-i", &format!("{parts}/list.txt")]);
        if let Some(a) = sound { c.args(["-protocol_whitelist", "file", "-i", a, "-map", "0:v", "-map", "1:a", "-movflags", "+faststart"]); }
        c.args(["-c", "copy", &video]).status().is_ok_and(|s| s.success())
    };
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
    // what was made here, for the next render (a piece that cannot be moved is not there, and is made again then)
    if let Some(d) = &units {
        for (i, s) in scenes.iter().enumerate() {
            let dir = format!("{d}/{}", s.id);
            if given("scenes", s).is_none() {
                if scenes.len() == 1 || std::fs::rename(format!("{parts}/{i}"), &dir).is_err() { let _ = std::fs::create_dir_all(&dir); }
                let _ = std::fs::rename(format!("{parts}/{i}.mp4"), format!("{dir}/video.mp4"));
            }
            if blended(i) && given("transitions", s).is_none() {
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::rename(format!("{parts}/t{i}.mp4"), format!("{dir}/next.mp4"));
            }
        }
        if !audio.is_empty() && given_sound.is_none() { let _ = std::fs::rename(&made_sound, format!("{d}/sound.m4a")); }
    }
    // (a check that still tries canvases nobody drew into is not to write into the folder that is taken away now)
    for mut c in trying { let _ = c.kill(); let _ = c.wait(); }
    if let Err(e) = stop::publish() { give_up(&[format!("output: {e}")]) }
    stats["rendered"] = json!(true);
    stats["unsupported"] = json!([]);
    stats["total_ms"] = json!(t0.elapsed().as_secs_f64() * 1e3);
    println!("{stats}");
    std::process::exit(0)
}
