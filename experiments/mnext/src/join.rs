//! Workers that are processes of their own: how they are started, and how what every worker made becomes one video.
use crate::page::st;
use crate::report::note;
use crate::workers::{remove, straight};
use serde_json::{Value, json};
use std::process::{Child, Command, Stdio};

/// A range of frames and the file its video is in.
pub(crate) type Part = (u32, u32, String);

/// Starts a worker that opens the page itself: for the frames lo..hi, or with `table` (`MNEXT_PIECES`) for the pieces it
/// takes from there.
pub(crate) fn worker((lo, hi): (u32, u32), out: &str, table: Option<String>) -> Child {
    let args: Vec<String> = std::env::args().collect();
    let mut own = vec![];
    let mut i = 1;
    while i < args.len() { if matches!(args[i].as_str(), "--workers" | "--max-workers" | "--out") { i += 2; } else { own.push(args[i].clone()); i += 1; } }
    Command::new(std::env::current_exe().unwrap()).args(own).args(["--range", &format!("{lo}:{hi}"), "--out", out]).envs(table.map(|t| ("MNEXT_PIECES", t))).stdout(Stdio::piped()).spawn().unwrap()
}

/// The reports of workers that have ended, and how many of them failed.
pub(crate) fn reports(workers: Vec<Child>) -> (Vec<Value>, u32) {
    let (mut all, mut failed) = (vec![], 0);
    for c in workers {
        let o = c.wait_with_output().unwrap();
        if !o.status.success() { failed += 1; }
        all.extend(serde_json::from_slice(&o.stdout).ok());
    }
    (all, failed)
}

/// Pieces that do not fit together: all of the video once more, every worker going through all the frames before its own.
pub(crate) fn start_over(parts: &[Part]) -> ! {
    for p in parts { remove(&p.2); }
    eprintln!("mnext: a frame of this page depends on the ones before it: rendering again without jumps");
    let again = Command::new(std::env::current_exe().unwrap()).args(std::env::args().skip(1)).env("MNEXT_STRAIGHT", "1").status().unwrap();
    std::process::exit(again.code().unwrap_or(4));
}

/// Joins the files of `parts`, which follow each other, into `out`, takes them away, and adds up the workers' reports.
pub(crate) fn join(out: &str, frames: u32, parts: &[Part], reports: &[Value], failed: u32) -> Value {
    let list = format!("{out}.txt");
    // a piece whose frames are all a transition's has no file
    let edges = std::env::var("MNEXT_EDGES").ok().and_then(|e| { let mut p = e.splitn(3, ':'); Some((p.next()?.parse::<u32>().ok()?, p.next()?.parse::<u32>().ok()?)) }).unwrap_or((0, frames));
    std::fs::write(&list, parts.iter().filter(|p| p.0.max(edges.0) < p.1.min(edges.1)).map(|p| format!("file '{}'\n", std::path::Path::new(&p.2).file_name().unwrap().to_string_lossy())).collect::<String>()).unwrap();
    let ok = Command::new(std::env::var("FFMPEG").unwrap_or("ffmpeg".into())).args(["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i", &list, "-c", "copy", out]).status().unwrap().success();
    for p in parts { remove(&p.2); }
    remove(&list);
    let sum = |key: &str| reports.iter().map(|p| p[key].as_f64().unwrap_or(0.0)).sum::<f64>();
    let of = |key: &str| reports.iter().map(|p| p[key].clone()).collect::<Vec<_>>();
    let seen: Vec<Value> = reports.iter().flat_map(|p| p["guard"].as_array().cloned().unwrap_or_default()).collect();
    for p in reports { for u in p["notes"].as_array().into_iter().flatten() { if let Some(u) = u.as_str() { note(u.to_string()); } } }
    for p in reports { for u in p["unsupported"].as_array().into_iter().flatten() { if let Some(u) = u.as_str() { st().unsup.push(u.to_string()); } } }
    let mut all = json!({ "failed_workers": failed, "joined": ok, "rendered_again": straight(), "guard": seen, "workers_drawn": of("drawn"), "workers_ms": of("busy_ms") });
    for key in ["drawn", "media_ms", "preroll_ms", "script_ms", "resolve_ms", "paint_ms", "encode_ms", "canvas_ms", "webgl_ms", "webgl_read_ms", "busy_ms", "open_ms", "cpu_ms", "held_frames", "part_frames", "part_bad"] { all[key] = json!(sum(key)); }
    // (a page can ask for WebGL after the first frame, and then only a worker knows what drew it)
    if let Some(p) = reports.iter().find(|p| p["webgl_renderer"].is_string()) { for key in ["webgl", "webgl_renderer"] { all[key] = p[key].clone(); } }
    all
}

/// Where the time of a render went, all its processes together: opening the page, and of the time they spent on frames
/// (`frames_ms`) WebGL (the page's calls and reading the picture, which waits for it to be drawn; `webgl_read_ms` is the
/// reading alone), the encoder (converting frames and waiting for FFmpeg to take them) and all else (scripts, layout,
/// Skia). `webgl_share` is WebGL's part of `frames_ms`.
pub(crate) fn split(stats: &Value) -> Value {
    let ms = |key: &str| stats[key].as_f64().unwrap_or(0.0);
    let (frames, webgl, encode) = (ms("busy_ms"), ms("webgl_ms"), ms("encode_ms"));
    json!({ "open_ms": ms("open_ms"), "frames_ms": frames, "webgl_ms": webgl, "webgl_read_ms": ms("webgl_read_ms"), "page_ms": (frames - webgl - encode).max(0.0), "encode_ms": encode, "webgl_share": if frames > 0.0 { webgl / frames } else { 0.0 } })
}
