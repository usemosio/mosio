# Declarative Blender scenes

Write a scene as JSON instead of Python. A `*.blender.json` file lists the models, lights, camera and motion; Mosio
validates it, turns it into a Blender scene inside the existing sandboxed Blender path and renders it
deterministically. There is no bpy to write and no project code to trust.

- Schema: `mosio.blender-scene/1` ([`schemas/mosio.blender-scene-1.schema.json`](../../schemas/mosio.blender-scene-1.schema.json)).
- Examples: `fixtures/3d/bscene-hero` (turntable), `bscene-exploded` (exploded view and crane), `bscene-cycles`
  (Cycles beauty shot). `fixtures/3d/f5-bscene-bad` has one example of every error class.
- Related: [BLENDER.md](BLENDER.md) (render sources, process model), [RENDER-ARTIFACTS.md](RENDER-ARTIFACTS.md),
  [../TROUBLESHOOTING.md](../TROUBLESHOOTING.md) (error codes).

## Use it

1. Put the GLB in the project and declare it, together with the scene file, in `assets`.
2. Point a Blender render source at the scene file. Resolution, fps and the frame count come from the project and the
   render source, not from the spec.
3. Show the render in a scene with `<img data-mosio-render="hero">`, as for any Blender render.

```jsonc
// mosio.json
"assets": ["assets/speaker.glb", "blender/hero.blender.json"],
"requires": ["blender-eevee"],
"renders": [{ "id": "hero", "kind": "blender", "scene": "blender/hero.blender.json", "frames": 90 }]
```

```jsonc
// blender/hero.blender.json
{
  "schema": "mosio.blender-scene/1",
  "models": [{ "id": "speaker", "src": "assets/speaker.glb", "fit": { "size": 1.8, "align": "floor" },
               "materials": { "grille_metal": { "preset": "brushed_aluminium" } } }],
  "ground": { "preset": "matte_dark" },
  "lighting": { "rig": "studio_3point" },
  "camera": { "lens_mm": 70, "path": { "kind": "dolly", "azimuth_deg": 18, "elevation_deg": 12, "ease": "ease_in_out" } },
  "animations": [{ "kind": "turntable", "model": "speaker" }],
  "render": { "engine": "eevee", "samples": 16 }
}
```

`mosio check P` validates the spec (and every model and material name against the GLB) and reports problems with a
typed code, the JSON path, and a fix. `mosio renders P --render hero` and `mosio render P` render it.

Everything except `schema` is optional. Defaults: studio three-point rig, a 50 mm camera framing the first model from
the front-right, no ground, a dark world, EEVEE at 32 samples on the CPU.

## Conventions

- Blender coordinates: metres, right-handed, **Z up**. A GLB's Y-up is converted on import. The front of a scene is
  the `-Y` side; camera and light **azimuth** is measured from there (0 = front, 90 = from `+X`), **elevation** up from
  the horizon.
- A **ref** is a model id (the centre of its bounding box at rest) or a point `[x, y, z]`.
- Times are **seconds** from the start of the render (`frames / fps` long). Colours are `#rrggbb` (sRGB).
- Every curve is evaluated per frame by Mosio (Core), not by Blender, with a fixed `ease`:
  `linear`, `ease_in`, `ease_out`, `ease_in_out`, `sine_in_out`, `back_out` (overshoots). A span holds its first value
  before `t0_s` and its last value after `t1_s`.
- **Framing radius** `R`: 0.45 of the model's bounding-box diagonal. Rigs are laid out in multiples of `R`, and an
  omitted camera distance frames the target (`R` fits the narrower field of view with a 15 % margin).

## Models

```jsonc
{ "id": "speaker", "src": "assets/speaker.glb",
  "position": [0, 0, 0], "rotation_deg": [0, 0, 0], "scale": 1,
  "fit": { "size": 1.8, "align": "floor" },        // optional
  "materials": { "plastic_white": { "preset": "ceramic", "roughness": 0.3 } },
  "visible": true }
```

| Field | |
|---|---|
| `src` | Project-relative `.glb` (or self-contained `.gltf`), declared in `assets`. No `..`, no absolute path, no link. |
| `fit.size` | Scale so the largest dimension is this many metres, before `scale`. |
| `fit.align` | `floor` (default: bounding-box bottom centre at the origin), `center`, `origin` (keep the file's origin). Turntables rotate around this point. |
| `materials` | glTF material name, or `*` for all, to an override. `*` is applied first. A name the GLB does not have is `E_BSCENE_MATERIAL`; the fix lists the real names. |

The GLB's own animation clips are not used: motion comes from the spec only.

**Material override:** `preset`, then `color` (base colour), `roughness`, `metallic` (0 to 1) and
`emission: { color, strength }` on top. Without a preset the file's material is kept and only the given fields change
(a texture on that input is replaced).

| Presets | |
|---|---|
| matte | `matte_white`, `matte_black`, `matte_dark` |
| glossy | `glossy_white`, `glossy_black`, `ceramic`, `rubber` |
| metal | `brushed_aluminium`, `steel`, `chrome`, `gold`, `copper` |
| other | `glass` (transmission), `emissive` |

A preset is expanded to concrete values before the render, and those values are part of the cache key.

## Ground and world

- `ground` (absent = none): `{ preset, color, size, z }`, a square plane.
- `world`: `kind` is `color` (default), `gradient` (`horizon` to `zenith`, above the horizon only) or `sky`
  (ground, `horizon`, `zenith` and a sun: `{ elevation_deg, azimuth_deg, energy, color }`). `strength` scales the world
  light. `visible_to_camera: false` shows `color` behind the model while the world still lights it.
- The sky is **procedural**. The repository bundles no HDRI, and a pinned HDRI asset would be a licensed third-party
  file, so `hdri` is a sky made of nodes plus a sun light, not an image.

## Lighting

`lighting.rig` places lights around `lighting.target` (default: the first model) in multiples of `R`:

| Rig | Lights |
|---|---|
| `studio_3point` (default) | warm key from front-right, cool soft fill from front-left, back light |
| `softbox` | large overhead softbox and a wide front fill |
| `rim` | two strong rim lights from behind (cool and warm) and a faint front fill |
| `hdri` | no rig lights: the procedural `sky` world and its sun light the scene |
| `none` | only `lights` and the world |

`intensity` multiplies every rig light and the sky, `color` tints the rig, `rotation_deg` turns it around the target.
Rig energies are defined for `R = 1 m` and scale with `R²`, so exposure does not depend on model size.

Extra lights: `lights: [{ "kind": "area" | "point" | "spot" | "sun", "position": [x, y, z], "look_at": ref,
"energy": 500, "color": "#ffffff", "size_m": 1, "spot_deg": 40 }]` (`energy` in watts; for a sun, W/m²).

## Camera

```jsonc
"camera": { "lens_mm": 50, "sensor_mm": 36, "clip": [0.01, 1000],
            "look_at": "speaker",
            "position": [0, -6, 1.5],                       // a fixed camera, or:
            "path": { "kind": "orbit", ... },
            "dof": { "focus": "speaker", "f_stop": 2.8 } }  // or "distance": metres
```

`look_at` defaults to the lighting target. `position` and `path` are exclusive. Without either, the camera frames the
target from the front-right.

| `path.kind` | Fields | Motion |
|---|---|---|
| `orbit` | `azimuth_deg` (default `[0, 360]`), `elevation_deg` (15), `distance` (auto) | around the target |
| `dolly` | `azimuth_deg`, `elevation_deg` (numbers), `distance` `[from, to]` (default auto x 1.15 to 0.85) | straight in or out |
| `crane` | `azimuth_deg` (number or `[from, to]`), `distance` (auto, horizontal), `height` `[from, to]` (metres above the target) | rises or falls while looking at the target |
| `points` | `points: [[x, y, z], ...]` (2 to 64, evenly spaced in time), `interpolation`: `smooth` (Catmull-Rom, default) or `linear` | through the points, looking at `look_at` |

All paths take `ease`, `t0_s`, `t1_s`. A field that does not apply to the kind is `E_BSCENE_VALUE`. `dof` focuses on
the look-at target unless `focus` (ref) or `distance` is given; the focus distance follows the camera every frame.

## Object animation

`animations` (at most one of each kind per model):

| `kind` | Fields |
|---|---|
| `turntable` | `turns` (1; negative reverses), `axis` (`z`), `ease`, `t0_s`, `t1_s`. With the default span it loops: frame `n` would equal frame 0. |
| `exploded` | `factor` (1: parts move by their offset from the model centre), `mode` `radial` or `axis` (+ `axis`), `from` and `to` (0 to 1), `ease`, `t0_s`, `t1_s`. Every mesh part of the GLB moves along the line from the model centre through the part's own centre. |
| `keyframes` | `keys: [{ "t_s", "position", "rotation_deg", "scale", "ease" }]`, each channel interpolated over the keys that set it; `ease` on a key is how it moves to the next key. Values are absolute. |

## Render settings

```jsonc
"render": { "engine": "cycles", "samples": 32, "denoise": true, "device": "cpu",
            "motion_blur": { "enabled": false, "shutter": 0.5 },
            "transparent": false, "view": "standard" }
```

| Field | |
|---|---|
| `engine` | `eevee` (default) or `cycles`. |
| `samples` | 1 to 4096; default 32 (EEVEE) or 64 (Cycles). |
| `denoise` | Cycles only (a value with EEVEE is `W_BSCENE_IGNORED`). |
| `device` | `cpu` (default, the deterministic baseline) or `gpu` (Cycles only: CUDA, OptiX, HIP or oneAPI, else `E_BLENDER_GPU_UNAVAILABLE`, never a silent CPU run; see `mosio caps` for `cycles_devices`). |
| `view` | `standard` (matches HTML), `agx`, `filmic`. |

**The spec owns these.** For a declarative scene, `engine`, `device`, `samples`, `transparent` and `view` of the
`renders` entry are ignored, with `W_BSCENE_IGNORED` when they differ. Output size, fps, `frames`, `output`
(`png8`/`png16`/`exr`), `proxy` and `timeout_s` still come from the project and the `renders` entry. Set `requires` to
`blender-cycles` for a Cycles spec.

## Security model

A declarative scene is data. There is nowhere to put code.

- **No Python path.** The spec has no `script`, `python`, `expr` or `import` field, every object refuses unknown
  fields (`E_BSCENE_PARSE`), and every string that reaches Blender is either an enum, a colour, an id or a material name
  that is compared, never evaluated.
- **Rust validates, Blender applies.** `mosio` parses and checks every field (type, range, enum, reference, time) and
  expands presets, rigs and curves to a plan. The driver receives the plan in `job.json`, not the project's file, and
  runs a fixed list of operations (import GLB, set material inputs, add lights and camera, insert keyframes).
- **Files.** The only file a spec can name is a model: a plain relative path, declared in `assets`, resolved to a real
  file (no symlink, inside the project), hashed, and bound read-only into the sandbox. The rest of the model directory
  is not visible. A `.gltf` must be self-contained.
- **Always sandboxed.** The render runs under the same bubblewrap jail as any Blender render (no network, no
  capabilities, only `out/` writable). `"trust": "trusted"` has no effect on a declarative scene.
- **Limits:** spec 1 MiB; 16 models; 16 extra lights; 32 animations; 256 keys; 64 path points; 64 material overrides
  per model; 36 000 frames.

## Determinism and the cache key

- All time-dependent values are computed in Rust per frame from the frame number and rounded to 1e-9. The driver uses no
  clock and no random numbers; the Cycles seed comes from the project seed and the render id, with no per-frame seed.
- The render's cache key contains the Blender version, the driver, the hash of the **canonical spec** (parsed and
  re-serialised: whitespace and key order do not matter), the hash of the **expanded plan** (presets, rigs, curves),
  the hash of every model file and the host identity (binary, CPU features, rasteriser). Any edit that can change a
  pixel changes the key; a reformatting does not.
- On the CPU the same spec gives byte-identical frames on repeated runs (`scripts/3d-acceptance.sh bscene`: two fresh
  copies, file hashes and pixels equal, for the three examples). The artifact manifest records the spec hash under
  `producer.config.scene_spec`.
- GPU and other machines can differ in pixels, exactly as for any Blender render ([BLENDER.md](BLENDER.md)).

## Errors

Every problem has a code, a JSON path and a fix. The full list is in
[TROUBLESHOOTING.md](../TROUBLESHOOTING.md#3d) (`E_BSCENE_READ`, `_PARSE`, `_VERSION`, `_VALUE`, `_TIME`, `_REF`,
`_MODEL`, `_MATERIAL`, `_LIMIT`, `_RENDER`, `_BUILD`, and the warning `W_BSCENE_IGNORED`).

```
E_BSCENE_MATERIAL  blender/exploded.blender.json: /models/0/materials/case_back: assets/speaker.glb has no
                   material named "case_back"
  fix: use one of: battery_wrap, brand_red, plastic_grey, plastic_white, ... (or "*" for all)
```
