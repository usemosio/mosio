# 3D authoring kit

High-level, deterministic building blocks for [`mosio-three`](THREE-ADAPTER.md) scenes, so an agent describes a shot
("orbit, push in, studio lights, exploded view") instead of writing raw Three.js. Source: `primitives/3d/shared/mosio-kit-3d.js`.
It is a project file, not a runtime change: declare it in `"shared"` and import it from the scene.

```json
{ "libraries": ["three@0.187.0", "mosio-three@0.1.0"],
  "shared": ["shared/tokens.css", "shared/mosio-kit-3d.js"],
  "assets": ["assets/fonts/Inter-ExtraBold.otf"], "requires": ["webgl2"] }
```
```js
import * as THREE from "three";
import { createStage } from "/_lib/mosio-three@0.1.0/mosio-three.js";
import { createKit } from "/shared/mosio-kit-3d.js";
const K = createKit(THREE);
await createStage({
  THREE, canvas, backend: "webgl", shadows: true, background: K.tokens().get("bg"), fov: 30,
  async setup(ctx) {
    K.lights.studio(ctx, { target: [0, 0.6, 0], size: 1.2 });
    const cam = K.camera(ctx.camera).orbit({ target: [0, 0.6, 0], radius: [4.4, 3.7], azimuth: [-20, 0], elevation: [16, 9], start: 0, end: 5 });
    ctx.tracks = K.tracks(cam, K.turntable(product, { start: 0.3, end: 5, turns: 1 }));
  },
  update(t, frame, ctx) { ctx.tracks.at(t); },
});
```

## The rule: a pure function of `t`
Every helper that animates returns a **track** `{ start, end, at(t) }`. `at(t)` writes the whole state for that instant
(never "previous state plus a step"), so any frame can be rendered alone, in any order, on any page. There is no
`Math.random`, `Date`, `performance`, `requestAnimationFrame`, `THREE.Clock` or `AnimationMixer` fade in the kit
(`scripts/kit3d.mjs validate` and the node tests grep for them). `K.tracks(a, b, ...)` bundles tracks; call `.at(t)` once in `update`.

Units are scene units (metres in the examples). `size` on a lighting rig is the radius of the thing being lit: distances,
shadow frustum and bias scale with it. `start`/`end` (or `start` + `duration`) are seconds on the scene's clock.

## Eases
`easeFn(spec)` turns a GSAP name into `(0..1) => 0..1`: `none`/`linear`, `power1..4` (`quad`, `cubic`, `quart`, `quint`,
`strong`), `sine`, `expo`, `circ`, `back(overshoot)`, `elastic(amplitude, period)`, `bounce`, each `.in`, `.out` or `.inOut`
(`"power2.inOut"`, `"back.out(1.7)"`, `"elastic.out(1, 0.3)"`). Functions pass through; unknown names throw `E_KIT_EASE`.
`span(t, a, b, ease)` is progress of `t` in `[a, b]`. Defaults: camera moves `power2.inOut`, turntable `none`, reveals `power3.out`.

## Camera moves: `K.camera(camera)`
A rig holds consecutive moves; chain them. Before the first move the camera holds its first pose, between moves the
previous end pose, after the last the final pose. A move starting before the previous ends throws `E_KIT_OVERLAP`.
Every move takes `start`, `end`, `ease`, and an optional `fov: [from, to]`.

| Move | Options |
|---|---|
| `orbit` | `target`, `radius` (n or `[a, b]`), `azimuth` degrees (0 = +z), `elevation` degrees |
| `dolly` | `from`, `to` (positions), `look` (point, or `[from, to]`) |
| `pushIn` | `from`, `target`, `amount` (0..1 of the distance closed) |
| `crane` | `target`, `height: [y0, y1]`, `radius`, `azimuth`, `lookY` |
| `followPath` | `points` (Catmull-Rom, centripetal, constant speed), then `look` (fixed) or `lookPoints` (a second spline) or `lookAhead` |

`rig.at(t)` writes `camera.position`, `lookAt` and `fov`; `rig.poseAt(t)` returns the pose without touching the camera.

## Lighting rigs: `K.lights.*(ctx, opts)`
One call each; `ctx` is the stage context. Common options: `target`, `size`, `intensity` (master), `shadows` (default true),
`shadowMap` (2048), colours as token names or CSS colours. Shadow defaults: PCF-soft map, frustum fitted to `size`,
`bias -0.0005`, `normalBias 0.02 x size`. Lights get ids `light/<name>`. Enable `shadows: true` on `createStage`.

| Rig | Lights | Notes |
|---|---|---|
| `studio` | warm key (shadow), fill in `--main`, rim, hemisphere | the default product setup |
| `softbox` (async) | overhead + two strip `RectAreaLight`s, one soft shadow caster | clean reflections on glossy parts |
| `rim` | two coloured spot rims from behind, dim key | dark, dramatic; titles and metals |
| `daylight` | sun (`azimuth`, `elevation`), sky hemisphere | `background: true` sets a sky colour |

`K.floor(ctx, { radius, color, shadowOnly })` adds the ground disc (or a transparent shadow catcher).

## Product presentation
- `K.turntable(obj, { start, end, turns, ease, axis, phase })`, or `{ start, dps }` for endless constant speed.
- `K.exploded(root, { parts, start, end, distance, stagger, order, axes, ease, collapse: { start, end } })`: each part moves along the
  direction from the assembly centre to its bounding-box centre, measured once from the rest pose. Farther parts travel
  farther; `stagger` seconds between parts (`order`: `outward` first by default, `inward`, `index`); a part at the exact
  centre moves toward `+z`. `ex.set(a)` poses all parts at amount `a` for hand-driven scenes.
- `K.floatSettle(obj, { start, settleAt, height, hz, damping, drop, dropTime })`: a bob that a critically damped spring brings to rest after `settleAt`.
- `K.revealFromBelow(ctx, obj, { start, end, distance, floorY, scaleFrom })`: rises out of the floor plane, clipped at `floorY`
  (turns on `renderer.localClippingEnabled`, sets `clipShadows`).
- `K.appear(obj, { start, end, rise, scaleFrom, tilt, ease, exit })`: entrance (and optional exit) for any object.

## Materials: `K.materials(tokens)`
Presets take a token name (`"accent"`), a CSS colour or a `THREE.Color`, and return a fresh `MeshPhysicalMaterial`:
`plastic`, `metal` (anisotropic brushed), `glass` (transmission), `clay`, `emissive` (self-lit; there is no bloom pass, keep
`intensity` 1.5 to 4). `K.tokens()` reads the page's CSS custom properties (`--bg --main --accent --text --surface ...`,
the same `tokens.css` as the 2D primitives; `color-mix()` resolves through computed style), so a 3D scene follows the theme.

## 3D text: `await K.text3d(ctx, { text, font, size, depth, bevel, material, align, id })`
Extruded text from a font in the project's `assets` (the repo already uses Inter OTF). Outlines come from three's
`TTFLoader` (opentype.js, shipped with the pinned `three@0.187.0` addons), so there is no new font file or dependency.
The mesh is centred on its alignment point; `mesh.userData.bounds` has the width and height. A missing font is `E_ASSET_MISSING`.
Keep titles short (extrusion reads as clutter past about 12 characters).

## Examples (`primitives/3d/<id>/`)
Each is a runnable `scene.html`, a `primitive.json` manifest (`mosio.primitive3d/1`: helpers, use/avoid/pairs, usage snippet,
golden frames and tolerance) and three 640x360 `golden/*.png`. They share `shared/demo-product.js`, a procedural desk speaker with
named parts (`product/<part>` ids), so no model file is needed.

| Example | Shows |
|---|---|
| `product-turntable` | studio rig, reveal from below, one turn, orbit |
| `exploded-view` | softbox rig, exploded with stagger and collapse |
| `flythrough-title` | rim rig, `followPath` + `pushIn`, extruded title |
| `hybrid-lower-third` | daylight, float and settle, a 2D `lowerThird` primitive and an HTML callout that tracks `product/led_ring` |

```sh
node scripts/kit3d.mjs list
node scripts/kit3d.mjs validate
node scripts/kit3d.mjs project out/kit --size 1280x720        # all four, fonts from the system Inter
node scripts/kit3d.mjs project out/one --only exploded-view   # one example
```

## Tests
- `node --test tests/kit3d` (no browser): ease maths, manifests and house rules, camera/exploded/float/turntable maths on the pinned three.js
  (set `KIT_THREE=/path/to/three.module.js`; skipped when it is missing).
- `scripts/kit3d-e2b.sh` (sandbox): check, golden frames, determinism (every frame twice in order and once in random order over three pages,
  identical hashes), inspect, render and frame counts. `--update-goldens` rewrites the goldens.
- Goldens use the same tolerance as the 2D primitives, loosened to mean abs 2.5 and outlier share 1 % for 3D shading.
