#![expect(clippy::unwrap_used, reason = "tests: an unexpected error is the failure")]

use super::*;
use serde_json::{Value, json};
use std::collections::HashMap;

fn vars(kind: &str, mode: &str) -> HashMap<String, String> {
    [
        ("KIND", kind),
        ("MODE", mode),
        ("MAX_SECONDS", "60"),
        ("VIDEO_MAX_SIDE", "640"),
        ("IMAGE_MAX_SIDE", "1280"),
        ("FPS", "30"),
        ("WAVEFORM_POINTS", "100"),
        ("BIN_SECONDS", "0.05"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

fn clip(dir: &Path) -> Option<PathBuf> {
    let f = dir.join("clip.mov");
    let ok = crate::childenv::command("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=1280x720:rate=25:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
        ])
        .args(["-shortest", "-pix_fmt", "yuv420p"])
        .arg(&f)
        .status()
        .is_ok_and(|s| s.success());
    ok.then_some(f)
}

fn manifest(dir: &Path, outputs: &[&str]) -> (String, PathBuf) {
    let sent = dir.join("sent");
    let outs: Vec<Value> = outputs.iter().map(|n| json!({ "name": n, "url": format!("file://{}", sent.join(n).display()) })).collect();
    let m = dir.join("manifest.json");
    std::fs::write(
        &m,
        json!({ "inputs": [{ "path": "source", "url": format!("file://{}", dir.join("clip.mov").display()) }], "outputs": outs })
            .to_string(),
    )
    .unwrap();
    (format!("file://{}", m.display()), sent)
}

/// The `mosio task` path end to end: manifest in, a prepared copy and its measurements out through the output URLs.
#[test]
fn task_media_prepares_a_copy_and_measures_it_from_a_manifest() {
    let d = tempfile::tempdir().unwrap();
    if clip(d.path()).is_none() {
        eprintln!("skipped: no ffmpeg");
        return;
    }
    let (url, sent) = manifest(d.path(), &["result.json", "media.log", "edit.mp4", "poster.jpg", "frames.jpg", "edit.m4a"]);
    let (job, out) = (d.path().join("job"), d.path().join("out"));
    let work = d.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let m = fetch_all(&url, &work, &job, &out).unwrap();
    let env = vars("video", "prepare");
    let code = media::run_from_env(&|k| env.get(k).cloned(), &job.join("source"), &out);
    assert_eq!(upload_all(&m, &out).unwrap(), 5, "edit.m4a was never written, so it is not sent");
    assert_eq!(code, 0, "{}", std::fs::read_to_string(out.join("media.log")).unwrap_or_default());

    let r: Value = serde_json::from_slice(&std::fs::read(sent.join("result.json")).unwrap()).unwrap();
    assert_eq!((r["ok"].clone(), r["ext"].clone(), r["hasAudio"].clone()), (json!(true), json!("mp4"), json!(true)));
    assert_eq!((r["width"].clone(), r["height"].clone()), (json!(640), json!(360)), "the long side is capped");
    assert_eq!(r["bytes"].as_u64().unwrap(), std::fs::metadata(sent.join("edit.mp4")).unwrap().len());
    assert_eq!(r["waveform"].as_array().unwrap().len(), 100);
    assert!(r["bins"].as_array().unwrap().len() >= 55, "about 3 s of 0.05 s bins");
    assert_eq!(r["posterBytes"].as_u64().unwrap(), std::fs::metadata(sent.join("poster.jpg")).unwrap().len());
    assert_eq!(r["framesBytes"].as_u64().unwrap(), std::fs::metadata(sent.join("frames.jpg")).unwrap().len());
    let a = &r["analysis"];
    assert!(a["frames"].as_array().unwrap().len() >= 2 && a["sheet"]["columns"].as_u64().unwrap() >= 1);
    assert!(a.get("loudness_lufs").is_some() && a["scenes"].is_array() && a["silences"].is_array());

    // MODE=analyze looks at the copy only: no new copy, no poster
    let env = vars("video", "analyze");
    let again = tempfile::tempdir().unwrap();
    let code = media::run_from_env(&|k| env.get(k).cloned(), &sent.join("edit.mp4"), again.path());
    let r: Value = serde_json::from_slice(&std::fs::read(again.path().join("result.json")).unwrap()).unwrap();
    assert_eq!((code, r["posterBytes"].clone(), r["waveform"].clone()), (0, Value::Null, json!([])));
    assert!(r["analysis"].get("loudness_lufs").is_some(), "best effort: older ffmpeg builds cannot run ebur128 to a null output");
}

#[test]
fn bad_input_fails_with_the_node_tasks_codes() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("source"), b"not media").unwrap();
    let run = |env: &HashMap<String, String>| {
        let code = media::run_from_env(&|k| env.get(k).cloned(), &d.path().join("source"), d.path());
        let r: Value = serde_json::from_slice(&std::fs::read(d.path().join("result.json")).unwrap()).unwrap();
        (code, r["code"].as_str().unwrap().to_string())
    };
    assert_eq!(run(&vars("video", "prepare")), (1, "media_unreadable".into()));
    assert_eq!(run(&vars("video", "transcribe")), (1, "invalid_task".into()));
    assert_eq!(run(&vars("image", "analyze")), (1, "invalid_task".into()));
    let mut short = vars("video", "prepare");
    short.insert("FPS".into(), "0".into());
    assert_eq!(run(&short), (1, "invalid_task".into()));
}

#[test]
fn job_paths_stay_inside_the_job_folder() {
    let root = Path::new("/tmp/job");
    assert!(in_job(root, "source").is_ok() && in_job(root, "a/b").is_ok());
    for bad in ["", "/etc/passwd", "../x", "a/../../x"] {
        assert!(in_job(root, bad).is_err(), "{bad}");
    }
}

#[test]
fn silences_use_the_recordings_own_floor_and_still_times_stay_apart() {
    // 3 s of speech, a 1 s pause, 3 s of speech, in 0.1 s bins
    let rms: Vec<f64> = (0..70).map(|i| if (30..40).contains(&i) { 0.001 } else { 0.2 }).collect();
    let (found, audio) = analysis::silences(&rms, 0.1);
    assert_eq!(found, vec![[3.0, 4.0]]);
    assert_eq!(audio["reliable"], json!(true));
    assert_eq!(analysis::silences(&[0.2; 9], 0.1).1, Value::Null, "too short to measure");
    assert!(analysis::silences(&[0.2; 20], 0.1).0.is_empty(), "no level separates the speech from the floor");

    let t = analysis::still_times(10.0, &[2.0, 5.0], 24);
    assert!(t.windows(2).all(|w| w[1] - w[0] >= 10.0 / 24.0 - 1e-9) && t[0] == 0.2 && t.contains(&9.7), "{t:?}");
}

// ---- inspect and render (the Mosio engine's own tasks) ----

type Runner<'a> = &'a dyn Fn(&dyn Fn(&str) -> Option<String>) -> i32;

fn env_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// A one-scene Mosio project (720x1280, 30 frames) in `<job>/project`.
fn native_project(job: &Path) {
    let p = job.join("project");
    std::fs::create_dir_all(p.join("scenes")).unwrap();
    std::fs::write(
        p.join("mosio.json"),
        json!({ "mosio": 0, "name": "t", "width": 720, "height": 1280, "fps": 30, "seed": 1, "background": "#0b1020",
                "libraries": [], "shared": [], "assets": [], "transitions": [], "audio": [],
                "scenes": [{ "id": "a", "src": "scenes/a.html", "frames": 30 }] })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        p.join("scenes/a.html"),
        r#"<!doctype html><html><head><meta charset="utf-8"><style>
* { margin: 0; padding: 0; } html, body { width: 720px; height: 1280px; overflow: hidden; background: #0b1020; color: #f8fafc; font: 700 48px sans-serif; }
h1 { position: absolute; left: 60px; top: 300px; }</style></head><body><h1 data-mosio-id="a/title">Halo Mosio</h1></body></html>"#,
    )
    .unwrap();
}

/// Chrome from `$MOSIO_HOME` and ffmpeg: the engine tests need both (the rest of the suite runs without).
fn engine_ready() -> bool {
    let chrome = std::env::var_os("MOSIO_HOME").is_some_and(|h| Path::new(&h).join("browsers").is_dir());
    let ffmpeg = crate::childenv::command("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success());
    if !(chrome && ffmpeg) {
        eprintln!("skipped: no Chrome ($MOSIO_HOME/browsers) or ffmpeg");
    }
    chrome && ffmpeg
}

#[test]
fn inspect_and_render_refuse_bad_variables_with_the_scripts_codes() {
    let d = tempfile::tempdir().unwrap();
    native_project(d.path());
    let (job, out, work) = (d.path(), d.path().join("out"), d.path().join("work"));
    std::fs::create_dir_all(&out).unwrap();
    let code_of = |run: Runner<'_>, env: &[(&str, &str)]| {
        let env = env_of(env);
        let code = run(&|k| env.get(k).cloned());
        let r: Value = serde_json::from_slice(&std::fs::read(out.join("result.json")).unwrap()).unwrap();
        (code, r["code"].as_str().unwrap().to_string(), r["message"].as_str().unwrap().to_string())
    };
    let inspect = |g: &dyn Fn(&str) -> Option<String>| engine::inspect(g, job, &out, &work);
    let render = |g: &dyn Fn(&str) -> Option<String>| engine::render(g, job, &out, &work);

    let good = [("ENTRY", "mosio.json"), ("PROJECT_FORMAT", "mosio"), ("AT", "1,4.5"), ("WIDTH", "720"), ("HEIGHT", "1280")];
    let with = |k: &str, v: &str| -> Vec<(String, String)> {
        let mut m: Vec<(String, String)> = good.iter().filter(|(g, _)| *g != k).map(|(a, b)| (a.to_string(), b.to_string())).collect();
        m.push((k.into(), v.into()));
        m
    };
    let call = |run: Runner<'_>, v: Vec<(String, String)>| {
        let v: Vec<(&str, &str)> = v.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        code_of(run, &v)
    };
    assert_eq!(call(&inspect, with("AT", "1;rm")).1, "invalid_task");
    assert_eq!(call(&inspect, with("AT", "1;rm")).2, "AT tidak valid");
    assert_eq!(call(&inspect, with("ENTRY", "../x")).2, "ENTRY tidak valid");
    assert_eq!(call(&inspect, with("WIDTH", "12")).2, "Ukuran tidak valid");
    assert_eq!(call(&inspect, with("ENTRY", "other.json")).2, "Proyek Mosio memakai mosio.json");
    assert_eq!(call(&inspect, with("PROJECT_FORMAT", "zip")).2, "PROJECT_FORMAT tidak valid");

    let mut r = with("FPS", "25");
    r.push(("PROJECT".into(), "1".into()));
    assert_eq!(call(&render, r.clone()), (1, "invalid_task".into(), "FPS tidak valid".into()));
    r = with("FPS", "30");
    assert_eq!(call(&render, r).2, "Hanya proyek yang bisa dirender");
    let mut r = with("QUALITY", "ultra");
    r.push(("PROJECT".into(), "1".into()));
    assert_eq!(call(&render, r).2, "QUALITY tidak valid");
    // a project without its entry
    std::fs::remove_file(d.path().join("project/mosio.json")).unwrap();
    assert_eq!(call(&inspect, with("AT", "1")).2, "Komposisi tidak ditemukan");
}

#[test]
fn inspect_stills_name_moments_of_the_film_in_a_mosio_project() {
    // AT counts seconds of the whole film: in a Mosio project (many scenes) that is a film anchor, one scene only
    let film = Some((1799, 30.0)); // 60 s at 30 fps
    assert_eq!(engine::stills_anchors("54.8", film), "@54.8s");
    assert_eq!(engine::stills_anchors("1,4.5,30", film), "@1s,@4.5s,@30s");
    // a time that rounds past the last frame is the last frame, not a moment no scene shows
    assert_eq!(engine::stills_anchors("1,9.99", Some((299, 30.0))), "@1s,@299");
    assert_eq!(engine::stills_anchors("9.98", Some((299, 30.0))), "@9.98s");
    // an import has one scene: its seconds are the film's
    assert_eq!(engine::stills_anchors("1,4.5", None), "1s,4.5s");
    for spec in [
        engine::stills_anchors("6,18,54.8", film),
        engine::stills_anchors("1,9.99", Some((299, 30.0))),
        engine::stills_anchors("6,18", None),
    ] {
        assert!(crate::review::parse_anchors(&spec).is_ok(), "{spec}");
    }
}

#[test]
fn inspect_checks_the_scenes_showing_the_times_asked_for() {
    let d = tempfile::tempdir().unwrap();
    native_project(d.path());
    let p = d.path().join("project");
    let mut m: Value = serde_json::from_slice(&std::fs::read(p.join("mosio.json")).unwrap()).unwrap();
    for id in ["b", "c"] {
        std::fs::copy(p.join("scenes/a.html"), p.join(format!("scenes/{id}.html"))).unwrap();
        m["scenes"].as_array_mut().unwrap().push(json!({ "id": id, "src": format!("scenes/{id}.html"), "frames": 30 }));
    }
    std::fs::write(p.join("mosio.json"), m.to_string()).unwrap();
    // three 1 s scenes: 1.2 s is scene b only; 2.99 s rounds to frame 90, past the film, so the last frame (c)
    assert_eq!(engine::scenes_at(&p, "1.2"), vec!["b"]);
    assert_eq!(engine::scenes_at(&p, "2.99,0.2,1.5,0.4"), vec!["a", "b", "c"]);
    assert!(engine::scenes_at(&d.path().join("missing"), "1").is_empty());
}

#[test]
fn a_scene_whose_checks_did_not_finish_is_a_warning_in_the_report() {
    let f = engine::unchecked("s3", &engine::Unanswered::Stopped);
    let r = engine::report(&json!({}), &json!({ "findings": [f] }), "54.8");
    let all: Vec<&Value> =
        ["lint", "runtime", "layout", "motion", "contrast"].iter().flat_map(|a| r[*a]["findings"].as_array().unwrap()).collect();
    assert_eq!(all.len(), 1, "{r}");
    assert_eq!((all[0]["severity"].clone(), all[0]["code"].clone()), (json!("warning"), json!("W_SCENE_UNCHECKED")));
}

#[test]
fn inspect_report_has_the_shape_the_api_reads() {
    let check = json!({ "reports": [{ "errors": [{ "code": "E_X", "message": "bad", "fix": "do y" }], "warnings": ["plain"] }] });
    let inspect = json!({ "findings": [
        { "severity": "warning", "code": "W_LOW_CONTRAST", "detail": "grey on grey", "samples": ["a/title: x"], "time_s": 1.5 },
        { "severity": "note", "code": "W_POSITION_JUMP", "message": "moved" },
        { "severity": "error", "code": "E_TEXT_CLIPPED" },
    ] });
    let r = engine::report(&check, &inspect, "1,4.5");
    assert_eq!(r["at"], json!([1.0, 4.5]));
    assert_eq!(r["engine"], json!("mosio"));
    let lint = r["lint"]["findings"].as_array().unwrap();
    assert_eq!(
        (lint[0]["severity"].clone(), lint[0]["code"].clone(), lint[0]["fixHint"].clone()),
        (json!("error"), json!("E_X"), json!("do y"))
    );
    assert_eq!((lint[1]["code"].clone(), lint[1]["message"].clone()), (json!("check"), json!("plain")));
    let c = &r["contrast"]["findings"][0];
    assert_eq!((c["selector"].clone(), c["time"].clone(), c["message"].clone()), (json!("a/title"), json!(1.5), json!("grey on grey")));
    assert_eq!(r["motion"]["findings"][0]["severity"], json!("info"));
    assert_eq!(r["layout"]["findings"][0]["code"], json!("E_TEXT_CLIPPED"));
    assert!(r["runtime"]["findings"].as_array().unwrap().is_empty());
}

/// `TASK=inspect` end to end: the contact sheet and the report come out, `result.json` names their sizes.
#[test]
fn task_inspect_writes_the_sheet_and_the_report() {
    on_big_stack(task_inspect_writes_the_sheet_and_the_report_body);
}

fn task_inspect_writes_the_sheet_and_the_report_body() {
    if !engine_ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    native_project(d.path());
    let out = d.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let env = env_of(&[("ENTRY", "mosio.json"), ("PROJECT_FORMAT", "mosio"), ("AT", "0.2,0.8"), ("WIDTH", "720"), ("HEIGHT", "1280")]);
    let code = engine::inspect(&|k| env.get(k).cloned(), d.path(), &out, &d.path().join("work"));
    let log = std::fs::read_to_string(out.join("inspect.log")).unwrap_or_default();
    assert_eq!(code, 0, "{log}");
    let r: Value = serde_json::from_slice(&std::fs::read(out.join("result.json")).unwrap()).unwrap();
    assert_eq!(r["sheetBytes"].as_u64().unwrap(), std::fs::metadata(out.join("sheet.jpg")).unwrap().len());
    assert_eq!(r["reportBytes"].as_u64().unwrap(), std::fs::metadata(out.join("report.json")).unwrap().len());
    let jpg = std::fs::read(out.join("sheet.jpg")).unwrap();
    assert_eq!(&jpg[..2], &[0xff, 0xd8], "a JPEG");
    let rep: Value = serde_json::from_slice(&std::fs::read(out.join("report.json")).unwrap()).unwrap();
    assert!(rep["lint"]["findings"].is_array() && rep["engine"] == "mosio");
}

/// `TASK=render` end to end: `video.mp4` and the metrics the worker reads.
#[test]
fn task_render_writes_the_video_and_its_metrics() {
    on_big_stack(task_render_writes_the_video_and_its_metrics_body);
}

fn task_render_writes_the_video_and_its_metrics_body() {
    if !engine_ready() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    native_project(d.path());
    let out = d.path().join("out");
    std::fs::create_dir_all(&out).unwrap();
    let env = env_of(&[("PROJECT", "1"), ("ENTRY", "mosio.json"), ("PROJECT_FORMAT", "mosio"), ("FPS", "30"), ("QUALITY", "draft")]);
    let code = engine::render(&|k| env.get(k).cloned(), d.path(), &out, &d.path().join("work"));
    let log = std::fs::read_to_string(out.join("render.log")).unwrap_or_default();
    assert_eq!(code, 0, "{log}");
    let r: Value = serde_json::from_slice(&std::fs::read(out.join("result.json")).unwrap()).unwrap();
    assert_eq!((r["ok"].clone(), r["captureMode"].clone(), r["flashes"].clone()), (json!(true), json!("mosio"), Value::Null));
    assert_eq!(r["bytes"].as_u64().unwrap(), std::fs::metadata(out.join("video.mp4")).unwrap().len());
    assert!((r["durationSeconds"].as_f64().unwrap() - 1.0).abs() < 0.2, "30 frames at 30 fps");
    assert_eq!(r["sha256"].as_str().unwrap().len(), 64);
}

/// The engine runs on the binary's 16 MB main thread; a test thread's 2 MB default overflows in debug builds.
fn on_big_stack(f: fn()) {
    std::thread::Builder::new().stack_size(16 * 1024 * 1024).spawn(f).unwrap().join().unwrap();
}

#[test]
fn matte_checks_its_range_and_reads_the_source_before_the_model_runs() {
    let d = tempfile::tempdir().unwrap();
    let run = |from: &str, to: &str, source: &Path| {
        let env: HashMap<String, String> = [("FROM", from), ("TO", to), ("FPS", "25")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let code = matte::run_from_env(&|k| env.get(k).cloned(), source, d.path(), d.path());
        let r: Value = serde_json::from_slice(&std::fs::read(d.path().join("result.json")).unwrap()).unwrap();
        (code, r["code"].as_str().unwrap().to_string())
    };
    let junk = d.path().join("source");
    std::fs::write(&junk, b"not media").unwrap();
    assert_eq!(run("1", "9", &junk), (1, "invalid_task".into()), "longer than MAX_SECONDS (6)");
    assert_eq!(run("1", "3", &junk), (1, "cutout_unreadable".into()));
}
