//! `TASK=matte`: a person cut out of one stretch of an edit copy (`<job>/source`), for text that goes behind them. The
//! same MODNet model and the same in-process cutout as `mosio media cutout` (the model and the ONNX Runtime are in the
//! image under `$MOSIO_HOME/cutout`, verified by `toolchain.lock.json`; nothing is downloaded).
//!
//! In: `FROM`, `TO` (seconds on the edit copy, at most `MAX_SECONDS` apart), `FPS`, `MAX_SECONDS`, `THREADS`. `EVERY` and
//! `SIZE` of the old Node script are accepted and ignored: the model sees every frame, at the lock file's input size.
//! Out: `cutout.webm` (VP9 with alpha, only that stretch, the edit copy's size and frame rate, so frame k is the edit
//! copy's frame at `FROM + k/FPS`), `poster.png` (the middle frame, transparent around the subject), `matte.log` and
//! `result.json` with the fields the worker's `cutout::outcome` reads.

use super::analysis::{self, append};
use super::media::Fail;
use crate::cutout::{self, CutoutArgs};
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::time::Instant;

type Get<'a> = &'a dyn Fn(&str) -> Option<String>;

fn fail<T>(code: &'static str, message: impl Into<String>) -> Result<T, Fail> {
    Err(Fail { code, message: message.into() })
}

fn num(get: Get<'_>, name: &str, min: f64, max: f64, default: Option<f64>) -> Result<f64, Fail> {
    get(name)
        .map(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(default)
        .filter(|v| v.is_finite() && (min..=max).contains(v))
        .ok_or_else(|| Fail { code: "invalid_task", message: format!("{name} tidak valid") })
}

/// Width, height and duration of the source, from ffprobe.
fn probe(source: &Path) -> Option<(u32, u32, f64)> {
    let out = crate::childenv::command("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height:format=duration", "-of", "json", "--"])
        .arg(source)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    let s = &v["streams"][0];
    let secs = v["format"]["duration"].as_str()?.parse::<f64>().ok()?;
    Some((u32::try_from(s["width"].as_u64()?).ok()?, u32::try_from(s["height"].as_u64()?).ok()?, secs))
}

fn cutout(get: Get<'_>, source: &Path, out: &Path, work: &Path) -> Result<Value, Fail> {
    let started = Instant::now();
    let log = out.join("matte.log");
    let max_seconds = num(get, "MAX_SECONDS", 0.5, 30.0, Some(6.0))?;
    let fps = num(get, "FPS", 1.0, 60.0, Some(30.0))?;
    let threads = num(get, "THREADS", 1.0, 16.0, Some(2.0))?.round() as u32;
    let (from, to) = (num(get, "FROM", 0.0, 3600.0, None)?, num(get, "TO", 0.0, 3600.0, None)?);
    if to <= from || to - from > max_seconds + 0.01 {
        return fail("invalid_task", format!("Rentang {from}–{to} tidak valid (paling panjang {max_seconds} detik)"));
    }
    let frames = ((to - from) * fps).round().max(1.0) as u32;
    let Some((width, height, length)) = probe(source) else {
        return fail("cutout_unreadable", "Video ini tidak bisa dibaca.");
    };
    if to > length + 0.05 {
        return fail("invalid_task", format!("Rentang sampai detik {to}, videonya {length:.1} detik"));
    }

    // the stretch, as its own near-lossless clip: the cutout then runs on exactly these frames
    let stretch = work.join("stretch.mp4");
    let cut = analysis::ffmpeg(
        &[
            "-hide_banner",
            "-v",
            "error",
            "-y",
            "-ss",
            &format!("{from:.4}"),
            "-i",
            &source.to_string_lossy(),
            "-t",
            &format!("{:.4}", to - from),
            "-an",
            "-frames:v",
            &frames.to_string(),
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "10",
            "-pix_fmt",
            "yuv420p",
            &stretch.to_string_lossy(),
        ],
        &log,
    );
    if !cut.ok || !stretch.is_file() {
        return fail("cutout_unreadable", "Bagian video ini tidak bisa dibaca.");
    }

    let webm = out.join("cutout.webm");
    let args = CutoutArgs {
        input: Some(stretch),
        out: Some(webm.clone()),
        model: "portrait".into(),
        feather: 1,
        erode: 1,
        clamp: "12,243".into(),
        smooth: 0,
        keep: vec![],
        drop: vec![],
        keep_all: false,
        no_decontaminate: false,
        skip_empty: None,
        png: false,
        threads,
        fetch: false,
        offline: true,
        no_cache: true, // the image's file system is read-only outside /tmp
        progress: None,
    };
    let lock = crate::lock_path(None).map_err(|e| Fail { code: "cutout_failed", message: format!("{e:#}") })?;
    let res = match cutout::run(&args, &lock) {
        Ok(r) => r,
        Err(e) => {
            append(&log, &format!("{e:#}\n"));
            return fail("cutout_failed", "Potongan subjek gagal dibuat.");
        }
    };
    let coverage = res["max_coverage_bp"].as_u64().unwrap_or(0) as f64 / 10_000.0;
    if coverage < 0.005 {
        let _ = std::fs::remove_file(&webm);
        return fail("cutout_no_subject", "Tidak ada orang yang bisa dipisahkan di bagian video ini.");
    }
    let seconds = res["timing"]["seconds"].as_f64().unwrap_or(0.0);

    // one still from the middle; libvpx's own decoder keeps the alpha
    let poster = out.join("poster.png");
    let still = analysis::ffmpeg(
        &[
            "-hide_banner",
            "-v",
            "error",
            "-y",
            "-c:v",
            "libvpx-vp9",
            "-i",
            &webm.to_string_lossy(),
            "-vf",
            &format!("select=eq(n\\,{}),scale=w='min(480,iw)':h=-2", frames / 2),
            "-frames:v",
            "1",
            &poster.to_string_lossy(),
        ],
        &log,
    );
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    Ok(json!({
        "ok": true,
        "bytes": size(&webm),
        "posterBytes": if still.ok { size(&poster) } else { None },
        "width": width, "height": height, "from": from, "to": to,
        "frames": res["frames"].as_u64().unwrap_or(u64::from(frames)),
        "inferred": res["frames"].as_u64().unwrap_or(u64::from(frames)),
        "coverage": (coverage * 10_000.0).round() / 10_000.0,
        "inferSeconds": seconds,
        "encodeSeconds": 0.0,
        "wallSeconds": (started.elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
    }))
}

/// Runs the matte; writes `result.json`; returns the exit code (0, or 1 with the reason in `result.json`).
pub fn run_from_env(get: Get<'_>, source: &Path, out: &Path, work: &Path) -> i32 {
    let (doc, code) = match cutout(get, source, out, work) {
        Ok(v) => (v, 0),
        Err(f) => (json!({ "ok": false, "code": f.code, "message": f.message }), 1),
    };
    if let Err(e) = std::fs::write(out.join("result.json"), doc.to_string()) {
        eprintln!("mosio-task: result.json: {e}");
        return 1;
    }
    code
}
