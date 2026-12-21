mod load;

use super::*;

fn spec(extra: &str) -> Spec {
    serde_json::from_str(&format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/m.glb"}}]{extra}}}"#)).unwrap()
}

fn spec_full(body: &str) -> Spec {
    serde_json::from_str(&format!(r#"{{"schema":"{SCHEMA}",{body}}}"#)).unwrap()
}

fn codes(s: &Spec) -> Vec<&'static str> {
    validate(s, 90, 30).iter().map(|p| p.code).collect()
}

#[test]
fn minimal_spec_is_valid_and_defaults_are_filled() {
    let s = spec("");
    assert!(validate(&s, 90, 30).is_empty());
    assert_eq!(s.lighting.rig, "studio_3point");
    assert_eq!(s.render.engine, "eevee");
    assert_eq!(s.camera.lens_mm, 50.0);
    let back = serde_json::to_value(&s).unwrap();
    assert_eq!(back["lighting"]["intensity"], json!(1.0));
    assert_eq!(back["models"][0]["scale"], json!(1.0));
}

#[test]
fn unknown_fields_and_bad_versions_are_refused() {
    assert!(serde_json::from_str::<Spec>(&format!(r#"{{"schema":"{SCHEMA}","script":"import os"}}"#)).is_err());
    assert!(
        serde_json::from_str::<Spec>(&format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"a","src":"a.glb","python":"x"}}]}}"#)).is_err()
    );
    let mut s = spec("");
    s.schema = "mosio.blender-scene/2".into();
    assert_eq!(codes(&s), ["E_BSCENE_VERSION"]);
}

#[test]
fn values_are_range_checked_with_typed_codes() {
    for (extra, want) in [
        (r#","lighting":{"rig":"disco"}"#, "E_BSCENE_VALUE"),
        (r#","lighting":{"intensity":0}"#, "E_BSCENE_VALUE"),
        (r#","lighting":{"target":"nope"}"#, "E_BSCENE_REF"),
        (r#","camera":{"lens_mm":2}"#, "E_BSCENE_VALUE"),
        (r#","camera":{"look_at":"ghost"}"#, "E_BSCENE_REF"),
        (r#","camera":{"position":[0,-3,1],"path":{"kind":"orbit"}}"#, "E_BSCENE_VALUE"),
        (r#","camera":{"path":{"kind":"spiral"}}"#, "E_BSCENE_VALUE"),
        (r#","camera":{"path":{"kind":"orbit","ease":"bouncy"}}"#, "E_BSCENE_VALUE"),
        (r#","camera":{"path":{"kind":"orbit","t1_s":99}}"#, "E_BSCENE_TIME"),
        (r#","camera":{"path":{"kind":"orbit","t0_s":2,"t1_s":1}}"#, "E_BSCENE_TIME"),
        (r#","camera":{"path":{"kind":"orbit","height":[0,1]}}"#, "E_BSCENE_VALUE"),
        (r#","camera":{"path":{"kind":"points","points":[[0,0,0]]}}"#, "E_BSCENE_VALUE"),
        (r#","camera":{"dof":{"focus":"m","distance":2}}"#, "E_BSCENE_VALUE"),
        (r#","animations":[{"kind":"turntable","model":"ghost"}]"#, "E_BSCENE_REF"),
        (r#","animations":[{"kind":"turntable","model":"m","factor":2}]"#, "E_BSCENE_VALUE"),
        (r#","animations":[{"kind":"exploded","model":"m","mode":"axis"}]"#, "E_BSCENE_VALUE"),
        (r#","animations":[{"kind":"keyframes","model":"m","keys":[{"t_s":1,"scale":2},{"t_s":1,"scale":3}]}]"#, "E_BSCENE_TIME"),
        (r#","animations":[{"kind":"keyframes","model":"m","keys":[{"t_s":0},{"t_s":1,"scale":3}]}]"#, "E_BSCENE_VALUE"),
        (r#","render":{"engine":"eevee","device":"gpu"}"#, "E_BSCENE_RENDER"),
        (r#","render":{"samples":0}"#, "E_BSCENE_VALUE"),
        (r#","world":{"color":"red"}"#, "E_BSCENE_VALUE"),
        (r#","world":{"kind":"color","sun":{}}"#, "E_BSCENE_VALUE"),
        (r#","lighting":{"rig":"hdri"},"world":{"kind":"color"}"#, "E_BSCENE_VALUE"),
        (r#","ground":{"preset":"lava"}"#, "E_BSCENE_MATERIAL"),
        (r#","lighting":{"lights":[{"kind":"area","position":[0,0,3],"spot_deg":30}]}"#, "E_BSCENE_VALUE"),
    ] {
        let s = spec(extra);
        assert!(codes(&s).contains(&want), "{extra} -> {:?}", codes(&s));
    }
    assert!(validate(&spec_full(r#""models":[]"#), 90, 30).is_empty());
    // duplicate ids, bad preset, empty override
    let s: Spec = serde_json::from_str(&format!(
        r#"{{"schema":"{SCHEMA}","models":[{{"id":"a","src":"a.glb","materials":{{"x":{{"preset":"mud"}},"y":{{}}}}}},{{"id":"a","src":"b.glb"}}]}}"#
    ))
    .unwrap();
    let c = codes(&s);
    assert!(c.contains(&"E_BSCENE_MATERIAL") && c.iter().filter(|c| **c == "E_BSCENE_VALUE").count() >= 2, "{c:?}");
    // one animation per kind and model
    let s = spec(r#","animations":[{"kind":"turntable","model":"m"},{"kind":"turntable","model":"m"}]"#);
    assert!(codes(&s).contains(&"E_BSCENE_VALUE"));
}

#[test]
fn errors_say_where_and_how_to_fix() {
    let s = spec(r#","camera":{"lens_mm":2}"#);
    let p = &validate(&s, 90, 30)[0];
    assert!(p.message.starts_with("/camera/lens_mm"), "{}", p.message);
    assert!(p.fix.contains("4"), "{}", p.fix);
    let s = spec(r#","lighting":{"target":"ghost"}"#);
    assert!(validate(&s, 90, 30)[0].fix.contains("m"), "lists the known ids");
}

#[test]
fn eases_are_pinned_at_the_ends_and_monotonic() {
    for e in EASES {
        assert!(ease(e, 0.0).abs() < 1e-12 && (ease(e, 1.0) - 1.0).abs() < 1e-12, "{e}");
        if *e != "back_out" {
            let mut last = -1.0;
            for i in 0..=100 {
                let y = ease(e, i as f64 / 100.0);
                assert!(y >= last - 1e-12, "{e} at {i}");
                last = y;
            }
        }
    }
    assert!(ease("back_out", 0.8) > 1.0, "back_out overshoots");
    assert_eq!(ease("ease_in_out", 0.5), 0.5);
}

#[test]
fn turntable_loops_seamlessly_and_curves_are_deterministic() {
    let s = spec(r#","animations":[{"kind":"turntable","model":"m"}]"#);
    let a = plan(&s, 90, 30);
    let b = plan(&s, 90, 30);
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
    let ang = a["curves"]["animations"][0]["angle_deg"].as_array().unwrap();
    assert_eq!(ang.len(), 90);
    assert_eq!(ang[0], json!(0.0));
    // frame n would be 360 deg = frame 0: one step is 4 degrees, the last frame is 356
    assert_eq!(ang[1], json!(4.0));
    assert_eq!(ang[89], json!(356.0));
}

#[test]
fn keyframes_interpolate_per_channel_and_hold_outside() {
    let s = spec(
        r#","animations":[{"kind":"keyframes","model":"m","keys":[
        {"t_s":0,"position":[0,0,0],"scale":1},{"t_s":1,"position":[3,0,0]},{"t_s":2,"scale":3}]}]"#,
    );
    assert!(validate(&s, 90, 30).is_empty());
    let a = plan(&s, 90, 30);
    let pos = &a["curves"]["animations"][0]["position"];
    assert_eq!(pos[0], json!([0.0, 0.0, 0.0]));
    assert_eq!(pos[15], json!([1.5, 0.0, 0.0]));
    assert_eq!(pos[30], json!([3.0, 0.0, 0.0]));
    assert_eq!(pos[89], json!([3.0, 0.0, 0.0]), "held after the last key that sets the channel");
    let sc = &a["curves"]["animations"][0]["scale"];
    assert_eq!(sc[0], json!([1.0]));
    assert_eq!(sc[60], json!([3.0]));
    assert!(a["curves"]["animations"][0]["rotation_deg"].is_null());
}

#[test]
fn camera_paths_get_eased_progress_and_point_splines() {
    let s = spec(r#","camera":{"path":{"kind":"orbit","ease":"ease_in_out","t0_s":1,"t1_s":2}}"#);
    let u = plan(&s, 90, 30)["curves"]["camera"]["u"].clone();
    assert_eq!(u[0], json!(0.0));
    assert_eq!(u[30], json!(0.0));
    assert_eq!(u[45], json!(0.5));
    assert_eq!(u[60], json!(1.0));
    assert_eq!(u[89], json!(1.0));
    let s = spec(r#","camera":{"path":{"kind":"points","interpolation":"linear","t1_s":3,"points":[[0,-4,1],[4,-4,1],[4,0,1]]}}"#);
    let p = plan(&s, 91, 30)["curves"]["camera"]["positions"].clone();
    assert_eq!(p[0], json!([0.0, -4.0, 1.0]));
    assert_eq!(p[45], json!([4.0, -4.0, 1.0]));
    assert_eq!(p[90], json!([4.0, 0.0, 1.0]));
    let s = spec(r#","camera":{"path":{"kind":"points","t1_s":3,"points":[[0,-4,1],[4,-4,1],[4,0,1],[0,2,1]]}}"#);
    let p = plan(&s, 91, 30)["curves"]["camera"]["positions"].clone();
    assert_eq!(p[0], json!([0.0, -4.0, 1.0]));
    assert_eq!(p[90], json!([0.0, 2.0, 1.0]), "a Catmull-Rom spline passes through its end points");
}

#[test]
fn presets_and_rigs_are_expanded_into_the_plan() {
    let s = spec_full(
        r##""models":[{"id":"m","src":"assets/m.glb","materials":{"*":{"preset":"gold","roughness":0.5}}}],
        "lighting":{"rig":"rim","intensity":2,"color":"#808080"},"ground":{"preset":"matte_white"}"##,
    );
    let p = plan(&s, 30, 30);
    let g = &p["expanded"]["materials"]["m"]["*"];
    assert_eq!(g["base_color"], json!("#ffc65c"));
    assert_eq!(g["metallic"], json!(1.0));
    assert_eq!(g["roughness"], json!(0.5), "an explicit field wins over the preset");
    let rig = p["expanded"]["rig_lights"].as_array().unwrap();
    assert_eq!(rig.len(), 3);
    assert_eq!(rig[0]["energy"], json!(800.0));
    assert_eq!(rig[0]["color"], json!("#677080"));
    assert_eq!(p["expanded"]["ground"]["material"]["base_color"], json!("#e8e8e6"));
    assert_eq!(p["expanded"]["world"]["kind"], json!("color"));
    let h = plan(&spec(r#","lighting":{"rig":"hdri"}"#), 30, 30);
    assert_eq!(h["expanded"]["world"]["kind"], json!("sky"));
    assert!(h["expanded"]["world"]["sun"].is_object());
    assert!(h["expanded"]["rig_lights"].as_array().unwrap().is_empty());
}

#[test]
fn every_preset_name_is_unique_and_listed() {
    let names = preset_names();
    assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len());
    for n in names {
        assert!(is_hex(PRESETS.iter().find(|p| p.0 == n).unwrap().1));
    }
    for r in RIGS.iter().filter(|r| !["hdri", "none"].contains(r)) {
        assert!(!rig_lights(r).is_empty(), "{r}");
    }
}

#[test]
fn effective_source_takes_the_specs_render_block() {
    let r: RenderSource = serde_json::from_str(r#"{"id":"h","kind":"blender","scene":"blender/h.blender.json","frames":30}"#).unwrap();
    let s = spec(r#","render":{"engine":"cycles","samples":24,"device":"cpu","view":"agx","transparent":true}"#);
    let e = effective(&r, &s);
    assert_eq!((e.engine.as_str(), e.samples, e.view.as_str(), e.transparent), ("cycles", Some(24), "agx", true));
    assert_eq!(effective(&r, &spec("")).samples, Some(32));
}
