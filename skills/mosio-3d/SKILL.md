---
name: mosio-3d
description: Make 3D shots in a Mosio video - animated 3D characters from GLB clips or Blender, an object turning or opening up, a fly-through to a 3D title, a label pinned to a moving part, or a Blender shot with real reflections and motion blur. Use it alongside the mosio-engine skill whenever a scene needs a 3D object, camera move or GLB model.
---

# Mosio 3D

Two routes, both deterministic: the **browser kit** (Three.js inside a scene, mixed freely with HTML) and **declarative
Blender scenes** (a JSON file that Mosio turns into a Blender render). The `mosio-engine` skill owns the project
contract, timing, layout and the loop; this skill adds what 3D needs.

Full reference for both routes: `references/kit-and-blender.md`. Characters and models with their own animation
clips (GLB, `.blend`): `references/characters.md`. Characters and sets in Blender for stories and lessons (sequencing
actions, lip-sync from word timings, a toon look, cameras): `references/blender-story.md`.

## Pick the route

| The shot | Route |
|---|---|
| product turning or rising, next to HTML text and primitives | browser kit |
| exploded view with labels, 3D title, short fly-through | browser kit |
| glass, chrome, soft shadows, depth of field, a still-life beauty shot | Blender, `cycles` |
| quick 3D product clip without heavy materials | Blender, `eevee` |
| fast camera move that needs motion blur | Blender (`render.motion_blur`) |
| a character or model with its own animation clips (GLB) | browser adapter `ctx.clips`, or a Blender scene script (`references/characters.md`) |
| an animator's `.blend` with actions | Blender with the `.blend` as the scene |
| a card tilt or parallax that only looks 3D | neither: CSS transforms in a normal scene |

A plain three.js `WebGLRenderer` (or raw WebGL) drawn from `__mosio.onSeek` needs no capture workaround on a GPU
profile: Mosio reads every WebGL canvas back after each seek and shows it through a 2D canvas over it (no
`preserveDrawingBuffer`, `gl.finish()` or `readPixels` → `putImageData` in the scene). `data-mosio-present="compositor"`
on a canvas turns that off.

Run `mosio caps --project P` before committing to a route: it reports whether this machine can render `webgl2`,
`blender-eevee` or `blender-cycles`, and whether a GPU is there.

### WebGL on the GPU (`renderer.webgl`)

Without a `renderer` entry WebGL renders on the CPU (SwiftShader): bit-exact on every machine, but a heavy three.js
scene takes minutes per frame. On a machine with a GPU (`mosio caps` says `"gpu_present": true`) add

```json
"renderer": { "webgl": "gpu" }
```

to `mosio.json`: frames take seconds. `mosio check` and `mosio caps --project P` suggest it (`W_WEBGL_ON_CPU`) when a
three.js project would render on the CPU on a machine with a GPU. The profile uses ANGLE on Direct3D 11 on Windows and
on EGL on Linux; `mosio caps` probes it as `chromium["webgl-gpu"]`, whose `software.webgl` must be `false` (`true`
means the browser fell back to a software rasteriser such as WARP, "Microsoft Basic Render Driver"). On a laptop
with two GPUs the engine picks the one with the most VRAM and checks the page really uses it
(`chromium["webgl-gpu"].selected_adapter`); `"adapter": "integrated" | "nvidia" | …` in `renderer` or `MOSIO_GPU`
chooses another, and `W_GPU_NOT_SELECTED` says it could not. Values: `webgl`
`"swiftshader"` (default) | `"gpu"`; `webgpu` `"off"` (default) | `"swiftshader"` | `"gpu"`. A GPU render repeats
exactly only on the same GPU and driver; render the final on the machine (or the Hub) that will render it again.

On a GPU profile the determinism canary (one frame rendered twice) may accept two GPU frames that differ within a small
tolerance; the render report then says "within tolerance" and the render's `warnings` carry
`W_CANARY_WITHIN_TOLERANCE` with the numbers (a few pixels 1/255 apart is GPU noise, not a scene bug; no
`--no-canary` needed). Set `"renderer": { "canary": "exact" }` when the output must
repeat bit for bit. When the canary fails (`E_NONDETERMINISTIC`), the frames and their difference are in
`<output>.canary/` (for `out.mp4`, `out.mp4.canary/`).

## Shot recipes

Starting points; adjust timing with `mosio-engine` `references/timing.md`.

| Shot | Light | Camera | Object | Length |
|---|---|---|---|---|
| hero turntable | studio | slow orbit, about 20 degrees, ending still | rise from the floor, one turn | 4 to 6 s |
| what is inside | softbox | fixed three-quarter view, small push in | exploded with stagger, hold, close again | 5 to 8 s |
| title arrival | rim | travel along a path, push in at the end | extruded title of one or two words | 3 to 5 s |
| feature callout | daylight or studio | still or very slow orbit | float and settle; HTML label pinned to the part | 3 to 5 s |
| beauty shot (Blender) | `studio_3point` or `softbox` | dolly in, depth of field on the product | turntable or still | 3 to 6 s |

- One camera move per shot, then a hold: the viewer looks at the object once the camera stops.
- Light first, then camera, then motion; a dark side or a blown highlight does not improve by moving.
- Keep words in HTML above the 3D layer unless the word is the object; HTML text stays sharp, editable by id and checked
  by `inspect`.

## Loop additions

1. **Plan:** for each 3D shot write the one thing to notice (shape, material, inside, a feature) and the route.
2. **Build:** start from a kit example (`node scripts/kit3d.mjs project out/x --only product-turntable`) or a Blender
   scene file; declare libraries, shared files, the GLB and `requires`.
3. **Check:** `mosio check P`; Blender scene files are validated too (errors name the field and, for materials, the real
   names in the GLB).
4. **Look:** `mosio stills P --at` at the start, middle and end of every camera move and at the hold. Look for parts
   through the floor, clipping at the frame edge, a dark side, labels drifting off their part. A still replays its
   scene from frame 0, so a heavy frame late in a long scene costs every frame before it. When the scene draws each
   frame from the frame number alone (the kit scenes do; no state carried between `onSeek` calls), add
   `"seek": "direct"` to the scene in `mosio.json` (or pass `--direct`) and stills, frames and `media frame` seek
   straight to the frame. Renders always replay. Check it once: `mosio frames P --scene S --frames 90,10,60 --direct`
   gives the same hashes as the same frames of `mosio frames P --scene S`.
5. **Render:** Blender is slow, Cycles slower; render one shot at a time and keep samples low until the look is settled.

## Commands

| Command | For |
|---|---|
| `mosio caps --project P [--blender-render-test]` | what this machine can render |
| `node scripts/kit3d.mjs list`, `project DIR --only ID` | browser kit examples, a ready project |
| `mosio stills P --at scene.start,1.5s,scene.end` | frames across a camera move |
| `mosio render P -o out/final.mp4` | render; Blender clips are cached by their scene file and settings |

Every option: `docs/3d/KIT.md` and `docs/3d/BLENDER-SCENES.md` in the Mosio repo.
