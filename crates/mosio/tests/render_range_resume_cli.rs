//! `mosio render --start/--end` (issue #34) and resuming an interrupted render (issue #35). Both render for real, so
//! they need the pinned browser and FFmpeg (`common::require_lock`); CI has them.

mod common;

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-range-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn mosio_env(args: &[&str], env: &[(&str, &str)]) -> (i32, Value) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mosio"));
    c.args(args);
    for (k, v) in env {
        c.env(k, v);
    }
    let o = c.output().unwrap();
    let v = serde_json::from_slice(&o.stdout).unwrap_or_else(|_| json!({ "stdout": String::from_utf8_lossy(&o.stdout) }));
    (o.status.code().unwrap_or(-1), v)
}

fn mosio(args: &[&str]) -> (i32, Value) {
    mosio_env(args, &[])
}

/// A 48 kHz mono 16-bit WAV: a tone whose pitch rises over `secs`, so every range has different samples.
fn wav(path: &Path, secs: f64) {
    let n = (secs * 48000.0) as u32;
    let mut b = Vec::with_capacity(44 + 2 * n as usize);
    b.extend(b"RIFF");
    b.extend((36 + 2 * n).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(48000u32.to_le_bytes());
    b.extend(96000u32.to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend((2 * n).to_le_bytes());
    for i in 0..n {
        let t = i as f64 / 48000.0;
        let s = (2.0 * std::f64::consts::PI * (220.0 + 110.0 * t) * t).sin() * 8000.0;
        b.extend((s as i16).to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// A project of `scenes` scenes of `frames` frames each at 320x180, 30 fps: every frame is a pure function of its
/// number (a moving square and the frame number), with a tone over the whole video when `audio`.
fn project(root: &Path, scenes: usize, frames: u32, audio: bool) -> PathBuf {
    let dir = root.join("p");
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    let mut list = Vec::new();
    for i in 0..scenes {
        let file = format!("scenes/s{i}.html");
        std::fs::write(
            dir.join(&file),
            format!(
                r#"<!doctype html><html><head><style>html,body{{margin:0;background:#102030}}#b{{position:absolute;top:60px;width:40px;height:40px;background:hsl({h},80%,55%)}}#n{{position:absolute;right:8px;top:8px;color:#fff;font:20px sans-serif}}</style></head>
<body><div id="b"></div><div id="n"></div><script>
const b = document.getElementById("b"), n = document.getElementById("n");
__mosio.onSeek((t, f) => {{ b.style.left = ((f * 3) % 280) + "px"; n.textContent = "{i}:" + f; }});
</script></body></html>"#,
                h = i * 90
            ),
        )
        .unwrap();
        list.push(json!({ "id": format!("s{i}"), "src": file, "frames": frames }));
    }
    let mut m = json!({ "mosio": 1, "name": "p", "width": 320, "height": 180, "fps": 30, "seed": 1, "background": "#102030",
        "scenes": list });
    if audio {
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        wav(&dir.join("assets/tone.wav"), scenes as f64 * frames as f64 / 30.0);
        m["assets"] = json!(["assets/tone.wav"]);
        m["audio"] = json!([{ "id": "tone", "src": "assets/tone.wav", "start_frame": 0 }]);
    }
    std::fs::write(dir.join("mosio.json"), serde_json::to_string_pretty(&m).unwrap()).unwrap();
    dir
}

fn frames_of(mp4: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(mp4.with_extension("frames.json")).unwrap()).unwrap()
}

/// `(codec_type, duration, frames)` of each stream.
fn streams(mp4: &Path) -> Vec<(String, f64, u64)> {
    let o = Command::new("ffprobe")
        .args(["-v", "error", "-count_frames", "-show_entries", "stream=codec_type,duration,nb_read_frames", "-of", "csv=p=0"])
        .arg(mp4)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(|l| {
            let f: Vec<&str> = l.split(',').collect();
            (f[0].to_string(), f[1].parse().unwrap_or(0.0), f.get(2).and_then(|x| x.parse().ok()).unwrap_or(0))
        })
        .collect()
}

/// Two ranges cut inside scenes start at 0, hold exactly their frames and their audio, and join into the whole video
/// frame for frame; a range on scene boundaries is the cached scenes as they are (no re-encode).
#[test]
fn time_ranges_render_their_frames_and_audio_and_join_into_the_whole_video() {
    if !common::require_lock() || !common::require_tool("ffprobe") {
        return;
    }
    let root = scratch("join");
    let dir = project(&root, 4, 30, true);
    let d = dir.to_str().unwrap();
    let out = |n: &str| root.join(format!("{n}.mp4"));
    let full = out("full");
    let (code, v) = mosio(&["render", d, "-o", full.to_str().unwrap()]);
    assert_eq!(code, 0, "{v:#}");
    let whole = frames_of(&full);
    assert_eq!(whole["frames"].as_array().unwrap().len(), 120);

    // 0 to 1.5 s and 1.5 s to the end: both cut inside a scene, both reuse the cached scenes
    let (code, a) = mosio(&["render", d, "--start", "0", "--end", "1.5", "-o", out("a").to_str().unwrap()]);
    assert_eq!(code, 0, "{a:#}");
    let (code, b) = mosio(&["render", d, "--start", "1.5", "-o", out("b").to_str().unwrap()]);
    assert_eq!(code, 0, "{b:#}");
    assert_eq!(a["range"]["start_frame"], 0);
    assert_eq!(a["range"]["end_frame"], 45);
    assert_eq!(a["range"]["cut"], true);
    assert_eq!(b["range"]["start_frame"], 45);
    assert_eq!(b["range"]["end_frame"], 120);
    assert_eq!((a["segments_rendered"].as_u64(), b["segments_rendered"].as_u64()), (Some(0), Some(0)), "the scenes come from the cache");
    let (fa, fb) = (frames_of(&out("a")), frames_of(&out("b")));
    let joined: Vec<Value> = fa["frames"].as_array().unwrap().iter().chain(fb["frames"].as_array().unwrap()).cloned().collect();
    assert_eq!(joined, *whole["frames"].as_array().unwrap(), "the two ranges hold the whole video's frames, in order");
    assert_eq!(fa["audio_samples"].as_u64().unwrap() + fb["audio_samples"].as_u64().unwrap(), whole["audio_samples"].as_u64().unwrap());
    for (name, secs, n) in [("a", 1.5, 45), ("b", 2.5, 75)] {
        let s = streams(&out(name));
        let video = s.iter().find(|x| x.0 == "video").unwrap_or_else(|| panic!("{name}: {s:?}"));
        let audio = s.iter().find(|x| x.0 == "audio").unwrap_or_else(|| panic!("{name}: no audio stream: {s:?}"));
        assert_eq!(video.2, n, "{name}: {s:?}");
        assert!((video.1 - secs).abs() < 0.04 && (audio.1 - secs).abs() < 0.04, "{name}: {s:?}");
    }

    // 1 s to 3 s falls on scene boundaries: the cached scenes are copied, frame for frame
    let (code, c) = mosio(&["render", d, "--start", "1", "--end", "3", "-o", out("c").to_str().unwrap()]);
    assert_eq!(code, 0, "{c:#}");
    assert_eq!(c["range"]["cut"], false, "{c:#}");
    assert_eq!(frames_of(&out("c"))["frames"], json!(whole["frames"].as_array().unwrap()[30..90]));

    // a range that holds no frame, or a range with a split render, is refused before anything renders
    let (code, v) = mosio(&["render", d, "--start", "9"]);
    assert_eq!((code, v["code"].as_str()), (2, Some("E_RANGE")), "{v:#}");
    let (code, v) = mosio(&["render", d, "--start", "1", "--plan"]);
    assert_eq!(v["code"], "E_SPLIT_ARGS", "{code} {v:#}");
    std::fs::remove_dir_all(&root).ok();
}

/// A render killed (or cancelled) after it stored a piece of a long scene leaves that piece in the cache: `mosio plan`
/// counts it as cached, and the next render captures only the rest, with the same bytes as an uninterrupted render.
#[test]
fn an_interrupted_render_resumes_from_the_pieces_it_stored() {
    if !common::require_lock() {
        return;
    }
    let root = scratch("resume");
    // one scene of 240 frames: 4 pieces of one GOP (60 frames) each
    let dir = project(&root, 1, 240, false);
    let d = dir.to_str().unwrap();
    let reference = root.join("ref.mp4");
    let (code, v) = mosio(&["render", d, "--no-cache", "--workers", "1", "-o", reference.to_str().unwrap()]);
    assert_eq!(code, 0, "{v:#}");

    for (fault, want) in [("kill@piece:1", None), ("cancel@piece:2", Some("E_CANCELLED"))] {
        std::fs::remove_dir_all(dir.join(".mosio/cache")).ok();
        let first = root.join("first.mp4");
        let (code, v) = mosio_env(&["render", d, "--workers", "1", "-o", first.to_str().unwrap()], &[("MOSIO_FAULT", fault)]);
        assert_ne!(code, 0, "{fault}: the render was meant to stop: {v:#}");
        if let Some(c) = want {
            assert_eq!(v["code"], c, "{fault}: {v:#}");
        }
        assert!(!first.exists(), "{fault}: an interrupted render publishes no output");
        let stored: u64 = fault.rsplit(':').next().unwrap().parse().unwrap();

        let (code, plan) = mosio(&["plan", d]);
        assert_eq!(code, 0, "{plan:#}");
        assert_eq!(plan["units"][0]["pieces_cached"], stored, "{fault}: {plan:#}");
        assert_eq!(plan["frames_to_render"], 240 - 60 * stored, "{fault}: {plan:#}");

        let again = root.join("again.mp4");
        let (code, v) = mosio(&["render", d, "--workers", "1", "-o", again.to_str().unwrap()]);
        assert_eq!(code, 0, "{fault}: {v:#}");
        assert_eq!(v["frames_resumed"], 60 * stored, "{fault}: {v:#}");
        assert_eq!(v["frames_rendered"], 240 - 60 * stored, "{fault}: {v:#}");
        assert_eq!(frames_of(&again)["frames"], frames_of(&reference)["frames"], "{fault}");
        assert_eq!(std::fs::read(&again).unwrap(), std::fs::read(&reference).unwrap(), "{fault}: the resumed render is byte-identical");

        // the scene is cached whole now; its pieces are dropped and a third render reuses it
        let (_, plan) = mosio(&["plan", d]);
        assert_eq!((plan["units_cached"].as_u64(), plan["frames_to_render"].as_u64()), (Some(1), Some(0)), "{fault}: {plan:#}");
        assert!(plan["units"][0].get("pieces_cached").is_none(), "{fault}: {plan:#}");
    }
    std::fs::remove_dir_all(&root).ok();
}

/// `mosio plan` uses the capture `mosio render` uses by default, so after a render it reports every unit cached.
#[test]
fn plan_after_a_render_reports_the_units_cached() {
    if !common::require_lock() {
        return;
    }
    let root = scratch("plan");
    let dir = project(&root, 2, 30, false);
    let d = dir.to_str().unwrap();
    let (code, v) = mosio(&["render", d, "-o", root.join("o.mp4").to_str().unwrap()]);
    assert_eq!(code, 0, "{v:#}");
    let (code, plan) = mosio(&["plan", d]);
    assert_eq!(code, 0, "{plan:#}");
    assert_eq!(
        (plan["units_cached"].as_u64(), plan["units_to_render"].as_u64(), plan["frames_to_render"].as_u64()),
        (Some(2), Some(0), Some(0)),
        "{plan:#}"
    );
    std::fs::remove_dir_all(&root).ok();
}
