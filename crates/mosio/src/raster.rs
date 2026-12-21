//! Who rasterises the page: the GPU or the CPU (`renderer.raster`, `MOSIO_RASTER`).
//!
//! Every frame of a 2D page (SVG filters, blurs, many layers) is rasterised by Chromium, and on the CPU baseline
//! (SwiftShader) that is where almost all of a render goes. `auto` (the default)
//! therefore uses the GPU when this machine has a real one: once per machine a browser is launched with the GPU flag set
//! and the WebGL renderer string it reports is checked; the result is kept on disk beside the other host state. A host
//! without a GPU (cloud images, CI) keeps the software flags exactly as they were.
//!
//! The mode is part of the renderer fingerprint (a GPU profile's flags and GPU identity join it), so a CPU cache entry
//! is never reused for GPU output. `renderer.webgl = "gpu"` / `renderer.webgpu = "gpu"` keep their meaning: they ask for
//! the GPU flags themselves and need no probe.

use crate::render::{Env, gpu_profile, gpu_raster_flags, profile_flags};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// What was decided for one render, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// true: the browser launches with the GPU raster flags
    pub gpu: bool,
    /// one line: who asked for it, or what the probe found
    pub reason: String,
    /// the WebGL renderer string the probe saw (hardware or software), when it ran
    pub renderer: Option<String>,
}

impl Default for Decision {
    fn default() -> Decision {
        Decision::cpu("not decided (baseline software raster)")
    }
}

impl Decision {
    pub fn cpu(reason: impl Into<String>) -> Decision {
        Decision { gpu: false, reason: reason.into(), renderer: None }
    }
    pub fn gpu(reason: impl Into<String>) -> Decision {
        Decision { gpu: true, reason: reason.into(), renderer: None }
    }
    pub fn mode(&self) -> &'static str {
        if self.gpu { "gpu" } else { "cpu" }
    }
    /// `execution.browser` entries: `raster` = "gpu" | "cpu", `raster_reason`, and the renderer the probe saw.
    pub fn report(&self) -> Value {
        let mut v = json!({ "raster": self.mode(), "raster_reason": self.reason });
        if let Some(r) = &self.renderer {
            v["raster_renderer"] = json!(r);
        }
        v
    }
}

/// What a probe of this machine found.
#[derive(Clone, Debug, PartialEq)]
pub struct Probed {
    pub hardware: bool,
    pub renderer: Option<String>,
    pub why: String,
}

/// Everything the decision depends on besides the probe.
pub struct Inputs<'a> {
    /// `MOSIO_RASTER` (wins over the project)
    pub env_var: Option<&'a str>,
    /// `renderer.raster`: "auto" | "gpu" | "cpu"
    pub setting: &'a str,
    /// `renderer.webgl = "gpu"` or `renderer.webgpu = "gpu"`: the project already asks for the GPU flags
    pub profile_gpu: bool,
    /// the project draws three.js WebGL on the CPU baseline: its pixels are the deterministic SwiftShader ones
    pub webgl_baseline: bool,
}

/// The decision, with the machine probe passed in (unit-tested with a fake probe).
pub fn decide_with(i: &Inputs, probe: &mut dyn FnMut() -> Probed) -> Decision {
    if i.profile_gpu {
        return Decision::gpu("renderer.webgl/webgpu = gpu");
    }
    let (wanted, source) = match i.env_var.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) if matches!(v, "cpu" | "gpu") => (v, "MOSIO_RASTER"),
        _ => (if matches!(i.setting, "cpu" | "gpu") { i.setting } else { "auto" }, "renderer.raster"),
    };
    match wanted {
        "cpu" => Decision::cpu(format!("{source} = cpu")),
        "gpu" => Decision::gpu(format!("{source} = gpu")),
        _ if i.webgl_baseline => Decision::cpu(
            "auto: the project draws WebGL on the CPU baseline (deterministic SwiftShader pixels); set renderer.raster = gpu to use the GPU",
        ),
        _ => {
            let p = probe();
            let mut d = if p.hardware { Decision::gpu(format!("auto: {}", p.why)) } else { Decision::cpu(format!("auto: {}", p.why)) };
            d.renderer = p.renderer;
            d
        }
    }
}

/// The decision for one project on this machine.
pub fn decide(env: &Env, p: &crate::project::Project) -> Decision {
    let r = p.renderer.as_ref();
    let env_var = std::env::var("MOSIO_RASTER").ok();
    let inputs = Inputs {
        env_var: env_var.as_deref(),
        setting: r.map_or("auto", |r| r.raster.as_str()),
        profile_gpu: r.is_some_and(|r| r.webgl == "gpu" || r.webgpu == "gpu"),
        webgl_baseline: crate::caps::three_on_swiftshader(p),
    };
    decide_with(&inputs, &mut || probe_machine(env))
}

/// Linux has no hardware GPU without a DRM render node: only then is a browser launched to look.
fn has_render_node(dri: &Path) -> bool {
    std::fs::read_dir(dri)
        .map(|d| d.filter_map(Result::ok).any(|e| e.file_name().to_string_lossy().starts_with("renderD")))
        .unwrap_or(false)
}

fn memo() -> &'static std::sync::Mutex<std::collections::HashMap<String, Probed>> {
    static M: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Probed>>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// Probe this machine: once per machine and browser, remembered in this process and in `<mosio home>/raster-probe.json`.
pub fn probe_machine(env: &Env) -> Probed {
    use crate::lifecycle::LockRecover;
    if cfg!(target_os = "linux") && !has_render_node(Path::new("/dev/dri")) {
        return Probed { hardware: false, renderer: None, why: "no /dev/dri/renderD* render node, no GPU to use".into() };
    }
    let Some(gpu) = crate::caps::gpu_identity() else {
        return Probed { hardware: false, renderer: None, why: "no hardware display adapter".into() };
    };
    let key = format!(
        "{}|{}|{gpu}|{}",
        env.fingerprint,
        std::env::consts::OS,
        crate::gpu_pick::fingerprint_flags(&crate::render::gpu_raster_flags())
    );
    if let Some(p) = memo().lock_or_recover().get(&key) {
        return p.clone();
    }
    let file = cache_file(env);
    if let Some(p) = file.as_deref().and_then(|f| read_cache(f, &key)) {
        memo().lock_or_recover().insert(key, p.clone());
        return p;
    }
    let p = match crate::caps::probe_chromium(env, &crate::render::gpu_raster_flags()) {
        Ok(v) => judge(&v),
        // a browser that did not start says nothing about the GPU: fall back to the CPU for this run, remember nothing
        Err(e) => return Probed { hardware: false, renderer: None, why: format!("GPU probe failed ({e:#}); using the CPU") },
    };
    if let Some(f) = &file {
        write_cache(f, &key, &p);
    }
    memo().lock_or_recover().insert(key, p.clone());
    p
}

/// A probe page's answer: hardware only when WebGL exists and its renderer is not a software rasteriser.
pub fn judge(v: &Value) -> Probed {
    let renderer = ["webgl2", "webgl"]
        .iter()
        .find(|k| v[**k]["available"].as_bool() == Some(true))
        .and_then(|k| v[*k]["renderer"].as_str())
        .map(String::from);
    match renderer {
        None => Probed { hardware: false, renderer: None, why: "the GPU flag set gave no WebGL context".into() },
        Some(r) if r.trim().is_empty() || crate::caps::software_renderer(&r) => {
            Probed { why: format!("the GPU flag set still renders in software ({r})"), hardware: false, renderer: Some(r) }
        }
        Some(r) => Probed { why: format!("GPU found: {r}"), hardware: true, renderer: Some(r) },
    }
}

fn cache_file(env: &Env) -> Option<PathBuf> {
    env.lib_dir.parent().filter(|h| h.is_dir()).map(|h| h.join("raster-probe.json"))
}

fn read_cache(file: &Path, key: &str) -> Option<Probed> {
    let v: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    let e = v.get(key)?;
    Some(Probed {
        hardware: e["hardware"].as_bool()?,
        renderer: e["renderer"].as_str().map(String::from),
        why: e["why"].as_str()?.to_string(),
    })
}

/// Best effort: a read-only home just probes again next time. One entry per key; other keys (another browser, another
/// GPU) stay.
fn write_cache(file: &Path, key: &str, p: &Probed) {
    let mut all: serde_json::Map<String, Value> =
        std::fs::read(file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    all.insert(key.to_string(), json!({ "hardware": p.hardware, "renderer": p.renderer, "why": p.why }));
    let tmp = file.with_extension(format!("json.{}.tmp", std::process::id()));
    if std::fs::write(&tmp, serde_json::to_vec_pretty(&all).unwrap_or_default()).is_ok() && std::fs::rename(&tmp, file).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

impl Env {
    /// [`Env::for_project`] with the raster decision made (the unit tests pass theirs).
    pub(crate) fn for_project_decided(&self, p: &crate::project::Project, raster: crate::raster::Decision) -> Env {
        let mut e = self.clone();
        e.extra_flags = profile_flags(p);
        e.gpu_pick = None;
        // GPU raster of a project that did not ask for a GPU profile (`renderer.raster` auto/gpu): the same flag set
        let raster_added = raster.gpu && !e.extra_flags.iter().any(|f| f == "--ignore-gpu-blocklist");
        if raster_added {
            e.extra_flags.extend(gpu_raster_flags());
        }
        e.raster = raster;
        // WebGL (or raster) on the GPU: the adapter is chosen and verified (a hybrid laptop's discrete GPU, not DXGI adapter 0)
        let webgl_gpu = p.renderer.as_ref().is_some_and(|r| r.webgl == "gpu");
        if (webgl_gpu || raster_added)
            && let Some(sel) = crate::gpu_pick::select(self, p.renderer.as_ref().map_or("auto", |r| r.adapter.as_str()))
        {
            e.extra_flags = crate::gpu_pick::apply(&e.extra_flags, &sel);
            e.gpu_pick = Some(sel);
        }
        if !e.extra_flags.is_empty() {
            // a hardware profile renders with this host's GPU and driver: they are part of the identity. A chosen
            // adapter is named by vendor, device and the renderer string (with its driver); its per-boot LUID is not.
            let gpu = match &e.gpu_pick {
                Some(s) => s.identity(),
                None if gpu_profile(p) || e.raster.gpu => crate::caps::gpu_identity().unwrap_or_else(|| "none".into()),
                None => String::new(),
            };
            let h = blake3::hash(format!("{}\n{}\n{gpu}", self.fingerprint, crate::gpu_pick::fingerprint_flags(&e.extra_flags)).as_bytes());
            e.fingerprint = h.to_hex()[..16].to_string();
        }
        e
    }

    /// `execution.browser`: the sandbox and who rasterised (`raster` = "gpu" | "cpu", with the reason).
    pub fn browser_report(&self) -> serde_json::Value {
        let mut v = self.raster.report();
        v["sandbox"] = serde_json::json!(crate::sandbox::status());
        v
    }

    /// Whether this render is rasterised on a GPU (explicit profile or the raster decision).
    pub fn gpu_raster(&self) -> bool {
        self.raster.gpu
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs<'a>(env_var: Option<&'a str>, setting: &'a str) -> Inputs<'a> {
        Inputs { env_var, setting, profile_gpu: false, webgl_baseline: false }
    }
    fn hw() -> Probed {
        Probed { hardware: true, renderer: Some("ANGLE (Intel, Mesa Intel(R) UHD Graphics (TGL GT2))".into()), why: "GPU found".into() }
    }
    fn sw() -> Probed {
        Probed { hardware: false, renderer: None, why: "no render node".into() }
    }
    fn never() -> Probed {
        panic!("the probe must not run")
    }

    #[test]
    fn auto_follows_the_probe_and_the_reason_says_so() {
        let d = decide_with(&inputs(None, "auto"), &mut hw);
        assert!(d.gpu && d.reason.starts_with("auto:") && d.renderer.is_some());
        let d = decide_with(&inputs(None, "auto"), &mut sw);
        assert!(!d.gpu && d.reason.contains("no render node"));
        assert_eq!(d.report()["raster"], "cpu");
    }

    #[test]
    fn an_explicit_choice_never_probes_and_the_environment_wins() {
        assert!(!decide_with(&inputs(None, "cpu"), &mut never).gpu);
        assert!(decide_with(&inputs(None, "gpu"), &mut never).gpu);
        assert!(!decide_with(&inputs(Some("cpu"), "gpu"), &mut never).gpu);
        assert!(decide_with(&inputs(Some("gpu"), "cpu"), &mut never).gpu);
        // an unknown MOSIO_RASTER is ignored, the project's setting applies
        assert!(!decide_with(&inputs(Some("fast"), "cpu"), &mut never).gpu);
        assert!(decide_with(&inputs(Some(""), "auto"), &mut hw).gpu);
    }

    #[test]
    fn a_gpu_webgl_profile_keeps_its_meaning_and_baseline_webgl_stays_on_the_cpu() {
        let i = Inputs { profile_gpu: true, ..inputs(None, "cpu") };
        assert!(decide_with(&i, &mut never).gpu);
        let i = Inputs { webgl_baseline: true, ..inputs(None, "auto") };
        let d = decide_with(&i, &mut never);
        assert!(!d.gpu && d.reason.contains("WebGL"));
        let i = Inputs { webgl_baseline: true, ..inputs(None, "gpu") };
        assert!(decide_with(&i, &mut never).gpu, "an explicit gpu still wins");
    }

    #[test]
    fn the_probe_page_is_judged_by_its_renderer_string() {
        let v = |r: &str| json!({ "webgl2": { "available": true, "renderer": r } });
        assert!(judge(&v("ANGLE (Intel, Mesa Intel(R) UHD Graphics (TGL GT2), OpenGL ES 3.2)")).hardware);
        assert!(judge(&v("ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU Direct3D11 vs_5_0 ps_5_0, D3D11)")).hardware);
        for s in [
            "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)",
            "ANGLE (Mesa, llvmpipe (LLVM 15.0.7, 256 bits), OpenGL ES 3.2)",
            "ANGLE (Mesa, Vulkan 1.3 (lavapipe), lavapipe)",
            "ANGLE (Microsoft, Microsoft Basic Render Driver Direct3D11, D3D11)",
            "Software Rasterizer",
            "",
        ] {
            assert!(!judge(&v(s)).hardware, "{s}");
        }
        assert!(!judge(&json!({ "webgl2": { "available": false }, "webgl": { "available": false } })).hardware);
        // WebGL 1 answers when WebGL 2 does not
        assert!(judge(&json!({ "webgl2": { "available": false }, "webgl": { "available": true, "renderer": "AMD Radeon" } })).hardware);
    }

    #[test]
    fn the_probe_result_is_remembered_per_key() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("raster-probe.json");
        assert!(read_cache(&f, "k1").is_none());
        write_cache(&f, "k1", &hw());
        write_cache(&f, "k2", &sw());
        assert_eq!(read_cache(&f, "k1"), Some(hw()));
        assert_eq!(read_cache(&f, "k2"), Some(sw()));
        assert!(read_cache(&f, "other-gpu").is_none());
    }

    #[test]
    fn a_dri_directory_without_a_render_node_is_no_gpu() {
        let d = tempfile::tempdir().unwrap();
        assert!(!has_render_node(d.path()));
        std::fs::write(d.path().join("card0"), "").unwrap();
        assert!(!has_render_node(d.path()));
        std::fs::write(d.path().join("renderD128"), "").unwrap();
        assert!(has_render_node(d.path()));
        assert!(!has_render_node(&d.path().join("missing")));
    }
}

#[cfg(test)]
mod env_tests {
    use super::Decision;
    use crate::render as super_render;
    use crate::render::Env;
    use serde_json::json;

    fn env() -> Env {
        Env {
            chrome: Default::default(),
            chrome_version: "c".into(),
            lib_dir: Default::default(),
            fingerprint: "base".into(),
            ffmpeg_build_id: "x".into(),
            extra_flags: vec![],
            renders: Default::default(),
            render_keys: Default::default(),
            lock: Default::default(),
            gpu_pick: None,
            raster: Default::default(),
        }
    }

    fn project(renderer: serde_json::Value) -> crate::project::Project {
        let mut v = json!({ "mosio": 0, "name": "t", "width": 2, "height": 2, "fps": 30, "scenes": [] });
        if !renderer.is_null() {
            v["renderer"] = renderer;
        }
        serde_json::from_value(v).unwrap()
    }

    /// CPU raster keeps the baseline (no flag, the same fingerprint as before); GPU raster adds the GPU flag set and
    /// changes the fingerprint, which is the renderer part of every scene cache key (export/plan.rs `scene_key_inputs`).
    #[test]
    fn raster_mode_selects_the_flags_and_the_fingerprint_so_the_caches_never_mix() {
        let p = project(serde_json::Value::Null);
        let cpu = env().for_project_decided(&p, Decision::cpu("test"));
        assert!(cpu.extra_flags.is_empty() && !cpu.gpu_raster());
        assert_eq!(cpu.fingerprint, "base");
        assert_eq!(cpu.browser_report()["raster"], "cpu");
        let gpu = env().for_project_decided(&p, Decision::gpu("test"));
        assert!(gpu.gpu_raster());
        for f in ["--enable-gpu-rasterization", "--ignore-gpu-blocklist", "--use-gl=angle", super_render::GPU_WEBGL_ANGLE] {
            assert!(gpu.extra_flags.iter().any(|x| x == f), "{f} in {:?}", gpu.extra_flags);
        }
        assert_ne!(gpu.fingerprint, cpu.fingerprint);
        assert_eq!(gpu.browser_report()["raster"], "gpu");
        assert_eq!(gpu.browser_report()["raster_reason"], "test");
        // an explicit CPU choice on a project that sets renderer.raster is still the baseline
        let p = project(json!({ "raster": "cpu" }));
        assert_eq!(env().for_project_decided(&p, Decision::cpu("renderer.raster = cpu")).fingerprint, "base");
    }

    /// `renderer.webgl = "gpu"` keeps its flag list (the GPU flags are not added twice) and its fingerprint.
    #[test]
    fn a_gpu_webgl_profile_does_not_get_the_raster_flags_twice() {
        let p = project(json!({ "webgl": "gpu" }));
        let webgl = env().for_project_decided(&p, Decision::gpu("renderer.webgl/webgpu = gpu"));
        assert_eq!(webgl.extra_flags.iter().filter(|f| *f == "--enable-gpu-rasterization").count(), 1);
        assert_eq!(webgl.extra_flags.iter().filter(|f| f.starts_with("--use-angle=")).count(), 1);
        assert_eq!(super_render::profile_flags(&p), super_render::gpu_raster_flags(), "the profile's flags are the shared GPU set");
    }

    #[test]
    fn the_browser_gets_the_software_flags_on_cpu_and_none_of_them_on_gpu() {
        let sw = ["--disable-gpu", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"];
        let cpu = crate::cdp::browser_args(std::path::Path::new("/tmp/mosio-test"), &[], true);
        assert!(sw.iter().all(|f| cpu.iter().any(|a| a == f)), "{cpu:?}");
        let gpu = crate::cdp::browser_args(std::path::Path::new("/tmp/mosio-test"), &super_render::gpu_raster_flags(), true);
        assert!(sw.iter().all(|f| !gpu.iter().any(|a| a == f)), "{gpu:?}");
        assert!(gpu.iter().any(|a| a == "--enable-gpu-rasterization"));
    }
}
