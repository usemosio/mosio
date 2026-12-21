//! Chromium flags of a project's renderer profile (docs/3d/RENDERERS.md), per OS.

/// ANGLE backend of a WebGL GPU profile: EGL on Linux (validated on NVIDIA through glvnd), Direct3D 11 on Windows,
/// where EGL over desktop GL does not exist and ANGLE fell back to WARP ("Microsoft Basic Render Driver", software),
/// Metal on macOS, where neither EGL nor Vulkan exists and the Linux flags left WebGL without a context.
pub const GPU_WEBGL_ANGLE: &str = if cfg!(windows) {
    "--use-angle=d3d11"
} else if cfg!(target_os = "macos") {
    "--use-angle=metal"
} else {
    "--use-angle=gl-egl"
};

/// Flags of a WebGPU-only GPU profile: Dawn on Vulkan with ANGLE on Vulkan (Linux, Windows); on macOS Dawn uses Metal
/// on its own, so there ANGLE goes to Metal too and the Vulkan feature (absent on macOS) is not asked for.
const GPU_WEBGPU_ONLY: &[&str] = if cfg!(target_os = "macos") {
    &["--enable-unsafe-webgpu", "--use-angle=metal", "--ignore-gpu-blocklist"]
} else {
    &["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=vulkan", "--ignore-gpu-blocklist"]
};

/// With WebGL on the GPU as well, the WebGL set below brings the one `--use-angle`.
const GPU_WEBGPU_WITH_WEBGL: &[&str] =
    if cfg!(target_os = "macos") { &["--enable-unsafe-webgpu"] } else { &["--enable-unsafe-webgpu", "--enable-features=Vulkan"] };

/// The flags of GPU raster (and WebGL on the GPU): hardware ANGLE on this OS's backend, the blocklist ignored, GPU
/// rasterisation on. Shared by `renderer.webgl = "gpu"`, `renderer.raster = "gpu"` and the raster probe, so all three
/// launch the browser the same way.
pub fn gpu_raster_flags() -> Vec<String> {
    let mut f = vec!["--use-gl=angle", GPU_WEBGL_ANGLE];
    // a dual-GPU Mac (integrated + discrete) would otherwise render on the integrated GPU
    if cfg!(target_os = "macos") {
        f.push("--force_high_performance_gpu");
    }
    f.extend(["--ignore-gpu-blocklist", "--enable-gpu-rasterization"]);
    f.into_iter().map(String::from).collect()
}

/// Browser flags for a project's renderer profile. The baseline profile adds none, so existing keys do not change.
pub fn profile_flags(p: &crate::project::Project) -> Vec<String> {
    let mut f = Vec::new();
    if let Some(r) = &p.renderer {
        match r.webgpu.as_str() {
            // Dawn on SwiftShader Vulkan (CPU). Like --enable-unsafe-swiftshader, for trusted content only.
            // MOSIO_WEBGPU_FLAGS (space-separated) replaces this set for experiments; it still enters the fingerprint
            "swiftshader" => match std::env::var("MOSIO_WEBGPU_FLAGS") {
                Ok(v) => return v.split_whitespace().map(String::from).collect(),
                Err(_) => f.extend([
                    "--enable-unsafe-webgpu",
                    "--enable-features=Vulkan",
                    "--use-vulkan=swiftshader",
                    "--use-webgpu-adapter=swiftshader",
                ]),
            },
            // Exactly one --use-angle per profile (two made the result depend on flag order): a WebGPU-only GPU profile
            // keeps ANGLE on Vulkan; with WebGL on the GPU too, ANGLE goes over EGL (below). Dawn picks the Vulkan ICD
            // itself either way. Single-profile flag lists are unchanged, so their fingerprints are too.
            "gpu" if r.webgl == "gpu" => f.extend(GPU_WEBGPU_WITH_WEBGL.iter().copied()),
            "gpu" => f.extend(GPU_WEBGPU_ONLY.iter().copied()),
            _ => {}
        }
        if r.webgl == "gpu" {
            return f.into_iter().map(String::from).chain(gpu_raster_flags()).collect();
        }
    }
    f.into_iter().map(String::from).collect()
}
