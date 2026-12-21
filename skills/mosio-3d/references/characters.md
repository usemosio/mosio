# 3D characters and animated models

A character with its own animation clips (idle, walk, wave, talk) comes as a GLB, or as a `.blend` file from an
animator. Mosio plays those clips in two places: the Three.js adapter in a browser scene, and Blender as an external
renderer (the GLB or `.blend` sits next to its scene script, as below). Both give the same frame for the same time,
every render.

| Situation | Route |
|---|---|
| a GLB character next to HTML text, labels and 2D animation | Three.js adapter, `ctx.clips` |
| a character that needs Blender's lighting, hair, cloth or Cycles | Blender scene script (`.py`) that imports the GLB |
| an animator delivered a `.blend` with actions already set up | Blender with the `.blend` as the scene |
| a product turntable or exploded view | the declarative `*.blender.json` scene (it ignores a GLB's own clips) |

## Three.js: play the GLB's clips

```js
await createStage({
  THREE, canvas, backend: "webgl", background: "#0b0d12",
  async setup(ctx) {
    await ctx.roomEnvironment(0.6);
    const g = await ctx.load.gltf("/assets/guide.glb", { prefix: "guide" });   // ids from node names
    ctx.scene.add(g.scene);
    ctx.clips(g, [
      { clip: "Idle", start: 0,   end: 2.7, loop: "repeat", fadeOut: 0.2 },
      { clip: "Wave", start: 2.5, end: 4.2, loop: "once",   fadeIn: 0.2, fadeOut: 0.2 },
      { clip: "Walk", start: 4.0, end: 9.0, loop: "repeat", fadeIn: 0.2, hold: true },
    ]);
  },
  update(t, frame, ctx) { /* move the root along the walk: a pure function of t */ },
});
```

- `ctx.clips` sets each action's time and weight from `t` (fades, `once` / `repeat` / `pingpong`, speed, offset,
  hold), so any frame can be rendered alone. Overlap neighbouring clips by their `fadeIn` / `fadeOut` so poses blend,
  and give the last clip `hold: true`: after its `end` an action's weight drops to 0 and the model snaps to its rest
  pose. Do not use `AnimationMixer` fades or `mixer.update(delta)` yourself.
- Clip names, bounds and scale come from `mosio assets3d P --asset assets/guide.glb`: it lists the clips and the
  model's size. Many character files are modelled in centimetres; scale the root so the character is about 1.7 units
  tall before placing cameras.
- A walk clip animates the legs in place: move the character's root forward in `update(t)` at the speed that keeps the
  feet planted, and check a still at a few foot contacts.
- To change one bone the clip also drives (turn the head toward a label, raise an arm higher), write it in
  `update(t)`: each frame the clips are applied first, then `update`, so your value wins on that frame and a frame
  rendered alone matches. A `mosio edit` transform3d change is applied after `update`.
- Pin a label to a bone or part with `ctx.label(el, "guide/head")`; the label stays HTML, readable and editable.
- Declare `three@0.187.0` and `mosio-three@0.1.0` in `libraries` and the GLB in `assets` (docs: `docs/3d/THREE-ADAPTER.md`).

## Blender: a scene script

A render source whose `scene` is a `.py` file calls `build(ctx)` inside Blender, in a sandbox, with `bpy` available.
`ctx` carries `fps`, `frames`, `width`, `height`, `seed`, `params` (from `mosio.json`), `quality`, `engine`,
`transparent`, `rng` (a `random.Random` seeded from the project), `scene_dir` and `asset(rel)`.

Blender does not run in the project folder, and the sandbox mounts only the folder that holds the scene script. Put the
GLB next to the script (`blender/guide.glb`), declare both in `assets`, and open it with `ctx.asset("guide.glb")`.
Action names come from the file (`mosio assets3d` lists the GLB's clips; after import they are usually the same names,
without an armature prefix). `print` output from `build()` is not shown; to inspect something while writing the
script, raise an exception with the value in its message: the render stops with `E_BLENDER_SCENE_SCRIPT` and the
message.

```python
import bpy

def build(ctx):
    sc = bpy.context.scene
    sc.frame_start, sc.frame_end = 0, ctx.frames - 1
    bpy.ops.import_scene.gltf(filepath=ctx.asset("guide.glb"))  # blender/guide.glb, declared in assets
    rig = next(o for o in bpy.context.selected_objects if o.type == "ARMATURE")
    act = bpy.data.actions[ctx.params.get("action", "Walk")]
    ad = rig.animation_data or rig.animation_data_create()
    ad.action = None
    for t in list(ad.nla_tracks): ad.nla_tracks.remove(t)   # the importer adds a track per clip; start clean
    tr = ad.nla_tracks.new()
    st = tr.strips.new(act.name, 0, act)                     # one strip, repeated to fill the shot
    st.repeat = max(1.0, ctx.frames / max(1.0, act.frame_range[1] - act.frame_range[0]))
    # camera, lights and any keyframes go here, all set from ctx.frames, never from the clock
```
```jsonc
"renders": [{ "id": "guide", "kind": "blender", "scene": "blender/guide.py", "frames": 150,
              "params": { "action": "Walk" } }]
```

- Show the render in a scene with `<img data-mosio-render="guide">` and put text and 2D animation around it in HTML.
- Everything the script does must depend only on `ctx`: no time, no network, and randomness only from `ctx.rng`. A changed script or param re-renders; an unchanged one is reused from the cache.
- Scene scripts and `.blend` files are code. They run sandboxed by default; a file that needs more is a decision for the
  person running Mosio, not for the agent (`docs/3d/BLENDER.md`, trust).
- An action assigned directly plays once and then holds its last pose; a cycle (walk, idle) is a repeated NLA strip as
  above, or a sequence of strips (`blender-story.md`).
- Blender 5 actions are layered: their curves are under `action.layers[].strips[].channelbags[].fcurves`, not
  `action.fcurves`.
- Blender is slow: keep `samples` low while blocking the animation and render one shot at a time.

## Checks for animated 3D

- Stills at the first frame of each clip and at every change between clips: a pop in the pose means the clips do not
  blend or the timing is off by a frame.
- During a walk, a foot in contact stays on the same spot of the floor; an object being carried moves with the hand
  that carries it.
- Labels still attached to the parts they name, at the start, middle and end of each move.
