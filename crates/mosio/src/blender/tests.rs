use super::*;

fn info(v: &str) -> BlenderInfo {
    BlenderInfo { path: PathBuf::from("/nonexistent/blender"), version: v.into(), source: "test".into(), pinned: None }
}

fn proj() -> Project {
    serde_json::from_str(
        r#"{"mosio":0,"name":"t","width":640,"height":360,"fps":30,"seed":3,
            "assets":["blender/s.py","blender/tex.png","other/x.png"],
            "scenes":[{"id":"a","src":"scenes/a.html","frames":10}],
            "renders":[{"id":"hero","kind":"blender","scene":"blender/s.py","frames":10,"engine":"cycles","samples":32,
                        "proxy":{"scale":0.5}}]}"#,
    )
    .unwrap()
}

#[test]
fn job_key_tracks_inputs_settings_and_quality() {
    let dir = std::env::temp_dir().join(format!("mosio-blender-key-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("blender")).unwrap();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    std::fs::write(dir.join("blender/s.py"), "def build(ctx): pass\n").unwrap();
    std::fs::write(dir.join("blender/tex.png"), "a").unwrap();
    std::fs::write(dir.join("other/x.png"), "b").unwrap();
    let p = proj();
    let r = &p.renders[0];
    let a = job(&p, &dir, r, &info("5.2.5 LTS"), Quality::Final).unwrap();
    assert_eq!(a.inputs.keys().collect::<Vec<_>>(), ["blender/s.py", "blender/tex.png"]);
    let px = job(&p, &dir, r, &info("5.2.5 LTS"), Quality::Proxy).unwrap();
    assert_ne!(a.key, px.key);
    assert_eq!((px.width, px.height, px.samples), (320, 180, Some(8)));
    // unrelated asset: same key; input in the scene's directory: new key; other Blender: new key
    std::fs::write(dir.join("other/x.png"), "c").unwrap();
    assert_eq!(job(&p, &dir, r, &info("5.2.5 LTS"), Quality::Final).unwrap().key, a.key);
    std::fs::write(dir.join("blender/tex.png"), "z").unwrap();
    let b = job(&p, &dir, r, &info("5.2.5 LTS"), Quality::Final).unwrap();
    assert_ne!(b.key, a.key);
    assert_ne!(job(&p, &dir, r, &info("5.3.0"), Quality::Final).unwrap().key, b.key);
    let mut p2 = proj();
    p2.renders[0].transparent = true;
    assert_ne!(job(&p2, &dir, &p2.renders[0], &info("5.2.5 LTS"), Quality::Final).unwrap().key, b.key);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn resume_only_trusts_frames_whose_hash_still_matches() {
    let dir = std::env::temp_dir().join(format!("mosio-blender-resume-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let j = Job {
        id: "x".into(),
        key: "k".into(),
        quality: Quality::Final,
        width: 2,
        height: 2,
        samples: None,
        dir: dir.clone(),
        inputs: BTreeMap::new(),
        settings: json!({}),
        source: proj().renders[0].clone(),
        spec: None,
    };
    std::fs::create_dir_all(dir.join("frames")).unwrap();
    std::fs::write(dir.join("frames/000000.png"), "frame0").unwrap();
    std::fs::write(dir.join("frames/000001.png"), "frame1").unwrap();
    std::fs::write(dir.join("000002.png"), "frame2").unwrap();
    let rec = |i: u32, data: &str| {
        serde_json::to_string(&FrameRec {
            index: i,
            pts: [i, 30],
            file: if i == 2 { "../000002.png".into() } else { frame_name(i, "png") },
            blake3: blake3::hash(data.as_bytes()).to_hex().to_string(),
            bytes: 6,
            render_ms: None,
        })
        .unwrap()
    };
    // frame 2's record points outside frames/: never trusted, even though the hash matches
    std::fs::write(dir.join("frames.jsonl"), format!("{}\n{}\n{}\n", rec(0, "frame0"), rec(1, "tampered"), rec(2, "frame2"))).unwrap();
    let v = verified_frames(&j, 30);
    assert_eq!(v.keys().collect::<Vec<_>>(), [&0]);
    assert!(verified_frames(&j, 25).is_empty(), "a different fps changes every pts");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)] // plants a symlink or FIFO, or checks a Unix mode
#[test]
fn renderer_output_reads_refuse_links_fifos_and_oversize() {
    use std::os::unix::fs::symlink;
    let dir = std::env::temp_dir().join(format!("mosio-blender-read-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let secret = dir.join("host-secret.txt");
    std::fs::write(&secret, "host data").unwrap();
    std::fs::write(dir.join("ok.png"), b"0123456789").unwrap();
    assert_eq!(read_renderer_file(&dir.join("ok.png"), 100).unwrap(), b"0123456789");
    symlink(&secret, dir.join("link.png")).unwrap();
    let e = format!("{:#}", read_renderer_file(&dir.join("link.png"), 100).unwrap_err());
    // ELOOP (os error 40 on Linux, 62 on macOS) is what O_NOFOLLOW returns for a symlink: the refusal comes from
    // the open itself
    assert!(e.contains("E_BLENDER_OUTPUT") && e.contains(&format!("os error {}", libc::ELOOP)), "{e}");
    std::fs::hard_link(&secret, dir.join("hard.png")).unwrap();
    assert!(format!("{:#}", read_renderer_file(&dir.join("hard.png"), 100).unwrap_err()).contains("hard links"));
    let fifo = std::ffi::CString::new(dir.join("fifo.png").to_str().unwrap()).unwrap();
    // SAFETY: valid NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
    assert!(format!("{:#}", read_renderer_file(&dir.join("fifo.png"), 100).unwrap_err()).contains("not a regular file"));
    assert!(format!("{:#}", read_renderer_file(&dir.join("ok.png"), 5).unwrap_err()).contains("limit"));
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "host data");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn bounded_lines_drop_overlong_lines() {
    let mut data = b"a\n".to_vec();
    data.extend(std::iter::repeat_n(b'x', (1 << 20) + 10));
    data.extend(b"\nb\n");
    let (tx, rx) = mpsc::channel();
    bounded_lines(std::io::Cursor::new(data), tx);
    assert_eq!(rx.iter().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn artifact_v2_lists_a_contiguous_prefix_and_keeps_out_of_order_frames_aside() {
    let dir = std::env::temp_dir().join(format!("mosio-blender-v2-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("blender")).unwrap();
    std::fs::write(dir.join("blender/s.py"), "def build(ctx): pass\n").unwrap();
    std::fs::write(dir.join("blender/tex.png"), "a").unwrap();
    let p = proj();
    let r = &p.renders[0];
    let j = job(&p, &dir, r, &info("5.2.5 LTS"), Quality::Final).unwrap();
    std::fs::create_dir_all(&j.dir).unwrap();
    let rec = |i: u32| FrameRec { index: i, pts: [i, 30], file: frame_name(i, "png"), blake3: format!("h{i}"), bytes: 10, render_ms: None };
    let done: BTreeMap<u32, FrameRec> = [0, 1, 5].into_iter().map(|i| (i, rec(i))).collect();
    let o = RunOpts { timeout: Duration::from_secs(1), retries: 0, threads: None, revision: Some("rev1".into()), progress: false };
    let m = write_manifest(&info("5.2.5 LTS"), &p, r, &j, &done, &o, &json!({})).unwrap();
    assert_eq!(m["schema"], "mosio.render-artifact/2");
    for k in [
        "artifact_id",
        "revision_id",
        "producer",
        "quality",
        "timebase",
        "rate",
        "frames",
        "width",
        "height",
        "pixel_format",
        "alpha",
        "color",
        "output",
        "inputs",
        "input_key",
        "content_key",
        "status",
        "diagnostics",
    ] {
        assert!(m.get(k).is_some(), "missing {k}");
    }
    assert_eq!(m["status"]["state"], "partial");
    assert_eq!(m["status"]["progress"]["frames_done"], 2);
    assert_eq!(m["output"]["files"].as_array().unwrap().len(), 2);
    assert_eq!(m["extensions"]["mosio3d"]["frames_out_of_order"][0]["index"], 5);
    assert_eq!(m["content_key"], "");
    assert_eq!(m["input_key"], j.key);
    assert_eq!(m["producer"]["config"]["job_key"], j.key);
    assert_eq!((m["pixel_format"].as_str(), m["alpha"].as_str()), (Some("rgb8"), Some("opaque")));
    let on_disk: Value = serde_json::from_slice(&std::fs::read(j.dir.join("artifact.json")).unwrap()).unwrap();
    assert_eq!(on_disk, m);
    assert_eq!(artifact_summary(&m)["frames_rendered"], 3);
    assert_eq!(artifact_frame(&m, 5).unwrap()["path"], "frames/000005.png");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renderer_events_are_checked_against_the_launch() {
    let todo: BTreeSet<u32> = [0, 1].into_iter().collect();
    let mut done = BTreeMap::new();
    assert_eq!(frame_event(&json!({ "frame": 1, "file": "../../../../etc/passwd" }), &todo, &done).unwrap(), 1);
    let e = format!("{:#}", frame_event(&json!({ "frame": 7 }), &todo, &done).unwrap_err());
    assert!(e.starts_with("E_BLENDER_PROTOCOL"), "{e}");
    assert!(frame_event(&json!({ "frame": -1 }), &todo, &done).is_err());
    assert!(frame_event(&json!({ "frame": 1u64 << 40 }), &todo, &done).is_err());
    done.insert(1, FrameRec { index: 1, pts: [1, 30], file: frame_name(1, "png"), blake3: "h".into(), bytes: 1, render_ms: None });
    assert!(frame_event(&json!({ "frame": 1 }), &todo, &done).is_err(), "a frame cannot be announced twice");
    assert_eq!(renderer_error(&json!({ "code": "E_INTERNAL_PWNED", "message": "x" })).0, "E_BLENDER_RENDER");
    assert_eq!(renderer_error(&json!({ "code": "E_BLENDER_CAMERA", "message": "x" })).0, "E_BLENDER_CAMERA");
    assert_eq!(renderer_error(&json!({ "code": "E_BLENDER_RENDER", "message": "y".repeat(5000) })).1.len(), 2000);
}

#[cfg(unix)] // plants a symlink or FIFO, or checks a Unix mode
#[test]
fn scratch_dir_is_outside_the_project_and_removed_with_its_links() {
    let secret = std::env::temp_dir().join(format!("mosio-scratch-secret-{}", std::process::id()));
    std::fs::write(&secret, "keep").unwrap();
    let path = {
        let sc = Scratch::create(0).unwrap();
        std::fs::create_dir(sc.0.join("out")).unwrap();
        std::os::unix::fs::symlink(&secret, sc.0.join("out/leak")).unwrap();
        std::fs::write(sc.0.join("frames.jsonl"), "forged").unwrap();
        sc.0
    };
    assert!(!path.exists(), "scratch removed on drop");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "keep", "removal does not follow links");
    let _ = std::fs::remove_file(&secret);
}

#[cfg(unix)] // plants a symlink or FIFO, or checks a Unix mode
#[test]
fn scratch_dirs_are_unique_private_and_not_guessable() {
    use std::os::unix::fs::PermissionsExt;
    let (a, b) = (Scratch::create(0).unwrap(), Scratch::create(0).unwrap());
    assert_ne!(a.0, b.0);
    for s in [&a, &b] {
        assert_eq!(std::fs::metadata(&s.0).unwrap().permissions().mode() & 0o777, 0o700);
        // not the old `mosio-blender-<pid>-<n>-<attempt>` pattern
        let name = s.0.file_name().unwrap().to_string_lossy().into_owned();
        assert!(!name.ends_with(&format!("-{}-0", std::process::id())) && name.len() > "mosio-blender-1-0-".len() + 4, "{name}");
    }
}
