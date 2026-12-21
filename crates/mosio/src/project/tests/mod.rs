mod schema;

use super::*;
use std::collections::BTreeSet;

fn base() -> Project {
    serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":640,"height":360,"fps":30,
            "scenes":[{"id":"a","src":"a.html","frames":30},{"id":"b","src":"b.html","frames":60}],
            "transitions":[{"from":"a","to":"b","kind":"crossfade","frames":10}]}"#,
    )
    .unwrap()
}

#[test]
fn clip_label_is_optional_bounded_plain_text() {
    let with = |label: &str| -> Project {
        serde_json::from_str(&format!(
            r#"{{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"assets":["assets/a.mp4"],
                "scenes":[{{"id":"a","src":"a.html","frames":30}}],
                "tracks":[{{"id":"v","kind":"video","clips":[{{"id":"c1","src":"assets/a.mp4","start":0,"frames":30{label}}}]}}]}}"#
        ))
        .unwrap()
    };
    let bad = |p: &Project| p.check(Path::new("."), false).errors.iter().any(|e| e.code == "E_CLIP_LABEL");
    let p = with(r#","label":"Camera A, wide""#);
    assert_eq!(p.tracks[0].clips[0].label.as_deref(), Some("Camera A, wide"));
    assert!(!bad(&p));
    assert_eq!(serde_json::to_value(&p.tracks[0].clips[0]).unwrap()["label"], "Camera A, wide");
    // unset: absent from the document, not an error
    let p = with("");
    assert!(p.tracks[0].clips[0].label.is_none() && !bad(&p));
    assert!(serde_json::to_value(&p.tracks[0].clips[0]).unwrap().get("label").is_none());
    assert!(!bad(&with(&format!(r#","label":"{}""#, "x".repeat(MAX_CLIP_LABEL_CHARS)))));
    assert!(bad(&with(&format!(r#","label":"{}""#, "x".repeat(MAX_CLIP_LABEL_CHARS + 1)))));
    assert!(bad(&with(r#","label":"   ""#)));
    assert!(bad(&with(r#","label":"a\nb""#)));
    // the clip schema stays closed for everything else
    let unknown = r#"{"mosio":0,"name":"t","width":64,"height":64,"fps":30,"scenes":[],
        "tracks":[{"id":"v","kind":"video","clips":[{"id":"c","src":"a","start":0,"frames":1,"title":"x"}]}]}"#;
    assert!(serde_json::from_str::<Project>(unknown).is_err());
}

#[test]
fn total_frames_subtracts_transition_overlap() {
    assert_eq!(base().total_frames(), 80);
}

#[test]
fn valid_project_has_no_errors() {
    let r = base().check(Path::new("."), false);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
}

#[test]
fn frame_size_and_length_have_upper_bounds() {
    let codes = |p: &Project| -> Vec<&'static str> { p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect() };
    let mut p = base();
    assert!(!codes(&p).iter().any(|c| c.ends_with("_LIMIT")));
    p.width = 16386;
    assert!(codes(&p).contains(&"E_SIZE_LIMIT"));
    p.width = 16384;
    p.height = 16384; // each side fits, the area does not
    assert!(codes(&p).contains(&"E_SIZE_LIMIT"));
    let mut p = base();
    p.scenes[0].frames = u32::MAX;
    p.scenes[1].frames = u32::MAX;
    assert!(codes(&p).contains(&"E_FRAMES_LIMIT"));
}

#[test]
fn detects_bad_transitions_and_sizes() {
    let mut p = base();
    p.width = 641;
    p.transitions[0].frames = 31;
    p.transitions.push(Transition {
        from: "b".into(),
        to: "a".into(),
        kind: "spin".into(),
        frames: 5,
        params: Default::default(),
        easing: None,
    });
    let codes: Vec<_> = p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect();
    assert!(codes.contains(&"E_SIZE"));
    assert!(codes.contains(&"E_TRANSITION_FRAMES"));
    assert!(codes.contains(&"E_TRANSITION_ORDER"));
    assert!(codes.contains(&"E_TRANSITION_KIND"));
}

#[test]
fn render_sources_are_validated() {
    let mut p = base();
    p.assets.push("blender/s.py".into());
    p.renders = serde_json::from_str(
        r#"[{"id":"hero","kind":"blender","scene":"blender/s.py","frames":10},
            {"id":"hero","kind":"maya","scene":"x.ma","frames":0,"engine":"arnold","output":"tiff"}]"#,
    )
    .unwrap();
    p.requires = vec!["webgl2".into(), "raytracing".into()];
    let mut eg = p.renders[0].clone();
    eg.id = "eg".into();
    eg.device = "gpu".into();
    p.renders.push(eg);
    let codes: Vec<_> = p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect();
    for c in [
        "E_RENDER_DEVICE",
        "E_RENDER_ID",
        "E_RENDER_KIND",
        "E_RENDER_SCENE",
        "E_UNDECLARED_ASSET",
        "E_RENDER_FRAMES",
        "E_RENDER_ENGINE",
        "E_RENDER_OUTPUT",
        "E_CAPABILITY_UNKNOWN",
    ] {
        assert!(codes.contains(&c), "{c} missing in {codes:?}");
    }
    assert_eq!(p.renders[0].engine, "eevee");
    assert_eq!(p.renders[0].trust, "sandboxed");
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn symlinked_files_are_reported() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("scenes")).unwrap();
    std::fs::write(d.path().join("real.html"), "<html></html>").unwrap();
    std::os::unix::fs::symlink(d.path().join("real.html"), d.path().join("scenes/a.html")).unwrap();
    std::fs::write(d.path().join("scenes/b.html"), "<html></html>").unwrap();
    let mut p = base();
    p.scenes[0].src = "scenes/a.html".into();
    p.scenes[1].src = "scenes/b.html".into();
    let codes: Vec<_> = p.check(d.path(), true).errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, vec!["E_SYMLINK"]);
}

#[cfg(unix)]
#[test]
fn symlinked_media_is_refused_before_a_render_reads_it() {
    // a render loads with check_files off: a link (to a file, or a linked folder on the way) is still refused, because
    // FFmpeg would read whatever it points at outside the project
    let d = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("private.mp4"), b"x").unwrap();
    std::fs::create_dir_all(d.path().join("assets")).unwrap();
    std::os::unix::fs::symlink(outside.path().join("private.mp4"), d.path().join("assets/a.mp4")).unwrap();
    std::os::unix::fs::symlink(outside.path(), d.path().join("linked")).unwrap();
    let mut p = base();
    for (asset, bad) in [("assets/a.mp4", true), ("linked/private.mp4", true), ("assets/missing.mp4", false)] {
        p.assets = vec![asset.to_string()].into();
        let errors = p.check(d.path(), false).errors;
        assert_eq!(
            errors.iter().any(|e| e.code == "E_SYMLINK"),
            bad,
            "{asset}: {:?}",
            errors.iter().map(|e| &e.message).collect::<Vec<_>>()
        );
    }
}

#[cfg(windows)]
#[test]
fn windows_paths_that_leave_the_project_are_refused() {
    let mut p = base();
    for bad in ["..\\x.mp4", "C:\\x.mp4", "\\\\server\\share\\x.mp4", "assets\\..\\..\\x.mp4"] {
        p.assets = vec![bad.to_string()].into();
        assert!(p.check(Path::new("."), false).errors.iter().any(|e| e.code == "E_PATH"), "{bad}");
    }
}

#[test]
fn format_1_versioning_rules() {
    let v1 = |extra: &str| {
        format!(r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[{{"id":"a","src":"a.html","frames":3}}]{extra}}}"#)
    };
    // unknown top-level keys: a warning, and kept on write
    let p = Project::parse(&v1(r#","future":{"x":1}"#)).unwrap();
    let r = p.check(Path::new("."), false);
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert_eq!(r.warnings.iter().map(|w| w.code).collect::<Vec<_>>(), vec!["W_UNKNOWN_FIELD"]);
    assert!(p.to_manifest().unwrap().contains("\"future\""));
    // nested objects stay strict
    assert!(Project::parse(&v1(r#","renderer":{"webgl":"gpu","bogus":1}"#)).is_err());
    // extensions: namespaced, ignored
    let p = Project::parse(&v1(r#","extensions":{"studio.layout":{"zoom":1.5},"bad":1}"#)).unwrap();
    let codes: Vec<_> = p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, vec!["E_EXTENSION_NAME"]);
    // requires constraints
    let p = Project::parse(&v1(r#","requires":["engine>=1","key_schema>=1","webgl2"]"#)).unwrap();
    assert!(p.check(Path::new("."), false).errors.is_empty());
    let p = Project::parse(&v1(r#","requires":["engine>=2","teapot>=1","engine>=x"]"#)).unwrap();
    let codes: Vec<_> = p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, vec!["E_REQUIRES_UNSATISFIED", "E_REQUIRES_UNKNOWN", "E_REQUIRES_UNKNOWN"]);
    // mosio>=X.Y.Z: refused as the manifest is read, before an unknown field, with its own code
    let p = Project::parse(&v1(r#","requires":["mosio>=0.1.0"]"#)).unwrap();
    assert!(p.check(Path::new("."), false).errors.is_empty());
    let e = Project::parse(&v1(r#","requires":["mosio>=99.0"],"renderer":{"webgl":"gpu","bogus":1}"#)).unwrap_err().to_string();
    assert!(e.starts_with("E_MOSIO_TOO_OLD: this project needs mosio >= 99.0; this is mosio "), "{e}");
    let e = Project::parse(r#"{"mosio":0,"requires":["mosio>=99"],"name":"t","bogus":1}"#).unwrap_err().to_string();
    assert!(e.starts_with("E_MOSIO_TOO_OLD"), "{e}");
    let p = Project::parse(&v1(r#","requires":["mosio>=one"]"#)).unwrap();
    let codes: Vec<_> = p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect();
    assert_eq!(codes, vec!["E_REQUIRES_UNKNOWN"]);
    // an unknown field names this mosio and the way to ask for a newer one
    let e = Project::parse(r#"{"mosio":0,"name":"t","width":2,"height":2,"fps":30,"scenes":[],"bogus":1}"#).unwrap_err().to_string();
    assert!(e.contains("unknown field") && e.contains("this is mosio ") && e.contains("mosio>=VERSION"), "{e}");
    assert_eq!(super::release_version("1.0.0-next.1"), Some((1, 0, 0)));
    assert_eq!(super::release_version("v2.3"), Some((2, 3, 0)));
    assert_eq!(super::release_version("1.x"), None);
    // format-1 fields in a format-0 file
    let p = Project::parse(
        r#"{"mosio":0,"name":"t","width":2,"height":2,"fps":30,"scenes":[{"id":"a","src":"a.html","frames":3}],"extensions":{"a.b":1}}"#,
    )
    .unwrap();
    assert_eq!(p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect::<Vec<_>>(), vec!["E_FORMAT_FIELD"]);
    // format 2 is unknown: refused when read, with its own code
    let e = Project::parse(&v1("").replace("\"mosio\":1", "\"mosio\":2")).unwrap_err().to_string();
    assert!(e.starts_with("E_FORMAT_VERSION"), "{e}");
}

#[test]
fn rational_fps_and_time() {
    let fps = |j: &str| serde_json::from_str::<Fps>(j).map_err(|e| e.to_string());
    assert_eq!(fps("30").unwrap(), Fps::int(30));
    assert_eq!(fps("\"30000/1001\"").unwrap(), Fps { num: 30000, den: 1001 });
    assert_eq!(fps("{\"num\": 60, \"den\": 2}").unwrap(), Fps::int(30));
    assert_eq!(fps("\"24\"").unwrap(), Fps::int(24));
    assert!(fps("29.97").unwrap_err().starts_with("E_FPS_AMBIGUOUS"));
    assert!(fps("\"29.97\"").unwrap_err().starts_with("E_FPS_AMBIGUOUS"));
    assert!(fps("\"30/0\"").unwrap_err().contains("denominator"));
    // written back as an integer when it is one, otherwise as {num, den}
    assert_eq!(serde_json::to_string(&Fps::int(30)).unwrap(), "30");
    assert_eq!(serde_json::to_string(&Fps::new(60000, 2002).unwrap()).unwrap(), r#"{"num":30000,"den":1001}"#);
    let doc = |m: u32, f: &str, extra: &str| {
        Project::parse(&format!(
            r#"{{"mosio":{m},"name":"t","width":2,"height":2,"fps":{f},"scenes":[{{"id":"a","src":"a.html","frames":3}}]{extra}}}"#
        ))
        .unwrap()
    };
    let codes = |p: &Project| p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect::<Vec<_>>();
    // format 1 accepts NTSC; this engine refuses to render it
    assert_eq!(codes(&doc(1, "\"30000/1001\"", "")), vec!["E_FPS_UNSUPPORTED"]);
    assert_eq!(codes(&doc(0, "\"30000/1001\"", "")), vec!["E_FORMAT_FIELD", "E_FPS_UNSUPPORTED"]);
    assert!(codes(&doc(1, "30", r#","time":{"mode":"cfr","audio_rate":48000}"#)).is_empty());
    assert_eq!(codes(&doc(1, "30", r#","time":{"mode":"vfr","audio_rate":44100}"#)), vec!["E_TIME_UNSUPPORTED", "E_TIME_UNSUPPORTED"]);
    assert_eq!(doc(1, "{\"num\":30,\"den\":1}", "").to_manifest().unwrap().matches("\"fps\": 30,").count(), 1);
}

#[test]
fn format_1_reserved_fields() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a.png"), b"png").unwrap();
    let sha = "1e14a0c8a6f5b6f1f9ac5b7e64b1d2c4b1f55ec3bbbea5d1ba2b0d4a5bb5f14f";
    let good = {
        use sha2::Digest;
        format!("{:x}", sha2::Sha256::digest(b"png"))
    };
    let doc = |extra: &str| {
        Project::parse(&format!(
            r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[{{"id":"a","src":"a.html","frames":30}},{{"id":"b","src":"b.html","frames":30}}]{extra}}}"#
        ))
        .unwrap()
    };
    let codes = |p: &Project| p.check(d.path(), true).errors.iter().map(|e| e.code).filter(|c| *c != "E_ASSET_MISSING").collect::<Vec<_>>();
    // assets: strings and objects, written back as they were
    let p = doc(&format!(r#","assets":["x.png",{{"path":"a.png","sha256":"{good}","role":"logo","proxy":{{"path":"a.small.png"}}}}]"#));
    assert_eq!(p.assets.as_slice(), ["x.png".to_string(), "a.png".to_string()]);
    assert_eq!(p.assets.meta("a.png").unwrap().role.as_deref(), Some("logo"));
    let back: serde_json::Value = serde_json::from_str(&p.to_manifest().unwrap()).unwrap();
    assert_eq!(back["assets"][0], "x.png");
    assert_eq!(back["assets"][1]["proxy"]["path"], "a.small.png");
    assert!(!codes(&p).contains(&"E_ASSET_HASH"), "{:?}", codes(&p));
    let p = doc(&format!(r#","assets":[{{"path":"a.png","sha256":"{sha}"}},{{"path":"b.png","sha256":"ABC"}}]"#));
    assert_eq!(codes(&p).iter().filter(|c| **c == "E_ASSET_HASH").count(), 2);
    assert!(
        Project::parse(
            &serde_json::to_string(
                &serde_json::json!({"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[],"assets":[{"path":"a","bogus":1}]})
            )
            .unwrap()
        )
        .is_err()
    );
    // transitions: aliases, namespaced kinds, params, easing
    let t =
        |kind: &str, extra: &str| codes(&doc(&format!(r#","transitions":[{{"from":"a","to":"b","kind":"{kind}","frames":5{extra}}}]"#)));
    assert!(t("mosio.crossfade", r#","easing":"linear""#).is_empty());
    assert_eq!(t("acme.ripple", ""), vec!["E_TRANSITION_UNSUPPORTED"]);
    assert_eq!(t("crossfade", r#","params":{"x":1}"#), vec!["E_TRANSITION_UNSUPPORTED"]);
    assert_eq!(t("crossfade", r#","easing":"power2.inOut""#), vec!["E_TRANSITION_UNSUPPORTED"]);
    assert_eq!(t("ripple", ""), vec!["E_TRANSITION_KIND"]);
    // replay: only canonical; never downgraded silently
    assert!(codes(&doc(r#","replay":"canonical""#)).is_empty());
    let p = Project::parse(
        r#"{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[{"id":"a","src":"a.html","frames":3,"replay":"random-access"}]}"#,
    )
    .unwrap();
    assert_eq!(codes(&p), vec!["E_REPLAY_UNSUPPORTED"]);
    // output color: only the default pipeline
    assert!(codes(&doc(r#","output":{"default":{"color":{"primaries":"bt709","bit_depth":8}}}"#)).is_empty());
    assert_eq!(codes(&doc(r#","output":{"default":{"color":{"transfer":"pq","bit_depth":10}}}"#)), vec!["E_COLOR_UNSUPPORTED"]);
    // all of them need format 1
    let v0 = Project::parse(r#"{"mosio":0,"name":"t","width":2,"height":2,"fps":30,"scenes":[{"id":"a","src":"a.html","frames":3,"replay":"canonical"}],"assets":[{"path":"a.png"}]}"#).unwrap();
    assert_eq!(codes(&v0), vec!["E_FORMAT_FIELD", "E_FORMAT_FIELD"]);
}

/// Report 2026-12-04 #5: a scene's `"seek": "direct"` (format 0 and 1) lets single frames seek straight to the frame;
/// "replay" is the default; anything else is E_SEEK_MODE. It is never part of a cache key.
#[test]
fn scene_seek_mode() {
    let codes = |p: &Project| p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect::<Vec<_>>();
    let doc = |seek: &str| {
        Project::parse(&format!(
            r#"{{"mosio":0,"name":"t","width":2,"height":2,"fps":30,"scenes":[{{"id":"a","src":"a.html","frames":3{seek}}}]}}"#
        ))
        .unwrap()
    };
    let p = doc(r#","seek":"direct""#);
    assert!(p.scenes[0].seek_direct() && codes(&p).is_empty(), "{:?}", codes(&p));
    let p = doc(r#","seek":"replay""#);
    assert!(!p.scenes[0].seek_direct() && codes(&p).is_empty());
    assert!(!doc("").scenes[0].seek_direct());
    assert_eq!(codes(&doc(r#","seek":"random""#)), vec!["E_SEEK_MODE"]);
    // written back as given, and absent when absent
    let v = serde_json::to_value(&doc(r#","seek":"direct""#).scenes[0]).unwrap();
    assert_eq!(v["seek"], "direct");
    assert!(serde_json::to_value(&doc("").scenes[0]).unwrap().get("seek").is_none());
}

#[test]
fn params_and_reads() {
    let doc = |params: &str, scene_extra: &str| {
        Project::parse(&format!(
            r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"assets":["assets/logo.png"],"params":{params},"scenes":[{{"id":"a","src":"a.html","frames":3{scene_extra}}}]}}"#
        ))
        .unwrap()
    };
    let codes = |p: &Project| p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect::<Vec<_>>();
    let schema = r##"{"schema":{
        "headline":{"type":"string","default":"Launch"},
        "accent":{"type":"color","default":"#22c55e"},
        "price":{"type":"number","default":39,"min":0},
        "tone":{"type":"enum","options":["strong","muted"],"default":"strong"},
        "logo":{"type":"image","default":"assets/logo.png"}},
        "values":{"headline":"Rp 39k","price":12}}"##;
    let p = doc(schema, r#","reads":{"params":["headline","logo"]}"#);
    assert!(codes(&p).is_empty(), "{:?}", codes(&p));
    // defaults overlaid by values, limited to what the scene reads
    assert_eq!(
        serde_json::to_value(p.scene_params(&p.scenes[0])).unwrap(),
        serde_json::json!({"headline": "Rp 39k", "logo": "assets/logo.png"})
    );
    assert_eq!(p.param_values()["price"], 12);
    assert_eq!(p.scene_param_files(&p.scenes[0]), vec!["assets/logo.png".to_string()]);
    // absent reads: every param
    assert_eq!(doc(schema, "").scene_params(&doc(schema, "").scenes[0]).len(), 5);
    // typed validation
    let bad = r##"{"schema":{"a":{"type":"color","default":"green"},"b":{"type":"enum","options":[],"default":"x"},
        "c":{"type":"number","default":5,"max":3},"d":{"type":"image","default":"assets/none.png"},"e":{"type":"matrix","default":1}},
        "values":{"zz":1}}"##;
    let c = codes(&doc(bad, r#","reads":{"params":["nope"],"files":["undeclared.json"]}"#));
    assert_eq!(c.iter().filter(|x| **x == "E_PARAM_SCHEMA").count(), 6, "{c:?}");
    assert_eq!(c.iter().filter(|x| **x == "E_PARAM_UNKNOWN").count(), 2, "{c:?}");
    assert!(c.contains(&"E_UNDECLARED_READ"));
    let wrong =
        r#"{"schema":{"n":{"type":"number","default":1},"t":{"type":"enum","options":["a"],"default":"a"}},"values":{"n":"x","t":"b"}}"#;
    assert_eq!(codes(&doc(wrong, "")), vec!["E_PARAM_VALUE", "E_PARAM_VALUE"]);
}

#[test]
fn every_shipped_project_migrates_to_format_1() {
    // fixtures and showcases: each parses as format 0, migrates by changing only the version,
    // and reads back as the same project in format 1
    let repo = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut n = 0;
    for top in ["fixtures", "showcase"] {
        for dir in find_projects(&repo.join(top)).unwrap() {
            let text = std::fs::read_to_string(dir.join("mosio.json")).unwrap();
            let Ok(v0) = Project::parse(&text) else { continue }; // fault fixtures may not parse on purpose
            let Some(after) = migrate_text(&text).unwrap() else { continue };
            let v1 = Project::parse(&after).unwrap_or_else(|e| panic!("{}: {e:#}", dir.display()));
            assert_eq!(v1.mosio, 1);
            let strip = |p: &Project| {
                let mut v = serde_json::to_value(p).unwrap();
                v["mosio"] = serde_json::json!(null);
                v
            };
            assert_eq!(strip(&v0), strip(&v1), "{}", dir.display());
            assert_eq!(v1.check(&dir, false).errors.len(), v0.check(&dir, false).errors.len(), "{}", dir.display());
            n += 1;
        }
    }
    assert!(n >= 30, "only {n} projects found");
    assert!(migrate_text(r#"{"mosio": 1}"#).unwrap().is_none());
    assert!(migrate_text(r#"{"mosio": 2}"#).is_err());
}

#[test]
fn output_audio_shape() {
    let doc = |audio: &str, codec: &str| {
        Project::parse(&format!(
            r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[{{"id":"a","src":"a.html","frames":3}}],"output":{{"default":{{"codec":"{codec}","audio":{audio}}}}}}}"#
        ))
        .unwrap()
    };
    let codes = |p: &Project| p.check(Path::new("."), false).errors.iter().map(|e| e.code).collect::<Vec<_>>();
    let ok = r#"{"codec":"aac","bitrate_kbps":192,"sample_rate":48000,"channels":2,
        "loudness":{"standard":"ebu-r128","mode":"normalize","target_lufs":-14,"true_peak_dbtp":-1.0,"lra_max":11}}"#;
    assert!(codes(&doc(ok, "h264")).is_empty());
    assert!(codes(&doc(r#"{"loudness":{"mode":"measure"}}"#, "h264")).is_empty());
    let preset = crate::encode::OutputPreset::from_project(&doc(ok, "h264").output, "default", 30).unwrap();
    assert_eq!(
        (preset.audio.bitrate_kbps, preset.audio.loudness.mode.as_str(), preset.audio.loudness.target_lufs),
        (Some(192), "normalize", -14.0)
    );
    assert_eq!(crate::encode::OutputPreset::from_project(&BTreeMap::new(), "default", 30).unwrap().audio.loudness.mode, "normalize");
    // what the muxer cannot do is refused, not ignored
    for bad in [
        r#"{"sample_rate":44100}"#,
        r#"{"channels":6}"#,
        r#"{"codec":"mp3"}"#,
        r#"{"loudness":{"mode":"compress"}}"#,
        r#"{"loudness":{"target_lufs":3}}"#,
        r#"{"bogus":1}"#,
    ] {
        assert_eq!(codes(&doc(bad, "h264")), vec!["E_AUDIO_UNSUPPORTED"], "{bad}");
    }
    assert_eq!(codes(&doc(r#"{"codec":"aac"}"#, "prores_ks")), vec!["E_AUDIO_UNSUPPORTED"]);
}

#[test]
fn loudness_off_is_warned_only_with_audio() {
    let v1 = |extra: &str| {
        format!(
            r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"assets":["m.wav"],"scenes":[{{"id":"a","src":"a.html","frames":3}}]{extra}}}"#
        )
    };
    let warned = |extra: &str| {
        let p = Project::parse(&v1(extra)).unwrap();
        p.check(Path::new("."), false).warnings.iter().any(|w| w.code == "W_LOUDNESS_OFF")
    };
    let music = r#","tracks":[{"id":"music","kind":"audio","clips":[{"id":"bed","src":"m.wav","start":0,"frames":3}]}]"#;
    let off = r#","output":{"default":{"audio":{"loudness":{"mode":"measure"}}}}"#;
    // normalised by default: nothing to say, with or without sound
    assert!(!warned(""));
    assert!(!warned(music));
    // opted out: warned only when there is sound
    assert!(!warned(off));
    assert!(warned(&format!("{music}{off}")));
    let norm = r#","output":{"default":{"audio":{"loudness":{"mode":"normalize","target_lufs":-14}}}}"#;
    assert!(!warned(&format!("{music}{norm}")));
}

#[test]
fn track_duck_is_checked() {
    let codes = |duck: &str| {
        let j = format!(
            r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"assets":["m.wav","v.wav"],"scenes":[{{"id":"a","src":"a.html","frames":3}}],
               "tracks":[{{"id":"music","kind":"audio",{duck}"clips":[{{"id":"bed","src":"m.wav","start":0,"frames":3}}]}},
                         {{"id":"vo","kind":"audio","clips":[{{"id":"v1","src":"v.wav","start":0,"frames":3}}]}}]}}"#
        );
        Project::parse(&j).unwrap().check(Path::new("."), false).errors.iter().map(|e| e.code).collect::<Vec<_>>()
    };
    assert!(codes(r#""duck":{"under":"vo"},"#).is_empty());
    assert!(codes(r#""duck":{"under":"vo","db":-9,"attack_ms":100,"release_ms":300,"threshold_db":-50},"#).is_empty());
    for bad in [r#""duck":{"under":"music"},"#, r#""duck":{"under":"nope"},"#, r#""duck":{"under":"vo","db":3},"#] {
        assert_eq!(codes(bad), vec!["E_TRACK_DUCK"], "{bad}");
    }
    assert!(Project::parse(r#"{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[],"tracks":[{"id":"m","kind":"audio","duck":{"under":"vo","bogus":1},"clips":[]}]}"#).is_err());
}

#[test]
fn find_projects_skips_a_projects_reference_copies() {
    let d = tempfile::tempdir().unwrap();
    let mk = |rel: &str| {
        std::fs::create_dir_all(d.path().join(rel)).unwrap();
        std::fs::write(d.path().join(rel).join("mosio.json"), "{}").unwrap();
    };
    mk("p");
    mk("p/reference/kolase-arsip");
    mk("p/reference/kolase-arsip/example-9x16");
    mk("reference/q"); // a folder named reference outside any project is searched
    let found: Vec<String> =
        find_projects(d.path()).unwrap().iter().map(|p| p.strip_prefix(d.path()).unwrap().to_string_lossy().replace('\\', "/")).collect();
    assert_eq!(found, vec!["p", "reference/q"]);
}

#[test]
fn output_pix_fmt_and_preset_must_be_listed_names() {
    let doc = |o: &str| {
        Project::parse(&format!(
            r#"{{"mosio":1,"name":"t","width":2,"height":2,"fps":30,"scenes":[{{"id":"a","src":"a.html","frames":3}}],"output":{{"default":{o}}}}}"#
        ))
        .unwrap()
    };
    let codes = |o: &str| doc(o).check(Path::new("."), false).errors.into_iter().map(|e| e.code).collect::<Vec<_>>();
    assert!(!codes(r#"{"pix_fmt":"yuv420p","preset":"medium"}"#).contains(&"E_OUTPUT_FORMAT"));
    assert!(codes(r#"{"pix_fmt":"yuv420p,metadata=mode=print:file=x"}"#).contains(&"E_OUTPUT_FORMAT"));
    assert!(codes(r#"{"preset":"medium:x"}"#).contains(&"E_OUTPUT_FORMAT"));
}
