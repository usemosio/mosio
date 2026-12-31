# Renderer profiles and capability negotiation

## Chromium renderer profile (`renderer` in mosio.json)
```jsonc
"renderer": { "webgl": "swiftshader" | "gpu", "webgpu": "off" | "swiftshader" | "gpu", "adapter": "auto" | "integrated" | "<vendor>" | "<index>" },
"requires": ["webgl2", "webgpu", "blender", "blender-eevee", "blender-cycles", "gpu"]
```
| Profile | Flags added to the Chromium baseline | Status |
|---|---|---|
| (absent) = baseline | none: `--disable-gpu --use-angle=swiftshader --enable-unsafe-swiftshader` + the determinism flags | WebGL 1/2 on SwiftShader Vulkan (RUN VERIFIED); WebGPU: **no adapter** (RUN VERIFIED) |
| `webgpu: "swiftshader"` | `--enable-unsafe-webgpu --enable-features=Vulkan --use-vulkan=swiftshader --use-webgpu-adapter=swiftshader` | WebGPU adapter `google / swiftshader`, `isFallbackAdapter: true`, device creation, shader modules and error scopes OK (RUN VERIFIED). **three.js WebGPURenderer fails on this adapter** with `OperationError: Instance dropped in popErrorScope` (known blocker, BENCHMARKS.md) |
| `webgpu: "gpu"` | `--enable-unsafe-webgpu --enable-features=Vulkan --use-angle=vulkan --ignore-gpu-blocklist` (macOS: `--enable-unsafe-webgpu --use-angle=metal --ignore-gpu-blocklist`, no Vulkan there); drops `--disable-gpu`, `--use-angle=swiftshader`, `--enable-unsafe-swiftshader` | Pilot on an NVIDIA L4 (Cloud Run): renders on the GPU, deterministic. Refused unless a GPU is found (nvidia-smi device or DRM render node); mosio-three fails with `E_GPU_FALLBACK` when the WebGPU adapter is a fallback/software adapter or cannot be identified |
| `webgl: "gpu"` | `--use-gl=angle --use-angle=gl-egl --ignore-gpu-blocklist --enable-gpu-rasterization` (Windows: `--use-angle=d3d11`, macOS: `--use-angle=metal --force_high_performance_gpu` instead of `gl-egl`; the adapter flags of "Choosing the GPU" below replace the `--use-angle`); drops all three software flags | Pilot on an NVIDIA L4: ANGLE over EGL picks the NVIDIA driver through glvnd, deterministic. Windows has no EGL over desktop GL: with `gl-egl` ANGLE fell back to WARP ("Microsoft Basic Render Driver", software), so the Windows profile uses Direct3D 11. Refused unless a GPU is found; mosio-three fails with `E_GPU_FALLBACK` if WebGL still reports SwiftShader/llvmpipe/WARP |
| both `"gpu"` | `--enable-unsafe-webgpu --enable-features=Vulkan` + the `webgl: "gpu"` set: exactly one `--use-angle` (`gl-egl`); Dawn uses the Vulkan ICD itself | earlier versions passed `--use-angle=vulkan` and `--use-angle=gl-egl` together, which made the result depend on flag order |

- Profile flags enter the renderer fingerprint (`Env::for_project`), and hardware profiles also add the GPU identity
  (name + driver, or PCI ids), so profiles and different GPUs never share cache entries; the baseline profile leaves
  every existing key unchanged.
- `--enable-unsafe-webgpu` and `--enable-unsafe-swiftshader` are for **trusted content only** (Chromium docs); same
  posture as the Chromium baseline (the PoC environment is not a sandbox for untrusted compositions).
- `renderer.canary` (`"auto"`, `"exact"` or `"tolerance"`) picks the determinism canary comparison (`auto` is exact on
  CPU/SwiftShader and, on a GPU profile, accepts noise below 2/255 at once and larger differences within the tolerance
only when fresh pages disagree; either way the render warns `W_CANARY_WITHIN_TOLERANCE`); a GPU profile also
  hardens mosio-three (no MSAA by default, highp, per-frame buffer reset, `gl.finish`): docs/REPRODUCIBILITY.md.
- GPU profiles change pixels (different rasteriser) and their determinism is unmeasured: they are opt-in and must be
  re-validated with `scripts/stress-frames.sh` + `scripts/3d-acceptance.sh` on the GPU host before use.

On macOS the GPU profiles once got the Linux flags (`gl-egl`, Vulkan): WebGL had no context at all
(`Error creating WebGL context`) and caps' `webgl-gpu` reported no WebGL. macOS uses ANGLE on Metal; the macOS CI
smoke job checks it on the runner's Metal GPU (`scripts/gpu-webgl-check.sh`: a hardware WebGL 2 context in caps, and
a plain WebGL canvas captured with the GPU profile). The same script checks a Windows or Linux GPU machine by hand.

## GPU raster of 2D pages (`renderer.raster`, `MOSIO_RASTER`)
Chromium rasterises every page, not only WebGL ones. On the software baseline an SVG `feGaussianBlur`, a blur on a
camera move or a few hundred layers cost most of a render (`profile.stages`:
a 1080x1920 60 fps cut with glows and about 90 particles took 54-71 s on software raster and 26.7 s on an Intel
integrated GPU). `renderer.raster` chooses who rasterises:

| `renderer.raster` | meaning |
|---|---|
| `"auto"` (default) | the GPU when this machine has a real one, else the CPU |
| `"gpu"` | always the GPU flag set (`--use-gl=angle`, the OS's ANGLE backend, `--ignore-gpu-blocklist`, `--enable-gpu-rasterization`) |
| `"cpu"` | always the software baseline |

`MOSIO_RASTER=cpu|gpu` overrides the project (use `cpu` to render bit-for-bit as on a machine without a GPU).
`renderer.webgl = "gpu"` and `renderer.webgpu = "gpu"` keep their meaning and imply GPU raster. A project that draws
three.js WebGL on the CPU baseline stays on the CPU under `auto` (its SwiftShader pixels are the deterministic ones); set
`renderer.raster = "gpu"` to move it.

**The probe (`auto`).** Once per machine and browser, Mosio launches the browser with the GPU flag set and reads the
WebGL renderer string. Hardware means a context exists and the string does not name SwiftShader, llvmpipe, lavapipe,
"software" or "Basic" (Microsoft Basic Render Driver). On Linux the probe only runs when `/dev/dri/renderD*` exists;
Windows uses Direct3D 11 and macOS Metal, as for `webgl: "gpu"`. The answer is kept in `raster-probe.json` in the
Mosio home, keyed by the browser, the OS and the GPU identity, so a new driver or GPU probes again. A probe that cannot
start the browser is not kept and the render uses the CPU. Cloud images have no GPU, so they keep CPU raster. On a
machine with several GPUs the adapter is chosen as for `webgl: "gpu"` ("Choosing the GPU" below).

**Reporting and caches.** `execution.browser.raster` is `"gpu"` or `"cpu"`, `raster_reason` says why (the setting, or
what the probe found) and `raster_renderer` is the renderer string the probe saw. The GPU flags and the GPU identity
join the renderer fingerprint, which is part of every scene cache key, so a CPU cache entry is never reused for GPU
output (and the baseline fingerprint is unchanged). GPU raster is not bit-exact across drivers: the determinism canary
treats it like a GPU WebGL profile (above).

**Default quality.** GPU raster does not change the quality: a defaulted `mosio render` is `master` (JPEG q95
screenshots piped to FFmpeg, docs/RENDER.md) on every platform. Screenshot capture with GPU raster measured near
another engine's GPU render (26.7 s with PNG, JPEG is faster than PNG). `--quality` and `MOSIO_QUALITY` still win.
Worker counts are not changed by raster.

## Choosing the GPU (`renderer.adapter`, `MOSIO_GPU`)
On a hybrid laptop (Intel Iris Xe + NVIDIA RTX 3060) ANGLE on Direct3D 11 takes DXGI adapter 0, the integrated GPU:
the `webgl-gpu` profile rendered on Intel while `renderer_identity` said NVIDIA (it came from `nvidia-smi`). The engine
now picks and verifies the adapter for the WebGL GPU profile:

- **Windows:** DXGI lists the adapters (`EnumAdapters1`); software ones (flag `SOFTWARE`, vendor `0x1414` "Microsoft
  Basic Render Driver") are dropped, the rest are ranked by dedicated VRAM. For the best one, flag sets are tried in
  order until a page's `UNMASKED_RENDERER_WEBGL` names that adapter: `luid` (`--use-angle=d3d11
  --use-adapter-luid=<high>,<low>`, **decimal**: hex disables WebGL), `high-performance` (`--use-angle=d3d11
  --force_high_performance_gpu`), `vulkan` (`--use-angle=vulkan --enable-features=Vulkan`). About 2 s per probe, once
  per process.
- **Linux with several GPUs:** DRM render nodes (sysfs; VRAM from `mem_info_vram_total` or `nvidia-smi`); the chosen
  device is selected through the browser's environment (`__NV_PRIME_RENDER_OFFLOAD`/`__GLX_VENDOR_LIBRARY_NAME`/
  `__EGL_VENDOR_LIBRARY_FILENAMES` for NVIDIA, `DRI_PRIME=pci-…` for Mesa) with `--use-angle=gl-egl`. A Linux host with
  one GPU (Cloud Run L4) is unchanged: no probe, same flags, same fingerprint.
- **macOS:** no probe; the WebGL GPU profile adds `--force_high_performance_gpu` (the discrete GPU of a dual-GPU Mac).
- **Preference:** `"renderer": { "adapter": … }` in mosio.json, overridden by the `MOSIO_GPU` environment variable:
  `auto` (default: most dedicated VRAM), `integrated` (least), a vendor (`nvidia`, `amd`, `intel`, `qualcomm`)
  or an adapter index (as listed in caps). An invalid `MOSIO_GPU` falls back to `auto` with a note; an invalid
  `renderer.adapter` is `E_RENDERER_PROFILE`.
- **Report:** `mosio caps` → `chromium["webgl-gpu"].selected_adapter` (name, vendor, LUID `high,low`, dedicated VRAM,
  flag set, flags, renderer) plus `tried[]` and `adapters[]`; `mosio doctor` → `gpu.adapter` (Chromium only; `mnext.webgl` is mnext's card); render.json →
  `execution.renderer.gpu_adapter`. `renderer_identity` (fingerprint, cache keys, canary) is the chosen adapter's
  vendor and device ids plus its WebGL renderer string, which carries the driver version; the per-boot LUID is not part
  of it.
- **Never an error:** when the wanted adapter cannot be verified (probe failed or timed out, WebGL off, renderer does
  not match, no adapter matches the preference, DXGI unavailable) the profile keeps its own flags exactly as before
  (Windows: `--use-angle=d3d11`, the browser's default adapter) and caps, doctor and render say
  **`W_GPU_NOT_SELECTED`** (a warning) with the renderer actually used.

## WebGL present by readback (GPU profiles)
On a hardware GPU profile a plain WebGL canvas (three.js `WebGLRenderer` without mosio-three, raw WebGL) drawn from
`__mosio.onSeek` was not always composited into the captured frame: on Windows (RTX 3060) the canvas came out empty
and `drawImage` of it kept showing frame 0, while `gl.readPixels` returned the right image. So on every GPU profile the
runtime presents WebGL canvases itself: `getContext("webgl"|"webgl2")` gets `preserveDrawingBuffer: true`, and after
each seek (once the frame's async work has settled) every WebGL canvas is read with `readPixels` into a 2D canvas laid
exactly over it (same border box, border, padding, background, transform, opacity, filter, z-index; marked
`data-mosio-mirror`). The WebGL canvas keeps its place in the layout with `visibility: hidden`, so scripts keep their
reference and nothing moves. No scene code changes, no manual `readPixels` → `putImageData` workaround.
- `data-mosio-present="compositor"` on a canvas opts out (the browser composites it as on the CPU baseline);
  `data-mosio-present="readback"` opts in on any profile.
- CI checks the path on SwiftShader (no GPU on the runners): `scripts/gl-readback-check.sh` renders
  `fixtures/gl-readback` both ways and requires identical bytes and changing frames (Linux `ci-frames`, Windows smoke).
  The GPU itself is verified by hand on the GPU machine (the Windows report's steps).

## No silent fallback
| Situation | Result |
|---|---|
| `backend: "webgpu"` in mosio-three, no adapter (e.g. baseline profile) | `E_BACKEND_UNAVAILABLE` (RUN VERIFIED) |
| WebGPURenderer initialised its WebGL 2 fallback | `E_BACKEND_UNAVAILABLE` (never rendered with a different backend) |
| `requires: ["webgpu"]` with `renderer.webgpu: "off"` | `E_CAPABILITY_UNAVAILABLE` before any frame |
| `requires: ["gpu"]` / GPU profile on a CPU host | `E_CAPABILITY_UNAVAILABLE` |
| `webgpu: "gpu"` and WebGPU's adapter is a fallback/software adapter, or exposes no identity (also via `requestAdapterInfo()`) | `E_GPU_FALLBACK` before the renderer is created (the message says which). The check requests the adapter with the options three.js uses; on a multi-GPU host the browser could hand three another adapter, so `inspect3d` reports the adapter that was checked |
| render source with `device: "gpu"` and no Cycles GPU device | `E_BLENDER_GPU_UNAVAILABLE` (no CPU fallback) |
| Blender missing / other version | `E_BLENDER_MISSING` / `E_BLENDER_VERSION` |

## `mosio caps`
Host (OS, CPU, memory, `/dev/dri`, `nvidia-smi`, `vulkaninfo`; on Windows the hardware `display_adapters` from the
registry), `gpu_present` (the same test as the GPU profiles: an nvidia-smi device, a DRM render node on Linux, a
hardware display adapter on Windows, any Mac; a bare `/dev/dri` directory does not count), Chromium per profile (WebGL 1/2 renderer string,
limits, MSAA samples, compressed formats; WebGPU adapter (high-performance), features, limits), Blender (version,
engines, Cycles devices per backend, GPU context backend/renderer, optional EEVEE + Cycles test render), and with
`--project` the result of `requires` plus `suggestions`: `W_WEBGL_ON_CPU` when the project uses three.js on the CPU
baseline and this machine has a GPU (`mosio check` reports the same warning).
- **GPU profiles** (`chromium["webgl-gpu"]`, `chromium["webgpu-gpu"]`) are probed when the host has a GPU, or with
  `--gpu-profiles`. Each carries `software: {webgl, webgpu}`: `true` means that profile would render in software
  (SwiftShader/llvmpipe, a fallback adapter or an unidentifiable one) and mosio-three would fail it with
  `E_GPU_FALLBACK`. `gpu_profiles_probed` says whether they ran.
- **Cycles devices** are listed per backend Cycles knows (CUDA, OPTIX, HIP, ONEAPI, METAL; a backend this Blender
  build lacks is left out; an empty list = no device). `compute_device_type` is a dynamic enum whose RNA items are
  empty in background mode, which is why older versions reported `{}`. With `--blender-render-test`, each backend
  that has devices also renders one Cycles frame on the GPU (`render_CYCLES_<BACKEND>`), and `gpu_context.software`
  says whether EEVEE's headless context is a software rasteriser.

## WebGL vs WebGPU
WebGL 2 is the compatibility baseline: deterministic under Mosio's BeginFrame capture on SwiftShader, MSAA ×4,
shadows (PCF soft), transparency, IBL (PMREM RoomEnvironment), 8192² max texture/renderbuffer (so 4K output works).
WebGPU via SwiftShader works as an explicit profile; it is a CPU fallback adapter, so its value today is
compatibility (TSL/node materials, compute) rather than speed. Measured numbers and visual differences:
`scripts/3d-benchmark.sh`.
