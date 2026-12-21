use super::*;

fn project_dir(spec_text: &str, extra_assets: &str) -> (tempfile::TempDir, Project) {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("blender")).unwrap();
    std::fs::create_dir_all(d.path().join("assets")).unwrap();
    std::fs::write(d.path().join("blender/h.blender.json"), spec_text).unwrap();
    let mut glb =
        serde_json::to_vec(&json!({"asset":{"version":"2.0"},"materials":[{"name":"body"},{"name":"glass"}],"meshes":[{"primitives":[{"material":0},{"material":1}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}))
            .unwrap();
    while !glb.len().is_multiple_of(4) {
        glb.push(b' ');
    }
    let mut f = b"glTF".to_vec();
    f.extend(2u32.to_le_bytes());
    f.extend((20 + glb.len() as u32).to_le_bytes());
    f.extend((glb.len() as u32).to_le_bytes());
    f.extend(b"JSON");
    f.extend(&glb);
    std::fs::write(d.path().join("assets/m.glb"), f).unwrap();
    let p: Project = serde_json::from_str(&format!(
        r#"{{"mosio":1,"name":"t","width":640,"height":360,"fps":30,"assets":["blender/h.blender.json","assets/m.glb"{extra_assets}],
           "scenes":[{{"id":"a","src":"scenes/a.html","frames":30}}],
           "renders":[{{"id":"h","kind":"blender","scene":"blender/h.blender.json","frames":30}}]}}"#
    ))
    .unwrap();
    (d, p)
}

#[test]
fn load_resolves_models_and_hashes_the_canonical_spec() {
    let (d, p) = project_dir(
        &format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/m.glb","materials":{{"body":{{"preset":"steel"}}}}}}]}}"#),
        "",
    );
    let a = load(&p, d.path(), &p.renders[0]).unwrap();
    assert_eq!(a.models.len(), 1);
    assert_eq!(a.models[0].rel, "assets/m.glb");
    // whitespace and key order do not change the spec hash; a value does
    std::fs::write(
        d.path().join("blender/h.blender.json"),
        format!("{{ \"models\": [ {{\"materials\": {{\"body\": {{\"preset\": \"steel\"}}}}, \"src\": \"assets/m.glb\", \"id\": \"m\"}} ],\n \"schema\": \"{SCHEMA}\" }}"),
    )
    .unwrap();
    let b = load(&p, d.path(), &p.renders[0]).unwrap();
    assert_eq!(a.spec_hash, b.spec_hash);
    assert_eq!(a.plan_hash, b.plan_hash);
    std::fs::write(
        d.path().join("blender/h.blender.json"),
        format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/m.glb","materials":{{"body":{{"preset":"gold"}}}}}}]}}"#),
    )
    .unwrap();
    let c = load(&p, d.path(), &p.renders[0]).unwrap();
    assert_ne!(a.spec_hash, c.spec_hash);
    assert_ne!(a.plan_hash, c.plan_hash);
}

#[test]
fn model_references_cannot_leave_the_project_or_name_missing_things() {
    let case = |src: &str, extra_assets: &str, materials: &str| {
        let (d, p) = project_dir(&format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"{src}"{materials}}}]}}"#), extra_assets);
        load(&p, d.path(), &p.renders[0]).err().map(|e| e.iter().map(|x| x.code).collect::<Vec<_>>())
    };
    assert_eq!(case("assets/m.glb", "", ""), None);
    for bad in ["../x.glb", "/etc/passwd.glb", "assets/../../x.glb", "a\\b.glb", "assets//m.glb", ""] {
        assert_eq!(case(bad, "", ""), Some(vec!["E_BSCENE_MODEL"]), "{bad}");
    }
    assert_eq!(case("assets/m.obj", ",\"assets/m.obj\"", ""), Some(vec!["E_BSCENE_MODEL"]));
    assert_eq!(case("assets/other.glb", "", ""), Some(vec!["E_BSCENE_MODEL"]), "undeclared");
    assert_eq!(case("assets/gone.glb", ",\"assets/gone.glb\"", ""), Some(vec!["E_BSCENE_MODEL"]), "missing");
    assert_eq!(case("assets/m.glb", "", r#","materials":{"nosuch":{"preset":"gold"}}"#), Some(vec!["E_BSCENE_MATERIAL"]));
    assert_eq!(case("assets/m.glb", "", r#","materials":{"glass":{"preset":"glass"},"*":{"roughness":0.2}}"#), None);
}

#[cfg(unix)] // plants a symlink, FIFO or Unix mode
#[test]
fn a_symlinked_model_is_refused() {
    let (d, p) =
        project_dir(&format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/link.glb"}}]}}"#), ",\"assets/link.glb\"");
    std::os::unix::fs::symlink(d.path().join("assets/m.glb"), d.path().join("assets/link.glb")).unwrap();
    let e = load(&p, d.path(), &p.renders[0]).err().unwrap();
    assert_eq!(e[0].code, "E_BSCENE_MODEL");
}

#[test]
fn parse_failures_are_typed_and_scripts_have_no_place() {
    for (text, code) in [
        ("{not json", "E_BSCENE_PARSE"),
        (r#"{"models":[]}"#, "E_BSCENE_VERSION"),
        (r#"{"schema":"mosio.blender-scene/9"}"#, "E_BSCENE_VERSION"),
        (&format!(r#"{{"schema":"{SCHEMA}","python":"import os; os.system('id')"}}"#), "E_BSCENE_PARSE"),
        (&format!(r#"{{"schema":"{SCHEMA}","lighting":{{"rig":"studio_3point","script":"x"}}}}"#), "E_BSCENE_PARSE"),
        (&format!(r#"{{"schema":"{SCHEMA}","camera":{{"lens_mm":"fifty"}}}}"#), "E_BSCENE_PARSE"),
    ] {
        let (d, p) = project_dir(text, "");
        let e = load(&p, d.path(), &p.renders[0]).err().unwrap_or_else(|| panic!("{text}"));
        assert_eq!(e[0].code, code, "{text}");
        assert!(!e[0].fix.is_empty());
    }
}

#[test]
fn ignored_render_entry_settings_and_denoise_on_eevee_warn() {
    let (d, mut p) = project_dir(&format!(r#"{{"schema":"{SCHEMA}","models":[],"render":{{"denoise":false}}}}"#), "");
    p.renders[0].engine = "cycles".into();
    p.renders[0].trust = "trusted".into();
    let a = load(&p, d.path(), &p.renders[0]).unwrap();
    assert_eq!(a.warnings.len(), 3, "{:?}", a.warnings);
    assert!(a.warnings.iter().all(|w| w.code == "W_BSCENE_IGNORED"));
}

#[test]
fn job_key_includes_the_spec_and_the_effective_engine() {
    use crate::blender::{BlenderInfo, Quality, job};
    let body = |extra: &str| format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/m.glb"}}]{extra}}}"#);
    let (d, p) = project_dir(&body(""), "");
    let info = BlenderInfo { path: PathBuf::from("/nonexistent/blender"), version: "5.2.5".into(), source: "test".into(), pinned: None };
    let key = |p: &Project| job(p, d.path(), &p.renders[0], &info, Quality::Final).unwrap();
    let a = key(&p);
    assert_eq!(a.settings["engine"], json!("eevee"));
    assert_eq!(a.source.samples, Some(32));
    assert!(a.spec.is_some() && a.inputs.contains_key("assets/m.glb") && a.settings["scene_spec"]["blake3"].is_string());
    assert_eq!(key(&p).key, a.key, "same spec, same key");
    for (extra, what) in [
        (r#","render":{"engine":"cycles","samples":8}"#, "engine"),
        (r#","lighting":{"rig":"softbox"}"#, "lighting"),
        (r#","camera":{"lens_mm":35}"#, "camera"),
        (r#","animations":[{"kind":"turntable","model":"m"}]"#, "animation"),
        (r#","render":{"motion_blur":{"enabled":true}}"#, "motion blur"),
    ] {
        std::fs::write(d.path().join("blender/h.blender.json"), body(extra)).unwrap();
        let b = key(&p);
        assert_ne!(b.key, a.key, "{what} must change the cache key");
    }
    std::fs::write(d.path().join("blender/h.blender.json"), body(r#","render":{"engine":"cycles"}"#)).unwrap();
    assert_eq!(key(&p).settings["engine"], json!("cycles"), "the spec's engine wins over the renders entry");
    // an invalid spec is a typed error at job time, before Blender starts
    std::fs::write(d.path().join("blender/h.blender.json"), body(r#","camera":{"lens_mm":1}"#)).unwrap();
    let e = job(&p, d.path(), &p.renders[0], &info, Quality::Final).unwrap_err().to_string();
    assert!(e.starts_with("E_BSCENE_VALUE"), "{e}");
}

#[test]
fn material_name_rule_is_shared_with_the_driver() {
    for (n, want) in [
        ("steel", "steel"),
        ("steel.001", "steel"),
        ("a.b", "a.b"),
        ("x.12", "x.12"),
        ("x.1234", "x.1234"),
        (".001", ".001"),
        ("é.007", "é"),
        ("m.0a1", "m.0a1"),
    ] {
        assert_eq!(base_name(n), want, "{n}");
    }
    // the driver carries the identical rule (and matches by exact name first)
    assert!(
        crate::blender::DRIVER_PY
            .contains(r#"return n[:-4] if len(n) > 4 and n[-4] == "." and n[-3:].isascii() and n[-3:].isdigit() else n"#)
    );
    assert!(crate::blender::DRIVER_PY.contains("mt.name == key or base_name(mt.name) == key"));
}

#[test]
fn frame_range_is_reasserted_after_the_last_model_import() {
    let d = crate::blender::DRIVER_PY;
    let import = d.find("build_model(sc, m, plan, files, info)").unwrap();
    let last_range = d.rfind("sc.frame_start = 1").unwrap();
    let emit = d.find("emit(\"scene\"").unwrap();
    assert!(import < last_range && last_range < emit, "frame_start must be set again after every import");
    assert!(d[last_range..emit].contains("sc.frame_end = frames"));
}

fn glb_with(json: Value) -> Vec<u8> {
    let mut j = serde_json::to_vec(&json).unwrap();
    while !j.len().is_multiple_of(4) {
        j.push(b' ');
    }
    let mut f = b"glTF".to_vec();
    f.extend(2u32.to_le_bytes());
    f.extend((20 + j.len() as u32).to_le_bytes());
    f.extend((j.len() as u32).to_le_bytes());
    f.extend(b"JSON");
    f.extend(&j);
    f
}

fn load_with_glb(json: Value, body: &str) -> std::result::Result<Resolved, Vec<Problem>> {
    let (d, p) = project_dir(body, "");
    std::fs::write(d.path().join("assets/m.glb"), glb_with(json)).unwrap();
    load(&p, d.path(), &p.renders[0])
}

#[test]
fn only_used_materials_without_a_blender_suffix_can_be_overridden() {
    let body = |k: &str| {
        format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/m.glb","materials":{{"{k}":{{"preset":"gold"}}}}}}]}}"#)
    };
    let glb = json!({"asset":{"version":"2.0"},"materials":[{"name":"used"},{"name":"unused"},{"name":"Steel.001"}],
                    "meshes":[{"primitives":[{"material":0},{"material":2}]}],"nodes":[{"mesh":0}]});
    assert!(load_with_glb(glb, &body("used")).is_err_and(|e| e.iter().all(|p| p.code == "E_BSCENE_MATERIAL")), "Steel.001 in the file");
    let ok = json!({"asset":{"version":"2.0"},"materials":[{"name":"used"},{"name":"unused"}],"meshes":[{"primitives":[{"material":0}]}],"nodes":[{"mesh":0}]});
    assert!(load_with_glb(ok.clone(), &body("used")).is_ok());
    let e = load_with_glb(ok, &body("unused")).err().unwrap();
    assert_eq!(e[0].code, "E_BSCENE_MATERIAL");
    assert!(e[0].message.contains("no used material"), "{}", e[0].message);
}

#[test]
fn resolution_work_models_and_parts_are_bounded_before_blender_starts() {
    let body =
        format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":"assets/m.glb"}}],"animations":[{{"kind":"exploded","model":"m"}}]}}"#);
    let many = |n: usize| json!({"asset":{"version":"2.0"},"nodes":(0..n).map(|_| json!({"mesh":0})).collect::<Vec<_>>()});
    assert!(load_with_glb(many(10), &body).is_ok());
    let e = load_with_glb(many(MAX_MESHES + 1), &body).err().unwrap();
    assert!(e.iter().any(|p| p.code == "E_BSCENE_LIMIT" && p.message.contains("mesh nodes")));
    // exploded parts x frames: 30 frames in the helper project, so 2001 parts is over the mesh cap, 60k frames over the work cap
    let (d, mut p) = project_dir(&body, "");
    std::fs::write(d.path().join("assets/m.glb"), glb_with(many(100))).unwrap();
    p.renders[0].frames = 30_000;
    let e = load(&p, d.path(), &p.renders[0]).err().unwrap();
    assert!(e.iter().any(|x| x.message.contains("keyframes")), "{e:?}");
    let (d, mut p) = project_dir(&body, "");
    std::fs::write(d.path().join("assets/m.glb"), glb_with(many(1))).unwrap();
    p.renders[0].width = Some(8194);
    assert!(load(&p, d.path(), &p.renders[0]).err().unwrap().iter().any(|x| x.code == "E_BSCENE_LIMIT" && x.message.contains("8194")));
    p.renders[0].width = Some(8192);
    p.renders[0].height = Some(8192);
    assert!(load(&p, d.path(), &p.renders[0]).err().unwrap().iter().any(|x| x.message.contains("pixels")));
    p.renders[0].width = Some(3840);
    p.renders[0].height = Some(2160);
    p.renders[0].frames = 30;
    assert!(load(&p, d.path(), &p.renders[0]).is_ok());
    p.renders[0].frames = 20_000; // 20000 x 8.3 MP x 32 samples
    assert!(load(&p, d.path(), &p.renders[0]).err().unwrap().iter().any(|x| x.message.contains("work limit")));
    // a model over the size cap is refused from its metadata, without being read
    let (d, p) = project_dir(&body, "");
    std::fs::File::create(d.path().join("assets/m.glb")).unwrap().set_len(MAX_GLB_BYTES + 1).unwrap();
    let e = load(&p, d.path(), &p.renders[0]).err().unwrap();
    assert!(e.iter().any(|x| x.code == "E_BSCENE_MODEL" && x.message.contains("bytes")));
}

#[test]
fn hidden_directories_and_equal_camera_targets_are_refused() {
    let (d, p) = project_dir(&format!(r#"{{"schema":"{SCHEMA}","models":[{{"id":"m","src":".mosio/m.glb"}}]}}"#), ",\".mosio/m.glb\"");
    let e = load(&p, d.path(), &p.renders[0]).err().unwrap();
    assert_eq!(e[0].code, "E_BSCENE_MODEL");
    assert!(codes(&spec(r#","camera":{"position":[0,-3,1],"look_at":[0,-3,1]}"#)).contains(&"E_BSCENE_VALUE"));
}

#[test]
fn description_and_default_denoise_do_not_change_the_hash() {
    let hash = |extra: &str, desc: &str| {
        let (d, p) = project_dir(
            &format!(r#"{{"schema":"{SCHEMA}","description":"{desc}","models":[{{"id":"m","src":"assets/m.glb"}}]{extra}}}"#),
            "",
        );
        let r = load(&p, d.path(), &p.renders[0]).unwrap();
        (r.spec_hash, r.plan_hash)
    };
    let base = hash(r#","render":{"engine":"cycles"}"#, "a");
    assert_eq!(base, hash(r#","render":{"engine":"cycles","denoise":true}"#, "b"));
    assert_ne!(base, hash(r#","render":{"engine":"cycles","denoise":false}"#, "a"));
}

#[test]
fn a_trusted_request_is_forced_back_to_sandboxed() {
    let mut r = project_dir(&format!(r#"{{"schema":"{SCHEMA}"}}"#), "").1.renders[0].clone();
    r.trust = "trusted".into();
    assert_eq!(effective(&r, &spec("")).trust, "sandboxed");
}

/// The JSON Schema file lists exactly the fields serde reads: a maximal instance has the same keys at every level.
#[test]
fn json_schema_matches_the_serde_types() {
    let schema: Value = serde_json::from_str(include_str!("../../../../../schemas/mosio.blender-scene-1.schema.json")).unwrap();
    let full = json!({
        "schema": SCHEMA, "description": "d",
        "models": [{"id":"m","src":"a.glb","position":[0,0,0],"rotation_deg":[0,0,0],"scale":1,"fit":{"size":2,"align":"floor"},
                    "materials":{"*":{"preset":"gold","color":"#ffffff","roughness":0.1,"metallic":1,"emission":{"color":"#ffffff","strength":1}}},"visible":true}],
        "ground": {"preset":"matte_dark","color":"#101010","size":10,"z":0},
        "lighting": {"rig":"studio_3point","target":"m","intensity":1,"color":"#ffffff","rotation_deg":0,
                     "lights":[{"kind":"spot","position":[0,0,3],"look_at":[0,0,0],"energy":500,"color":"#ffffff","size_m":1,"spot_deg":40}]},
        "world": {"kind":"sky","color":"#000000","strength":1,"horizon":"#ffffff","zenith":"#0000ff","sun":{"elevation_deg":30,"azimuth_deg":40,"energy":3,"color":"#ffffff"},"visible_to_camera":true},
        "camera": {"lens_mm":50,"sensor_mm":36,"clip":[0.01,100],"position":[0,-3,1],"look_at":"m","dof":{"focus":"m","distance":2,"f_stop":2.8},
                   "path":{"kind":"orbit","ease":"linear","t0_s":0,"t1_s":1,"azimuth_deg":[0,90],"elevation_deg":[10,20],"distance":2,"height":[0,1],
                           "points":[[0,0,0],[1,1,1]],"interpolation":"smooth"}},
        "animations": [{"kind":"turntable","model":"m","ease":"linear","t0_s":0,"t1_s":1,"turns":1,"axis":"z","factor":1,"mode":"radial","from":0,"to":1,
                        "keys":[{"t_s":0,"position":[0,0,0],"rotation_deg":[0,0,0],"scale":1,"ease":"linear"}]}],
        "render": {"engine":"cycles","samples":8,"denoise":true,"device":"cpu","motion_blur":{"enabled":true,"shutter":0.5},"transparent":false,"view":"standard"}
    });
    let spec: Spec = serde_json::from_value(full).unwrap();
    let back = serde_json::to_value(&spec).unwrap();
    fn walk(schema: &Value, root: &Value, v: &Value, at: &str) {
        let schema = match schema.get("$ref").and_then(Value::as_str) {
            Some(r) => &root["$defs"][r.strip_prefix("#/$defs/").unwrap()],
            None => schema,
        };
        if let (Some(props), Some(o)) = (schema.get("properties").and_then(Value::as_object), v.as_object()) {
            let sk: BTreeSet<&String> = props.keys().collect();
            let vk: BTreeSet<&String> = o.keys().collect();
            assert_eq!(sk, vk, "{at}: schema and serde fields differ");
            assert_eq!(schema["additionalProperties"], json!(false), "{at}: must refuse unknown keys");
            for (k, x) in o {
                walk(&props[k], root, x, &format!("{at}/{k}"));
            }
        } else if let (Some(items), Some(a)) = (schema.get("items"), v.as_array()) {
            for (i, x) in a.iter().enumerate() {
                walk(items, root, x, &format!("{at}/{i}"));
            }
        } else if let (Some(ap), Some(o)) = (schema.get("additionalProperties").filter(|a| a.is_object()), v.as_object()) {
            for (k, x) in o {
                walk(ap, root, x, &format!("{at}/{k}"));
            }
        }
    }
    walk(&schema, &schema, &back, "");
    // the enums of the schema are the lists the validator uses
    let en = |p: &Value| p["enum"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect::<Vec<_>>();
    let want = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let d = &schema["$defs"];
    assert_eq!(en(&d["ease"]), want(EASES));
    assert_eq!(en(&d["lighting"]["properties"]["rig"]), want(RIGS));
    assert_eq!(en(&d["preset"]), preset_names().iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(en(&d["camPath"]["properties"]["kind"]), want(PATH_KINDS));
    assert_eq!(en(&d["animation"]["properties"]["kind"]), want(ANIM_KINDS));
    assert_eq!(en(&d["world"]["properties"]["kind"]), want(WORLD_KINDS));
    assert_eq!(schema["properties"]["schema"]["const"], json!(SCHEMA));
}
