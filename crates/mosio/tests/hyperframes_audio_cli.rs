//! `mosio import-hyperframes` carries a composition's `<audio>` clips into mosio.json, and `mosio check` and
//! `mosio render` say so when a scene still holds sound that mosio.json does not mix (issue #33: the import kept the
//! clips in the scene HTML, wrote `"audio": []`, and the render was silent while it reported `ok`).

mod common;

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("mosio-hfaudio-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn mosio(args: &[&str]) -> (i32, Value) {
    let o = Command::new(env!("CARGO_BIN_EXE_mosio")).args(args).output().unwrap();
    let v = serde_json::from_slice(&o.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)));
    (o.status.code().unwrap_or(-1), v)
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/hyperframes-import/a3")
}

fn audio_warnings(check: &Value) -> Vec<String> {
    check["reports"][0]["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["code"] == "W_SCENE_AUDIO_NOT_MIXED")
        .map(|w| w["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn import_carries_audio_clips_into_mosio_json() {
    let root = scratch("import");
    let dst = root.join("p");
    let (code, r) = mosio(&["import-hyperframes", fixture().to_str().unwrap(), dst.to_str().unwrap()]);
    assert_eq!(code, 0, "{r:#}");
    assert_eq!(r["scenes"], serde_json::json!(["s1", "s2", "s3"]), "audio clips do not add scene cuts: {r:#}");
    assert_eq!(r["audio"].as_array().unwrap().len(), 3, "{r:#}");
    let m: Value = serde_json::from_str(&std::fs::read_to_string(dst.join("mosio.json")).unwrap()).unwrap();
    let tracks = m["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1, "one HyperFrames track, no overlaps: {tracks:#?}");
    assert_eq!(tracks[0]["kind"], "audio");
    let clips = tracks[0]["clips"].as_array().unwrap();
    let got: Vec<(&str, &str, i64, i64)> = clips
        .iter()
        .map(|c| (c["id"].as_str().unwrap(), c["src"].as_str().unwrap(), c["start"].as_i64().unwrap(), c["frames"].as_i64().unwrap()))
        .collect();
    assert_eq!(got, [("a1", "assets/s1.wav", 0, 30), ("a2", "assets/s2.wav", 30, 30), ("a3", "assets/s3.wav", 60, 30)]);
    assert_eq!(clips[1]["gain_db"], -6.02, "data-volume 0.5");
    assert_eq!(clips[2]["source_in"], "0.25", "data-media-start");
    for i in 1..=3 {
        assert!(dst.join(format!("assets/s{i}.wav")).is_file(), "the clip's file is copied");
    }
    for f in ["scenes/01-s1.html", "scenes/02-s2.html", "scenes/03-s3.html"] {
        assert!(!std::fs::read_to_string(dst.join(f)).unwrap().contains("<audio"), "{f} still holds an <audio> element");
    }
    let (code, check) = mosio(&["check", dst.to_str().unwrap()]);
    assert_eq!(code, 0, "{check:#}");
    assert!(audio_warnings(&check).is_empty(), "{check:#}");

    // the 0.1.2 import: the clips left in the scenes and nothing in mosio.json. check names every one of them
    let mut silent = m.clone();
    silent.as_object_mut().unwrap().remove("tracks");
    std::fs::write(dst.join("mosio.json"), serde_json::to_string_pretty(&silent).unwrap()).unwrap();
    let s1 = std::fs::read_to_string(dst.join("scenes/01-s1.html")).unwrap();
    let with_audio = s1.replacen("</body>", "<audio class=\"clip\" id=\"a1\" data-start=\"0\" src=\"/assets/s1.wav\"></audio></body>", 1);
    std::fs::write(dst.join("scenes/01-s1.html"), with_audio).unwrap();
    let (_, check) = mosio(&["check", dst.to_str().unwrap()]);
    let ws = audio_warnings(&check);
    assert_eq!(ws.len(), 1, "{check:#}");
    assert!(ws[0].contains("scene 's1'") && ws[0].contains("assets/s1.wav") && ws[0].contains("plays nothing"), "{ws:?}");
    std::fs::remove_dir_all(&root).ok();
}

/// The imported project renders with an audio stream as long as the video (needs the pinned browser and FFmpeg).
#[test]
fn imported_project_renders_with_sound() {
    if !common::require_lock() || !common::require_tool("ffprobe") {
        return;
    }
    let root = scratch("render");
    let dst = root.join("p");
    let (code, r) = mosio(&["import-hyperframes", fixture().to_str().unwrap(), dst.to_str().unwrap()]);
    assert_eq!(code, 0, "{r:#}");
    let out = root.join("p.mp4");
    let (code, r) = mosio(&["render", dst.to_str().unwrap(), "-o", out.to_str().unwrap()]);
    assert_eq!(code, 0, "{r:#}");
    assert!(r["warnings"].as_array().is_none_or(|w| w.iter().all(|w| w["code"] != "W_SCENE_AUDIO_NOT_MIXED")), "{r:#}");
    let probe = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "stream=codec_type,duration", "-of", "csv=p=0"])
        .arg(&out)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&probe.stdout).to_string();
    let audio = text.lines().find(|l| l.starts_with("audio")).unwrap_or_else(|| panic!("no audio stream: {text}"));
    let secs: f64 = audio.split(',').nth(1).unwrap().parse().unwrap();
    assert!((secs - 3.0).abs() < 0.05, "audio lasts {secs} s: {text}");
    std::fs::remove_dir_all(&root).ok();
}
