//! Blender as a process-isolated external renderer (docs/3d/BLENDER.md).
//!
//! Core stays authoritative: a render source in mosio.json gets a content key (Blender version, driver, scene
//! inputs, settings, quality), its frames are rendered by `blender -b` running Mosio's driver script, verified,
//! hashed and recorded in a render-artifact manifest (docs/3d/RENDER-ARTIFACTS.md). Scenes show the frames
//! through `<img data-mosio-render>`, so the timeline, cache, inspection and export stay the Chromium pipeline.
//!
//! Process model: one Blender process per job in its own process group, environment cleared, autoexec disabled,
//! factory settings; JSON events on stdout; timeout and cancellation kill the whole group; missing frames are
//! retried (failure recovery) and frames already on disk are reused (resume). Untrusted scene code runs only
//! under bubblewrap (no network, read-only inputs, private /tmp, only the output directory writable).

use crate::lifecycle::LockRecover;
use crate::project::{Project, RenderSource};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

mod artifact;
mod frames;
mod run;
#[cfg(test)]
mod tests;

pub use self::artifact::*;
pub use self::frames::*;
pub use self::run::*;

pub const DRIVER_PY: &str = include_str!("../adapters/blender_driver.py");
pub const ARTIFACT_SCHEMA: &str = "mosio.render-artifact/2";
const KEY_SCHEMA: &str = "blender-job/1";

fn cancelled() -> bool {
    crate::lifecycle::global().is_cancelled()
}

#[derive(Debug, Clone, Serialize)]
pub struct BlenderInfo {
    pub path: PathBuf,
    pub version: String,
    pub source: String,
    pub pinned: Option<String>,
}

static TRUST_FLAG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Record the operator's `--trust-blender` choice for this process.
pub fn set_trust_opt_in(on: bool) {
    TRUST_FLAG.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Has the operator (not the project) allowed Blender scene code to run without the sandbox? `--trust-blender` or
/// `MOSIO_TRUST_BLENDER=1`.
pub fn trust_opt_in() -> bool {
    TRUST_FLAG.load(std::sync::atomic::Ordering::SeqCst) || std::env::var("MOSIO_TRUST_BLENDER").as_deref() == Ok("1")
}

/// A project may only *request* `"trust": "trusted"`; the scene code runs unsandboxed only when the operator also opted in.
fn runs_trusted(r: &RenderSource) -> bool {
    r.trust == "trusted" && trust_opt_in()
}

/// Find Blender: $MOSIO_BLENDER, then the pinned install under $MOSIO_HOME/blender, then `blender` on PATH.
/// A version different from the lock is an error unless MOSIO_BLENDER_ANY_VERSION=1 (never a silent switch).
pub fn discover(lock_path: &Path) -> Result<BlenderInfo> {
    let lock: Value = serde_json::from_str(&std::fs::read_to_string(lock_path)?)?;
    let pinned = lock["blender"]["version"].as_str().map(String::from);
    let repo = lock_path.parent().unwrap_or(Path::new("."));
    let home = std::env::var_os("MOSIO_HOME").map(PathBuf::from).unwrap_or_else(|| repo.join(".mosio-home"));
    let mut cands: Vec<(PathBuf, &str)> = Vec::new();
    if let Some(p) = std::env::var_os("MOSIO_BLENDER") {
        cands.push((PathBuf::from(p), "MOSIO_BLENDER"));
    }
    if let Some(rel) = lock["blender"]["binary_relpath"].as_str() {
        cands.push((home.join("blender").join(crate::doctor::lock_relpath(rel)?), "pinned"));
    }
    // PATH lookup resolved to an absolute path, so the binary's identity (hash) is always known
    if let Some(found) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join("blender")).find(|c| c.is_file())) {
        cands.push((found, "PATH"));
    }
    for (p, src) in cands {
        let Ok(o) =
            crate::lifecycle::harden(Command::new(&p).arg("--version").env_clear().env("PATH", "/usr/bin:/bin").stdin(Stdio::null()))
                .output()
        else {
            continue;
        };
        let first = String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string();
        let Some(ver) = first.strip_prefix("Blender ") else { continue };
        let ver = ver.trim().to_string();
        let num = ver.split_whitespace().next().unwrap_or("").to_string();
        if let Some(pin) = &pinned
            && &num != pin
            && std::env::var("MOSIO_BLENDER_ANY_VERSION").as_deref() != Ok("1")
        {
            bail!(
                "E_BLENDER_VERSION: {} is Blender {num}, the lock pins {pin} (set MOSIO_BLENDER_ANY_VERSION=1 to accept, which changes every Blender key)",
                p.display()
            );
        }
        return Ok(BlenderInfo { path: p, version: ver, source: src.into(), pinned });
    }
    bail!("E_BLENDER_MISSING: no Blender found (MOSIO_BLENDER, $MOSIO_HOME/blender, PATH); run scripts/bootstrap-3d.sh")
}

/// Capabilities as Blender itself reports them (engines, Cycles devices per backend, GPU context backend).
/// `render_test` also renders one 64x36 EEVEE and Cycles frame, which proves the headless GPU context works.
pub fn probe(info: &BlenderInfo, render_test: bool) -> Result<Value> {
    let script = format!(
        r#"
import bpy, json, time
out = {{"version": bpy.app.version_string, "engines": [e.identifier for e in bpy.types.RenderSettings.bl_rna.properties['engine'].enum_items]}}
prefs = bpy.context.preferences.addons['cycles'].preferences
# compute_device_type is a dynamic enum: its RNA enum_items list nothing in background mode, so try the backends
# Cycles knows; a backend this build does not have raises on assignment and is left out
devs = {{}}
for t in ('CUDA', 'OPTIX', 'HIP', 'ONEAPI', 'METAL'):
    try:
        prefs.compute_device_type = t
    except Exception:
        continue
    try:
        prefs.refresh_devices()
        devs[t] = sorted({{d.name for d in prefs.devices if d.type == t}})
    except Exception as e:
        devs[t] = 'error: %s' % e
out['cycles_devices'] = devs
gpu_types = [t for t, d in devs.items() if isinstance(d, list) and d]
if {render_test}:
    sc = bpy.context.scene; sc.render.resolution_x = 64; sc.render.resolution_y = 36; sc.render.resolution_percentage = 100
    for eng in ('BLENDER_EEVEE', 'CYCLES'):
        sc.render.engine = eng
        if eng == 'CYCLES': sc.cycles.samples = 2
        sc.render.filepath = bpy.app.tempdir + 'mosio-probe-' + eng
        t = time.time()
        try:
            bpy.ops.render.render(write_still=True); out['render_' + eng] = {{'ok': True, 'ms': round((time.time() - t) * 1000)}}
        except Exception as e:
            out['render_' + eng] = {{'ok': False, 'error': str(e)}}
    # Cycles on each GPU backend that has devices (unsandboxed probe: device nodes are visible here)
    for t in gpu_types:
        try:
            prefs.compute_device_type = t; prefs.refresh_devices()
            for d in prefs.devices: d.use = d.type == t
            sc.render.engine = 'CYCLES'; sc.cycles.device = 'GPU'; sc.cycles.samples = 2
            sc.render.filepath = bpy.app.tempdir + 'mosio-probe-CYCLES-' + t
            t0 = time.time(); bpy.ops.render.render(write_still=True)
            out['render_CYCLES_' + t] = {{'ok': True, 'ms': round((time.time() - t0) * 1000)}}
        except Exception as e:
            out['render_CYCLES_' + t] = {{'ok': False, 'error': str(e)}}
    sc.cycles.device = 'CPU'
    try:
        import gpu
        out['gpu_context'] = {{'backend': gpu.platform.backend_type_get(), 'renderer': gpu.platform.renderer_get(), 'version': gpu.platform.version_get(), 'device_type': gpu.platform.device_type_get()}}
    except Exception as e:
        out['gpu_context'] = {{'error': str(e)}}
print('MOSIO_JSON ' + json.dumps(out))
"#,
        render_test = if render_test { "True" } else { "False" }
    );
    let t0 = Instant::now();
    // Blender writes its config under HOME: a private unique directory, never the shared temp dir itself
    let probe_home = crate::lifecycle::TempDir::new("mosio-blender-probe-")?;
    let o = crate::lifecycle::harden(&mut Command::new(&info.path))
        .args(["-b", "--factory-startup", "-noaudio", "--disable-autoexec", "--python-expr", &script])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", probe_home.path())
        .stdin(Stdio::null())
        .output()
        .context("E_BLENDER_LAUNCH")?;
    let text = String::from_utf8_lossy(&o.stdout);
    let line = text.lines().find_map(|l| l.strip_prefix("MOSIO_JSON ")).ok_or_else(|| {
        anyhow!(
            "E_BLENDER_PROBE: no probe output; stderr: {}",
            String::from_utf8_lossy(&o.stderr).lines().rev().take(5).collect::<Vec<_>>().join(" | ")
        )
    })?;
    let mut v: Value = serde_json::from_str(line)?;
    v["probe_ms"] = json!(t0.elapsed().as_millis());
    v["path"] = json!(info.path);
    // EEVEE's headless context: a software rasteriser (Mesa llvmpipe/lavapipe) means EEVEE renders on the CPU
    if let Some(r) = v["gpu_context"]["renderer"].as_str() {
        let r = r.to_ascii_lowercase();
        v["gpu_context"]["software"] = json!(["llvmpipe", "lavapipe", "softpipe", "swiftshader", "software"].iter().any(|k| r.contains(k)));
    }
    v["egl_warnings"] = json!(String::from_utf8_lossy(&o.stdout).matches("EGL Error").count());
    Ok(v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Final,
    Proxy,
}

impl Quality {
    pub fn parse(s: &str) -> Result<Quality> {
        match s {
            "final" => Ok(Quality::Final),
            "proxy" => Ok(Quality::Proxy),
            _ => bail!("E_RENDER_QUALITY: use final or proxy"),
        }
    }
}

/// The resolved job for one render source at one quality.
#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub id: String,
    pub key: String,
    pub quality: Quality,
    pub width: u32,
    pub height: u32,
    pub samples: Option<u32>,
    pub dir: PathBuf,
    pub inputs: BTreeMap<String, String>,
    pub settings: Value,
    /// the render source as it runs: for a declarative scene the spec's render block is applied (bscene::effective)
    #[serde(skip)]
    pub source: RenderSource,
    /// the validated declarative scene (spec, plan, model files); None for .py and .blend scenes
    #[serde(skip)]
    pub spec: Option<crate::bscene::Resolved>,
}

fn hash_file(p: &Path) -> Result<String> {
    let mut h = blake3::Hasher::new();
    let mut f = std::fs::File::open(p).with_context(|| format!("E_ASSET_MISSING: {}", p.display()))?;
    let mut buf = vec![0; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().to_hex().to_string())
}

fn even(x: f64) -> u32 {
    ((x / 2.0).round() as u32).max(1) * 2
}

/// Key and directory of a render job. Inputs: the scene file plus every declared asset in the same top-level
/// directory (a scene script may read its textures and data from there). Anything else a script reads is
/// outside the key, so `mosio check` warns about scripts that open files elsewhere (not enforced statically).
pub fn job(p: &Project, dir: &Path, r: &RenderSource, info: &BlenderInfo, q: Quality) -> Result<Job> {
    // absolute: the job paths become bubblewrap mount targets and Blender argv
    let dir = &dir.canonicalize().with_context(|| format!("E_PROJECT: {}", dir.display()))?;
    // a declarative scene (docs/3d/BLENDER-SCENES.md) is validated here, and its render block replaces the entry's engine settings
    let spec = if crate::bscene::is_spec_scene(&r.scene) { Some(crate::bscene::resolve(p, dir, r)?) } else { None };
    let effective = spec.as_ref().map(|sp| crate::bscene::effective(r, &sp.spec));
    let r = effective.as_ref().unwrap_or(r);
    let top = r.scene.split('/').next().unwrap_or("");
    let mut inputs = BTreeMap::new();
    inputs.insert(r.scene.clone(), hash_file(&dir.join(&r.scene))?);
    if r.scene.contains('/') {
        for a in p.assets.iter().filter(|a| a.starts_with(&format!("{top}/")) && **a != r.scene) {
            let f = dir.join(a);
            inputs.insert(a.clone(), if f.is_file() { hash_file(&f)? } else { "missing".into() });
        }
    }
    if let Some(sp) = &spec {
        for m in &sp.models {
            inputs.insert(m.rel.clone(), m.blake3.clone());
        }
    }
    let (w0, h0) = (r.width.unwrap_or(p.width), r.height.unwrap_or(p.height));
    let (width, height, samples) = match (q, &r.proxy) {
        (Quality::Final, _) => (w0, h0, r.samples),
        (Quality::Proxy, Some(px)) => {
            (even(w0 as f64 * px.scale), even(h0 as f64 * px.scale), px.samples.or(r.samples.map(|s| (s / 4).max(1))))
        }
        (Quality::Proxy, None) => (even(w0 as f64 * 0.25), even(h0 as f64 * 0.25), r.samples.map(|s| (s / 4).max(1))),
    };
    let seed = crate::render::scene_seed(p.seed, &format!("render:{}", r.id));
    let mut settings = json!({
        "engine": r.engine, "device": r.device, "samples": samples, "camera": r.camera, "transparent": r.transparent,
        "output": r.output, "view": r.view, "fps": p.fps_int(), "frames": r.frames, "width": width, "height": height,
        "seed": seed, "params": r.params, "quality": q, "glb_proxy": r.glb_proxy,
    });
    let mut key_v = json!({
        "schema": KEY_SCHEMA, "blender": info.version, "driver": blake3::hash(DRIVER_PY.as_bytes()).to_hex().to_string(),
        "inputs": inputs, "settings": settings, "trust": r.trust,
        // frames depend on the binary, the rasteriser and the CPU, not only on the version string
        "host": host_identity(info, &r.engine, &r.device),
    });
    // the spec and its expanded plan (presets, rigs, curves) are part of the key, so any edit that can change a pixel changes it
    if let Some(sp) = &spec {
        key_v["bscene"] = json!({ "schema": crate::bscene::SCHEMA, "spec": sp.spec_hash, "plan": sp.plan_hash });
    }
    if let Some(sp) = &spec {
        settings["scene_spec"] = json!({ "schema": crate::bscene::SCHEMA, "blake3": sp.spec_hash, "plan_blake3": sp.plan_hash });
    }
    let key = blake3::hash(serde_json::to_string(&key_v)?.as_bytes()).to_hex().to_string();
    let jdir = dir.join(".mosio/renders").join(&r.id).join(&key[..16]);
    Ok(Job { id: r.id.clone(), key, quality: q, width, height, samples, dir: jdir, inputs, settings, source: r.clone(), spec })
}

/// What else changes Blender's pixels on this machine: the exact binary, the CPU vector ISA (Cycles/llvmpipe kernels),
/// the Mesa build that runs EEVEE without a GPU, and the GPU + driver when one is used. Cached per process.
fn host_identity(info: &BlenderInfo, engine: &str, device: &str) -> Value {
    static CPU: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
    static BIN: std::sync::OnceLock<std::sync::Mutex<BTreeMap<PathBuf, String>>> = std::sync::OnceLock::new();
    let cpu = CPU.get_or_init(|| {
        let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let model = text.lines().find_map(|l| l.strip_prefix("model name").map(|v| v.trim_start_matches([' ', '\t', ':']).to_string()));
        let flags: BTreeSet<&str> = text.lines().find_map(|l| l.strip_prefix("flags")).unwrap_or("").split_whitespace().collect();
        let isa: Vec<&str> =
            ["sse4_2", "avx", "avx2", "fma", "avx512f", "avx512bw", "avx512vl", "f16c"].into_iter().filter(|f| flags.contains(f)).collect();
        json!({ "arch": std::env::consts::ARCH, "model": model, "isa": isa })
    });
    let bin = {
        let mut m = BIN.get_or_init(Default::default).lock_or_recover();
        m.entry(info.path.clone()).or_insert_with(|| hash_file(&info.path).unwrap_or_else(|_| "missing".into())).clone()
    };
    let mut v = json!({ "cpu": cpu, "blender_bin": bin });
    if engine == "eevee" && device == "cpu" {
        v["mesa"] = json!(mesa_identity());
    }
    if device == "gpu" {
        v["gpu"] = json!(crate::caps::gpu_identity());
    }
    v
}

/// BLAKE3 of the Mesa software rasteriser library (llvmpipe/lavapipe), which EEVEE uses on a GPU-less host.
fn mesa_identity() -> Option<String> {
    let dirs = ["/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu", "/usr/lib64", "/usr/lib"];
    for d in dirs {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        let mut libs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("libgallium") && n.contains(".so")))
            .collect();
        libs.sort();
        if let Some(l) = libs.first() {
            return hash_file(l).ok();
        }
    }
    None
}
