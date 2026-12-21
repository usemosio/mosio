# Mosio 3D: architecture

Mosio Core stays authoritative for the frame clock, project format, revision and asset identity, render planning,
cache, inspection and export. 3D adds **no second timeline, scheduler, project model or playback engine**:

```text
mosio.json ── scenes[] (HTML, Chromium) ──────────────┐
          └── renders[] (Blender jobs) ── artifact ───┤  <img data-mosio-render="id">
                                                       ▼
              Core: plan → keys → cache → ScenePage (pinned Chromium, BeginFrame) → encode → MP4
                         ▲                     │
   mosio-three (Three.js inside the page, ─────┘ frame-driven via __mosio.onSeek)
```

| Piece | Where | Role |
|---|---|---|
| `mosio-three` adapter | `crates/mosio/src/adapters/mosio-three.js`, served at `/_lib/mosio-three@0.1.0/` (embedded; part of the renderer fingerprint) | Three.js scenes as a pure function of the frame ([THREE-ADAPTER.md](THREE-ADAPTER.md)) |
| Render sources | `renders[]` in `mosio.json`, `crates/mosio/src/blender.rs`, driver `adapters/blender_driver.py` | Blender as a process-isolated external renderer ([BLENDER.md](BLENDER.md)) |
| Render artifacts | `.mosio/renders/<id>/<input_key16>/` + `artifact.json` (`mosio.render-artifact/2`) | Content-keyed frames + metadata; consumed by scenes, and by Native Media later ([RENDER-ARTIFACTS.md](RENDER-ARTIFACTS.md)) |
| glTF analysis | `crates/mosio/src/gltf.rs`, `mosio assets3d` | Dependencies, identity, hierarchy, ids, bounds, clips ([ASSETS.md](ASSETS.md)) |
| Capabilities | `crates/mosio/src/caps.rs`, `mosio caps`, `requires[]`, `renderer{}` | Measured capabilities; typed failure instead of silent fallback ([RENDERERS.md](RENDERERS.md)) |
| Inspection | `crates/mosio/src/inspect3d.rs`, `mosio inspect3d` | Live (Three.js) vs cached (Blender) inspection ([INSPECTION.md](INSPECTION.md)) |
| UI | `packages/ui-3d`, `apps/3d-playground` | Reusable inspector components on the Penguin tokens ([UI.md](UI.md)) |

## Why Blender frames go through Chromium
A Blender render is an *input* to a scene, like an image sequence: the scene shows it with `<img data-mosio-render>`,
the runtime sets the frame per seek, the frame-ready barrier fully decodes it, and HTML typography, CSS effects and
transitions compose on top with the existing pipeline. Consequences:

- One timeline, one export path, one cache. The scene key contains the render's artifact key, so a Blender change
  re-renders exactly the scenes that show it, and an HTML edit next to a Blender render re-renders only that scene
  (RUN VERIFIED, `hybrid-export-incremental`).
- This is not a new compositor. When the Native Media compositor exists, it can read the same artifact directly
  (EXR, premultiplied alpha, linear light) without Chromium. The contract for that is in RENDER-ARTIFACTS.md.
- Limit: Chromium shows 8-bit sRGB images, so the in-scene path is display-referred. EXR output is produced for
  external compositors only.

## Determinism model
- Three.js: Core's canonical history (every frame is "frame f of a sequential run from frame 0 on a fresh page")
  already makes captured pixels independent of request order. The adapter additionally makes the **scene state** a pure
  function of `t`, so interactive scrubbing in a live preview shows the same state as export (RUN VERIFIED, `seek-safety`).
- Blender: frames are rendered once per content key and then served from the artifact; repeat renders were compared
  for bit-equality (`scripts/3d-benchmark.sh` measures it). Cycles uses a fixed seed (`use_animated_seed = false`).

## Not built (by design)
No native Rust 3D renderer (wgpu/Bevy): no demonstrated need, and Three.js-in-Chromium + Blender cover
browser-native and offline-quality 3D. No 3D editor application, no Player, no compositor, no asset management platform.
