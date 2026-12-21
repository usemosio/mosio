# Camera: shots aimed at elements

The camera moves the whole scene (the `<body>`) toward the thing the viewer should look at. Use it when the idea is "look
here, then here" or "how big is this really"; do not use it to add life to a still scene. The scene's own animation keeps
running underneath. Full format and every key: `docs/PROJECT-FORMAT.md`, section "Camera".

## 1. Declare it

One block per scene, anywhere in the document, JSON, times in seconds from the start of the scene. Aim at elements by
`data-mosio-id` (with or without `#`), so give every target one.

```html
<div id="city" data-mosio-id="jakarta"></div>
<script type="application/mosio-camera">
{ "feel": "calm",
  "shots": [
    { "shot": "earth-zoom", "from": "globe", "via": ["java"], "to": "jakarta", "at": 0.4, "dur": 2.4, "fit": 0.2 }
  ] }
</script>
```

Targets are measured at every frame, so a shot aimed at something that moves follows it (a running figure, a card
sliding in). For a fixed framing over a moving subject (punch in on a fight, frame a chase), aim at an empty
`position:absolute` box with its own `data-mosio-id` placed over the area to frame; the box must have a size and need
not be visible. A target that changes size (a figure scaling up) changes the zoom with it.

A shot without `at` starts when the previous one ends; shots on the camera never overlap (`E_CAMERA_OVERLAP`); `shake`,
`handheld` and `parallax` ride on top and may overlap. A wrong id or shot name fails the render at once
(`E_CAMERA_UNKNOWN_TARGET`, `E_CAMERA_BAD_SHOT`) with the shot's index.

## 2. Which shot for which job

| Idea | Shot | Notes |
|---|---|---|
| a place on a map, a country in the world, a city in a region | `earth-zoom` | list the nested boxes in `via` (globe, then region, then place); the path pulls back over long distances by itself |
| diagram or process in steps 1, 2, 3; a slide-like walk | `tour` | `"hold": "auto"` holds each stop long enough to read it; a stop can be a group `["#a", "#b"]` |
| a scale story: cell, nucleus, DNA; a planet, a street, a door | `zoom-through` | dive until the target fills the frame, then cut to a scene that starts inside it (same colours at the seam) |
| an archive photo, a portrait, a painting | `ken-burns` | 5 to 8 s, slow; `zoom: [1.05, 1.2]`; keep the face or the subject inside the drift |
| the conclusion, "the whole picture" | `reveal` | start tight on one detail (`from`), pull back to everything (`to`, default the whole stage) |
| a detail to read or point at | `zoom-in`; then `zoom-out` to conclude | push in = focus, pull back = conclude |
| a long timeline or tall infographic | `pan` (`by` or `to`), with `stage: [w, h]` for the size of the artwork | constant speed, slow |
| a route, a river, a process line | `trace` with `along` an SVG path | zoom 1.5 to 2.5 so the path stays inside |
| a molecule, a building, a product turning | `orbit` | 2.5D: a perspective turn of the page, so keep `yaw` within about 25 degrees |
| a chapter change | `whip` to the next area | 0.3 to 0.5 s; it is a cut, not a move to read |
| impact: a hit, a surprise, a wrong answer | `shake` `bump` | once, short, on the beat; `recoil` for a push; `rumble` for something heavy passing |
| documentary feel | `handheld` | off unless declared; sparingly |
| depth in a layered scene | `parallax` + `data-mosio-depth` | far layers (positive depth) move less than near ones |

Changing from one shot to a different framing without a move is a cut: use `blend` (`cut`, `ease-in-out`, `ease-in`,
`ease-out`, `hard-in`, `hard-out`, `linear`) on a shot that starts from its own view (`reveal`, `ken-burns`, `from`).

## 3. Feel

`feel` sets the ease, the overshoot and the noise: `calm` (default look for teaching and storytelling), `firm` (quick and
confident, a small settle), `dramatic` (slow in, fast through, slow out), `handheld` (adds drift while the shot runs).
Override any number on the shot: `ease`, `overshoot` (0 for none), `noise`. Keep one feel per scene.

## 4. Readability rules

These are the numbers `mosio inspect` checks (`W_CAMERA_*`, see `docs/CLI.md` "Camera checks"); follow them while you write.

- Hold on text: a stop holds at least `max(0.8 s, characters / 15)` seconds. `hold: "auto"` does this for you; a short label
  still holds 0.8 s. Never hold less than the viewer needs to read the whole line.
- The text in the target is fully inside the frame during the hold, and inside the safe zone of the platform (9:16: keep
  clear of the top 250 and bottom 400 px of 1920). Use `fit` 0.5 to 0.7 for a text target so it has air; the camera never
  shows outside the stage, so a target at the stage edge ends up off-centre (use `anchor` or move the content inwards).
- Do not move the camera while the viewer is reading: put the text in after the move lands, or hold first. Moves of 0.8 to
  1.2 s read as deliberate; below 0.5 s they feel like a cut (use `whip` on purpose).
- One camera idea per scene. Do not combine a tour with a shake or a zoom-through; two moves in a row need a hold between.
- `shake` is for one beat: at most once per scene, 0.3 to 0.6 s. A long or repeated shake reads as a mistake and makes text
  unreadable. `handheld` never runs under text the viewer must read.
- Stable background behind text: moving texture behind static text tires the eye. Keep the area that moves behind
  readable text small (under about 10% of the central field), or let the text move with the camera (it does).
- Captions or a logo that must not move cannot be exempted from the camera yet: put them in a scene without a camera, or
  composite them as a caption track.

## 5. Checks

The camera block is read when the scene loads, so a mistake shows as a camera error code on the first render, not in
`mosio check`. `mosio inspect` then solves the camera at every frame time and warns, with the shot index, the time range
and a numeric fix, when a hold is shorter than `max(0.8 s, characters / 15)` (`W_CAMERA_READ_TIME`), text is cut by the
frame (`W_CAMERA_TEXT_CUT`), the camera zooms faster than 3 octaves/s or pans faster than 1.5 frame widths/s over readable
text (`W_CAMERA_MOVE_SPEED`; these two caps are provisional and will be tuned from measurements), parallax layers move
behind text (`W_CAMERA_MOTION_BEHIND_TEXT`), a shake runs over 0.6 s or more than twice in 5 s (`W_CAMERA_SHAKE`), the
frame shows past the stage (`W_CAMERA_EMPTY_EDGES`) or 9:16 text sits in the platform bands (`W_CAMERA_SAFE_ZONE`). Render stills at the start, the middle and the end of each shot and in the middle of every hold
(`mosio stills P --scene S --at 0,1.5s,scene.end`): the target must be framed, readable and not cut by the frame. Frames
are a function of their time, so a still equals the same frame of a full render.
