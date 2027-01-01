//! Tests for `engine`: what keeps a render from mnext, and what is left behind when it does not render.

use super::*;

fn args() -> RenderArgs {
    RenderArgs {
        preset: "default".into(),
        encoder: None,
        fast: false,
        workers: None,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        delays: vec![],
        capture: None,
        quality: None,
        render_quality: "final".into(),
    }
}

fn why(r: &RenderArgs, s: &SplitArgs) -> Vec<String> {
    unsupported_options(r, s, false, "high", None, false)
}

fn manifest(extra: &str) -> project::Project {
    project::Project::parse(&format!(
        r#"{{"mosio": 1, "name": "t", "width": 64, "height": 64, "fps": 30, "scenes": [{{"id": "a", "src": "a.html", "frames": 3}}]{extra}}}"#
    ))
    .unwrap()
}

fn preset_why(extra: &str, name: &str) -> Vec<String> {
    let p = manifest(extra);
    unsupported_preset(&p, &encode::OutputPreset::from_project(&p.output, name, p.fps_int()).unwrap())
}

#[test]
fn the_flag_wins_over_the_environment_and_neither_means_nothing_is_said() {
    assert_eq!(requested(None, None).unwrap(), None);
    assert_eq!(requested(None, Some("")).unwrap(), None);
    assert_eq!(requested(None, Some("auto")).unwrap(), Some(Engine::Auto));
    assert_eq!(requested(Some(Engine::Chromium), Some("mnext")).unwrap(), Some(Engine::Chromium));
    assert!(requested(None, Some("firefox")).unwrap_err().to_string().starts_with("E_ENGINE:"));
    let mut v = json!({ "ok": true });
    Choice { asked: None, installed: false, mnext: None, warning: None }.report(&mut v);
    assert_eq!(v, json!({ "ok": true }), "without the mnext program a render reports what it always did");
    Choice { asked: None, installed: true, mnext: Some("/mnext".into()), warning: None }.report(&mut v);
    assert_eq!(v["engine"], "mnext", "with the program, mnext is the default and the result says so");
}

#[test]
fn mnext_is_looked_for_beside_the_executable_by_the_name_the_system_gives_programs() {
    let d = tempfile::tempdir().unwrap();
    let dir = crate::platform::canonicalize(d.path()).unwrap();
    let exe = dir.join(format!("mosio{}", std::env::consts::EXE_SUFFIX));
    let want = dir.join(if cfg!(windows) { "mnext.exe" } else { "mnext" });
    assert_eq!(beside(&exe), want, "an executable that cannot be resolved");
    std::fs::write(&exe, "").unwrap();
    assert_eq!(beside(&exe), want);
}

#[cfg(unix)]
#[test]
fn mnext_is_looked_for_beside_the_executable_a_link_leads_to() {
    let d = tempfile::tempdir().unwrap();
    let dir = crate::platform::canonicalize(d.path()).unwrap();
    let (kit, path) = (dir.join("kit/bin"), dir.join("path"));
    std::fs::create_dir_all(&kit).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(kit.join("mosio"), "").unwrap();
    std::os::unix::fs::symlink(kit.join("mosio"), path.join("mosio")).unwrap();
    assert_eq!(beside(&path.join("mosio")), kit.join("mnext"));
}

#[test]
fn an_option_mnext_cannot_honour_is_a_reason_against_it() {
    let (r, s) = (args(), SplitArgs::default());
    assert!(why(&r, &s).is_empty());
    assert!(why(&RenderArgs { workers: Some(2), encoder: Some("libx264".into()), ..args() }, &s).is_empty());
    for (what, r) in [
        ("--encoder", RenderArgs { encoder: Some("auto".into()), ..args() }),
        ("--fast", RenderArgs { fast: true, ..args() }),
        ("--timeout-ms", RenderArgs { timeout_ms: 1, ..args() }),
        ("--delay", RenderArgs { delays: vec!["/a=1".into()], ..args() }),
        ("--capture", RenderArgs { capture: Some("png".into()), ..args() }),
        ("--render-quality", RenderArgs { render_quality: "proxy".into(), ..args() }),
    ] {
        let w = why(&r, &s);
        assert!(w.len() == 1 && w[0].contains(what), "{what}: {w:?}");
    }
    for (what, s) in
        [("--plan", SplitArgs { plan: Some(None), ..Default::default() }), ("--start", SplitArgs { end: Some(1.0), ..Default::default() })]
    {
        let w = why(&r, &s);
        assert!(w.len() == 1 && w[0].contains(what), "{what}: {w:?}");
    }
    // a cache of its own is mnext's to use as well
    assert!(why(&r, &SplitArgs { cache_dir: Some("c".into()), ..Default::default() }).is_empty());
    let all = unsupported_options(&r, &s, true, "fast", Some(Path::new("a.mov")), true);
    assert_eq!(all.len(), 4, "{all:?}");
    assert!(unsupported_options(&r, &s, false, "master", Some(Path::new("a.MP4")), false).is_empty());
}

#[test]
fn a_preset_mnext_encodes_differently_is_a_reason_against_it() {
    assert!(preset_why("", "default").is_empty());
    assert!(preset_why(r#", "output": {"web": {"crf": 28, "preset": "slow"}}"#, "web").is_empty());
    for (field, what) in [
        (r#""scale": 0.51"#, "scale 0.51 of 64x64"),
        (r#""gop_frames": 12"#, "gop_frames"),
        (r#""threads": 1"#, "threads"),
        (r#""pix_fmt": "yuv444p""#, "yuv444p"),
    ] {
        let w = preset_why(&format!(r#", "output": {{"default": {{{field}}}}}"#), "default");
        assert!(w.len() == 1 && w[0].contains(what), "{field}: {w:?}");
    }
    // sound only matters to a project that has some
    let quiet = r#", "output": {"default": {"audio": {"bitrate_kbps": 96, "loudness": {"target_lufs": -20}}}}"#;
    assert!(preset_why(quiet, "default").is_empty());
    let audio = format!(r#"{quiet}, "audio": [{{"id": "m", "src": "m.wav"}}]"#);
    assert_eq!(preset_why(&audio, "default").len(), 2);
}

#[test]
fn a_preset_with_a_scale_is_mnexts_where_the_size_comes_out_whole_and_even() {
    let size = |width: u32, height: u32, scale: f64| {
        let p = project::Project { width, height, ..manifest(&format!(r#", "output": {{"s": {{"scale": {scale}}}}}"#)) };
        let o = encode::OutputPreset::from_project(&p.output, "s", 30).unwrap();
        let size = video_size(&p, &o);
        assert_eq!(unsupported_preset(&p, &o).is_empty(), size.is_some(), "{width}x{height} at {scale}");
        size
    };
    assert_eq!(size(1920, 1080, 0.5), Some((960, 540)));
    assert_eq!(size(1080, 1920, 0.5), Some((540, 960)));
    assert_eq!(size(1280, 720, 2.0), Some((2560, 1440)));
    assert_eq!(size(1920, 1080, 0.7), Some((1344, 756)), "1344 is not what 1920 * 0.7 is in a computer");
    assert_eq!(size(1080, 1350, 0.5), None, "540x675");
    assert_eq!(size(1920, 1080, 0.33), None);
    assert_eq!(size(64, 64, 0.01), None);
    // the draft that is built in, and one of the project's own
    assert!(preset_why("", "draft").is_empty());
    assert!(preset_why(r#", "output": {"draft": {"scale": 0.25, "crf": 30}}"#, "draft").is_empty());
}

#[test]
fn auto_falls_back_with_a_warning_and_mnext_stops_with_the_reasons() {
    let miss = Miss::refused(["one", "two", "three", "four"].map(String::from).to_vec());
    let choice = |e| Choice { asked: Some(e), installed: true, mnext: Some("/mnext".into()), warning: None };
    let mut auto = choice(Engine::Auto);
    auto.give_up(&miss, None).unwrap();
    assert!(auto.mnext().is_none());
    let mut v = json!({ "warnings": [{ "code": "W_X" }] });
    auto.report(&mut v);
    assert_eq!((v["engine"].as_str(), v["warnings"][1]["code"].as_str()), (Some("chromium"), Some("W_ENGINE_FALLBACK")));
    assert!(v["warnings"][1]["message"].as_str().unwrap().ends_with("one; two; three (and 1 more)"));
    let e = choice(Engine::Mnext).give_up(&miss, None).unwrap_err().to_string();
    assert!(e.starts_with("E_ENGINE_REFUSED:") && e.contains("four"), "{e}");
}

#[test]
fn the_warning_never_says_the_video_is_fine_before_chromium_rendered_it() {
    let warn = |miss: Miss| {
        let mut c = Choice { asked: None, installed: true, mnext: Some("/mnext".into()), warning: None };
        c.give_up(&miss, None).unwrap();
        c.warning.unwrap()
    };
    let why = || vec!["css x".to_string()];
    let (refused, failed) = (warn(Miss::refused(why())), warn(Miss::failed(why())));
    assert!(refused["fix"].as_str().unwrap().contains("if Chromium renders"), "{refused}");
    assert!(failed["fix"].as_str().unwrap().contains("if it fails too"), "{failed}");
    assert!(refused.get("missing_files").is_none());

    let d = tempfile::tempdir().unwrap();
    let p = manifest(r#", "assets": ["there.png", "gone.png"]"#);
    std::fs::write(d.path().join("there.png"), "").unwrap();
    std::fs::write(d.path().join("a.html"), r#"<img src="/there.png"><style>@font-face{font-family:F;src:url("/f.woff2")}</style>"#)
        .unwrap();
    for miss in [Miss::refused(why()), Miss::failed(why())] {
        let w = warn(miss.of_project(&p, d.path()));
        assert_eq!(w["missing_files"], json!(["f.woff2", "gone.png"]), "declared, and read by the page");
        let fix = w["fix"].as_str().unwrap();
        assert!(fix.contains("f.woff2; gone.png") && fix.contains("fails in Chromium too"), "{fix}");
    }
}

/// A stand-in for mnext that runs `body` with `$out` set to the `--out` file.
#[cfg(unix)]
fn render_with(dir: &Path, body: &str) -> std::result::Result<Value, Miss> {
    render_by(dir, body, Some(1))
}

#[cfg(unix)]
fn render_by(dir: &Path, body: &str, workers: Option<usize>) -> std::result::Result<Value, Miss> {
    render_as(dir, body, workers, &manifest(""), "default")
}

#[cfg(unix)]
fn render_as(dir: &Path, body: &str, workers: Option<usize>, p: &project::Project, preset: &str) -> std::result::Result<Value, Miss> {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("mnext");
    std::fs::write(&bin, format!("#!/bin/sh\nout=$4\n{body}\n")).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    // the scene's page: its reads are listed for mnext before it runs
    std::fs::write(dir.join("a.html"), "<!doctype html><html><body></body></html>").unwrap();
    let preset = encode::OutputPreset::from_project(&p.output, preset, 30).unwrap();
    let out = dir.join("out/v.mp4");
    let lock = dir.join("toolchain.lock.json");
    let o = super::super::opts(&args(), true, true).unwrap();
    render(&Job { bin: &bin, lock: Some(&lock), p, dir, out: &out, preset: &preset, workers, base: None, o: &o }).unwrap()
}

#[cfg(unix)]
#[test]
fn only_a_whole_video_is_published_and_nothing_else_is_left() {
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("out");
    let files = || std::fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    let refused = r#"echo partial > "$out"; echo '{"rendered": false, "unsupported": ["scene a: css x"]}'; exit 3"#;
    let m = render_with(d.path(), refused).unwrap_err();
    assert_eq!((m.code, m.why), ("E_ENGINE_REFUSED", vec!["scene a: css x".to_string()]));
    let m = render_with(d.path(), r#"echo partial > "$out"; echo boom >&2; exit 4"#).unwrap_err();
    assert!(m.code == "E_ENGINE_FAILED" && m.why[0].contains("boom"), "{m:?}");
    for body in [
        // no file, and a video of another length
        r#"echo '{"rendered": true, "frames": 3}'"#,
        r#"echo video > "$out"; echo '{"rendered": true, "frames": 2}'"#,
    ] {
        assert_eq!(render_with(d.path(), body).unwrap_err().code, "E_ENGINE_FAILED", "{body}");
    }
    assert_eq!(files(), Vec::<String>::new());
    std::fs::write(out.join("v.frames.json"), "{}").unwrap();
    let v = render_with(d.path(), r#"echo video > "$out"; echo '{"rendered": true, "frames": 3, "unsupported": []}'"#).unwrap();
    assert_eq!((v["ok"].as_bool(), v["total_frames"].as_u64()), (Some(true), Some(3)));
    assert_eq!(files(), ["v.mp4"], "the frame hashes of an earlier render go");
}

#[cfg(unix)]
#[test]
fn mnext_is_told_the_workers_asked_for_and_otherwise_decides_itself() {
    let d = tempfile::tempdir().unwrap();
    let body = r#"echo "$*" > "$(dirname "$0")/args"; echo video > "$out"; echo '{"rendered": true, "frames": 3, "unsupported": [], "scene_stats": [{"workers": 2}, {}]}'"#;
    let asked = |n| {
        let v = render_by(d.path(), body, n).unwrap();
        (std::fs::read_to_string(d.path().join("args")).unwrap(), v["workers"].as_u64())
    };
    let (args, workers) = asked(Some(3));
    assert!(args.contains("--workers 3") && !args.contains("--max-workers"), "{args}");
    assert_eq!(workers, Some(2), "what mnext says it used");
    let (args, _) = asked(None);
    assert!(args.contains("--workers auto --max-workers 1"), "three frames are too few for two: {args}");
}

#[cfg(unix)]
#[test]
fn mnext_is_told_the_size_and_quality_of_a_draft_and_has_to_make_it() {
    let d = tempfile::tempdir().unwrap();
    let told = |extra: &str, preset: &str, size: &str| {
        let body = format!(
            r#"echo "$*" > "$(dirname "$0")/args"; echo video > "$out"; echo '{{"rendered": true, "frames": 3, {size} "unsupported": []}}'"#
        );
        let r = render_as(d.path(), &body, Some(1), &manifest(extra), preset);
        (std::fs::read_to_string(d.path().join("args")).unwrap(), r)
    };
    let (args, r) = told("", "draft", r#""size": [32, 32],"#);
    assert!(args.contains("--crf 23 --preset veryfast --scale 0.5") && !args.contains("--output"), "{args}");
    r.unwrap();
    let own = r#", "output": {"draft": {"scale": 2, "crf": 30}}"#;
    let (args, r) = told(own, "draft", r#""size": [128, 128],"#);
    assert!(args.contains("--output draft --scale 2") && !args.contains("--crf"), "mosio.json has the rest: {args}");
    r.unwrap();
    // one that does not know --scale
    for size in ["", r#""size": [64, 64],"#] {
        let m = told("", "draft", size).1.unwrap_err();
        assert!(m.code == "E_ENGINE_FAILED" && m.why[0].contains("another size than 32x32"), "{m:?}");
    }
    let (args, r) = told("", "default", "");
    assert!(!args.contains("--scale") && !args.contains("--crf"), "{args}");
    r.unwrap();
}

#[test]
fn one_word_and_the_distinct_renderers_say_what_drew_the_webgl() {
    let used = |s: Value| {
        let (w, r) = webgl_used(&s);
        (w.map(String::from), r)
    };
    let (cpu, card) =
        (json!({ "webgl": "swiftshader", "webgl_renderer": "SwiftShader" }), json!({ "webgl": "gpu", "webgl_renderer": "Iris" }));
    let none = json!({ "webgl": "none" });
    assert_eq!(used(Value::Null), (None, None));
    assert_eq!(used(json!([{}])), (None, None), "an mnext that does not say");
    assert_eq!(used(json!([none])), (Some("none".into()), None));
    assert_eq!(used(json!([none, card, card])), (Some("gpu".into()), Some(json!("Iris"))));
    assert_eq!(used(json!([cpu, card])), (Some("gpu".into()), Some(json!(["SwiftShader", "Iris"]))));
    assert_eq!(used(json!([none, { "webgl": "lavapipe" }])), (Some("lavapipe".into()), None), "any word is passed on");
}

#[cfg(unix)]
#[test]
fn the_result_says_what_drew_the_webgl() {
    let d = tempfile::tempdir().unwrap();
    let body = |scenes: &str| format!(r#"echo video > "$out"; echo '{{"rendered": true, "frames": 3, "scene_stats": {scenes}}}'"#);
    let v = render_with(d.path(), &body(r#"[{"webgl": "gpu", "webgl_renderer": "ANGLE (Intel)"}, {"webgl": "none"}]"#)).unwrap();
    let r = &v["execution"]["renderer"];
    assert_eq!((&r["engine"], &r["webgl"], &r["webgl_renderer"]), (&json!("mnext"), &json!("gpu"), &json!("ANGLE (Intel)")));
    assert!(v["execution"]["stats"].get("scene_stats").is_none());
    let v = render_with(d.path(), &body(r#"[{"webgl": "none"}]"#)).unwrap();
    assert!(v["execution"]["renderer"].get("webgl_renderer").is_none(), "{v}");
}

#[cfg(unix)]
#[test]
fn a_card_asked_for_by_name_is_used_or_the_render_stops() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("mnext");
    let says = |line: &str| {
        std::fs::write(&bin, format!("#!/bin/sh\n{line}\n")).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let asked = Some(std::ffi::OsStr::new("radeon"));
    says(r#"echo '{"webgl": "none", "error": "no card named radeon: Intel Iris Xe, NVIDIA RTX 3060"}'"#);
    let e = format!("{:#}", card_asked_for(&bin, asked).unwrap_err());
    assert!(e.starts_with("E_GL_ADAPTER: no card named radeon: Intel Iris Xe, NVIDIA RTX 3060"), "{e}");
    // nobody asked: mnext is not even started
    card_asked_for(Path::new("/nonexistent/mnext"), None).unwrap();
    card_asked_for(Path::new("/nonexistent/mnext"), Some(std::ffi::OsStr::new(""))).unwrap();
    says(r#"echo '{"webgl": "gpu", "renderer": "ANGLE (AMD, Radeon)", "adapters": []}'"#);
    card_asked_for(&bin, asked).unwrap();
    // an mnext from before the choice existed would ignore it without a word
    says("echo unknown command >&2; exit 2");
    let e = format!("{:#}", card_asked_for(&bin, asked).unwrap_err());
    assert!(e.starts_with("E_GL_ADAPTER: MNEXT_GL_ADAPTER is set and mnext did not say"), "{e}");
}

#[test]
fn only_mnext_gets_its_own_settings() {
    for k in GL_VARS {
        assert!(!childenv::keep(k.as_ref()), "{k} would reach Chromium and FFmpeg");
    }
    // tests of this process share its environment: what is set is passed on, what is not stays unset
    let cmd = command(Path::new("mnext"));
    for k in GL_VARS {
        let given = cmd.get_envs().find(|(n, _)| *n == k).and_then(|(_, v)| v.map(ToOwned::to_owned));
        assert_eq!(given, std::env::var_os(k), "{k}");
    }
}

#[cfg(unix)]
#[test]
fn a_run_that_never_ends_is_a_failure() {
    let mut cmd = std::process::Command::new("/bin/sh");
    let e = run(cmd.args(["-c", "sleep 60 & sleep 60"]), Duration::from_millis(200)).unwrap().err().unwrap();
    assert!(e.contains("did not finish"), "{e}");
}
