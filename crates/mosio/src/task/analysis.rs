//! What `mosio task media` measures about an edit copy: Studio's waveform and level bins, silences against the
//! recording's own noise floor, integrated loudness, hard cuts and the contact sheet. The numbers are the Node
//! `mosio-media`'s (same filters, same rounding), because the API and the assistant's tools read them unchanged.

use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;

pub fn round2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

fn round_to(n: f64, digits: i32) -> f64 {
    let k = 10f64.powi(digits);
    (n * k).round() / k
}

fn db(v: f64) -> f64 {
    20.0 * v.max(1e-7).log10()
}

/// One ffmpeg run: exit success, its stdout and (always) its stderr; stderr is appended to `log`.
pub struct Ran {
    pub ok: bool,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

pub fn ffmpeg(args: &[&str], log: &Path) -> Ran {
    let out = crate::childenv::command("ffmpeg").args(args).stdin(Stdio::null()).output();
    match out {
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
            append(log, &stderr);
            Ran { ok: o.status.success(), stdout: o.stdout, stderr }
        }
        Err(e) => Ran { ok: false, stdout: Vec::new(), stderr: format!("ffmpeg: {e}") },
    }
}

pub fn append(log: &Path, text: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
        let _ = f.write_all(text.as_bytes());
    }
}

/// Studio's waveform: mono at 4 kHz without the AAC priming samples, the loudest sample of each of `points`
/// stretches, scaled so the loudest is 1.
pub fn waveform(file: &Path, points: usize, log: &Path) -> Vec<f64> {
    let f = file.to_string_lossy();
    let r = ffmpeg(
        &["-v", "error", "-i", &f, "-af", "atrim=start_sample=1152", "-f", "f32le", "-ac", "1", "-ar", "4000", "-vn", "pipe:1"],
        log,
    );
    let samples: Vec<f32> = r.stdout.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
    if !r.ok || samples.is_empty() {
        return Vec::new();
    }
    let step = samples.len() as f64 / points as f64;
    let peaks: Vec<f64> = (0..points)
        .map(|i| {
            let start = (i as f64 * step).floor() as usize;
            let end = (((i + 1) as f64 * step).floor() as usize).min(samples.len());
            samples.get(start..end.max(start)).unwrap_or(&[]).iter().fold(0.0f64, |m, v| m.max(f64::from(v.abs())))
        })
        .collect();
    let top = peaks.iter().copied().fold(1e-3, f64::max);
    peaks.iter().map(|p| round_to(p / top, 4)).collect()
}

/// Studio's level bins: the loudest sample, any channel, per `bin_seconds` at 48 kHz; the same pass keeps each bin's
/// RMS over all channels for the silence analysis. Empty on any failure.
pub struct Levels {
    pub peaks: Vec<f64>,
    pub rms: Vec<f64>,
}

pub fn levels(file: &Path, channels: usize, bin_seconds: f64, log: &Path) -> Levels {
    let empty = Levels { peaks: Vec::new(), rms: Vec::new() };
    let channels = channels.max(1);
    let per_bin = ((48000.0 * bin_seconds).round() as u64).max(1);
    let frame_bytes = 4 * channels;
    let spawned = crate::childenv::command("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-map", "0:a:0", "-vn", "-ar", "48000", "-f", "f32le", "pipe:1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let Ok(mut child) = spawned else { return empty };
    let (Some(mut stdout), Some(mut stderr)) = (child.stdout.take(), child.stderr.take()) else { return empty };
    let err_thread = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let (mut peaks, mut squares): (Vec<f64>, Vec<f64>) = (Vec::new(), Vec::new());
    let (mut frame, mut carry, mut buf) = (0u64, Vec::<u8>::new(), vec![0u8; 1 << 16]);
    loop {
        let n = match stdout.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        carry.extend_from_slice(&buf[..n]);
        let whole = carry.len() - carry.len() % frame_bytes;
        for fr in carry[..whole].chunks_exact(frame_bytes) {
            let (mut peak, mut square) = (0f64, 0f64);
            for s in fr.as_chunks::<4>().0 {
                let v = f64::from(f32::from_le_bytes(*s));
                peak = peak.max(v.abs());
                square += v * v;
            }
            let bin = (frame / per_bin) as usize;
            if peaks.len() <= bin {
                peaks.push(0.0);
                squares.push(0.0);
            }
            if peak > peaks[bin] {
                peaks[bin] = peak;
            }
            squares[bin] += square / channels as f64;
            frame += 1;
        }
        carry.drain(..whole);
    }
    let ok = child.wait().is_ok_and(|s| s.success());
    append(log, &err_thread.join().unwrap_or_default());
    if !ok || squares.is_empty() {
        return empty;
    }
    let last = frame - (squares.len() as u64 - 1) * per_bin;
    let count = squares.len();
    Levels {
        peaks: peaks.iter().map(|p| round_to(p.min(64.0), 4)).collect(),
        rms: squares.iter().enumerate().map(|(i, sq)| (sq / (if i == count - 1 { last } else { per_bin }) as f64).sqrt()).collect(),
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    let i = ((p * (sorted.len() as f64 - 1.0)).floor().max(0.0) as usize).min(sorted.len() - 1);
    sorted[i]
}

/// Silences of at least 0.3 s against the recording's own noise floor: the floor is the 10th percentile of the bins'
/// RMS level, speech the 90th. When speech stands less than 8 dB above the floor no level separates the two and no
/// silences are given.
pub fn silences(rms: &[f64], bin_seconds: f64) -> (Vec<[f64; 2]>, Value) {
    if rms.len() < 10 {
        return (Vec::new(), Value::Null);
    }
    let levels: Vec<f64> = rms.iter().map(|v| db(*v)).collect();
    let mut sorted = levels.clone();
    sorted.sort_by(f64::total_cmp);
    let (floor, speech) = (percentile(&sorted, 0.1), percentile(&sorted, 0.9));
    let reliable = speech - floor >= 8.0;
    let threshold = (floor + 0.35 * (speech - floor)).max(speech - 30.0);
    let audio = json!({
        "floor_db": round_to(floor.max(-120.0), 1),
        "speech_db": round_to(speech.max(-120.0), 1),
        "threshold_db": round_to(threshold.max(-120.0), 1),
        "reliable": reliable,
    });
    if !reliable {
        return (Vec::new(), audio);
    }
    let min_bins = (0.3 / bin_seconds - 1e-9).ceil() as usize;
    let mut found = Vec::new();
    let mut start: Option<usize> = None;
    for i in 0..=levels.len() {
        let quiet = i < levels.len() && levels[i] < threshold;
        if quiet && start.is_none() {
            start = Some(i);
        }
        if !quiet
            && let Some(s) = start.take()
            && i - s >= min_bins
        {
            found.push([round2(s as f64 * bin_seconds), round2(i as f64 * bin_seconds)]);
        }
    }
    found.truncate(1000);
    (found, audio)
}

/// Integrated loudness (EBU R128) in LUFS; `None` when it cannot be measured.
pub fn loudness(file: &Path, log: &Path) -> Option<f64> {
    let f = file.to_string_lossy();
    let r = ffmpeg(
        &["-hide_banner", "-nostats", "-v", "info", "-i", &f, "-map", "0:a:0", "-vn", "-af", "ebur128=framelog=quiet", "-f", "null", "-"],
        log,
    );
    let summary = &r.stderr[r.stderr.rfind("Summary:")?..];
    let line = summary.lines().map(str::trim).find(|l| l.starts_with("I:") && l.ends_with("LUFS"))?;
    let v: f64 = line.trim_start_matches("I:").trim_end_matches("LUFS").trim().parse().ok()?;
    (r.ok && v.is_finite()).then_some(v)
}

/// Hard cuts in the footage (ffmpeg scdet: score 0-100, a cut at 10 or more), at most 100.
pub fn scenes(file: &Path, duration: f64, out: &Path, log: &Path) -> Vec<f64> {
    let marks = out.join(".scenes.txt");
    let f = file.to_string_lossy();
    let filter =
        format!("scale=-2:144:flags=fast_bilinear,scdet=threshold=10:sc_pass=1,metadata=print:key=lavfi.scd.time:file={}", marks.display());
    let r = ffmpeg(
        &["-hide_banner", "-v", "error", "-skip_loop_filter", "all", "-i", &f, "-map", "0:v:0", "-an", "-vf", &filter, "-f", "null", "-"],
        log,
    );
    let text = std::fs::read_to_string(&marks).unwrap_or_default();
    let _ = std::fs::remove_file(&marks);
    if !r.ok {
        return Vec::new();
    }
    // A flash or a one-frame blend scores on consecutive frames: one cut, at the first.
    let mut cuts: Vec<f64> = Vec::new();
    for part in text.split("lavfi.scd.time=").skip(1) {
        let num: String = part.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let Ok(t) = num.parse::<f64>().map(round2) else { continue };
        if t > 0.05 && t < duration - 0.05 && t - cuts.last().copied().unwrap_or(-1.0) >= 0.3 {
            cuts.push(t);
        }
    }
    cuts.truncate(100);
    cuts
}

/// The stills on the contact sheet: the first moment, just after each cut (thinned evenly when there are many), an even
/// spread (one every two seconds) and the end; at most `max`, none closer than `gap` seconds.
pub fn still_times(duration: f64, cuts: &[f64], max: usize) -> Vec<f64> {
    let end = (duration - 0.3).max(0.0);
    let first = 0.2f64.min(end);
    let gap = 1f64.min(duration / max as f64);
    let mut picked = vec![first];
    let near = |p: &[f64], t: f64| p.iter().any(|x| (x - t).abs() < gap);
    if !near(&picked, end) {
        picked.push(end);
    }
    let shots: Vec<f64> = cuts.iter().map(|c| end.min(c + 0.15)).collect();
    let room = ((max as f64 - 2.0) * 0.6).floor().max(1.0);
    let step = (shots.len() as f64 / room).max(1.0);
    let mut i = 0.0;
    while (i as usize) < shots.len() && picked.len() < max {
        let t = shots[i as usize];
        if !near(&picked, t) {
            picked.push(t);
        }
        i += step;
    }
    let spread = ((max - picked.len() + 1) as f64).min(6f64.max((duration / 2.0).ceil())) as usize;
    for k in 1..spread {
        if picked.len() >= max {
            break;
        }
        let t = duration * k as f64 / spread as f64;
        if !near(&picked, t) {
            picked.push(t);
        }
    }
    let mut times: Vec<f64> = picked.into_iter().map(round2).collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    times
}

/// The contact sheet (`frames.jpg`): numbered, timed stills tiled, about 320 px on a still's long side, the sheet within
/// about 1600 x 1600. Returns `{frames, sheet, bytes}`; `None` when any still fails.
pub fn contact_sheet(
    file: &Path,
    duration: f64,
    cuts: &[f64],
    size: (u32, u32),
    out: &Path,
    font: &str,
    log: &Path,
) -> Result<Option<(Value, u64)>> {
    let times = still_times(duration, cuts, 24);
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    if times.is_empty() || size.0 == 0 || size.1 == 0 {
        return Ok(None);
    }
    let pad = 6.0;
    let (mut tw, mut th) =
        if width >= height { (320.0, (320.0 * height / width).round()) } else { ((320.0 * width / height).round(), 320.0) };
    let layout = |tw: f64| {
        let cols = (((1600.0 - pad) / (tw + pad)).floor()).clamp(1.0, times.len() as f64);
        (cols, (times.len() as f64 / cols).ceil())
    };
    let (mut cols, mut rows) = layout(tw);
    let tall = rows * (th + pad) + pad;
    if tall > 1600.0 {
        let k = (1600.0 - pad) / (tall - pad);
        tw = (tw * k).floor();
        th = (th * k).floor();
        (cols, rows) = layout(tw);
    }
    tw -= tw % 2.0;
    th -= th % 2.0;
    let fsize = 12f64.max((tw.min(th) / 11.0).round());
    let margin = (fsize / 2.0).round();
    let mut tiles = Vec::new();
    let result = (|| -> Result<Option<(Value, u64)>> {
        for (i, t) in times.iter().enumerate() {
            let tile = out.join(format!(".still-{i:02}.jpg"));
            tiles.push(tile.clone());
            let vf = format!(
                "scale={tw}:{th}:force_original_aspect_ratio=decrease,pad={tw}:{th}:-1:-1:color=0x111111,drawtext=fontfile={font}:expansion=none:text='#{} {t:.1}s':fontsize={fsize}:fontcolor=white:box=1:boxcolor=black@0.65:boxborderw={}:x={margin}:y=h-th-{margin}",
                i + 1,
                (fsize / 4.0).round()
            );
            let r = ffmpeg(
                &[
                    "-hide_banner",
                    "-v",
                    "error",
                    "-y",
                    "-ss",
                    &t.to_string(),
                    "-i",
                    &file.to_string_lossy(),
                    "-frames:v",
                    "1",
                    "-an",
                    "-vf",
                    &vf,
                    "-q:v",
                    "3",
                    &tile.to_string_lossy(),
                ],
                log,
            );
            if !r.ok {
                return Ok(None);
            }
        }
        let pattern = out.join(".still-%02d.jpg");
        let sheet = out.join("frames.jpg");
        let tile = format!("tile={cols}x{rows}:padding={pad}:margin={pad}:color=0x111111");
        let r = ffmpeg(
            &[
                "-hide_banner",
                "-v",
                "error",
                "-y",
                "-start_number",
                "0",
                "-i",
                &pattern.to_string_lossy(),
                "-vf",
                &tile,
                "-frames:v",
                "1",
                "-q:v",
                "4",
                &sheet.to_string_lossy(),
            ],
            log,
        );
        if !r.ok {
            return Ok(None);
        }
        let bytes = std::fs::metadata(&sheet)?.len();
        ensure!(bytes > 0, "empty contact sheet");
        let frames: Vec<Value> = times.iter().enumerate().map(|(i, t)| json!({ "index": i + 1, "t": t })).collect();
        Ok(Some((
            json!({ "frames": frames, "sheet": { "columns": cols as u64, "rows": rows as u64, "tile_width": tw as u64, "tile_height": th as u64 } }),
            bytes,
        )))
    })();
    for t in tiles {
        let _ = std::fs::remove_file(t);
    }
    result
}
