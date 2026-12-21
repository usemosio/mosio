//! Which GPU a WebGL GPU profile renders on (docs/3d/RENDERERS.md, "Choosing the GPU").
//!
//! A laptop with an integrated and a discrete GPU gave Chromium's ANGLE the first adapter, the integrated one: on
//! Windows Direct3D 11 takes DXGI adapter 0 (Intel Iris Xe next to an RTX 3060). Here the hardware adapters are listed
//! (DXGI on Windows, DRM render nodes on Linux), ranked (most dedicated video memory first, or as `MOSIO_GPU` /
//! `renderer.adapter` asks), and the browser is pointed at the first one with a flag set that is then verified: a page
//! started with exactly those flags must report that adapter in `UNMASKED_RENDERER_WEBGL`. When nothing verifies, the
//! profile keeps its default flags and says so (`W_GPU_NOT_SELECTED`) instead of claiming a GPU it does not use.
//!
//! macOS needs none of this (`--force_high_performance_gpu` in the profile asks for the discrete GPU of a dual-GPU
//! Mac). A Linux host with one GPU (Cloud Run L4) is left exactly as before: no probe, no new flag, same fingerprint.

use crate::lifecycle::LockRecover;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// One display adapter as the OS lists it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Adapter {
    /// position in the OS list (DXGI enumeration order; render node order on Linux)
    pub index: u32,
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    /// dedicated video memory in bytes (0 when unknown or shared)
    pub dedicated_vram: u64,
    /// software rasteriser (WARP, "Microsoft Basic Render Driver") or a Microsoft virtual adapter: never chosen
    pub software: bool,
    /// Windows adapter LUID (high, low), as `--use-adapter-luid` takes it
    #[serde(skip_serializing_if = "Option::is_none")]
    pub luid: Option<(i32, u32)>,
    /// Linux: the PCI address of the device behind the render node ("0000:01:00.0")
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pci: Option<String>,
}

impl Adapter {
    pub fn vendor(&self) -> &'static str {
        vendor_name(self.vendor_id)
    }
}

pub fn vendor_name(id: u32) -> &'static str {
    match id {
        0x10de => "nvidia",
        0x1002 | 0x1022 => "amd",
        0x8086 => "intel",
        0x1414 => "microsoft",
        0x5143 => "qualcomm",
        0x106b => "apple",
        _ => "other",
    }
}

/// What the user asked for: `MOSIO_GPU` (wins) or `renderer.adapter`; "auto" by default.
#[derive(Clone, Debug, PartialEq)]
pub enum Pref {
    /// the adapter with the most dedicated video memory (a discrete GPU before an integrated one)
    Auto,
    /// the adapter with the least dedicated video memory (the integrated GPU of a hybrid laptop)
    Integrated,
    /// the adapter at this position in the OS list (`mosio caps` shows them)
    Index(u32),
    /// the first adapter of this vendor ("nvidia", "amd", "intel", "qualcomm")
    Vendor(String),
}

impl Pref {
    pub fn parse(s: &str) -> Option<Pref> {
        let s = s.trim().to_ascii_lowercase();
        match s.as_str() {
            "" | "auto" | "discrete" | "high-performance" => Some(Pref::Auto),
            "integrated" | "low-power" => Some(Pref::Integrated),
            _ if s.chars().all(|c| c.is_ascii_digit()) => s.parse().ok().map(Pref::Index),
            "nvidia" | "amd" | "intel" | "qualcomm" => Some(Pref::Vendor(s)),
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        match self {
            Pref::Auto => "auto".into(),
            Pref::Integrated => "integrated".into(),
            Pref::Index(i) => i.to_string(),
            Pref::Vendor(v) => v.clone(),
        }
    }
}

/// The values `renderer.adapter` accepts (checked by `mosio check`).
pub fn valid_setting(s: &str) -> bool {
    Pref::parse(s).is_some()
}

/// The preference in force: `MOSIO_GPU` over the project's `renderer.adapter`; an unreadable value is "auto" plus a note.
pub fn preference(project_setting: &str) -> (Pref, Option<String>) {
    let env = std::env::var("MOSIO_GPU").ok().filter(|v| !v.trim().is_empty());
    let (src, v) = match &env {
        Some(v) => ("MOSIO_GPU", v.as_str()),
        None => ("renderer.adapter", project_setting),
    };
    match Pref::parse(v) {
        Some(p) => (p, None),
        None => (
            Pref::Auto,
            Some(format!("{src} '{v}' is not auto, integrated, an adapter index or a vendor (nvidia, amd, intel, qualcomm); using auto")),
        ),
    }
}

/// Hardware adapters in the order they should be tried for `pref`. Software adapters never appear.
pub fn rank(adapters: &[Adapter], pref: &Pref) -> Vec<Adapter> {
    let mut hw: Vec<Adapter> = adapters.iter().filter(|a| !a.software).cloned().collect();
    // most dedicated memory first; equal memory keeps the OS order
    hw.sort_by(|a, b| b.dedicated_vram.cmp(&a.dedicated_vram).then(a.index.cmp(&b.index)));
    match pref {
        Pref::Auto => hw,
        Pref::Integrated => {
            hw.sort_by(|a, b| a.dedicated_vram.cmp(&b.dedicated_vram).then(a.index.cmp(&b.index)));
            hw
        }
        Pref::Index(i) => hw.into_iter().filter(|a| a.index == *i).collect(),
        Pref::Vendor(v) => hw.into_iter().filter(|a| a.vendor() == v).collect(),
    }
}

/// `--use-adapter-luid` in decimal (`high,low`): Chromium parses decimal, and a hex LUID left WebGL without a context.
pub fn luid_flag(high: i32, low: u32) -> String {
    format!("--use-adapter-luid={high},{low}")
}

/// Whether a WebGL renderer string (`UNMASKED_RENDERER_WEBGL`) is this adapter: no software rasteriser, and the
/// adapter's vendor (or its name) in the string.
pub fn renderer_matches(renderer: &str, a: &Adapter) -> bool {
    let r = renderer.to_ascii_lowercase();
    if ["swiftshader", "llvmpipe", "lavapipe", "basic render", "warp", "software"].iter().any(|k| r.contains(k)) {
        return false;
    }
    let vendor = match a.vendor() {
        "amd" => r.contains("amd") || r.contains("radeon") || r.contains("ati "),
        "qualcomm" => r.contains("qualcomm") || r.contains("adreno"),
        "other" => false,
        v => r.contains(v),
    };
    vendor || (!a.name.is_empty() && r.contains(&a.name.to_ascii_lowercase()))
}

/// The flag sets tried for one adapter, in order, each replacing the profile's single `--use-angle`. Windows: the
/// adapter's LUID; asking for the high-performance GPU; ANGLE on Vulkan (whose device choice follows Dawn's).
pub fn flag_sets(a: &Adapter) -> Vec<(&'static str, Vec<String>)> {
    let mut out = Vec::new();
    if let Some((h, l)) = a.luid {
        out.push(("luid", vec!["--use-angle=d3d11".to_string(), luid_flag(h, l)]));
        out.push(("high-performance", vec!["--use-angle=d3d11".into(), "--force_high_performance_gpu".into()]));
        out.push(("vulkan", vec!["--use-angle=vulkan".into(), "--enable-features=Vulkan".into()]));
    }
    if let Some(pci) = &a.pci {
        out.push((
            "render-node",
            linux_env(a, pci).into_iter().map(|(k, v)| format!("{ENV_FLAG}{k}={v}")).chain(["--use-angle=gl-egl".into()]).collect(),
        ));
    }
    out
}

/// A pseudo-flag the browser launcher turns into an environment variable of the browser process (Linux), never into
/// a command-line argument (cdp::browser_args).
pub const ENV_FLAG: &str = "--mosio-env=";

/// Linux: the environment that makes EGL use this device. NVIDIA through PRIME render offload (glvnd), Mesa drivers
/// through DRI_PRIME with the PCI address.
pub fn linux_env(a: &Adapter, pci: &str) -> Vec<(String, String)> {
    if a.vendor() == "nvidia" {
        vec![
            ("__NV_PRIME_RENDER_OFFLOAD".into(), "1".into()),
            ("__GLX_VENDOR_LIBRARY_NAME".into(), "nvidia".into()),
            ("__EGL_VENDOR_LIBRARY_FILENAMES".into(), "/usr/share/glvnd/egl_vendor.d/10_nvidia.json".into()),
        ]
    } else {
        vec![("DRI_PRIME".into(), format!("pci-{}", pci.replace([':', '.'], "_")))]
    }
}

/// One tried flag set.
#[derive(Clone, Debug, Serialize)]
pub struct Tried {
    pub adapter: String,
    pub set: String,
    pub flags: Vec<String>,
    pub renderer: Option<String>,
    pub matched: bool,
}

/// The adapter a GPU profile uses on this machine and how it got there.
#[derive(Clone, Debug, Serialize)]
pub struct Selection {
    pub preference: String,
    /// the chosen adapter; None = nothing verified (the profile's default flags are used)
    pub adapter: Option<Adapter>,
    /// "luid", "high-performance", "vulkan", "render-node" or "default"
    pub flag_set: String,
    /// flags that replace the profile's `--use-angle` (pseudo-flags for the browser environment included)
    pub flags: Vec<String>,
    /// `UNMASKED_RENDERER_WEBGL` of a page started with these flags
    pub renderer: Option<String>,
    pub tried: Vec<Tried>,
    pub adapters: Vec<Adapter>,
    /// `W_GPU_NOT_SELECTED` text when the wanted adapter could not be verified
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Selection {
    /// The renderer identity for the fingerprint, the cache keys and the canary: vendor and device ids plus the
    /// renderer string, which carries the driver version on Windows ("... D3D11-31.0.15.4617"). Never the LUID, which
    /// changes at every boot.
    pub fn identity(&self) -> String {
        match (&self.adapter, &self.renderer) {
            (Some(a), r) => format!("{}:{:04x}:{:04x}; {}", a.vendor(), a.vendor_id, a.device_id, r.as_deref().unwrap_or(&a.name)),
            (None, Some(r)) => format!("unselected; {r}"),
            (None, None) => "unselected".into(),
        }
    }

    pub fn json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

/// The profile flags with the selection applied: the single `--use-angle` of the WebGL set is replaced.
pub fn apply(flags: &[String], sel: &Selection) -> Vec<String> {
    if sel.flags.is_empty() {
        return flags.to_vec();
    }
    let mut out = Vec::new();
    for f in flags {
        if f.starts_with("--use-angle=") {
            out.extend(sel.flags.iter().cloned());
        } else if !sel.flags.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

/// Flags as they enter the fingerprint: a LUID is a per-boot handle, not an identity (the adapter is in the identity).
pub fn fingerprint_flags(flags: &[String]) -> String {
    flags.iter().map(|f| if f.starts_with("--use-adapter-luid=") { "--use-adapter-luid" } else { f.as_str() }).collect::<Vec<_>>().join(" ")
}

/// The hardware adapters of this machine. Windows: DXGI. Linux: DRM render nodes (sysfs). Elsewhere: none.
pub fn adapters() -> Vec<Adapter> {
    #[cfg(windows)]
    {
        dxgi::adapters()
    }
    #[cfg(target_os = "linux")]
    {
        linux_adapters()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "linux")]
fn linux_adapters() -> Vec<Adapter> {
    let hex = |s: String| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).unwrap_or(0);
    // NVIDIA's dedicated memory per PCI bus id (sysfs has none for the proprietary driver)
    let nv: Vec<(String, u64)> = crate::lifecycle::harden(
        std::process::Command::new("nvidia-smi").args(["--query-gpu=pci.bus_id,memory.total", "--format=csv,noheader,nounits"]),
    )
    .output()
    .ok()
    .filter(|o| o.status.success())
    .map(|o| {
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter_map(|l| {
                let (bus, mib) = l.split_once(',')?;
                Some((bus.trim().to_ascii_lowercase(), mib.trim().parse::<u64>().ok()? << 20))
            })
            .collect()
    })
    .unwrap_or_default();
    let mut nodes: Vec<_> = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .collect();
    nodes.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();
    for (i, e) in nodes.iter().enumerate() {
        let dev = e.path().join("device");
        let rd = |f: &str| std::fs::read_to_string(dev.join(f)).unwrap_or_default();
        let pci = std::fs::canonicalize(&dev).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
        let (vendor_id, device_id) = (hex(rd("vendor")), hex(rd("device")));
        let vram = rd("mem_info_vram_total").trim().parse::<u64>().ok().or_else(|| {
            let bus = pci.as_deref()?.to_ascii_lowercase();
            nv.iter().find(|(b, _)| b.ends_with(&bus)).map(|(_, m)| *m)
        });
        let name = format!("{} {:04x}:{:04x} ({})", vendor_name(vendor_id), vendor_id, device_id, e.file_name().to_string_lossy());
        out.push(Adapter {
            index: i as u32,
            name,
            vendor_id,
            device_id,
            dedicated_vram: vram.unwrap_or(0),
            // virtio/vmware/qxl virtual GPUs and render nodes without a PCI vendor are no GPU to choose
            software: matches!(vendor_id, 0 | 0x1af4 | 0x15ad | 0x1b36 | 0x1234),
            luid: None,
            pci,
        });
    }
    out
}

#[cfg(windows)]
mod dxgi {
    use super::Adapter;
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

    /// DXGI_ADAPTER_FLAG_SOFTWARE
    const SOFTWARE: u32 = 2;

    pub fn adapters() -> Vec<Adapter> {
        // SAFETY: CreateDXGIFactory1 has no preconditions; the returned interface is reference counted by `windows`.
        let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
        let mut out = Vec::new();
        for i in 0..64u32 {
            // SAFETY: `f` is a valid factory; an index past the last adapter returns DXGI_ERROR_NOT_FOUND (the end).
            let Ok(a) = (unsafe { f.EnumAdapters1(i) }) else { break };
            // SAFETY: `a` is a valid adapter returned by EnumAdapters1.
            let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
            let n = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            out.push(Adapter {
                index: i,
                name: String::from_utf16_lossy(&d.Description[..n]).trim().to_string(),
                vendor_id: d.VendorId,
                device_id: d.DeviceId,
                dedicated_vram: d.DedicatedVideoMemory as u64,
                software: d.Flags & SOFTWARE != 0 || d.VendorId == 0x1414,
                luid: Some((d.AdapterLuid.HighPart, d.AdapterLuid.LowPart)),
                pci: None,
            });
        }
        out
    }
}

/// Selections made in this process, per browser binary and preference (a probe costs about two seconds).
fn cache() -> &'static Mutex<HashMap<String, Arc<Selection>>> {
    static C: OnceLock<Mutex<HashMap<String, Arc<Selection>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The WebGL renderer a page reports with these profile flags (`None` when the browser or WebGL is unavailable).
pub type Probe<'a> = dyn FnMut(&[String]) -> Option<String> + 'a;

/// Choose and verify the adapter for a WebGL GPU profile. None = this host needs no choice (macOS, a Linux host with
/// one GPU and no explicit preference): the profile stays exactly as it was.
pub fn select(env: &crate::render::Env, project_setting: &str) -> Option<Arc<Selection>> {
    if cfg!(target_os = "macos") {
        return None;
    }
    let (pref, note) = preference(project_setting);
    let key = format!("{}\n{}", env.chrome.display(), pref.text());
    if let Some(s) = cache().lock_or_recover().get(&key) {
        return Some(s.clone());
    }
    let all = adapters();
    let hw = all.iter().filter(|a| !a.software).count();
    // Linux with a single GPU: nothing to choose, nothing changes (Cloud Run L4)
    if !cfg!(windows) && hw <= 1 && pref == Pref::Auto {
        return None;
    }
    let mut probe = |flags: &[String]| -> Option<String> {
        let mut full = vec!["--use-gl=angle".to_string()];
        full.extend(flags.iter().cloned());
        full.extend(["--ignore-gpu-blocklist".to_string(), "--enable-gpu-rasterization".to_string()]);
        crate::caps::probe_chromium(env, &full).ok().and_then(|v| v["webgl2"]["renderer"].as_str().map(String::from))
    };
    let mut s = choose(&all, &pref, &mut probe);
    s.note = note;
    let s = Arc::new(s);
    cache().lock_or_recover().insert(key, s.clone());
    Some(s)
}

/// The choice itself, with the browser probe passed in (unit-tested with a fake probe). The two best-ranked
/// adapters are tried with each of their flag sets; the first set whose page reports that adapter wins.
pub fn choose(all: &[Adapter], pref: &Pref, probe: &mut Probe) -> Selection {
    let ranked = rank(all, pref);
    let mut tried = Vec::new();
    let mut seen: HashMap<Vec<String>, Option<String>> = HashMap::new();
    // only the wanted adapter: anything short of a verified match keeps the profile's own flags (never an error)
    for a in ranked.iter().take(1) {
        for (set, flags) in flag_sets(a) {
            let renderer = seen.entry(flags.clone()).or_insert_with(|| probe(&flags)).clone();
            let matched = renderer.as_deref().is_some_and(|r| renderer_matches(r, a));
            tried.push(Tried { adapter: a.name.clone(), set: set.into(), flags: flags.clone(), renderer: renderer.clone(), matched });
            if matched {
                return Selection {
                    preference: pref.text(),
                    adapter: Some(a.clone()),
                    flag_set: set.into(),
                    flags,
                    renderer,
                    tried,
                    adapters: all.to_vec(),
                    warning: None,
                    note: None,
                };
            }
        }
    }
    let why = if ranked.is_empty() {
        format!("no hardware display adapter matches '{}'", pref.text())
    } else {
        format!("no flag set made the browser use {} (tried {})", ranked[0].name, tried.len())
    };
    // the renderer the default flags give, so the report names what is really used
    let default_renderer = if ranked.is_empty() { None } else { probe(&[crate::render::GPU_WEBGL_ANGLE.to_string()]) };
    Selection {
        preference: pref.text(),
        adapter: None,
        flag_set: "default".into(),
        flags: Vec::new(),
        renderer: default_renderer,
        tried,
        adapters: all.to_vec(),
        warning: Some(format!("W_GPU_NOT_SELECTED: {why}; the GPU profile uses the browser's default adapter")),
        note: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(index: u32, name: &str, vendor: u32, mib: u64, software: bool, luid: (i32, u32)) -> Adapter {
        Adapter {
            index,
            name: name.into(),
            vendor_id: vendor,
            device_id: 0x1000 + index,
            dedicated_vram: mib << 20,
            software,
            luid: Some(luid),
            pci: None,
        }
    }

    /// a typical Windows laptop: Intel first in DXGI order, then the RTX, then WARP
    fn laptop() -> Vec<Adapter> {
        vec![
            win(0, "Intel(R) Iris(R) Xe Graphics", 0x8086, 128, false, (0, 65020)),
            win(1, "NVIDIA GeForce RTX 3060 Laptop GPU", 0x10de, 6 * 1024, false, (0, 70312)),
            win(2, "Microsoft Basic Render Driver", 0x1414, 0, true, (0, 80000)),
        ]
    }

    #[test]
    fn auto_ranks_the_discrete_gpu_first_and_never_a_software_adapter() {
        let r = rank(&laptop(), &Pref::Auto);
        assert_eq!(
            r.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["NVIDIA GeForce RTX 3060 Laptop GPU", "Intel(R) Iris(R) Xe Graphics"]
        );
        let i = rank(&laptop(), &Pref::Integrated);
        assert_eq!(i[0].vendor(), "intel");
        assert!(i.iter().all(|a| !a.software));
        assert_eq!(rank(&laptop(), &Pref::Vendor("nvidia".into()))[0].index, 1);
        assert_eq!(rank(&laptop(), &Pref::Index(0))[0].vendor(), "intel");
        assert!(rank(&laptop(), &Pref::Index(2)).is_empty(), "WARP by index is still software");
        assert!(rank(&laptop()[2..], &Pref::Auto).is_empty());
    }

    #[test]
    fn luid_is_decimal() {
        assert_eq!(luid_flag(0, 65020), "--use-adapter-luid=0,65020");
        assert_eq!(luid_flag(-1, 4294967295), "--use-adapter-luid=-1,4294967295");
        assert_eq!(flag_sets(&laptop()[1])[0].1, ["--use-angle=d3d11", "--use-adapter-luid=0,70312"]);
    }

    #[test]
    fn preferences_parse() {
        assert_eq!(Pref::parse("AUTO"), Some(Pref::Auto));
        assert_eq!(Pref::parse("integrated"), Some(Pref::Integrated));
        assert_eq!(Pref::parse("1"), Some(Pref::Index(1)));
        assert_eq!(Pref::parse("NVIDIA"), Some(Pref::Vendor("nvidia".into())));
        assert_eq!(Pref::parse("rtx"), None);
        assert!(valid_setting("auto") && !valid_setting("fastest"));
    }

    #[test]
    fn renderer_strings_match_their_adapter_only() {
        let (intel, nv) = (&laptop()[0], &laptop()[1]);
        let nv_r = "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU (0x00002520) Direct3D11 vs_5_0 ps_5_0, D3D11-31.0.15.4617)";
        let in_r = "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics (0x00009A49) Direct3D11 vs_5_0 ps_5_0, D3D11-31.0.101.4502)";
        assert!(renderer_matches(nv_r, nv) && !renderer_matches(nv_r, intel));
        assert!(renderer_matches(in_r, intel) && !renderer_matches(in_r, nv));
        assert!(!renderer_matches("ANGLE (Microsoft, Microsoft Basic Render Driver Direct3D11, D3D11)", nv));
        assert!(!renderer_matches("ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device), SwiftShader driver)", nv));
    }

    #[test]
    fn choose_takes_the_first_verified_set_and_reports_the_rest() {
        let nv_r = "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Laptop GPU Direct3D11, D3D11-31.0.15.4617)";
        let in_r = "ANGLE (Intel, Intel(R) Iris(R) Xe Graphics Direct3D11, D3D11-31.0.101.4502)";
        // the LUID set works: chosen on the first probe
        let mut calls = 0;
        let s = choose(&laptop(), &Pref::Auto, &mut |f: &[String]| {
            calls += 1;
            Some(if f.iter().any(|x| x == "--use-adapter-luid=0,70312") { nv_r } else { in_r }.to_string())
        });
        assert_eq!((s.adapter.as_ref().map(|a| a.index), s.flag_set.as_str(), calls), (Some(1), "luid", 1));
        assert!(s.warning.is_none());
        assert!(s.identity().starts_with("nvidia:10de:1001; ANGLE (NVIDIA") && s.identity().contains("31.0.15.4617"), "{}", s.identity());
        // the LUID is ignored, the high-performance flag works
        let s = choose(&laptop(), &Pref::Auto, &mut |f: &[String]| {
            Some(if f.iter().any(|x| x == "--force_high_performance_gpu") { nv_r } else { in_r }.to_string())
        });
        assert_eq!(s.flag_set, "high-performance");
        assert_eq!(s.tried.len(), 2);
        // integrated: Intel, with its LUID
        let s = choose(&laptop(), &Pref::Integrated, &mut |f: &[String]| {
            Some(if f.iter().any(|x| x == "--use-adapter-luid=0,65020") { in_r } else { nv_r }.to_string())
        });
        assert_eq!(s.adapter.map(|a| a.vendor()), Some("intel"));
        // NVIDIA never verifies (the browser stays on Intel): the old profile, a warning, the renderer really used
        let s = choose(&laptop(), &Pref::Auto, &mut |_: &[String]| Some(in_r.to_string()));
        assert!(s.adapter.is_none() && s.flags.is_empty() && s.flag_set == "default");
        assert!(s.warning.as_deref().is_some_and(|w| w.starts_with("W_GPU_NOT_SELECTED")), "{:?}", s.warning);
        assert_eq!(s.renderer.as_deref(), Some(in_r));
        // nothing verifies: default flags, a warning, and the renderer actually used
        let warp = "ANGLE (Microsoft, Microsoft Basic Render Driver Direct3D11, D3D11)";
        let s = choose(&laptop(), &Pref::Auto, &mut |_: &[String]| Some(warp.to_string()));
        assert!(s.adapter.is_none() && s.flags.is_empty());
        assert!(s.warning.as_deref().is_some_and(|w| w.starts_with("W_GPU_NOT_SELECTED")));
        assert_eq!(s.renderer.as_deref(), Some(warp));
        // only WARP: nothing to try, no probe at all
        let s = choose(&laptop()[2..], &Pref::Auto, &mut |_: &[String]| panic!("no probe without a hardware adapter"));
        assert!(s.warning.is_some() && s.tried.is_empty());
    }

    #[test]
    fn apply_replaces_the_one_angle_flag_and_the_fingerprint_ignores_the_luid() {
        let profile: Vec<String> =
            ["--use-gl=angle", "--use-angle=d3d11", "--ignore-gpu-blocklist", "--enable-gpu-rasterization"].map(String::from).to_vec();
        let mut s = choose(&laptop(), &Pref::Auto, &mut |f: &[String]| {
            Some(if f.iter().any(|x| x.starts_with("--use-adapter-luid=0,70312")) { "ANGLE (NVIDIA, RTX)" } else { "ANGLE (Intel)" }.into())
        });
        let f = apply(&profile, &s);
        assert_eq!(
            f,
            ["--use-gl=angle", "--use-angle=d3d11", "--use-adapter-luid=0,70312", "--ignore-gpu-blocklist", "--enable-gpu-rasterization"]
        );
        let a = fingerprint_flags(&f);
        s.flags[1] = luid_flag(0, 99999); // the same adapter after a reboot
        assert_eq!(fingerprint_flags(&apply(&profile, &s)), a);
        let vk = Selection { flags: vec!["--use-angle=vulkan".into(), "--enable-features=Vulkan".into()], ..s.clone() };
        let with_webgpu: Vec<String> =
            ["--enable-unsafe-webgpu", "--enable-features=Vulkan"].iter().map(|x| x.to_string()).chain(profile).collect();
        let f = apply(&with_webgpu, &vk);
        assert_eq!(f.iter().filter(|x| *x == "--enable-features=Vulkan").count(), 1);
        assert_eq!(f.iter().filter(|x| x.starts_with("--use-angle=")).count(), 1);
    }

    #[test]
    fn a_failed_probe_never_fails_the_render_it_keeps_the_old_profile_flags() {
        let profile: Vec<String> =
            ["--use-gl=angle", "--use-angle=d3d11", "--ignore-gpu-blocklist", "--enable-gpu-rasterization"].map(String::from).to_vec();
        let ok = |s: &Selection| {
            assert!(s.adapter.is_none() && s.flags.is_empty(), "{s:?}");
            assert!(s.warning.as_deref().is_some_and(|w| w.starts_with("W_GPU_NOT_SELECTED")), "{:?}", s.warning);
            // exactly the profile as it was before adapter selection: same flags, same order
            assert_eq!(apply(&profile, s), profile);
            assert_eq!(fingerprint_flags(&apply(&profile, s)), fingerprint_flags(&profile));
        };
        // probe fails / times out / WebGL off: every call returns None
        let mut calls = 0;
        let s = choose(&laptop(), &Pref::Auto, &mut |_: &[String]| {
            calls += 1;
            None
        });
        ok(&s);
        assert!(s.renderer.is_none());
        assert_eq!(calls, 4, "three flag sets for the wanted adapter, then the default flags");
        assert!(s.tried.iter().all(|t| !t.matched && t.renderer.is_none()));
        // the renderer never matches (software fallback)
        ok(&choose(&laptop(), &Pref::Auto, &mut |_: &[String]| Some("ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device))".into())));
        // a preference nothing matches, and no adapters at all (DXGI failed): no probe, old flags
        ok(&choose(&laptop(), &Pref::Vendor("amd".into()), &mut |_: &[String]| panic!("no probe")));
        ok(&choose(&[], &Pref::Auto, &mut |_: &[String]| panic!("no probe")));
    }

    #[test]
    fn linux_offload_environment() {
        let nv = Adapter {
            index: 1,
            name: "nvidia".into(),
            vendor_id: 0x10de,
            device_id: 0x2520,
            dedicated_vram: 6 << 30,
            software: false,
            luid: None,
            pci: Some("0000:01:00.0".into()),
        };
        assert!(linux_env(&nv, "0000:01:00.0").iter().any(|(k, v)| k == "__NV_PRIME_RENDER_OFFLOAD" && v == "1"));
        let amd = Adapter { vendor_id: 0x1002, pci: Some("0000:03:00.0".into()), ..nv };
        assert_eq!(linux_env(&amd, "0000:03:00.0"), [("DRI_PRIME".to_string(), "pci-0000_03_00_0".to_string())]);
        let sets = flag_sets(&amd);
        assert_eq!(sets[0].0, "render-node");
        assert_eq!(sets[0].1, ["--mosio-env=DRI_PRIME=pci-0000_03_00_0", "--use-angle=gl-egl"]);
    }
}
