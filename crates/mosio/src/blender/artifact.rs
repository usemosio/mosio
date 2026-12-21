//! The render manifest and artifact views, `prepare` and the project environment.

use super::*;

pub(super) fn png_dims(b: &[u8]) -> Result<(u32, u32)> {
    if b.len() < 24 || &b[..8] != b"\x89PNG\r\n\x1a\n" || &b[12..16] != b"IHDR" {
        bail!("E_BLENDER_OUTPUT: not a PNG");
    }
    Ok((u32::from_be_bytes(b[16..20].try_into()?), u32::from_be_bytes(b[20..24].try_into()?)))
}

/// Write `artifact.json` (`mosio.render-artifact/2`) atomically. `input_key` is the job key (staleness);
/// `content_key` stays empty: Mosio seals it (`mosio media artifact --seal`) and re-verifies it on read. Provenance goes
/// into `producer.config` (feeds input_key, never content_key). v2 "partial" means a contiguous prefix from frame 0,
/// so frames rendered out of order (selected-frame preview) are listed only under `extensions.mosio3d`.
pub(super) fn write_manifest(
    info: &BlenderInfo,
    p: &Project,
    r: &RenderSource,
    j: &Job,
    done: &BTreeMap<u32, FrameRec>,
    o: &RunOpts,
    ready: &Value,
) -> Result<Value> {
    let exr = r.output == "exr";
    let prefix: u32 = (0..r.frames).take_while(|f| done.contains_key(f)).count() as u32;
    let complete = prefix == r.frames;
    let file = |f: &FrameRec| json!({ "index": f.index, "pts": f.index, "path": f.file, "blake3": f.blake3, "bytes": f.bytes });
    let files: Vec<Value> = (0..prefix).map(|i| file(&done[&i])).collect();
    let extra: Vec<Value> = done.values().filter(|f| f.index >= prefix).map(file).collect();
    let sidecar = |name: &str| -> Option<Value> {
        let path = j.dir.join(name);
        path.is_file().then(|| json!({ "path": name, "blake3": hash_file(&path).unwrap_or_default() }))
    };
    let mut config = j.settings.clone();
    config["job_key"] = json!(j.key);
    config["driver_blake3"] = json!(blake3::hash(DRIVER_PY.as_bytes()).to_hex().to_string());
    config["gpu_backend"] = ready["gpu_backend"].clone();
    config["sandbox"] = json!(!runs_trusted(r));
    config["host"] = host_identity(info, &r.engine, &r.device);
    let m = json!({
        "schema": ARTIFACT_SCHEMA,
        "artifact_id": r.id,
        "revision_id": o.revision,
        "producer": { "kind": "blender", "version": info.version, "capability": format!("blender-{}", r.engine), "config": config },
        "quality": j.quality,
        "timebase": { "num": 1, "den": p.fps_int() },
        "rate": { "num": p.fps_int(), "den": 1 },
        "frames": { "start": 0, "count": r.frames },
        "width": j.width, "height": j.height,
        "pixel_format": match r.output.as_str() { "png16" => "rgba16", "exr" => "rgba_f16", _ => if r.transparent { "rgba8" } else { "rgb8" } },
        "alpha": if !r.transparent { "opaque" } else if exr { "premultiplied" } else { "straight" },
        "color": {
            "primaries": "bt709", "transfer": if exr { "linear" } else { "srgb" }, "matrix": "rgb", "range": "full",
            "encoding": if exr { "scene_linear" } else { "display" }, "view_transform": r.view, "display": "sRGB",
        },
        "output": { "kind": "image_sequence", "files": files },
        "inputs": j.inputs.iter().map(|(path, h)| json!({ "path": path, "blake3": h, "role": if *path == r.scene { "scene" } else { "input" } })).collect::<Vec<_>>(),
        "input_key": j.key,
        "content_key": "",
        "status": { "state": if complete { "complete" } else { "partial" }, "progress": { "frames_done": prefix, "frames_total": r.frames } },
        "provenance": { "settings": j.settings, "scene_snapshot": sidecar("scene.json"), "glb_proxy": sidecar("proxy.glb"), "live": false },
        "extensions": { "mosio3d": { "frames_out_of_order": extra } },
        "diagnostics": {},
    });
    write_host_file(&j.dir.join("artifact.json"), &serde_json::to_vec_pretty(&m)?)?;
    Ok(m)
}

/// The fields mosio's own commands report from an `artifact.json` (v2).
pub fn artifact_summary(m: &Value) -> Value {
    let files = m["output"]["files"].as_array().map_or(0, Vec::len);
    let extra = m["extensions"]["mosio3d"]["frames_out_of_order"].as_array().map_or(0, Vec::len);
    let c = &m["producer"]["config"];
    json!({
        "complete": m["status"]["state"] == "complete",
        "frames_rendered": files + extra,
        "renderer": { "kind": m["producer"]["kind"], "version": m["producer"]["version"], "engine": c["engine"], "device": c["device"],
                      "gpu_backend": c["gpu_backend"], "samples": c["samples"], "sandbox": c["sandbox"] },
    })
}

/// Read a frame record from an artifact.json (v2): listed files first, then out-of-order preview frames.
pub fn artifact_frame(m: &Value, index: u32) -> Option<Value> {
    m["output"]["files"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(m["extensions"]["mosio3d"]["frames_out_of_order"].as_array().into_iter().flatten())
        .find(|x| x["index"] == index)
        .cloned()
}

/// Status of one render source for `plan` and `render` output.
#[derive(Debug, Clone, Serialize)]
pub struct RenderStatus {
    pub id: String,
    pub key: String,
    pub quality: Quality,
    pub status: String,
    pub frames: u32,
    pub frames_on_disk: usize,
    pub dir: PathBuf,
    pub stats: Option<RunStats>,
}

/// Resolve every render source that a scene uses: compute keys, render what is missing (when `run`), and
/// register artifact directories with the environment (server routes + scene keys).
pub fn prepare(
    p: &Project,
    dir: &Path,
    env: &mut crate::render::Env,
    q: Quality,
    run_missing: bool,
    scenes: Option<&[String]>,
    o: &RunOpts,
) -> Result<Vec<RenderStatus>> {
    if p.renders.is_empty() {
        return Ok(vec![]);
    }
    let deps = crate::compile::all_deps(p, dir)?;
    let used: BTreeSet<String> =
        deps.values().filter(|d| scenes.is_none_or(|s| s.contains(&d.scene))).flat_map(|d| d.renders.iter().cloned()).collect();
    let info = discover(&env.lock)?;
    let mut out = Vec::new();
    for r in p.renders.iter().filter(|r| used.contains(&r.id)) {
        let j = job(p, dir, r, &info, q)?;
        let have = verified_frames(&j, p.fps_int());
        let complete = (0..r.frames).all(|f| have.contains_key(&f));
        let mut st = RenderStatus {
            id: r.id.clone(),
            key: j.key.clone(),
            quality: q,
            status: if complete {
                "hit".into()
            } else if have.is_empty() {
                "miss".into()
            } else {
                "partial".into()
            },
            frames: r.frames,
            frames_on_disk: have.len(),
            dir: j.dir.clone(),
            stats: None,
        };
        if !complete && run_missing {
            // the render source's own timeout wins over the command default
            let ro = RunOpts {
                timeout: r.timeout_s.map_or(o.timeout, Duration::from_secs),
                retries: o.retries,
                threads: o.threads,
                revision: o.revision.clone(),
                progress: o.progress,
            };
            let (_, stats) = run(&info, p, dir, r, &j, None, &ro)?;
            st.stats = Some(stats);
            st.status = format!("rendered ({})", st.status);
            st.frames_on_disk = r.frames as usize;
        } else if complete && !j.dir.join("artifact.json").is_file() {
            write_manifest(&info, p, &j.source, &j, &have, o, &json!({}))?;
        }
        // /_render/<id>/ serves only the host-owned, verified frames/ directory
        env.renders.insert(r.id.clone(), j.dir.join("frames"));
        env.render_keys.insert(r.id.clone(), j.key);
        out.push(st);
    }
    Ok(out)
}

/// The environment for one project: renderer profile, capability check, and every render artifact the scenes
/// show (rendered first when `run_missing`).
/// `scenes` limits the work to the renders those scenes show (None = every scene).
pub fn project_env(
    lock: &Path,
    p: &Project,
    dir: &Path,
    q: Quality,
    run_missing: bool,
    scenes: Option<&[String]>,
) -> Result<(crate::render::Env, Vec<RenderStatus>)> {
    let mut env = crate::render::Env::from_lock(lock)?.for_project(p);
    crate::caps::require(p, &env)?;
    let o = RunOpts { timeout: Duration::from_secs(3600), retries: 1, threads: None, revision: None, progress: true };
    let st = prepare(p, dir, &mut env, q, run_missing, scenes, &o)?;
    Ok((env, st))
}
