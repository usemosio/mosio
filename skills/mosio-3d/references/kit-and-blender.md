# 3D: in the browser or in Blender

Two routes, both deterministic and both ending as frames in the same project. Pick by what the shot needs, not by habit.

| The shot | Route |
|---|---|
| a product or object turning, opening up or rising into view, next to HTML text and 2D primitives | **browser 3D**: the Three.js kit inside a scene |
| a 3D title, a short fly-through, an HTML label that follows a part of the model | browser 3D |
| a beauty shot that needs real reflections, glass, soft shadows or depth of field; a model with heavy materials | **Blender**: a declarative scene file rendered by Blender |
| motion blur on a fast 3D move | Blender (`render.motion_blur`) |
| flat motion that only looks 3D (a card tilt, parallax) | neither: CSS transforms in a normal scene |

Browser 3D renders with the page, so it is quick to iterate and mixes freely with HTML. Blender is slower (Cycles much
slower than EEVEE) and its output is an image sequence that a scene shows like a picture. Use `mosio caps --project P`
to confirm the machine can render what the project `requires` (`webgl2`, `blender-eevee`, `blender-cycles`).

## The rule for both

The state of every frame is computed from time alone. Nothing steps from the previous frame, nothing reads a clock,
nothing is random without a seed. A frame rendered first, last, twice or on another machine must match.

## Browser 3D: the kit

The kit is a project file (`shared/mosio-kit-3d.js`) over the pinned `three` and `mosio-three` libraries. Instead of
raw Three.js you describe the shot: a camera move, a lighting rig, a product move, materials from the theme tokens.

Start from one of the four runnable examples rather than a blank file:

```sh
node scripts/kit3d.mjs list                                      # the examples
node scripts/kit3d.mjs project out/turn --only product-turntable # a ready project you then change
```

| Example | Use it for |
|---|---|
| `product-turntable` | one object rises from the floor and turns once while the camera eases round it |
| `exploded-view` | parts move apart to show what is inside, then close again |
| `flythrough-title` | the camera travels along a path to an extruded title |
| `hybrid-lower-third` | a floating object with a 2D lower third and an HTML label pinned to one of its parts |

How a scene is built: create the stage, then in `setup` add a lighting rig, build the camera moves, and bundle every
animated thing into one set of tracks; in `update(t)` call `tracks.at(t)` once. Each helper returns a track whose
`at(t)` writes the whole state for that instant.

- **Camera:** `orbit`, `dolly`, `pushIn`, `crane`, `followPath`, chained one after another on one rig. Moves may not
  overlap. One move per shot, then a hold, reads as intent; a camera that never rests reads as a screensaver.
- **Light:** `studio` (the safe default for objects), `softbox` (glossy surfaces), `rim` (dark and dramatic, titles and
  metal), `daylight` (outdoor feel). `size` is roughly the radius of what is lit.
- **Object moves:** `turntable`, `exploded`, `floatSettle`, `revealFromBelow`, `appear`.
- **Materials:** `plastic`, `metal`, `glass`, `clay`, `emissive`, coloured from the same `tokens.css` as the 2D scenes,
  so 3D and 2D share one palette. There is no bloom, so keep emissive modest.
- **3D text:** short words only; extrusion turns long lines into clutter.
- Eases use the GSAP names you already use in 2D (`power3.out`, `sine.inOut`, ...), with the same jobs.

The API, every option and the errors are in the kit's own documentation (`docs/3d/KIT.md` in the Mosio repo) and in
each example's `primitive.json`.

## Blender: a scene file instead of code

You write a `*.blender.json` file (`"schema": "mosio.blender-scene/1"`) that lists models, materials, ground, light,
camera and motion; Mosio validates it, builds the Blender scene in its sandbox and renders it. There is no Python to
write. Wire it in three steps:

1. Put the `.glb` model and the scene file in `assets` of `mosio.json`, and add `blender-eevee` (or `blender-cycles`)
   to `requires`.
2. Add a render source: `"renders": [{ "id": "hero", "kind": "blender", "scene": "blender/hero.blender.json", "frames": 90 }]`.
3. Show it in a scene with `<img data-mosio-render="hero">` and put HTML text and primitives around it as usual.

What the file can say, in short:

- **Models:** a GLB with `fit` (largest size in metres, sitting on the floor or centred) and per-material overrides from
  presets (matte, glossy, ceramic, rubber, brushed aluminium, steel, chrome, gold, copper, glass, emissive). An override
  must name a material the GLB has; the error lists the real names.
- **Ground and world:** an optional ground plane; a plain colour, gradient or procedural sky behind it.
- **Light:** a rig (`studio_3point` by default, `softbox`, `rim`, `hdri` lit by the procedural sky, or `none`) placed relative to the model, plus
  extra lights if needed.
- **Camera:** fixed, or a path (`orbit`, `dolly`, `crane`, through points), with lens and optional depth of field.
- **Motion:** `turntable`, `exploded`, or keyframes. The model's own animation clips are ignored.
- **Render:** `eevee` (default, fast) or `cycles` (physically based, slow; GPU only when the machine has one), samples,
  motion blur, colour view. `standard` view matches the HTML colours.

Blender units are metres with Z up; azimuth counts from the front. The full schema, the presets and the error codes are
in `docs/3d/BLENDER-SCENES.md` in the Mosio repo.

### Building a model in Blender with the agent (optional)

Mosio renders Blender scenes; it does not model. When the user wants the agent to build or fix a model, material or
UVs in a live Blender, suggest the separate open-source rust-blender-mcp server (Apache-2.0, Blender 4.2+), installed
by the user: `npm install -g @el4cteo/rust-blender-mcp`, `rust-blender-mcp install`, then
`claude mcp add --scope user blender -- rust-blender-mcp`. Export the result as `.glb` (or save the `.blend`) into the
project's `assets`, and render it with Mosio as above. It is not part of Mosio: don't install it without the user's
go-ahead, and keep its `--exec` at the default `guarded`.

## Directing 3D

- Decide the one thing the viewer should notice (the shape, a material, what is inside) and give the camera only the move
  that shows it.
- Light first, camera second, motion last: a badly lit object does not improve by moving.
- Keep text in HTML on top of the 3D layer unless the text itself is the 3D object; HTML text stays sharp, editable by ID
  and checked by `inspect`.
- A label that points at a part of the model follows that part (the pointer rule in `mosio-engine`), never a fixed screen position.
- Look at stills at the start, middle and end of every camera move; 3D defects (clipping, a part through the floor, a
  dark side) show only in pictures.
