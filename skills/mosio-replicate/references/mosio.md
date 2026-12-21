# Building the replica in Mosio

The `mosio-engine` skill holds the project contract (paused timelines, declared files, `data-mosio-id`, fonts, whole
frames). This page maps the measurements onto it.

## From facts.json to mosio.json

| Measurement | Where it goes |
|---|---|
| `source.width`, `source.height` | `width`, `height` |
| `source.fps_text` | `fps`. This engine renders whole rates only (`"30000/1001"` is valid format but fails `check` with `E_FPS_UNSUPPORTED`): use the nearest whole rate, re-time from frame numbers, and name the change in the report |
| `source.frames` | must equal the sum of scene `frames` minus the sum of transition `frames` (the engine overlaps the two scenes during a transition), or the end of the last clip when footage runs longer |
| each shot (`start`, `duration`) | one scene per shot; a scene followed by a transition gets the shot's frames plus that transition's frames. Check: 150 + 570 + 255 + 210 scene frames with transitions of 15 and 12 frames make 1185 − 27 = 1158. A shot that is one continuous move stays one scene |
| a `cut` boundary | a hard cut between two scenes (no transition entry) |
| a `transition` window | an engine transition (`crossfade`, `wipe-left`, `push-left`) as long as the change takes in its strip (the detector's `end_frame` often runs a few frames long). An engine transition may be 1 frame up to the length of the shorter neighbouring scene (`E_TRANSITION_FRAMES` otherwise); for a replica keep the measured length even where `mosio-engine` `timing.md` would suggest another |
| a `flash` | a short white or colour overlay tweened over its measured frames inside the scene |
| camera `moves` | a GSAP tween on a full-frame wrapper in the scene: `scale` (push or pull), `x` / `y` (pan, tilt), with the measured start, length and nearest named ease |
| caption groups | the native caption track: plain cues for groups, or the `word-highlight` preset from word times; HTML caption groups only for a look the preset cannot make (the `mosio-media` skill) |
| `audio.file` | one clip on an audio track from frame 0, when the sound is kept |
| footage shots (filmed or generated) | clips on a video track, from files the person supplies (the `mosio-media` skill) |
| 3D shots | the browser kit or a Blender scene (the `mosio-3d` skill) |

Times: frame ÷ fps. Mosio wants starts and lengths on whole frames, so keep the measured frame numbers and convert at
the last step.

## Editable afterwards

| Later request | What makes it a small edit |
|---|---|
| "change the headline" | text written in the HTML with a `data-mosio-id`; `mosio edit P text ID "..."` |
| "use our colours / font" | colours and families as tokens in `shared/tokens.css`, never repeated inside scenes |
| "make this shot longer" | tweens timed from the scene's `T` constants plus one slow element that spans the scene, so `scene-retime` stretches a hold instead of exposing a still frame |
| "swap the photo" | images as declared assets referenced by one path |

## Work loop

```sh
mosio init P --width W --height H --fps F               # from facts.json
mosio check P                                           # after each scene
mosio stills P --at scene.start,scene.end,<frames>      # compare by eye with the reference strips (kept outside P)
mosio review-sheet P                                    # every seam of the replica on one image
mosio render P -o out/final.mp4
replicate-video diff <reference> out.mp4 -o .replicate/diff
```

- Reference frames and the reference video stay outside the project folder; keep `.replicate/` next to it, not in it.
- Fonts: the pinned toolchain ships Inter, Inter Display and DejaVu; any other face must be a supplied file. When the
  reference's face is not available, pick the closest available one and name the substitution in the report.
- CPU rendering of WebGL is slow; draw 2D looks with SVG and CSS, and use 3D only where the reference is 3D.
