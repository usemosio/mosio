//! 3D inspection (docs/3d/INSPECTION.md). Browser-native scenes are live: the scene is rendered to the requested
//! frame through the normal ScenePage (same history, same barrier), then mosio-three's `__mosio3d.inspect()`
//! returns hierarchy, transforms, camera, materials, lights, clips, renderer capabilities and frame diagnostics;
//! `--pick x,y` raycasts to a semantic object ID. Blender renders are NOT live scenes: their inspection is the
//! cached scene snapshot written by the driver at render time, labelled `"live": false`.

use crate::compile;
use crate::export::Opts;
use crate::project::Project;
use crate::render::{SceneCtx, ScenePage};
use crate::server::AssetServer;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::Path;

pub struct Args<'a> {
    pub scene: &'a Option<String>,
    pub frames: Vec<u32>,
    pub picks: Vec<(f64, f64)>,
    pub all: bool,
    pub render: &'a Option<String>,
    pub dispose: bool,
    /// seek directly in the given order without Core's canonical replay (tests that the scene state is a pure
    /// function of the frame, which interactive scrubbing relies on); no pixels are captured in this mode
    pub direct: bool,
}

pub fn run(lock: &Path, project: &Path, a: &Args, o: &Opts) -> Result<Value> {
    let p = Project::load_checked(project)?;
    if let Some(rid) = a.render {
        return render_snapshot(lock, &p, project, rid, &a.frames, o);
    }
    let s = match a.scene {
        Some(id) => p.scenes.iter().find(|s| &s.id == id).with_context(|| format!("E_UNKNOWN_SCENE: {id}"))?,
        None if p.scenes.len() == 1 => &p.scenes[0],
        None => bail!("E_SCENE_REQUIRED: the project has several scenes; pass --scene"),
    };
    let (env, _) = crate::blender::project_env(lock, &p, project, o.render_quality, true, Some(std::slice::from_ref(&s.id)))?;
    let deps = compile::scene_deps(&p, project, s)?;
    let server = AssetServer::start(project, &env.lib_dir, o.delays.clone(), &env.renders)?;
    let b = crate::cdp::Browser::launch(&env.chrome, &env.extra_flags)?;
    let ctx = SceneCtx::new(&p, s, &deps, 1.0, o.timeout_ms, &o.capture);
    let mut sp = ScenePage::open(&b, &server.origin, ctx)?;
    let mut frames = a.frames.clone();
    if frames.is_empty() {
        frames.push(0);
    }
    if !a.direct {
        frames.sort_unstable();
    }
    let mut out = Vec::new();
    for &f in &frames {
        if f >= s.frames {
            bail!("E_FRAME_RANGE: frame {f} outside 0..{}", s.frames);
        }
        let t = std::time::Instant::now();
        let hash = if a.direct {
            let r = sp.eval(&format!("window.__mosio._seek({f})"))?;
            if r["ok"].as_bool() != Some(true) {
                bail!("{}: scene '{}' frame {f}: direct seek failed: {}", r["code"].as_str().unwrap_or("E_RUNTIME"), s.id, r);
            }
            None
        } else {
            Some(blake3::hash(&sp.frame(f)?.rgba).to_hex().to_string())
        };
        let render_ms = t.elapsed().as_secs_f64() * 1000.0;
        let opts = json!({ "all": a.all });
        let insp = sp.eval(&format!("window.__mosio3d ? window.__mosio3d.inspect({opts}) : null"))?;
        if insp.is_null() {
            bail!(
                "E_NO_3D_STAGE: scene '{}' has no mosio-three stage (import createStage from /_lib/mosio-three@0.1.0/mosio-three.js)",
                s.id
            );
        }
        let mut picks = Vec::new();
        for (x, y) in &a.picks {
            picks.push(json!({ "x": x, "y": y, "hit": sp.eval(&format!("window.__mosio3d.pick({x}, {y})"))? }));
        }
        out.push(json!({
            "frame": f, "time": f as f64 / p.fps_int() as f64, "render_ms": render_ms,
            "frame_rgba_blake3": hash, "mode": if a.direct { "direct-seek" } else { "canonical" },
            "stages": insp, "picks": picks,
        }));
    }
    let dispose = if a.dispose { Some(sp.eval("window.__mosio3d.dispose()")?) } else { None };
    let times = sp.times.clone();
    sp.close();
    Ok(json!({
        "ok": true, "live": true, "scene": s.id, "renderer_fingerprint": env.fingerprint, "renderer_flags": env.extra_flags,
        "frames": out, "dispose": dispose, "stages_ms": times,
    }))
}

fn render_snapshot(lock: &Path, p: &Project, dir: &Path, rid: &str, frames: &[u32], o: &Opts) -> Result<Value> {
    let r = p.renders.iter().find(|r| r.id == rid).with_context(|| format!("E_UNKNOWN_RENDER: {rid}"))?;
    let info = crate::blender::discover(lock)?;
    let j = crate::blender::job(p, dir, r, &info, o.render_quality)?;
    let m: Value = serde_json::from_slice(&std::fs::read(j.dir.join("artifact.json")).with_context(|| {
        format!("E_RENDER_NOT_AVAILABLE: render '{rid}' ({:?}) has not been rendered; run `mosio renders` first", o.render_quality)
    })?)?;
    let s = crate::blender::artifact_summary(&m);
    let snap: Value = std::fs::read(j.dir.join("scene.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let picked: Vec<Value> = frames
        .iter()
        .map(|f| {
            json!({
                "frame": f,
                "image": crate::blender::artifact_frame(&m, *f),
                "state": snap["frames"].get(f.to_string()).cloned(),
            })
        })
        .collect();
    Ok(json!({
        "ok": true, "live": false,
        "note": "cached render inspection: the Blender scene is not running; object states exist only for the snapshot frames (first, middle, last) and selection is not available",
        "render": rid, "renderer": s["renderer"], "alpha": m["alpha"], "color": m["color"], "size": [m["width"], m["height"]],
        "complete": s["complete"], "frames_rendered": s["frames_rendered"], "artifact_schema": m["schema"],
        "snapshot": { "objects": snap["objects"], "actions": snap["actions"], "frames_available": snap["frames"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()) },
        "requested": picked, "glb_proxy": m["provenance"]["glb_proxy"]["path"],
    }))
}
