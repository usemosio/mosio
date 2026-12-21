//! `mosio media silences` through the real binary, on tone-and-silence WAV files generated here (needs ffprobe and
//! ffmpeg, like the other media CLI tests).

mod common;

use serde_json::Value;
use std::path::Path;
use std::process::Command;

fn mosio(args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).output().unwrap();
    let v = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("non-JSON ({e}): {}", String::from_utf8_lossy(&out.stdout)));
    (out.status.code().unwrap(), v)
}

/// 16-bit stereo 48 kHz WAV from `(seconds, amplitude)` tone segments.
fn wav(path: &Path, segs: &[(f64, f64)]) {
    let mut pcm = Vec::new();
    let mut n = 0usize;
    for &(sec, amp) in segs {
        for _ in 0..(sec * 48000.0) as usize {
            let x = (amp * (2.0 * std::f64::consts::PI * 220.0 * n as f64 / 48000.0).sin() * 32767.0) as i16;
            pcm.extend_from_slice(&x.to_le_bytes());
            pcm.extend_from_slice(&x.to_le_bytes());
            n += 1;
        }
    }
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    for x in [16u32, 0x0002_0001, 48000, 48000 * 4, 0x0010_0004] {
        w.extend_from_slice(&x.to_le_bytes());
    }
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(&pcm);
    std::fs::write(path, w).unwrap();
}

#[test]
fn reports_silences_and_speech_for_a_wav() {
    if !common::require_tool("ffprobe") {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("talk.wav");
    wav(&f, &[(1.0, 0.3), (1.0, 0.0), (1.0, 0.3)]);
    let (code, v) = mosio(&["media", "silences", f.to_str().unwrap()]);
    assert_eq!(code, 0, "{v:#}");
    assert_eq!((v["ok"].clone(), v["schema"].as_str()), (Value::Bool(true), Some("mosio.silences/1")));
    assert_eq!(v["silences"].as_array().unwrap().len(), 1);
    let s = &v["silences"][0];
    assert!((s["start_s"].as_f64().unwrap() - 1.08).abs() < 0.03 && (s["end_s"].as_f64().unwrap() - 1.92).abs() < 0.03, "{s}");
    assert_eq!(v["speech"].as_array().unwrap().len(), 2);
    // the same file, a wider pad and a stricter minimum
    let (_, w) = mosio(&["media", "silences", f.to_str().unwrap(), "--pad-ms", "200", "--min-ms", "1500"]);
    assert!(w["silences"].as_array().unwrap().is_empty(), "{w:#}");
    // deterministic
    let (_, again) = mosio(&["media", "silences", f.to_str().unwrap()]);
    assert_eq!(v, again);
}

#[test]
fn bad_arguments_and_inputs_have_stable_codes() {
    if !common::require_tool("ffprobe") {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("t.wav");
    wav(&f, &[(0.5, 0.3)]);
    let p = f.to_str().unwrap();
    let (code, v) = mosio(&["media", "silences", p, "--threshold-db", "5"]);
    assert_eq!((code != 0, v["code"].as_str()), (true, Some("E_SILENCE_ARGS")), "{v:#}");
    let (_, v) = mosio(&["media", "silences", p, "--min-ms", "100", "--pad-ms", "80"]);
    assert_eq!(v["code"], "E_SILENCE_ARGS");
    let (_, v) = mosio(&["media", "silences", d.path().join("none.wav").to_str().unwrap()]);
    assert_eq!(v["code"], "E_MEDIA_MISSING");
    let junk = d.path().join("junk.wav");
    std::fs::write(&junk, b"not media at all, not media at all").unwrap();
    let (_, v) = mosio(&["media", "silences", junk.to_str().unwrap()]);
    assert!(v["code"].as_str().is_some_and(|c| c.starts_with("E_MEDIA")), "{v:#}");
}

#[test]
fn a_file_without_audio_is_e_media_no_audio() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("silent.mp4");
    let ok = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=64x64:d=1:r=10",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&f)
        .status();
    if !ok.is_ok_and(|s| s.success()) {
        eprintln!("skipped: ffmpeg cannot write a video-only mp4 here");
        return;
    }
    let (code, v) = mosio(&["media", "silences", f.to_str().unwrap()]);
    assert_ne!(code, 0);
    assert_eq!(v["code"], "E_MEDIA_NO_AUDIO", "{v:#}");
}
