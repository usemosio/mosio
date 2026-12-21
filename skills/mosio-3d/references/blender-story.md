# Blender for stories and lessons

Recipes for the inside of a Blender scene script (`build(ctx)`, see `characters.md`) when the 3D is a character or a
place in a story rather than a product. Mosio pins **Blender 5.2 LTS**; the code below uses the 5.x API (layered
actions with slots). Keep every value a function of `ctx`.

## 1. Where the assets come from

Mosio renders and animates; it does not model. A character or a set is made first, in Blender by a person or an agent
driving Blender interactively, or by an animator, and handed over as a `.blend` or a GLB placed next to the scene
script. Ask for:

- the file, with the character's armature, its actions named clearly (`Idle`, `Walk`, `Wave`, `Talk`), and its
  mouth shape keys if it will speak;
- real-world scale (1 unit = 1 m) and the character standing at the origin, facing −Y (the front in Mosio's
  declarative scenes).

## 2. Sequence actions on the timeline (NLA)

Put each action in its own NLA strip at the frame it should start, with a short blend between neighbours.

```python
import bpy

def place(rig, name, start, blend=6, repeat=1.0):
    act = bpy.data.actions[name]
    ad = rig.animation_data or rig.animation_data_create()
    tr = ad.nla_tracks.new(); tr.name = name
    st = tr.strips.new(name, int(start), act)        # Blender 5 fills the strip's action slot
    st.repeat = repeat
    st.blend_in = st.blend_out = blend
    st.extrapolation = "HOLD_FORWARD"
    return st

def build(ctx):
    sc = bpy.context.scene
    sc.frame_start, sc.frame_end = 0, ctx.frames - 1
    bpy.ops.import_scene.gltf(filepath=ctx.asset("guide.glb"))
    rig = next(o for o in bpy.data.objects if o.type == "ARMATURE")
    ad = rig.animation_data
    if ad:                                   # the glTF importer already adds one NLA track per clip at frame 0
        ad.action = None
        for t in list(ad.nla_tracks): ad.nla_tracks.remove(t)
    s = ctx.fps
    place(rig, "Idle", 0,        repeat=2)
    place(rig, "Wave", 2.5 * s)
    place(rig, "Walk", 4 * s,    repeat=4)
```

A walk action moves the legs in place: key the rig's location forward over the walk strip, at the speed that keeps the
feet still on the floor, and check stills at foot contacts.

## 3. Lip-sync from word timings

If the character has mouth shape keys (for example `Mouth_Closed`, `Mouth_Open`, `Mouth_Wide`), drive them from the
same word list the captions use. The mesh to drive is the one that owns those keys:
`mesh = next(o for o in bpy.data.objects if o.type == "MESH" and o.data.shape_keys and "Mouth_Open" in o.data.shape_keys.key_blocks)`.
The word list is JSON (`{"words": [{"text", "start", "end"}]}`, see `mosio-media`); put it next to the script and
declare it.

```python
import json

def lipsync(ctx, mesh, words_file="words.json"):
    keys = mesh.data.shape_keys.key_blocks
    words = json.load(open(ctx.asset(words_file)))["words"]
    f = lambda t: round(t * ctx.fps)
    for w in words:
        shape = "Mouth_Wide" if any(v in w["text"].lower() for v in "aeo") else "Mouth_Open"
        for k in ("Mouth_Open", "Mouth_Wide"):
            keys[k].value = 0.0; keys[k].keyframe_insert("value", frame=f(w["start"]))
        keys[shape].value = 1.0; keys[shape].keyframe_insert("value", frame=f(w["start"]) + 2)
        keys[shape].value = 0.0; keys[shape].keyframe_insert("value", frame=max(f(w["end"]), f(w["start"]) + 4))
```

This opens the mouth on each word and closes it after; it reads as speech at video size. A rig with a full viseme set
can map letters to visemes the same way. Check stills on long words and on pauses (mouth closed).

## 4. A drawn, storybook look (toon)

Flat colour bands and dark outlines read well for children's stories and lessons, and render fast in EEVEE.

- **Bands:** in each material, a Diffuse BSDF into *Shader to RGB* into a Color Ramp set to *Constant* with two or three
  stops (shadow, base, highlight). *Shader to RGB* works in EEVEE only; use EEVEE for this look.
- **Outline:** a Solidify modifier with a small negative thickness and *Flip normals*, using an extra material slot
  whose material is unlit (an Emission or plain colour output, near black) with *Backface Culling* on. A lit material
  there picks up light and the outline turns grey. The shell shows only as a rim around the silhouette.
- **Light:** one key light and a flat world colour; soft, graded shadows work against the banded colour.
- Keep the outline thickness relative to the character's size, and check it in stills at the closest and farthest
  camera distance.

## 5. Cameras and light for a scene

- One camera per shot (`ctx` has no camera of its own; create one and set `scene.camera`). Lens 35 to 50 mm for a room,
  70 to 85 mm for a face.
- Move the camera with keyframes from `ctx.frames`, one move per shot, eased at both ends.
- A three-light setup or the declarative rigs' logic (key, fill, rim) for characters; a sun and sky for outdoors.
- Render with EEVEE while the shot is being set up and keep `samples` low; switch to final samples only for the render.

## 6. Checks

- `mosio check P` validates the render entry; a script error stops the render with `E_BLENDER_SCENE_SCRIPT` and the
  Python message.
- Stills at the first frame of each strip, at every blend, at foot contacts and on long words.
- `mosio caps --project P --blender-render-test` before the first render on a new machine.
