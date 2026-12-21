use super::*;

// -------------------------------------------------------------------------------------------- loading a spec

#[derive(Debug, Clone)]
pub struct ModelFile {
    pub id: String,
    pub rel: String,
    pub abs: PathBuf,
    pub blake3: String,
}

/// A validated spec with its plan, hashes and the host-verified model files.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub spec: Spec,
    pub spec_hash: String,
    pub plan: Value,
    pub plan_hash: String,
    pub models: Vec<ModelFile>,
    pub warnings: Vec<Problem>,
}

/// The render source with the spec's settings applied: for a declarative scene the spec's `render` block owns engine,
/// samples, device, transparency and view (the same keys of the `renders` entry are ignored, see W_BSCENE_IGNORED).
pub fn effective(r: &RenderSource, s: &Spec) -> RenderSource {
    let mut e = r.clone();
    e.engine = s.render.engine.clone();
    e.device = s.render.device.clone();
    e.transparent = s.render.transparent;
    e.view = s.render.view.clone();
    e.samples = s.render.samples.or(Some(if s.render.engine == "cycles" { 64 } else { 32 }));
    e.camera = None;
    e.trust = "sandboxed".into();
    e
}

/// Is `rel` a plain relative path with no way out of the project?
pub(super) fn plain_rel(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.starts_with('/')
        && !rel.contains('\\')
        && !rel.contains('\0')
        && rel.split('/').all(|c| !c.is_empty() && !c.starts_with('.'))
}

/// The one rule that maps a Blender material name to the glTF name it came from: Blender appends `.NNN` when it has to
/// make a duplicate name unique (the same GLB imported twice). The driver applies the same rule
/// (`base_name` in blender_driver.py; a test keeps the two equal) and `check` refuses glTF names that already end in
/// `.NNN`, so the two sides can never disagree.
pub fn base_name(n: &str) -> &str {
    let c: Vec<(usize, char)> = n.char_indices().collect();
    if c.len() > 4 && c[c.len() - 4].1 == '.' && c[c.len() - 3..].iter().all(|(_, ch)| ch.is_ascii_digit()) {
        &n[..c[c.len() - 4].0]
    } else {
        n
    }
}

/// The JSON of a .glb (first chunk) or .gltf, without reading the binary part; bounded.
pub(super) fn glb_json(path: &Path, len: u64) -> Result<Value> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    if path.extension().is_some_and(|e| e == "gltf") {
        if len > MAX_GLTF_JSON_BYTES {
            bail!("the glTF JSON is {len} bytes (limit {MAX_GLTF_JSON_BYTES})");
        }
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        return Ok(serde_json::from_slice(&b)?);
    }
    let mut h = [0u8; 20];
    f.read_exact(&mut h).map_err(|_| anyhow::anyhow!("too short for a GLB"))?;
    if &h[0..4] != b"glTF" || u32::from_le_bytes(h[4..8].try_into()?) != 2 {
        bail!("not a GLB version 2");
    }
    let (total, clen) = (u32::from_le_bytes(h[8..12].try_into()?) as u64, u32::from_le_bytes(h[12..16].try_into()?) as u64);
    if &h[16..20] != b"JSON" || total > len || 20 + clen > total {
        bail!("the first GLB chunk is not a JSON chunk inside the file");
    }
    if clen > MAX_GLTF_JSON_BYTES {
        bail!("the GLB JSON chunk is {clen} bytes (limit {MAX_GLTF_JSON_BYTES})");
    }
    let mut b = vec![0u8; clen as usize];
    f.read_exact(&mut b)?;
    Ok(serde_json::from_slice(&b)?)
}

pub(super) fn hash_stream(path: &Path) -> std::io::Result<String> {
    let mut h = blake3::Hasher::new();
    h.update_reader(std::fs::File::open(path)?)?;
    Ok(h.finalize().to_hex().to_string())
}

/// Names of the materials some primitive actually uses (an unused one is not imported by Blender), in file order.
pub(super) fn used_material_names(json: &Value) -> Vec<String> {
    let mats = json["materials"].as_array().cloned().unwrap_or_default();
    let used: BTreeSet<usize> = json["meshes"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|m| m["primitives"].as_array().into_iter().flatten())
        .filter_map(|p| p["material"].as_u64().map(|i| i as usize))
        .collect();
    let mut out = Vec::new();
    for (i, m) in mats.iter().enumerate() {
        if let Some(n) = m["name"].as_str()
            && used.contains(&i)
            && !out.iter().any(|o| o == n)
        {
            out.push(n.to_string());
        }
    }
    out
}

pub(super) fn hash_bytes(b: &[u8]) -> String {
    blake3::hash(b).to_hex().to_string()
}

/// Read, parse, validate and expand the spec of render `r` and verify its models. All problems are returned (a
/// parse error stops at that one).
pub fn load(p: &Project, dir: &Path, r: &RenderSource) -> std::result::Result<Resolved, Vec<Problem>> {
    let at = format!("render '{}'", r.id);
    let path = dir.join(&r.scene);
    let meta = std::fs::symlink_metadata(&path).map_err(|e| {
        vec![prob("E_BSCENE_READ", &at, format!("cannot read {}: {e}", r.scene), "create the file and declare it in \"assets\"")]
    })?;
    if !meta.is_file() || meta.len() > MAX_SPEC_BYTES {
        return Err(vec![prob(
            "E_BSCENE_READ",
            &at,
            format!("{} is not a regular file under {MAX_SPEC_BYTES} bytes", r.scene),
            "a scene spec is one small JSON file (symlinks are refused)",
        )]);
    }
    let text = std::fs::read_to_string(&path)
        .map_err(|e| vec![prob("E_BSCENE_READ", &at, format!("{}: {e}", r.scene), "the file must be UTF-8 JSON")])?;
    let raw: Value = serde_json::from_str(&text).map_err(|e| {
        vec![prob(
            "E_BSCENE_PARSE",
            &at,
            format!("{} is not valid JSON: {e}", r.scene),
            "fix the JSON syntax (no comments, no trailing commas)",
        )]
    })?;
    match raw.get("schema").and_then(Value::as_str) {
        Some(SCHEMA) => {}
        other => {
            return Err(vec![prob(
                "E_BSCENE_VERSION",
                &at,
                format!("schema is {:?}", other),
                format!("start the file with \"schema\": \"{SCHEMA}\""),
            )]);
        }
    }
    let spec: Spec = serde_json::from_value(raw)
        .map_err(|e| vec![prob("E_BSCENE_PARSE", &at, format!("{}: {e}", r.scene), "fix the field named in the message")])?;
    let mut problems = validate(&spec, r.frames, p.fps_int());
    let mut warnings = Vec::new();
    // models: declared, plain, inside the project, a real file, GLB or self-contained glTF
    let proj = dir.canonicalize().ok();
    let mut models = Vec::new();
    let mut total_bytes = 0u64;
    let mut mesh_counts: BTreeMap<String, u64> = BTreeMap::new();
    for (i, m) in spec.models.iter().enumerate() {
        let mat = format!("/models/{i}/src");
        let mut bad = |why: String, fix: String| problems.push(prob("E_BSCENE_MODEL", &mat, why, fix));
        if !plain_rel(&m.src) {
            bad(
                format!("{:?} is not a plain project-relative path", m.src),
                "use a path like assets/model.glb (no .., no absolute path)".into(),
            );
            continue;
        }
        if !(m.src.ends_with(".glb") || m.src.ends_with(".gltf")) {
            bad(format!("{:?} is not a .glb or .gltf", m.src), "export the model as GLB".into());
            continue;
        }
        if !p.assets.iter().any(|a| a == &m.src) {
            bad(format!("{} is not declared in \"assets\"", m.src), format!("add \"{}\" to \"assets\" in mosio.json", m.src));
            continue;
        }
        let abs = dir.join(&m.src);
        let Ok(sm) = std::fs::symlink_metadata(&abs) else {
            bad(
                format!("{} does not exist", m.src),
                "put the GLB in the project (scripts/gen-3d-assets.sh creates the speaker fixture)".into(),
            );
            continue;
        };
        let canon = abs.canonicalize().ok();
        if sm.file_type().is_symlink() || !sm.is_file() || canon.as_ref().zip(proj.as_ref()).is_none_or(|(c, pr)| !c.starts_with(pr)) {
            bad(format!("{} is a link or leaves the project", m.src), "copy the real file into the project".into());
            continue;
        }
        if sm.len() > MAX_GLB_BYTES {
            bad(format!("{} is {} bytes (limit {MAX_GLB_BYTES})", m.src, sm.len()), "decimate or compress the model".into());
            continue;
        }
        total_bytes += sm.len();
        let json = match glb_json(&abs, sm.len()) {
            Ok(x) => x,
            Err(e) => {
                bad(format!("{} is not a valid glTF: {e:#}", m.src), "re-export the model".into());
                continue;
            }
        };
        if !crate::gltf::external_uris(&json).is_empty() {
            bad(format!("{} references external files", m.src), "embed them: use a .glb".into());
            continue;
        }
        let meshes = json["nodes"].as_array().map_or(0, |n| n.iter().filter(|x| x.get("mesh").is_some()).count());
        if meshes > MAX_MESHES {
            problems.push(prob(
                "E_BSCENE_LIMIT",
                &format!("/models/{i}/src"),
                format!("{} has {meshes} mesh nodes (limit {MAX_MESHES})", m.src),
                "merge or decimate the model",
            ));
        }
        mesh_counts.insert(m.id.clone(), meshes as u64);
        let names = used_material_names(&json);
        for n in json["materials"].as_array().into_iter().flatten().filter_map(|x| x["name"].as_str()) {
            if base_name(n) != n {
                problems.push(prob(
                    "E_BSCENE_MATERIAL",
                    &format!("/models/{i}/src"),
                    format!("{} has a material named {n:?}, which ends in Blender's duplicate suffix .NNN", m.src),
                    "rename the material in the model; names ending in .001 style suffixes cannot be matched reliably",
                ));
            }
        }
        for k in m.materials.keys().filter(|k| k.as_str() != "*") {
            if !names.iter().any(|n| n == k) {
                problems.push(prob(
                    "E_BSCENE_MATERIAL",
                    &format!("/models/{i}/materials/{k}"),
                    format!("{} has no used material named {k:?}", m.src),
                    format!(
                        "use one of: {} (or \"*\" for all)",
                        if names.is_empty() { "(the file uses none)".into() } else { names.join(", ") }
                    ),
                ));
            }
        }
        let Ok(blake3) = hash_stream(&abs) else {
            problems.push(prob(
                "E_BSCENE_MODEL",
                &format!("/models/{i}/src"),
                format!("cannot read {}", m.src),
                "check the file permissions",
            ));
            continue;
        };
        models.push(ModelFile { id: m.id.clone(), rel: m.src.clone(), abs: canon.unwrap_or(abs), blake3 });
    }
    if total_bytes > MAX_TOTAL_GLB_BYTES {
        problems.push(prob(
            "E_BSCENE_LIMIT",
            "/models",
            format!("the models add up to {total_bytes} bytes (limit {MAX_TOTAL_GLB_BYTES})"),
            "decimate or compress the models",
        ));
    }
    // resolution and total work, before Blender starts
    let (w, h) = (r.width.unwrap_or(p.width), r.height.unwrap_or(p.height));
    let samples = spec.render.samples.unwrap_or(if spec.render.engine == "cycles" { 64 } else { 32 });
    if w > MAX_DIM || h > MAX_DIM || (w as u64) * (h as u64) > MAX_PIXELS {
        problems.push(prob(
            "E_BSCENE_LIMIT",
            &at,
            format!("{w}x{h} exceeds {MAX_DIM} per side or {MAX_PIXELS} pixels"),
            "lower width/height of the render source or the project",
        ));
    } else if (r.frames as u128) * (w as u128) * (h as u128) * (samples as u128) > MAX_WORK {
        problems.push(prob(
            "E_BSCENE_LIMIT",
            &at,
            format!("{} frames x {w}x{h} x {samples} samples is more than the work limit ({MAX_WORK})", r.frames),
            "lower the frames, the size or the samples",
        ));
    }
    for (i, a) in spec.animations.iter().enumerate().filter(|(_, a)| a.kind == "exploded") {
        let parts = mesh_counts.get(&a.model).copied().unwrap_or(0);
        if parts * r.frames as u64 > MAX_EXPLODE_WORK {
            problems.push(prob(
                "E_BSCENE_LIMIT",
                &format!("/animations/{i}"),
                format!("{parts} mesh parts x {} frames is more than {MAX_EXPLODE_WORK} keyframes", r.frames),
                "explode a model with fewer parts, or render fewer frames",
            ));
        }
    }
    // the renders entry's own engine settings are ignored for a declarative scene: say so instead of doing it silently
    let ignored: Vec<String> = [
        (r.engine != spec.render.engine).then(|| format!("engine {:?}", r.engine)),
        (r.device != spec.render.device).then(|| format!("device {:?}", r.device)),
        (r.samples.is_some() && r.samples != spec.render.samples).then(|| format!("samples {}", r.samples.unwrap_or(0))),
        (r.transparent && !spec.render.transparent).then(|| "transparent".to_string()),
        (r.view != spec.render.view).then(|| format!("view {:?}", r.view)),
        r.camera.as_ref().map(|c| format!("camera {c:?}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !ignored.is_empty() {
        warnings.push(Problem {
            code: "W_BSCENE_IGNORED",
            message: format!(
                "{at}: the renders entry sets {}, which a declarative scene ignores (its \"render\" block decides)",
                ignored.join(", ")
            ),
            fix: format!("set these in {}'s \"render\" block and drop them from the renders entry", r.scene),
        });
    }
    if spec.render.denoise.is_some() && spec.render.engine == "eevee" {
        warnings.push(Problem {
            code: "W_BSCENE_IGNORED",
            message: format!("{at}: /render/denoise only applies to Cycles"),
            fix: "remove denoise or use engine cycles".into(),
        });
    }
    if r.trust == "trusted" {
        warnings.push(Problem {
            code: "W_BSCENE_IGNORED",
            message: format!("{at}: \"trust\": \"trusted\" has no effect, a declarative scene always runs sandboxed"),
            fix: "remove \"trust\"".into(),
        });
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    // what cannot change a pixel does not change the key: the description, and an explicit default denoise
    let mut spec = spec;
    spec.description = None;
    spec.render.denoise = if spec.render.engine == "cycles" { Some(spec.render.denoise.unwrap_or(true)) } else { None };
    let canonical = serde_json::to_string(&spec).map_err(|e| vec![prob("E_BSCENE_PARSE", &at, e, "internal")])?;
    let plan = plan(&spec, r.frames, p.fps_int());
    let plan_text = serde_json::to_string(&plan).unwrap_or_default();
    if plan_text.len() > MAX_PLAN_BYTES {
        return Err(vec![prob(
            "E_BSCENE_LIMIT",
            &at,
            format!("the expanded plan is {} bytes (limit {MAX_PLAN_BYTES})", plan_text.len()),
            "use fewer animations or frames",
        )]);
    }
    Ok(Resolved { spec_hash: hash_bytes(canonical.as_bytes()), spec, plan, plan_hash: hash_bytes(plan_text.as_bytes()), models, warnings })
}

/// `load` for the render path: the first problem becomes a typed error.
pub fn resolve(p: &Project, dir: &Path, r: &RenderSource) -> Result<Resolved> {
    load(p, dir, r).or_else(|e| {
        let first = &e[0];
        bail!(
            "{}: {} (fix: {}){}",
            first.code,
            first.message,
            first.fix,
            if e.len() > 1 { format!(" [+{} more; run mosio check]", e.len() - 1) } else { String::new() }
        )
    })
}

/// `mosio check`: errors and warnings of every declarative scene of the project.
pub fn check_issues(p: &Project, dir: &Path) -> (Vec<Issue>, Vec<Issue>) {
    let (mut errors, mut warnings) = (vec![], vec![]);
    for r in p.renders.iter().filter(|r| r.kind == "blender" && is_spec_scene(&r.scene)) {
        match load(p, dir, r) {
            Ok(res) => warnings.extend(res.warnings.iter().map(|w| w.issue(&r.scene))),
            Err(ps) => errors.extend(ps.iter().map(|x| x.issue(&r.scene))),
        }
    }
    (errors, warnings)
}
