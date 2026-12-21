//! Clean-render oracle: per-frame BLAKE3 of raw RGBA pixels plus BLAKE3 of the
//! PCM, and a comparison that fails loudly on any difference. It is renderer-independent on purpose:
//! it hashes whatever frames it is given (a raw RGBA stream from a renderer, or a decoded file),
//! so the same check judges every renderer and capture path.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::io::{BufReader, Read};
use std::path::Path;
use std::process::Stdio;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct HashManifest {
    pub schema: u32,
    /// "raw-rgba" (pre-encode frames from a renderer) or "decoded-rgba" (decoded from a file)
    pub kind: String,
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub frames: Vec<String>,
    /// BLAKE3 of interleaved s16le stereo 48 kHz PCM, if the input has audio
    pub audio_pcm: Option<String>,
    pub audio_samples: Option<u64>,
}

fn hash_frames<R: Read>(mut r: R, frame_bytes: usize) -> Result<Vec<String>> {
    ensure!(frame_bytes > 0, "frame size is zero");
    let mut buf = vec![0u8; frame_bytes];
    let mut out = Vec::new();
    loop {
        let mut filled = 0;
        while filled < frame_bytes {
            let n = r.read(&mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        if filled == 0 {
            return Ok(out);
        }
        ensure!(filled == frame_bytes, "truncated frame {} ({filled} of {frame_bytes} bytes)", out.len());
        out.push(blake3::hash(&buf).to_hex().to_string());
    }
}

/// Hash a raw RGBA stream (`-` = stdin) of `width`x`height` frames.
pub fn hash_raw(path: &str, width: u32, height: u32) -> Result<HashManifest> {
    let fb = width as usize * height as usize * 4;
    let frames = if path == "-" {
        hash_frames(BufReader::new(std::io::stdin().lock()), fb)?
    } else {
        hash_frames(BufReader::new(std::fs::File::open(path).with_context(|| format!("open {path}"))?), fb)?
    };
    Ok(HashManifest {
        schema: 1,
        kind: "raw-rgba".into(),
        source: path.into(),
        width,
        height,
        frames,
        audio_pcm: None,
        audio_samples: None,
    })
}

#[derive(Debug, Deserialize)]
struct ProbeStreams {
    streams: Vec<ProbeStream>,
}
#[derive(Debug, Deserialize)]
struct ProbeStream {
    codec_type: String,
    width: Option<u32>,
    height: Option<u32>,
}

/// A path as an FFmpeg input argument: a relative name that starts with `-` is made `./-...` so it is never an option.
fn dash_safe(p: &Path) -> std::path::PathBuf {
    if p.is_relative() && p.to_string_lossy().starts_with('-') { Path::new(".").join(p) } else { p.to_path_buf() }
}

fn ffprobe_json(args: &[&str], input: &Path) -> Result<serde_json::Value> {
    let out = crate::lifecycle::output(
        crate::childenv::command("ffprobe")
            .args(["-v", "error", "-of", "json"])
            .args(crate::ffjob::untrusted_input(input)?)
            .args(args)
            .arg("-i")
            .arg(dash_safe(input)),
        "ffprobe",
        crate::lifecycle::global(),
    )?;
    ensure!(out.status.success(), "ffprobe failed: {}", String::from_utf8_lossy(&out.stderr));
    Ok(serde_json::from_slice(&out.stdout)?)
}

/// Decode a media file with FFmpeg (separate process) and hash every video frame as RGBA and the audio as PCM.
pub fn hash_media(input: &Path) -> Result<HashManifest> {
    let v = ffprobe_json(&["-show_entries", "stream=codec_type,width,height"], input)?;
    let streams: ProbeStreams = serde_json::from_value(v)?;
    let video = streams.streams.iter().find(|s| s.codec_type == "video").context("no video stream")?;
    let (w, h) = (video.width.context("no width")?, video.height.context("no height")?);
    let has_audio = streams.streams.iter().any(|s| s.codec_type == "audio");

    let mut cmd = crate::childenv::command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(crate::ffjob::untrusted_input(input)?)
        .arg("-i")
        .arg(dash_safe(input))
        .args(["-map", "0:v:0", "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = crate::lifecycle::harden(&mut cmd).spawn().context("spawning ffmpeg")?;
    let frames = hash_frames(BufReader::new(child.stdout.take().context("ffmpeg stdout")?), w as usize * h as usize * 4);
    let frames = match frames {
        Ok(f) => f,
        Err(e) => {
            // never leave a zombie or a running decoder behind on an error
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    ensure!(child.wait()?.success(), "ffmpeg video decode failed");

    let (audio_pcm, audio_samples) = if has_audio {
        let out = crate::lifecycle::output(
            crate::childenv::command("ffmpeg")
                .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
                .args(crate::ffjob::untrusted_input(input)?)
                .arg("-i")
                .arg(dash_safe(input))
                .args(["-map", "0:a:0", "-f", "s16le", "-ac", "2", "-ar", "48000", "-"]),
            "ffmpeg audio decode",
            crate::lifecycle::global(),
        )?;
        ensure!(out.status.success(), "ffmpeg audio decode failed: {}", String::from_utf8_lossy(&out.stderr));
        (Some(blake3::hash(&out.stdout).to_hex().to_string()), Some(out.stdout.len() as u64 / 4))
    } else {
        (None, None)
    };
    Ok(HashManifest {
        schema: 1,
        kind: "decoded-rgba".into(),
        source: input.display().to_string(),
        width: w,
        height: h,
        frames,
        audio_pcm,
        audio_samples,
    })
}

#[derive(Debug, Serialize)]
pub struct Comparison {
    pub equal: bool,
    pub frames_a: usize,
    pub frames_b: usize,
    pub size_equal: bool,
    pub mismatched_frames: usize,
    /// first 1000 mismatching indices
    pub mismatched: Vec<usize>,
    pub first_mismatch: Option<usize>,
    pub audio_equal: bool,
}

pub fn compare(a: &HashManifest, b: &HashManifest) -> Comparison {
    let n = a.frames.len().min(b.frames.len());
    let mism: Vec<usize> = (0..n).filter(|&i| a.frames[i] != b.frames[i]).collect();
    let size_equal = a.width == b.width && a.height == b.height;
    let audio_equal = a.audio_pcm == b.audio_pcm;
    let equal = size_equal && a.frames.len() == b.frames.len() && mism.is_empty() && audio_equal;
    let first = mism.first().copied().or((a.frames.len() != b.frames.len()).then_some(n));
    Comparison {
        equal,
        frames_a: a.frames.len(),
        frames_b: b.frames.len(),
        size_equal,
        mismatched_frames: mism.len(),
        mismatched: mism.into_iter().take(1000).collect(),
        first_mismatch: first,
        audio_equal,
    }
}

#[derive(Debug, Serialize)]
pub struct TimingReport {
    pub ok: bool,
    pub frames: usize,
    pub expected_frames: Option<usize>,
    pub fps: f64,
    pub pts_monotonic: bool,
    /// max |pts_i - pts_0 - i/fps| in frames
    pub max_pts_drift_frames: f64,
    pub video_duration_s: f64,
    pub audio_duration_s: Option<f64>,
    pub problems: Vec<String>,
}

/// Container timing checks: exact frame count, monotonic PTS on the fps grid, A/V duration.
pub fn probe_timing(input: &Path, fps: f64, expected_frames: Option<usize>) -> Result<TimingReport> {
    ensure!(fps > 0.0, "fps must be > 0");
    let v = ffprobe_json(&["-select_streams", "v:0", "-show_entries", "frame=pts_time,best_effort_timestamp_time"], input)?;
    let pts: Vec<f64> = v["frames"]
        .as_array()
        .context("no frames")?
        .iter()
        .map(|f| f["pts_time"].as_str().or(f["best_effort_timestamp_time"].as_str()).and_then(|s| s.parse().ok()))
        .collect::<Option<Vec<f64>>>()
        .context("frame without timestamp")?;
    let mut problems = Vec::new();
    let monotonic = pts.windows(2).all(|w| w[1] > w[0]);
    if !monotonic {
        problems.push("video PTS not strictly increasing".into());
    }
    let p0 = pts.first().copied().unwrap_or(0.0);
    let drift = pts.iter().enumerate().map(|(i, p)| ((p - p0) - i as f64 / fps).abs() * fps).fold(0.0, f64::max);
    if drift > 0.5 {
        problems.push(format!("PTS off the {fps} fps grid by up to {drift:.3} frames"));
    }
    if let Some(e) = expected_frames
        && e != pts.len()
    {
        problems.push(format!("frame count {} != expected {e}", pts.len()));
    }
    let video_duration = pts.len() as f64 / fps;
    let a = ffprobe_json(&["-select_streams", "a:0", "-show_entries", "stream=duration"], input)?;
    let audio_duration = a["streams"].get(0).and_then(|s| s["duration"].as_str()).and_then(|s| s.parse::<f64>().ok());
    if let Some(ad) = audio_duration
        && (ad - video_duration).abs() > 1.0 / fps + 0.025
    {
        problems.push(format!("audio duration {ad:.4}s vs video {video_duration:.4}s differs by more than one frame (+AAC padding)"));
    }
    Ok(TimingReport {
        ok: problems.is_empty(),
        frames: pts.len(),
        expected_frames,
        fps,
        pts_monotonic: monotonic,
        max_pts_drift_frames: drift,
        video_duration_s: video_duration,
        audio_duration_s: audio_duration,
        problems,
    })
}

pub fn load_manifest(path: &Path) -> Result<HashManifest> {
    let m: HashManifest = serde_json::from_str(&std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?)?;
    if m.schema != 1 {
        bail!("unsupported hash manifest schema {}", m.schema);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(frames: &[&str]) -> HashManifest {
        HashManifest {
            schema: 1,
            kind: "raw-rgba".into(),
            source: "t".into(),
            width: 2,
            height: 2,
            frames: frames.iter().map(|s| s.to_string()).collect(),
            audio_pcm: None,
            audio_samples: None,
        }
    }

    #[test]
    fn hashes_each_frame_and_rejects_truncation() {
        let data: Vec<u8> = (0..48).collect(); // three 2x2 RGBA frames
        let h = hash_frames(&data[..], 16).unwrap();
        assert_eq!(h.len(), 3);
        assert_ne!(h[0], h[1]);
        assert!(hash_frames(&data[..40], 16).is_err());
    }

    #[test]
    fn compare_flags_single_stale_frame() {
        let c = compare(&manifest(&["a", "b", "c"]), &manifest(&["a", "x", "c"]));
        assert!(!c.equal);
        assert_eq!(c.mismatched, vec![1]);
        assert_eq!(c.first_mismatch, Some(1));
    }

    #[test]
    fn compare_flags_missing_frames_and_audio() {
        let c = compare(&manifest(&["a", "b", "c"]), &manifest(&["a", "b"]));
        assert!(!c.equal);
        assert_eq!(c.first_mismatch, Some(2));
        let mut m = manifest(&["a"]);
        m.audio_pcm = Some("p".into());
        assert!(!compare(&manifest(&["a"]), &m).equal);
        assert!(compare(&manifest(&["a"]), &manifest(&["a"])).equal);
    }
}
