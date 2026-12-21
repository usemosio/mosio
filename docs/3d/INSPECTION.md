# 3D inspection contract

## Live (browser-native, mosio-three)
`mosio inspect3d P --scene s --frames 0,90 [--pick x,y]... [--all] [--direct] [--dispose]`

The scene is rendered to each frame through the normal ScenePage (canonical history, barrier), then
`window.__mosio3d.inspect()` runs in the page. Output per frame: `frame_rgba_blake3` (the exact pixels, same as
export) and per stage:

| Field | Content |
|---|---|
| `capabilities` | backend, API (`webgl2` / `webgpu`), renderer string, adapter info, max texture size, MSAA samples, drawing buffer, shadows, tone mapping, pixel ratio |
| `camera` | type, fov, zoom, near/far, aspect, world position, quaternion, view direction |
| `objects[]` | semantic id, name, type, parent, visibility (inherited), local + world transform, world AABB, projected screen rect (`onscreen`, or `offscreen/behind`), material names, triangles |
| `lights[]` | id, type, colour, intensity, world position, castShadow, visibility |
| `materials[]` | type, colour, emissive, metalness, roughness, opacity, transparency, transmission, side, texture slots |
| `clips[]` | name, duration, tracks, schedule (start/end/loop) and the evaluated `{time, weight}` at this frame |
| `labels[]` | HTML labels bound to objects with their projected position |
| `simulations[]` | hz, steps evaluated, snapshots |
| `environment` | background, IBL present, fog |
| `diagnostics` | draw calls, triangles, points, lines, geometries, textures, programs (`renderer.info`) |
| `assets[]` | loaded glTF URLs, clip names, extensions |

`--pick x,y` raycasts at canvas CSS pixels and returns the nearest **visible** object that has a semantic id
(walking up to the nearest ancestor with an id): `{id, object, distance, point}` or `null`.
`--direct` seeks in the given order without Core's replay and captures nothing: it checks that the scene **state**
is a pure function of the frame (used by the seek-safety acceptance test).
`--dispose` disposes the stage after inspection and reports leaked GPU resources.

Live preview exposes the same data over `postMessage` (THREE-ADAPTER.md, live mode).

## Cached (Blender)
`mosio inspect3d P --render id --frames 0,30` reads the artifact, never runs Blender:
`live: false`, renderer, alpha, colour, size, completeness, the snapshot's object list (type, parent, render
visibility, Principled base colour/metallic/roughness, light type/colour/energy, camera lens/sensor/clip, actions) and
object transforms **only at the snapshot frames** (first, middle, last). Selection by raycast is not offered.
UI rule: a Blender render is presented as frames with metadata, never as an interactive 3D scene; the GLB proxy is an
explicitly approximate stand-in (PREVIEW.md).
