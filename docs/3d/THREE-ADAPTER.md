# mosio-three: deterministic Three.js adapter

```html
<script type="importmap">{"imports":{"three":"/_lib/three@0.187.0/build/three.module.js",
  "three/webgpu":"/_lib/three@0.187.0/build/three.webgpu.js","three/addons/":"/_lib/three@0.187.0/examples/jsm/"}}</script>
<script type="module">
import * as THREE from "three";
import { createStage, span, ease } from "/_lib/mosio-three@0.1.0/mosio-three.js";
await createStage({
  THREE, canvas: document.getElementById("c"), backend: "webgl", shadows: true, background: "#0b0d12",
  async setup(ctx) {                                   // runs under a frame-ready handle
    await ctx.roomEnvironment(0.5);                    // IBL without an HDR file
    const g = await ctx.load.gltf("/assets/speaker.glb", { prefix: "speaker" });   // ids from node names / extras.mosioId
    ctx.scene.add(g.scene);
    ctx.clips(g, [{ clip: "spin", start: 0, end: 6, loop: "repeat", fadeOut: 0.5 }]);
    ctx.label(document.getElementById("lab"), "speaker/pcb", { anchor: "left" });
  },
  update(t, frame, ctx) { ctx.get("speaker").rotation.y = t * 0.5; },        // pure function of t
});
</script>
```
`mosio.json`: `"libraries": ["three@0.187.0", "mosio-three@0.1.0"]` (the dependency scanner finds `/_lib/...` in
import maps and module imports; undeclared libraries fail `mosio check` with `E_UNDECLARED_LIBRARY`).

## Rules the adapter enforces
| Rule | How |
|---|---|
| Time only from Mosio | `update(t, frame)` runs synchronously inside `__mosio.onSeek`; no `requestAnimationFrame`, no `Clock` (deprecated since r183 anyway). Render happens once per seek, then Core captures with BeginFrame. |
| Assets ready before frame 0 | `setup()` runs under `__mosio.delayFrame("three:setup")`; programs are precompiled with `renderer.compile()` and textures uploaded with `initTexture()`. |
| Typed asset failures | Loader errors and textures GLTFLoader would silently skip (`LoadingManager.onError`) call `__mosio.fail("E_ASSET_MISSING" \| "E_ASSET_DECODE", …)`: the frame fails with that code (RUN VERIFIED, fault `f1-missing-texture`). |
| Seek-safe clips | `ctx.clips()` sets every action's `time` and `weight` from `t` (fade in/out, `once`/`repeat`/`pingpong`, speed, offset, hold), then `mixer.update(0)` and writes every bound property from the mixer's result. three only writes a property when the clip value changed, so without that write a bone that scene code also adjusts (a procedural tweak on top of a clip) would keep its last tweak whenever the clip holds, and a frame would depend on the frames before it. The rule for scene code: set tweaks in `update(t)` after the clips (the adapter applies clips first), as a function of `t`, never accumulating from the previous value; `fixtures/3d/t3-clip-tweak` fails the scene (`E_CLIP_STATE`) if re-applying the same time does not give the same bone value. `AnimationMixer` fades are not used: after a fade completes the mixer disables the action, so seeking back is not restorable. |
| Seek-safe simulation | `ctx.simulation({ hz, init, step, snapshotEvery })`: fixed steps from t = 0, snapshots every N steps, its own seeded RNG whose state is part of each snapshot. `sim.at(t)` is order-independent. Rapier/physics engines plug in the same way (snapshot = `world.takeSnapshot()`); not bundled. |
| Seeded randomness | `ctx.rng(name)` = mulberry32 seeded from the scene seed and `name`; `Math.random` is already replaced by Core. |
| Explicit backend | `backend: "webgl"` (WebGLRenderer, baseline), `"webgpu"` (WebGPURenderer with the WebGPU backend only), `"webgl2-node"` (WebGPURenderer + `forceWebGL`, for TSL/node materials on WebGL 2, chosen explicitly). WebGPU without an adapter, or a WebGPURenderer that initialised its WebGL 2 fallback, fails with `E_BACKEND_UNAVAILABLE` (RUN VERIFIED). |
| GPU completion | WebGPU frames wait for `device.queue.onSubmittedWorkDone()` under a frame handle before capture. |
| Disposal | `__mosio3d.dispose()` / `pagehide` disposes geometries, materials, textures, environment, decoders, renderer; returns `renderer.info.memory` before/after (RUN VERIFIED: 0 geometries and 0 textures after). |

## Pitfall found while building it (RUN VERIFIED)
`WebGLRenderer.compileAsync()` polls `KHR_parallel_shader_compile` with `setTimeout`. Mosio's timers are virtual (they
advance only on seek), so awaiting it inside setup never resolves and every scene timed out with
`E_BARRIER_TIMEOUT pending ["handle:three:setup"]`. The adapter uses synchronous `compile()` on WebGL. **Any library
that waits on `setTimeout`/`requestAnimationFrame` during setup has the same problem** (documented in the skill notes).

## First attach on the software GPU

On the CPU baseline (SwiftShader) the time to the first frame is GPU-process work, not JavaScript: the page's own JS is
done in about 250 ms, and the rest is the GPU process executing what setup queued (`mosio3d:*` performance marks and
`scripts/3d-attach-bench.mjs` give the phases). What the adapter does about it:

- **RoomEnvironment PMREM is baked.** `ctx.roomEnvironment()` costs about 0.9 s on SwiftShader (shader JIT plus the GGX filter) and
  gives the same cube every time, so for exactly this setup (three r187, the pinned Chromium major, 256 px, sigma 0.04, SwiftShader) the
  filtered cube ships as `room-env-pmrem.json` and is uploaded. Any other setup (real GPU, other three or Chromium, a missing
  file) computes it live as before. `scripts/3d-bake-room-env.mjs` writes the file; `--verify` fails unless it equals a fresh live
  computation, byte for byte, and unless the baked path is the one taken. A pin bump must re-bake (a unit test reminds you).
- **`mosio_texmax` (opt-in, preview only).** A preview document URL with `mosio_texmax=<64..8192>` makes glTF images larger than that on
  their long side get resampled before upload (the upload of a 4096 px texture is about 250 ms on SwiftShader, and it
  blocks the page). Pixels differ from a render by design, so a render never sets it and the preview origin never adds it by
  itself: the host UI chooses it.

Large textures are otherwise the remaining cost: upload (and mip generation) is per texel and nothing in the adapter may change it
without changing pixels.

## Live mode (interactive preview)
Without `window.__mosio` (plain browser, iframe), the adapter installs a small host: time from rAF while playing, or
`postMessage({type:"mosio:seek", frame})`, `mosio:play`, `mosio:pause`; it posts `mosio:ready`, `mosio:frame`,
`mosio:error`. 3D messages: `{type:"mosio3d:pick", x, y}` → `{type:"mosio3d:picked", hit}`, `{type:"mosio3d:inspect"}` →
`{type:"mosio3d:inspection", stages}`. This is the provisional Player extension contract (UI.md).

## Inspection surface
`window.__mosio3d.inspect({all})`, `.pick(x, y)`, `.dispose()`; used by `mosio inspect3d` (INSPECTION.md).

## Design principle
mosio-three renders every frame as a pure function of the frame number: seek-safe clip evaluation, simulation
snapshots, typed failures, explicit backends and inspection.
