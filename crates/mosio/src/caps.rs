//! Capability negotiation (docs/3d/RENDERERS.md): what this machine can render, measured, never assumed.
//! `mosio caps` probes the host, the pinned Chromium under each renderer profile (WebGL 1/2, WebGPU adapter),
//! and Blender (engines, Cycles devices, headless GPU context). `require()` turns a project's `requires` list
//! into a typed failure before any frame is rendered, instead of a silent downgrade.

use crate::cdp::{Browser, Page, Policy};
use crate::project::Project;
use crate::render::Env;
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::Command;
use std::time::Duration;

const PROBE_HTML: &str = r#"<!doctype html><meta charset="utf-8"><title>mosio caps</title><body></body>"#;

const PROBE_JS: &str = r#"(async () => {
  const out = {};
  for (const api of ["webgl", "webgl2"]) {
    const c = document.createElement("canvas");
    const gl = c.getContext(api, { antialias: true });
    if (!gl) { out[api] = { available: false }; continue; }
    const dbg = gl.getExtension("WEBGL_debug_renderer_info");
    out[api] = {
      available: true,
      renderer: dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER),
      vendor: dbg ? gl.getParameter(dbg.UNMASKED_VENDOR_WEBGL) : gl.getParameter(gl.VENDOR),
      version: gl.getParameter(gl.VERSION),
      max_texture_size: gl.getParameter(gl.MAX_TEXTURE_SIZE),
      max_renderbuffer_size: gl.getParameter(gl.MAX_RENDERBUFFER_SIZE),
      max_samples: api === "webgl2" ? gl.getParameter(gl.MAX_SAMPLES) : null,
      max_viewport: Array.from(gl.getParameter(gl.MAX_VIEWPORT_DIMS)),
      antialias: gl.getContextAttributes().antialias,
      float_render: api === "webgl2" ? !!gl.getExtension("EXT_color_buffer_float") : !!gl.getExtension("WEBGL_color_buffer_float"),
      compressed: (gl.getSupportedExtensions() || []).filter((e) => /compressed/i.test(e)),
    };
  }
  out.webgpu = { navigator_gpu: !!navigator.gpu, secure_context: window.isSecureContext };
  if (navigator.gpu) {
    try {
      const ad = await navigator.gpu.requestAdapter({ powerPreference: "high-performance" });
      if (ad) {
        const i = ad.info || {};
        out.webgpu.available = true;
        out.webgpu.adapter = { vendor: i.vendor, architecture: i.architecture, device: i.device, description: i.description, is_fallback: i.isFallbackAdapter ?? ad.isFallbackAdapter ?? null };
        out.webgpu.features = Array.from(ad.features).sort();
        out.webgpu.max_texture_2d = ad.limits.maxTextureDimension2D;
        const dev = await ad.requestDevice();
        out.webgpu.device = true;
        dev.destroy();
      } else out.webgpu.available = false;
    } catch (e) { out.webgpu.available = false; out.webgpu.error = String(e); }
  } else out.webgpu.available = false;
  out.user_agent = navigator.userAgent;
  out.hardware_concurrency = navigator.hardwareConcurrency;
  return out;
})()"#;

/// Probe one Chromium renderer profile (flags) on a throwaway local origin.
pub fn probe_chromium(env: &Env, flags: &[String]) -> Result<Value> {
    // a unique 0700 directory (created exclusively, removed on drop), never a fixed name in the shared temp dir
    let tmp = crate::lifecycle::TempDir::new("mosio-caps-")?;
    let dir = tmp.path().to_path_buf();
    std::fs::write(dir.join("probe.html"), PROBE_HTML)?;
    let server = crate::server::AssetServer::start(&dir, &env.lib_dir, HashMap::new(), &HashMap::new())?;
    let t0 = std::time::Instant::now();
    let b = Browser::launch(&env.chrome, flags)?;
    let page = Page::open(&b, 320, 180, 1.0, false)?;
    b.set_policy(&page.session, Policy { origin: server.origin.clone(), allowed: None });
    page.call("Page.navigate", json!({ "url": format!("{}/probe.html", server.origin) }))?;
    for _ in 0..200 {
        if page.eval("document.readyState", Duration::from_secs(5)).ok().and_then(|v| v.as_str().map(String::from)).as_deref()
            == Some("complete")
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut v = page.eval(PROBE_JS, Duration::from_secs(60))?;
    page.close();
    v["flags"] = json!(flags);
    v["browser"] = json!(b.version);
    v["probe_ms"] = json!(t0.elapsed().as_millis());
    Ok(v)
}

/// Whether a WebGL renderer string (or WebGPU adapter identity) names a software rasteriser: SwiftShader, llvmpipe,
/// lavapipe, "Software", "Microsoft Basic Render Driver".
pub fn software_renderer(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    ["swiftshader", "llvmpipe", "lavapipe", "software", "basic"].iter().any(|k| s.contains(k))
}

/// Whether a probed profile actually renders in software: WebGL on SwiftShader/llvmpipe, a WebGPU fallback adapter
/// or one whose identity names a software rasteriser. `null` where the API is not available at all.
pub fn software(v: &Value) -> Value {
    let sw = software_renderer;
    let webgl = v["webgl2"]["available"].as_bool().filter(|a| *a).map(|_| sw(v["webgl2"]["renderer"].as_str().unwrap_or("")));
    let webgpu = v["webgpu"]["available"].as_bool().filter(|a| *a).map(|_| {
        let a = &v["webgpu"]["adapter"];
        let who = ["vendor", "architecture", "device", "description"].iter().filter_map(|k| a[*k].as_str()).collect::<Vec<_>>().join(" ");
        a["is_fallback"].as_bool() == Some(true) || sw(&who) || who.trim().is_empty()
    });
    json!({ "webgl": webgl, "webgpu": webgpu })
}

/// Probe the GPU renderer profiles (WebGL on the GPU, WebGPU on the GPU) and say whether each would fall back to
/// software. Runs when the host has a GPU or when asked (`mosio caps --gpu-profiles`).
pub fn probe_gpu_profiles(env: &Env) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for (name, renderer) in [("webgl-gpu", json!({ "webgl": "gpu" })), ("webgpu-gpu", json!({ "webgpu": "gpu" }))] {
        let p: Result<Project> = serde_json::from_value(
            json!({ "mosio": 0, "name": "caps", "width": 2, "height": 2, "fps": 30, "scenes": [], "renderer": renderer }),
        )
        .map_err(Into::into);
        // the flags a render would use on this machine: for WebGL that includes the chosen adapter (gpu_pick)
        let penv = p.as_ref().ok().map(|p| env.for_project(p));
        let v = penv.as_ref().map_or_else(|| Err(anyhow::anyhow!("caps project")), |e| probe_chromium(env, &e.extra_flags));
        let mut v = match v {
            Ok(mut v) => {
                v["software"] = software(&v);
                v
            }
            Err(e) => json!({ "error": format!("{e:#}") }),
        };
        if let Some(s) = penv.and_then(|e| e.gpu_pick)
            && name == "webgl-gpu"
        {
            v["selected_adapter"] = json!(s.adapter.as_ref().map(|a| json!({ "name": a.name, "vendor": a.vendor(),
                "vendor_id": format!("0x{:04x}", a.vendor_id), "device_id": format!("0x{:04x}", a.device_id),
                "luid": a.luid.map(|(h, l)| format!("{h},{l}")), "pci": a.pci, "dedicated_vram_mib": a.dedicated_vram >> 20,
                "flag_set": s.flag_set, "flags": s.flags, "renderer": s.renderer })));
            v["preference"] = json!(s.preference);
            v["tried"] = json!(s.tried);
            v["adapters"] = json!(s.adapters);
            if let Some(w) = &s.warning {
                v["warning"] = json!(w);
            }
            if let Some(n) = &s.note {
                v["note"] = json!(n);
            }
        }
        out.insert(name.into(), v);
    }
    out
}

pub fn host() -> Value {
    let cpu = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("model name").map(|x| x.trim_start_matches([' ', '\t', ':']).to_string())));
    let mem_kb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse::<u64>().ok()));
    let run = |c: &str, a: &[&str]| {
        crate::ffjob::run(Command::new(c).args(a), c, std::time::Duration::from_secs(10))
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    // macOS has no /proc: the same facts come from sysctl and sw_vers
    let (cpu, mem_kb) = if cfg!(target_os = "macos") {
        (
            cpu.or_else(|| run("sysctl", &["-n", "machdep.cpu.brand_string"])),
            mem_kb.or_else(|| run("sysctl", &["-n", "hw.memsize"]).and_then(|b| b.parse::<u64>().ok()).map(|b| b / 1024)),
        )
    } else {
        (cpu, mem_kb)
    };
    let os = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|x| x.trim_matches('"').to_string())))
        .or_else(windows_version)
        .or_else(|| if cfg!(target_os = "macos") { run("sw_vers", &["-productVersion"]).map(|v| format!("macOS {v}")) } else { None });
    let dri: Vec<String> = std::fs::read_dir("/dev/dri")
        .map(|d| d.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned())).collect())
        .unwrap_or_default();
    let vk = run("vulkaninfo", &["--summary"]).map(|s| {
        s.lines()
            .filter(|l| l.contains("deviceName") || l.contains("driverName") || l.contains("apiVersion"))
            .map(|l| l.trim().to_string())
            .collect::<Vec<_>>()
    });
    json!({
        "os": os,
        "kernel": if cfg!(windows) { None } else { run("uname", &["-r"]) },
        "arch": std::env::consts::ARCH,
        "cpu": cpu, "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).ok(),
        "memory_gib": mem_kb.map(|k| (k as f64 / 1048576.0 * 10.0).round() / 10.0),
        "dev_dri": dri,
        "nvidia_smi": run("nvidia-smi", &["--query-gpu=name,driver_version,memory.total", "--format=csv,noheader"]),
        "vulkan": vk,
        "display_adapters": if cfg!(windows) { json!(windows_adapters()) } else { Value::Null },
        // the same test the GPU renderer profiles use (`require`): a bare /dev/dri directory is no GPU, and on Windows
        // there is no /dev at all (nvidia-smi.exe, else the display adapters Windows lists)
        "gpu_present": gpu_identity().is_some(),
    })
}

/// The GPU that would render, as an identity string for cache keys: NVIDIA name + driver from nvidia-smi, else the
/// PCI vendor:device of each DRM render node. None = no usable GPU (a bare /dev/dri directory is not enough).
/// macOS: every Mac has a Metal GPU; the chip (Apple silicon GPUs are part of it) and the OS version (which ships the
/// driver) identify it. Windows: nvidia-smi.exe (installed with the NVIDIA driver, in System32), else the hardware
/// display adapters from the registry with their driver versions (no /dev, no DRM nodes there).
pub fn gpu_identity() -> Option<String> {
    if cfg!(target_os = "macos") {
        return Some(macos_gpu_identity());
    }
    if let Ok(o) =
        crate::lifecycle::harden(Command::new("nvidia-smi").args(["--query-gpu=name,driver_version", "--format=csv,noheader"])).output()
        && o.status.success()
        && !o.stdout.is_empty()
    {
        return Some(format!("nvidia:{}", String::from_utf8_lossy(&o.stdout).trim()));
    }
    if cfg!(windows) {
        let a = windows_adapters();
        return (!a.is_empty()).then(|| format!("windows:{}", a.join(",")));
    }
    let mut ids = Vec::new();
    for e in std::fs::read_dir("/sys/class/drm").into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("renderD") {
            continue;
        }
        let rd = |f: &str| std::fs::read_to_string(e.path().join("device").join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
        let driver =
            std::fs::read_link(e.path().join("device/driver")).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        ids.push(format!("{name}:{}:{}:{}", rd("vendor"), rd("device"), driver.unwrap_or_default()));
    }
    (!ids.is_empty()).then(|| ids.join(","))
}

/// A display adapter that renders in software or is not a GPU at all (WARP, the inbox display driver, remote and
/// virtual displays): it never counts as a GPU.
#[cfg_attr(all(not(windows), not(test)), expect(dead_code, reason = "only windows_adapters (Windows) and the tests use it"))]
pub fn software_adapter(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["microsoft basic", "microsoft remote display", "microsoft hyper-v", "indirect display", "virtual display", "parsec virtual"]
        .iter()
        .any(|k| n.contains(k))
}

/// The hardware display adapters Windows lists (display device class in the registry), as "name driver-version",
/// without software and virtual ones. Empty elsewhere.
#[cfg(windows)]
pub fn windows_adapters() -> Vec<String> {
    const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let mut out = Vec::new();
    for i in 0..32 {
        let key = format!(r"{CLASS}\{i:04}");
        let Some(name) = win_reg::hklm_string(&key, "DriverDesc") else { continue };
        if software_adapter(&name) {
            continue;
        }
        let ver = win_reg::hklm_string(&key, "DriverVersion").unwrap_or_default();
        out.push(format!("{name} {ver}").trim().to_string());
    }
    out
}

#[cfg(not(windows))]
pub fn windows_adapters() -> Vec<String> {
    Vec::new()
}

/// "Windows 11 Home 10.0.26300" from the registry (ProductName says Windows 10 on Windows 11: the build number decides).
#[cfg(windows)]
fn windows_version() -> Option<String> {
    const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let build = win_reg::hklm_string(NT, "CurrentBuildNumber").or_else(|| win_reg::hklm_string(NT, "CurrentBuild"))?;
    let mut product = win_reg::hklm_string(NT, "ProductName").unwrap_or_else(|| "Windows".into());
    if build.parse::<u32>().is_ok_and(|b| b >= 22000) {
        product = product.replacen("Windows 10", "Windows 11", 1);
    }
    Some(format!("{product} 10.0.{build}"))
}

#[cfg(not(windows))]
fn windows_version() -> Option<String> {
    None
}

#[cfg(windows)]
mod win_reg {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A REG_SZ value under HKEY_LOCAL_MACHINE, None when the key or value is missing.
    pub fn hklm_string(key: &str, value: &str) -> Option<String> {
        let (k, v) = (wide(key), wide(value));
        let mut buf = vec![0u16; 512];
        let mut bytes = (buf.len() * 2) as u32;
        // SAFETY: both names are NUL-terminated UTF-16 buffers that outlive the call; `buf` is writable for `bytes`
        // bytes, and RegGetValueW writes at most that many and stores the written size back into `bytes`.
        let r = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                k.as_ptr(),
                v.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if r != ERROR_SUCCESS {
            return None;
        }
        let n = (bytes as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

fn macos_gpu_identity() -> String {
    let out = |c: &str, a: &[&str]| {
        crate::lifecycle::harden(Command::new(c).args(a))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    format!("metal:{}:macos-{}", out("sysctl", &["-n", "machdep.cpu.brand_string"]), out("sw_vers", &["-productVersion"]))
}

/// Whether a project draws WebGL through three.js (the library or the mosio-three adapter) on the CPU baseline
/// (renderer.webgl unset or "swiftshader"): there every frame is rasterised by SwiftShader, minutes per frame for a
/// heavy scene, while a GPU profile takes seconds.
pub fn three_on_swiftshader(p: &Project) -> bool {
    let three = p.libraries.iter().any(|l| l.starts_with("three@") || l.starts_with("mosio-three@"));
    three && p.renderer.as_ref().is_none_or(|r| r.webgl == "swiftshader" || r.webgl.is_empty())
}

/// `W_WEBGL_ON_CPU` for `mosio check` and `mosio caps --project`: a three.js project on the CPU baseline on a machine
/// with a GPU (`gpu`: this host's [`gpu_identity`]). A hint, never an error: the baseline stays the default because
/// it is bit-exact on every machine, a GPU render is exact only on the same GPU and driver.
pub fn webgl_hint(p: &Project, gpu: Option<&str>) -> Option<crate::project::Issue> {
    let gpu = gpu?;
    three_on_swiftshader(p).then(|| crate::project::Issue {
        code: "W_WEBGL_ON_CPU",
        message: format!(
            "this project uses three.js and renders WebGL on the CPU (SwiftShader), but this machine has a GPU ({gpu}); CPU frames of a heavy 3D scene take minutes"
        ),
        fix: r#"add "renderer": { "webgl": "gpu" } to mosio.json (frames in seconds; exact only on the same GPU and driver, the canary then allows a strict tolerance), or keep the CPU baseline for bit-exact output on any machine"#.into(),
    })
}

/// Fail early when the project needs something this machine cannot provide (no silent fallback).
pub fn require(p: &Project, env: &Env) -> Result<()> {
    if p.requires.is_empty() && p.renderer.is_none() {
        return Ok(());
    }
    let gpu = gpu_identity().is_some();
    let r = p.renderer.clone().unwrap_or_default();
    let want_gpu = p.requires.iter().any(|c| c == "gpu") || r.webgl == "gpu" || r.webgpu == "gpu";
    if want_gpu && !gpu {
        bail!(
            "E_CAPABILITY_UNAVAILABLE: the project needs a GPU (requires/renderer profile) but no GPU was found (no nvidia-smi device, no DRM render node, no hardware display adapter)"
        );
    }
    if p.requires.iter().any(|c| c == "webgpu") && r.webgpu == "off" {
        bail!(
            "E_CAPABILITY_UNAVAILABLE: \"requires\" lists webgpu but renderer.webgpu is \"off\"; set renderer.webgpu to swiftshader or gpu"
        );
    }
    if p.requires.iter().any(|c| c.starts_with("blender")) || !p.renders.is_empty() {
        crate::blender::discover(&env.lock)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(renderer: Value) -> Vec<String> {
        let p: Project = serde_json::from_value(
            json!({ "mosio": 0, "name": "t", "width": 2, "height": 2, "fps": 30, "scenes": [], "renderer": renderer }),
        )
        .unwrap();
        crate::render::profile_flags(&p)
    }

    #[test]
    fn gpu_profiles_pass_exactly_one_angle_backend() {
        let angle = |f: &[String]| f.iter().filter(|x| x.starts_with("--use-angle=")).cloned().collect::<Vec<_>>();
        let both = flags(json!({ "webgl": "gpu", "webgpu": "gpu" }));
        assert_eq!(angle(&both), [crate::render::GPU_WEBGL_ANGLE]);
        assert_eq!(both.iter().filter(|x| *x == "--ignore-gpu-blocklist").count(), 1);
        assert!(both.contains(&"--enable-unsafe-webgpu".to_string()));
        // single profiles keep their flag lists (and so their fingerprints)
        let webgpu_only = flags(json!({ "webgpu": "gpu" }));
        if cfg!(target_os = "macos") {
            // no Vulkan on macOS: ANGLE and Dawn both on Metal
            assert_eq!(webgpu_only, ["--enable-unsafe-webgpu", "--use-angle=metal", "--ignore-gpu-blocklist"]);
            assert!(!both.iter().any(|f| f.contains("Vulkan")), "{both:?}");
        } else {
            assert_eq!(webgpu_only, ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=vulkan", "--ignore-gpu-blocklist"]);
        }
        // macOS asks for the discrete GPU on a dual-GPU Mac; elsewhere the adapter comes from gpu_pick
        let mac_hp: &[&str] = if cfg!(target_os = "macos") { &["--force_high_performance_gpu"] } else { &[] };
        let want_webgl: Vec<&str> = ["--use-gl=angle", crate::render::GPU_WEBGL_ANGLE]
            .into_iter()
            .chain(mac_hp.iter().copied())
            .chain(["--ignore-gpu-blocklist", "--enable-gpu-rasterization"])
            .collect();
        assert_eq!(flags(json!({ "webgl": "gpu" })), want_webgl);
        // Windows has no EGL over desktop GL: ANGLE there runs on Direct3D 11 (with gl-egl it fell back to WARP,
        // "Microsoft Basic Render Driver"); Linux keeps the validated EGL path, so its fingerprint does not change
        let want = if cfg!(windows) {
            "--use-angle=d3d11"
        } else if cfg!(target_os = "macos") {
            "--use-angle=metal"
        } else {
            "--use-angle=gl-egl"
        };
        assert_eq!(crate::render::GPU_WEBGL_ANGLE, want);
        assert!(flags(json!({})).is_empty());
    }

    #[test]
    fn software_detection() {
        let v = json!({ "webgl2": { "available": true, "renderer": "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)" },
                        "webgpu": { "available": true, "adapter": { "vendor": "google", "architecture": "swiftshader", "is_fallback": true } } });
        assert_eq!(software(&v), json!({ "webgl": true, "webgpu": true }));
        let g = json!({ "webgl2": { "available": true, "renderer": "ANGLE (NVIDIA Corporation, NVIDIA L4/PCIe/SSE2, OpenGL ES 3.2)" },
                        "webgpu": { "available": true, "adapter": { "vendor": "nvidia", "architecture": "ada-lovelace", "is_fallback": false } } });
        assert_eq!(software(&g), json!({ "webgl": false, "webgpu": false }));
        let empty =
            json!({ "webgl2": { "available": false }, "webgpu": { "available": true, "adapter": { "vendor": "", "architecture": "" } } });
        assert_eq!(software(&empty), json!({ "webgl": null, "webgpu": true }), "an unidentifiable adapter counts as software");
        let warp = json!({ "webgl2": { "available": true, "renderer": "ANGLE (Microsoft, Microsoft Basic Render Driver (0x0000008C) Direct3D11 vs_5_0 ps_5_0, D3D11)" } });
        assert_eq!(software(&warp)["webgl"], true, "WARP is a software rasteriser");
        for sw in ["llvmpipe (LLVM 15.0.7, 256 bits)", "Mesa Lavapipe", "Software Rasterizer", "Microsoft Basic Render Driver"] {
            assert!(software_renderer(sw), "{sw}");
        }
        assert!(!software_renderer("ANGLE (Intel, Mesa Intel(R) UHD Graphics (TGL GT2), OpenGL ES 3.2)"));
    }

    #[test]
    fn three_on_the_cpu_baseline_gets_a_gpu_hint_only_with_a_gpu() {
        let proj = |extra: Value| -> Project {
            let mut v =
                json!({ "mosio": 0, "name": "t", "width": 2, "height": 2, "fps": 30, "scenes": [], "libraries": ["three@0.187.0"] });
            v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value(v).unwrap()
        };
        let base = proj(json!({}));
        assert_eq!(webgl_hint(&base, Some("nvidia:RTX 3060, 617.42")).map(|i| i.code), Some("W_WEBGL_ON_CPU"));
        assert!(webgl_hint(&base, None).is_none(), "no GPU, nothing to suggest");
        assert!(webgl_hint(&proj(json!({ "renderer": { "webgl": "gpu" } })), Some("x")).is_none());
        assert!(webgl_hint(&proj(json!({ "renderer": { "webgl": "swiftshader" } })), Some("x")).is_some());
        assert!(webgl_hint(&proj(json!({ "libraries": ["gsap@3.15.1"] })), Some("x")).is_none(), "no three.js, no hint");
    }

    #[test]
    fn software_and_virtual_display_adapters_are_no_gpu() {
        for n in [
            "Microsoft Basic Render Driver",
            "Microsoft Basic Display Adapter",
            "Microsoft Remote Display Adapter",
            "Microsoft Hyper-V Video",
        ] {
            assert!(software_adapter(n), "{n}");
        }
        for n in ["NVIDIA GeForce RTX 3060 Laptop GPU", "AMD Radeon(TM) Graphics", "Intel(R) UHD Graphics"] {
            assert!(!software_adapter(n), "{n}");
        }
    }

    #[test]
    fn gpu_present_follows_gpu_identity() {
        // `host()` and `require()` must agree: a bare /dev/dri directory (hosts without a render node) or a
        // Windows machine without /dev were reported the wrong way round before
        let h = host();
        assert_eq!(h["gpu_present"].as_bool(), Some(gpu_identity().is_some()));
        if cfg!(windows) {
            assert!(h["display_adapters"].is_array());
            assert!(h["os"].as_str().is_some_and(|o| o.starts_with("Windows")), "{}", h["os"]);
        }
    }
}
