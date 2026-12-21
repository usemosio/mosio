use super::*;

#[cfg(unix)] // plants a symlink
#[test]
fn matte_and_sidecar_writes_are_atomic_and_replace_a_planted_link() {
    let d = tempfile::tempdir().unwrap();
    let victim = d.path().join("victim.txt");
    std::fs::write(&victim, "keep").unwrap();
    let out = d.path().join("matte.png");
    std::os::unix::fs::symlink(&victim, &out).unwrap();
    write_png(&out, &[255, 0, 0, 255], 1, 1).unwrap();
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep", "the link target must not be written through");
    assert!(!out.symlink_metadata().unwrap().file_type().is_symlink());
    assert_eq!(&std::fs::read(&out).unwrap()[1..4], b"PNG");
    let side = sidecar_path(&out, false);
    write_atomic(&side, b"{}").unwrap();
    assert_eq!(std::fs::read(&side).unwrap(), b"{}");
    let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(left.iter().all(|n| !n.contains(".tmp-")), "no staged leftovers: {left:?}");
}

fn lock() -> Value {
    serde_json::from_str(include_str!("../../../../toolchain.lock.json")).unwrap()
}

#[test]
fn the_repository_lock_has_a_valid_registry() {
    let r = Registry::from_lock(&lock()).unwrap();
    assert_eq!(r.runtime.name, "onnxruntime");
    assert_eq!(r.models.len(), 2);
    let d = r.resolve("auto").unwrap();
    assert_eq!(d.id, "modnet");
    assert_eq!(r.resolve("portrait").unwrap().id, "modnet");
    assert_eq!(r.resolve("subject").unwrap().id, "birefnet-lite");
    assert_eq!(r.resolve("birefnet-lite").unwrap().kind, OutKind::Logit);
    assert!(r.resolve("subject").unwrap().still_only && !d.still_only);
    assert_eq!(d.input.dims(1920, 1080), (896, 512));
}

#[test]
fn an_unknown_model_lists_the_known_ones() {
    let r = Registry::from_lock(&lock()).unwrap();
    let e = format!("{:#}", r.resolve("rvm").unwrap_err());
    assert!(e.starts_with("E_CUTOUT_PARAM") && e.contains("modnet (portrait)") && e.contains("birefnet-lite (subject)"), "{e}");
}

#[test]
fn a_new_model_is_one_registry_row() {
    let mut l = lock();
    let row = json!({ "id": "selfie", "roles": ["fast"], "default": false, "optional": true, "licence": "Apache-2.0", "url": "https://example.com/s.onnx",
        "file": "selfie.onnx", "sha256": "a".repeat(64), "kind": "prob", "input": "fixed:256x256", "mean": [0.0, 0.0, 0.0], "std": [1.0, 1.0, 1.0] });
    l["cutout"]["models"].as_array_mut().unwrap().push(row);
    let r = Registry::from_lock(&l).unwrap();
    let s = r.resolve("fast").unwrap();
    assert_eq!((s.id.as_str(), s.input.dims(1920, 1080)), ("selfie", (256, 256)));
}

#[test]
fn a_bad_registry_is_refused() {
    for (path, val) in [
        ("sha256", json!("short")),
        ("url", json!("http://x/y")),
        ("file", json!("../evil")),
        ("kind", json!("mask")),
        ("input", json!("huge")),
    ] {
        let mut l = lock();
        l["cutout"]["models"][0][path] = val;
        let e = format!("{:#}", Registry::from_lock(&l).unwrap_err());
        assert!(e.starts_with("E_CUTOUT_") || e.starts_with("E_LOCK_PATH"), "{path}: {e}");
    }
    let mut l = lock();
    l["cutout"]["models"][1]["default"] = json!(true);
    assert!(Registry::from_lock(&l).is_err(), "two defaults");
    assert!(Registry::from_lock(&json!({})).is_err());
    let mut l = lock();
    l["cutout"]["runtime"]["name"] = json!("../x");
    assert!(format!("{:#}", Registry::from_lock(&l).unwrap_err()).starts_with("E_LOCK_PATH"));
}

fn args(extra: &[&str]) -> CutoutArgs {
    use clap::Parser;
    #[derive(Parser)]
    struct W {
        #[command(flatten)]
        a: CutoutArgs,
    }
    W::parse_from(["x", "in.mp4"].into_iter().chain(extra.iter().copied())).a
}

#[test]
fn parameters_have_safe_defaults_and_are_validated() {
    let p = Params::from_args(&args(&[])).unwrap();
    assert_eq!(
        (p.feather, p.erode, p.clamp, p.smooth, p.keep_all, p.decontaminate, p.skip_empty_bp),
        (1, 1, [12, 243], 0, false, true, None)
    );
    let p = Params::from_args(&args(&["--clamp", "5,200", "--smooth", "2", "--skip-empty", "--no-decontaminate"])).unwrap();
    assert_eq!((p.clamp, p.smooth, p.skip_empty_bp, p.decontaminate), ([5, 200], 2, Some(300), false));
    let p = Params::from_args(&args(&["--keep", "10%, 0, 50%,100%", "--drop", "0,0,5,5", "--drop", "1,1,2,2"])).unwrap();
    assert_eq!((p.keep, p.drop), (vec!["10%,0,50%,100%".to_string()], vec!["0,0,5,5".to_string(), "1,1,2,2".to_string()]));
    for bad in [
        &["--keep", "1,2,3"][..],
        &["--drop", "a,b,c,d"],
        &["--clamp", "200,100"],
        &["--clamp", "12"],
        &["--clamp", "0,256"],
        &["--smooth", "9"],
        &["--feather", "99"],
        &["--threads", "0"],
        &["--skip-empty", "95"],
        &["--progress", "xml"],
    ] {
        let e = format!("{:#}", Params::from_args(&args(bad)).unwrap_err());
        assert!(e.starts_with("E_CUTOUT_PARAM"), "{bad:?}: {e}");
    }
}

#[test]
fn toolchain_paths_stay_inside_the_home_and_hashes_are_checked() {
    let r = Registry::from_lock(&lock()).unwrap();
    let home = Path::new("/h");
    assert_eq!(model_path(home, &r.models[0]), Path::new("/h/cutout/models/modnet/modnet.onnx"));
    assert_eq!(runtime_path(home, &r.runtime), Path::new("/h/cutout/runtime/onnxruntime-1.32.0/libonnxruntime.so"));
    let d = std::env::temp_dir().join(format!("mosio-cutout-test-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("f");
    assert_eq!(file_state(&f, &"0".repeat(64)), FileState::Missing);
    std::fs::write(&f, b"abc").unwrap();
    let want = crate::doctor::sha256_file(&f).unwrap();
    assert_eq!(file_state(&f, &want), FileState::Ok);
    assert!(matches!(file_state(&f, &"0".repeat(64)), FileState::Mismatch(g) if g == want));
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_missing_model_offline_and_a_wrong_hash_are_typed_errors() {
    let r = Registry::from_lock(&lock()).unwrap();
    let home = std::env::temp_dir().join(format!("mosio-cutout-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let e = format!("{:#}", ensure_installed(&home, &r, &r.models[0], false, false).err().unwrap());
    assert!(e.starts_with("E_CUTOUT_RUNTIME") && e.contains("downloads are off"), "{e}");
    // a runtime in place, the model missing offline
    let lib = runtime_path(&home, &r.runtime);
    std::fs::create_dir_all(lib.parent().unwrap()).unwrap();
    std::fs::write(&lib, b"not the library").unwrap();
    let e = format!("{:#}", ensure_installed(&home, &r, &r.models[0], false, false).err().unwrap());
    assert!(e.starts_with("E_CUTOUT_RUNTIME") && e.contains("sha256"), "wrong runtime hash: {e}");
    let mut r2 = r;
    r2.runtime.file_sha256 = crate::doctor::sha256_file(&lib).unwrap();
    let e = format!("{:#}", ensure_installed(&home, &r2, &r2.models[0], false, false).err().unwrap());
    assert!(e.starts_with("E_CUTOUT_MODEL_MISSING"), "{e}");
    let mp = model_path(&home, &r2.models[0]);
    std::fs::create_dir_all(mp.parent().unwrap()).unwrap();
    std::fs::write(&mp, b"tampered").unwrap();
    let e = format!("{:#}", ensure_installed(&home, &r2, &r2.models[0], true, false).err().unwrap());
    assert!(e.starts_with("E_CUTOUT_MODEL_HASH"), "{e}");
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn doctor_rows_report_not_installed_as_info() {
    let rows = doctor_checks(&lock(), Path::new("/nonexistent-mosio-home"));
    let get = |n: &str| rows.iter().find(|r| r.0 == n).unwrap_or_else(|| panic!("{n}")).1;
    assert_eq!(get("cutout.runtime_sha256"), "info");
    assert_eq!(get("cutout.model.modnet.sha256"), "info");
    assert_eq!(get("cutout.model.birefnet-lite.sha256"), "info");
    assert!(rows.iter().any(|r| r.0 == "cutout.licences"));
}

#[test]
fn the_refiner_cleans_a_synthetic_matte() {
    let (w, h) = (64usize, 64usize);
    let p = Params::from_args(&args(&["--feather", "0", "--erode", "0"])).unwrap();
    let rf = Refiner::new(w, h, &p).unwrap();
    let mut raw = vec![0u8; w * h];
    for y in 16..56 {
        for x in 20..44 {
            raw[y * w + x] = 250; // the person
        }
    }
    raw[30 * w + 30] = 90; // a soft hole inside
    for y in 2..6 {
        for x in 2..6 {
            raw[y * w + x] = 255; // a plant
        }
    }
    raw[60 * w + 60] = 8; // below the clamp: ghost
    let (a, fi) = rf.alpha(raw);
    assert_eq!(fi.components, 1);
    assert_eq!((a[3 * w + 3], a[60 * w + 60]), (0, 0));
    assert_eq!((a[30 * w + 30], a[30 * w + 25]), (255, 255));
    assert!(fi.coverage_bp > 1000);
    // skip-empty: a tiny subject below the threshold makes the whole frame transparent
    let p = Params::from_args(&args(&["--skip-empty", "50", "--feather", "0", "--erode", "0"])).unwrap();
    let rf = Refiner::new(w, h, &p).unwrap();
    let (a, fi) = rf.alpha(vec![250; w * h / 100].into_iter().chain(vec![0; w * h - w * h / 100]).collect());
    assert!(a.iter().all(|&v| v == 0) && fi.skipped);
}

#[test]
fn garbage_matte_boxes_apply_before_the_clean_up_and_are_checked_against_the_frame() {
    let (w, h) = (64usize, 64usize);
    let mk =
        |extra: &[&str]| Refiner::new(w, h, &Params::from_args(&args(&[&["--feather", "0", "--erode", "0"][..], extra].concat())).unwrap());
    let mut raw = vec![0u8; w * h];
    for y in 16..56 {
        for x in 8..56 {
            raw[y * w + x] = 255;
        }
    }
    let (a, _) = mk(&["--drop", "0,0,50%,100%"]).unwrap().alpha(raw.clone());
    assert_eq!((a[30 * w + 20], a[30 * w + 40]), (0, 255), "left half dropped, right half kept");
    let (a, _) = mk(&["--keep", "0,0,50%,100%"]).unwrap().alpha(raw.clone());
    assert_eq!((a[30 * w + 20], a[30 * w + 40]), (255, 0), "outside the keep box is cleared");
    let (a, fi) = mk(&["--keep", "0,0,4,4"]).unwrap().alpha(raw);
    assert!(a.iter().all(|&v| v == 0) && fi.coverage_bp == 0);
    let e = mk(&["--keep", "100,0,5,5"]).err().unwrap();
    assert!(format!("{e:#}").starts_with("E_CUTOUT_PARAM"), "{e:#}");
}

#[test]
fn composing_clears_colour_under_zero_alpha_and_removes_the_halo() {
    let p = Params::from_args(&args(&[])).unwrap();
    let rf = Refiner::new(4, 1, &p).unwrap();
    let mut rgba = vec![200, 10, 10, 255, 200, 10, 10, 255, 15, 15, 15, 255, 99, 99, 99, 255];
    rf.compose(&mut rgba, &[255, 255, 120, 0]);
    assert_eq!(&rgba[8..12], &[200, 10, 10, 120], "the halo pixel takes the interior colour");
    assert_eq!(&rgba[12..16], &[0, 0, 0, 0]);
}
