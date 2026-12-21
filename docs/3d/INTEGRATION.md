# 3D integration with the Core, media and the SDK

## Core changes made for 3D
All are additive; projects without 3D fields keep their keys, except that the **renderer fingerprint changes once**
because `runtime.js` gained two small APIs and the embedded adapter is hashed into it (every cache entry re-renders
once after upgrading).
| File | Change |
|---|---|
| `project.rs` | optional `renderer`, `requires`, `renders` (validated, stable codes) |
| `runtime.js` | `__mosio.fail(code, detail)`, `__mosio.seed`, `<img data-mosio-render>` binding |
| `compile.rs` | `/_lib/name@ver/` found anywhere; `.js/.mjs` scanned; glTF external URIs; `data-mosio-render` → `renders`; `E_UNKNOWN_RENDER` |
| `render.rs` | `SceneCtx.renders`; `Env.{extra_flags, renders, render_keys, lock}`; `profile_flags`, `Env::for_project`; fingerprint includes embedded libs |
| `cdp.rs` | hardware ANGLE profile drops the software-only flags |
| `server.rs` | embedded `/_lib/mosio-three@0.1.0/`; `/_render/<id>/`; glTF/HDR/EXR/WASM MIME types |
| `export.rs` | scene key gets `renders` only for scenes that show one; `Opts.render_quality` |
| `inspect.rs`, `main.rs` | project env via `blender::project_env`; new commands `caps`, `inspect3d`, `renders`, `assets3d` |
| `doctor.rs`, `bootstrap.sh`, lock | whole-tree libraries (`file_at`, `extract_dirs`); three 0.187.0; Blender 5.2.5 |

## Native media
- **Dependency:** the external-renderer artifact contract. The Blender writer emits `mosio.render-artifact/2` with explicit alpha,
  colour, rational timestamps, frame hashes, renderer version, inputs and revision.
- **What native media needs:** read the manifest; honour `alpha`, `color.transfer`, `timebase`; key compositing on
  artifact `key`. EXR (`output: "exr"`) exists for them; Mosio's in-scene path uses PNG.
- **Boundary:** we did not build a compositor. The HTML-over-Blender fixture uses the existing Chromium pipeline.

## SDK / Player
- **Dependency:** Player extension points for (a) a live-iframe provider and (b) selection overlays.
- **Provided:** live-mode `postMessage` contract (`mosio:seek|play|pause`, `mosio3d:pick|inspect`), inspection JSON
  (`inspect3d`), `@mosio/ui-3d` components; types in `packages/ui-3d/src/types.ts`.
- **Open item that affects 3D:** `mosio serve` (warm pages). A served preview origin would let the live
  provider load scenes with the pinned `/_lib/` (today the playground bundles the files).
- **Boundary:** no Player was implemented; the playground scrubber is labelled as an engineering control.

## Studio shell / ACP agent host
Not owned. `Inspector3DPanel` and `ObjectTree` are designed to drop into the Studio Inspector Panel and left column;
"Ask the agent" is a callback.

## Blockers and open items
| Item | Status |
|---|---|
| GPU host for WebGL-on-GPU, WebGPU-on-GPU, EEVEE on GPU, Cycles OptiX/CUDA | **Not provisioned** (needs approval). Profiles are implemented and refused on CPU hosts. |
| Production sandbox for untrusted Blender scenes | bubblewrap posture only (no seccomp/cgroups); a VM/gVisor boundary is needed before hosting third-party scenes. |
| Blender GPL and driver script | legal review item before any distribution (LICENSES.md). |
| Core: output preset `scale` > 1 | `--preset uhd` (scale 3) captured 1280×720 and failed `E_CAPTURE` ; affects any project, not only 3D. Needs a Core fix in capture/DSF handling. |
| three.js WebGPURenderer on SwiftShader | `Instance dropped in popErrorScope`; raw WebGPU works. Re-test on a GPU host and with newer three/Chromium. |
| Artifact v2 | the 3D writer switches to v2 after the schema file is published. |
| Selection | 3D picks still use the provisional `mosio3d:*` messages (now parent-only); selection/2 3D target pending in the SDK. |
