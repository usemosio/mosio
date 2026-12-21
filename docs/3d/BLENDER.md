# Blender external renderer

Pinned: **Blender 5.2.5 LTS** (`toolchain.lock.json` → `blender`, tarball SHA-256 verified by
`scripts/bootstrap-3d.sh`). Engine ids in 5.x: `BLENDER_EEVEE`, `CYCLES`.

## Render source (`mosio.json`)
```jsonc
"renders": [{
  "id": "hero", "kind": "blender",
  "scene": "blender/speaker.py",      // .blender.json declarative scene (BLENDER-SCENES.md, no code), .py scene script (build(ctx)) or .blend; must be declared in "assets"
  "frames": 90, "width": 1920, "height": 1080,   // default: project size
  "engine": "eevee",                  // "eevee" | "cycles"
  "samples": 12, "camera": "Camera", "transparent": false,
  "device": "cpu",                    // "cpu" | "gpu" (CUDA/OptiX/HIP/oneAPI or E_BLENDER_GPU_UNAVAILABLE; never a silent CPU fallback)
  "output": "png8",                   // "png8" | "png16" | "exr"
  "view": "standard",                 // "standard" (matches HTML sRGB) | "agx" | "filmic"
  "trust": "sandboxed",               // "sandboxed" (default, bubblewrap) | "trusted" (a request, see below)
  "params": { "shot": "turntable" },  // ctx.params for the scene script (part of the key)
  "proxy": { "scale": 0.25, "samples": 4 }, "glb_proxy": false, "timeout_s": 3600
}]
```
For an agent, the declarative form (`"scene": "blender/hero.blender.json"`, [BLENDER-SCENES.md](BLENDER-SCENES.md)) is the
safer and simpler choice: JSON validated by `mosio check`, rendered by the same sandboxed driver, with no project code.

A scene shows it with `<img data-mosio-render="hero" [data-mosio-render-offset="0"] [data-mosio-render-hold="hide"]>`.

## Commands
| Command | |
|---|---|
| `mosio renders P [--render id] [--frames 0,10..20] [--quality final\|proxy] [--status]` | render all / one / selected frames; JSON progress events on stderr |
| `mosio plan P` / `mosio render P` | renders are resolved first (plan: status only; render: missing frames rendered), their keys enter scene keys |
| `mosio inspect3d P --render id --frames 0,45` | cached snapshot inspection (`live: false`) |
| `mosio caps --blender-render-test` | version, engines, Cycles devices per backend, GPU context, 64×36 EEVEE + Cycles test render |

## Job key
`H(schema, Blender version, driver hash, inputs, settings, trust, host)`, where host = Blender binary hash, CPU
architecture/model/vector ISA, the Mesa llvmpipe build (EEVEE on CPU) and the GPU identity (device "gpu"). Inputs = the scene file + every declared asset in the
same top-level directory (a script may read its textures there). Settings = engine, device, samples, camera,
transparency, output, view, fps, frames, size, seed, params, quality, glb_proxy. Artifacts live in
`.mosio/renders/<id>/<key[..16]>/`. Unit-tested: unrelated assets keep the key; inputs, Blender version, quality and
settings change it.

## Process model
- `blender -b [file.blend] --factory-startup -noaudio --disable-autoexec --python-exit-code 3 --python driver.py -- job.json`,
  environment cleared (`PATH`, `HOME`, `LANG` only), own process group (`setsid`).
- Driver (`adapters/blender_driver.py`) loads the scene, applies settings (resolution, fps, film transparency,
  engine/samples/seed, device, view transform, output format, camera), renders exactly the requested frames with
  `write_still`, prints `MOSIO_EVENT {"event":"ready"|"frame"|"proxy"|"done"|"error"}` lines, writes `scene.json`
  (snapshot at first/middle/last frame) and optionally `proxy.glb`.
- Rust side: verified copy of each frame into `frames/`, `frames.jsonl` append (resume), RSS sampling of the whole
  process tree, per-render `timeout_s` (default 3600 s), cancellation through the Phase 0 cancel token (SIGINT/SIGTERM → `E_CANCELLED`, exit 130; also while waiting for the
  job lock and after the renderer closes stdout),
  retry of missing frames after a crash (`--retries`); deterministic scene errors are not retried; `artifact.json` (v2) at
  the end. `mosio render --render-quality proxy` is refused (`E_PROXY_EXPORT`): proxies are preview-only.
- Error codes: `E_BLENDER_MISSING`, `E_BLENDER_VERSION`, `E_BLENDER_LAUNCH`, `E_BLENDER_SCENE_SCRIPT`,
  `E_BLENDER_SCENE_LOAD`, `E_BLENDER_CAMERA`, `E_BLENDER_VIEW`, `E_BLENDER_GPU_UNAVAILABLE`, `E_BLENDER_OUTPUT`,
  `E_BLENDER_TIMEOUT`, `E_BLENDER_CRASHED`, `E_BLENDER_INCOMPLETE`, `E_BLENDER_PROTOCOL`, `E_CANCELLED`,
  `E_BLENDER_UNTRUSTED`, `E_PROXY_EXPORT`, `E_RENDER_FORMAT` (EXR render shown by a scene).

## Trust boundary and containment
`.blend` files and scene scripts are executable code (Python scene scripts, drivers, registered text blocks).
- Always: `--factory-startup` (no user add-ons), `--disable-autoexec` (no auto-run scripts or Python drivers in .blend
  files), cleared environment, no credentials, `PR_SET_PDEATHSIG` (Blender dies with mosio, even on SIGKILL), its own
  process group killed and reaped on every exit path, rlimits (no core dumps, 8 GiB file size, 4096 open files).
- **Host-owned state.** The job directory (`frames.jsonl`, `artifact.json`, `job.json`, `driver.py`, the lock and the
  verified `frames/`) is written only by mosio. The renderer gets a fresh, empty `out/` per launch as its only
  writable path, in a temp directory outside the project and the job directory, deleted when the launch ends on any
  path (renderer leftovers never persist where anything is served or read back). Mosio derives every frame path from the frame index (never from renderer output), opens it with
  `O_NOFOLLOW | O_NONBLOCK`, accepts only a size-bounded regular file with one link, checks it (PNG header and size,
  EXR magic), and copies the bytes into `frames/`, which is what `/_render/` serves. The scene snapshot is
  re-serialised and the GLB proxy validated before they are copied. Renderer events are protocol hints only:
  unrequested frames are `E_BLENDER_PROTOCOL`, unknown error codes become `E_BLENDER_RENDER`, lines are bounded.
- `trust: "sandboxed"` (default): bubblewrap with `--unshare-all --unshare-user --disable-userns --cap-drop ALL`
  (no network, own PID/IPC/user namespace, no capabilities, no nested user namespaces), read-only system dirs and
  Blender install, **only the scene's own directory** visible (read-only), private `/tmp` and `/home`, only `out/`
  writable, `--die-with-parent --new-session`. Without bubblewrap: `E_BLENDER_UNTRUSTED` (refuse, never unsandboxed).
- `trust: "trusted"`: a *request* for no sandbox. The project file cannot grant it: the render stays sandboxed unless
  the operator also passes `--trust-blender` (or sets `MOSIO_TRUST_BLENDER=1`). With the opt-in: no sandbox. The script can do anything the mosio user can, **including writing into the
  project and the job directory** (for example a forged `artifact.json`, which `renders --status` and
  `inspect3d --render` would then read). Only use it for code you trust. What still holds: the renderer's `out/` is
  outside the job directory, frame files are read with `O_NOFOLLOW` from index-derived paths, and resume ignores
  records whose path is not `frames/NNNNNN.ext`; the adversarial fixture passes with the same assertions in both modes.
- The asset origin never serves `/.mosio/...` and never follows symlinks (O_NOFOLLOW + canonical-root check), so a
  link planted anywhere in the project cannot pull a host file into a page (fixture `f4-route-leak`).
- Verified by fixtures: `f2-blender-escape` (writes into the project and `/root`, reading `/etc/shadow`, listing
  `/root`, TCP connect: all blocked) and `f3-blender-symlink`, one attack per run: planted symlink + fake host state
  (`E_BLENDER_OUTPUT` from O_NOFOLLOW, nothing recorded, no `out/` left, host file untouched), an unrequested frame
  (`E_BLENDER_PROTOCOL`), an unknown error code (mapped to `E_BLENDER_RENDER`), and a traversal `file` field (ignored:
  the frame is recorded as `frames/000000.png`).
- **This is local containment, not a multi-tenant boundary.** There is no seccomp filter and no cgroup CPU/memory
  limit (only the timeout bounds runtime), and the kernel attack surface is the host's. Do not run third-party scenes
  for other users on shared infrastructure until a VM/gVisor boundary exists.
- blender-mcp (MIT) exposes `exec()` of arbitrary code over a local socket; not used as a runtime dependency.

## Headless GPU facts (RUN VERIFIED, Daytona, AMD EPYC 4 vCPU, no GPU)
- EEVEE renders without a display: Blender's background mode falls back to a headless EGL context on Mesa
  **llvmpipe** (OpenGL 4.5 core). Three harmless `EGL_BAD_MATCH` messages are printed before the fallback succeeds.
- Under Xvfb the first EEVEE frame was faster (5.9 s vs 16 s for a 160×90 test, mostly shader compilation).
- Cycles: CPU device only (CUDA/OptiX/HIP/oneAPI libraries absent); `METAL` is not an enum value on Linux.
- Vulkan backend (`--gpu-backend vulkan`) on lavapipe: see ENVIRONMENT.md.
