# Checks: check, inspect, stills, fix

Four parts in the order you run them. The first two are automatic and cheap; the third is where real defects turn up.
In a baseline of five agent-made videos `check` and `inspect` were clean in almost every round, yet eleven defects
were found only by opening stills (a card overflowing, text past the bottom edge, flex rows that wrapped, hyphen breaks,
shapes in the wrong place, a line through a label, a visible mask edge). So: a clean report means "no known problem", not "good".
When a measurement and your eyes disagree, trust the measurement first for geometry and timing, and your eyes for taste.

## Part 1. `mosio check P` (static, no render)

Goal: 0 errors and 0 warnings. A warning is a prompt to decide: change the scene, or keep it and write the reason in your
hand-off record. Clear errors before warnings, and warnings before polish.

| Code | Meaning | Response |
|---|---|---|
| `W_GSAP_REPEAT_INFINITE` | a tween loops forever | finite `repeat` computed from the scene length, or one longer tween |
| `W_GSAP_RANDOM` | random values move when tweens are reordered | literals, or `__mosio.random()` stored in constants |
| `W_GSAP_FROM_HIDDEN` | `from()` on something CSS already hides: 0 to 0 | `fromTo` with both ends |
| `W_GSAP_OVERLAP` | two tweens write one property at once | sequence them or use another property |
| `W_GSAP_LATE_TIMELINE` | timeline built after an await or timer | build synchronously, or hold with `delayFrame` |
| `W_GSAP_FUNCTION_VALUE` | a property is a function | compute numbers first |
| `W_GSAP_NESTED_SVG` | a transform on an `<svg>` inside another `<svg>` lands off | animate a `<g>` wrapper, or a top-level `<svg>` in a div |
| `W_MOTION_NO_STAGGER` | three or more entrances on one frame | stagger 0.06 to 0.12 s, or keep and say why |
| `W_MOTION_LINEAR_UI` | a move over 0.3 s on a linear ease (a slow push on a visible element, scale ≤ 0.15 and ≤ 60 px over ≥ 1.5 s, is exempt) | `power3.out` in, `power2.in` out, `power2.inOut` travel |
| `W_MOTION_TITLE_DRIFT` | a title moves after it landed | freeze it; animate a background part |
| `W_MOTION_LONG_EXIT` | exit longer than 0.7x entrance | about 0.6x |
| `W_MOTION_LOOP_TITLE` | a title tween repeats | remove; loop only ambient parts, finitely |
| `W_MOTION_SAME_MOTION` | one entrance for every role | vary the entrance by role |
| `W_MOTION_SAME_TRANSITION` | one transition family (slide, wipe, iris...) on over 70 % of 3 or more scene changes | cut by default; vary kinds; soft seams only where the story changes |
| `W_3D_2D_TRANSITION` | a `push-left` or `wipe-left` seam on a 3D (three.js, WebGL) scene | no transition: a camera handoff across the scenes, or a hard cut |
| `W_MOTION_SCALE_FROM_ZERO` | an entrance starts at scale 0 | start at 0.05 (rule or bar) or 0.85 with opacity 0 |
| `W_MOTION_OVERSHOOT_TEXT` | `back` or `elastic` on text | `power3.out` on text |
| `W_LINT_SKIPPED` | scene too big for the lint | split it; nothing was linted |
| `W_OPAQUE_SCENE` | the scene reads something untracked (eval, computed `fetch()`/`import()`, a computed `src`/`href` given to an element by property or `setAttribute`), so every edit re-renders it; a data object's `src` field and `import("/shared/x.js")` with a literal are tracked | literal URLs, declared assets |
| `E_UNDECLARED_READ`, `E_REMOTE_URL`, `E_UNDECLARED_LIBRARY` | undeclared file, remote URL, undeclared library | declare or remove |
| `E_ASSET_MISSING`, `E_SYMLINK`, `E_TRANSITION_*`, `E_MANIFEST` | manifest or files wrong | see `docs/TROUBLESHOOTING.md` |

## Part 2. `mosio inspect P`

It renders each scene at 15, 50 and 90 % and reports per element ID. It sees: `E_TEXT_OVERFLOW`, `E_TEXT_CLIPPED`,
`E_TEXT_OUTSIDE_CARD`, `W_MARK_OUTSIDE_CARD`, `E_OFF_CANVAS`, `E_COVERED_TEXT` (centre point only), `E_FONT_FALLBACK`, `W_LOW_CONTRAST` (solid backgrounds only),
`W_CONSOLE_ERROR`, `E_SCENE_SCRIPT_ERROR`, `E_BARRIER_TIMEOUT`, `E_NONDETERMINISTIC`. With `--motion` it also steps frames (bounded) for
`W_ONE_FRAME_POP` (visible for exactly one frame) and `W_POSITION_JUMP` (an isolated jump between adjacent frames).

It also reports craft warnings: `W_BLANK_FIRST_FRAME` (the opening is still one flat colour 0.5 s in),
`W_FRAME_EMPTY_BAND` (a 9:16 scene leaves a quarter of the height empty inside the safe area) and
`W_NO_AUDIO` (over 15 s with no sound) every run, and with `--motion` `W_TEXT_HOLD_SHORT` and `W_DEAD_SPAN`.

Each finding carries `at` (scene `file:line`), a `fix` with computed numbers, `fix_options` (the same as data) and a
`crop_image` of the element: apply the number, do not guess. `mosio stills P --at scene.start,transition.end,2.5s` gives a
contact sheet at chosen moments (`2.5s` and `45` are per scene; `@28.9s` or `@867` is a moment of the whole film, in the
scene that shows it). Field reference: `docs/CLI.md`.

| Finding | Response |
|---|---|
| `E_FONT_FALLBACK` | `@font-face` family must equal the file's internal name (`references/project.md`) |
| `E_TEXT_OVERFLOW`, `E_TEXT_CLIPPED` | cut words, wrap, widen the box; at mid-entrance frames, pad the mask by 0.3 em |
| `E_TEXT_OUTSIDE_CARD` | a line of text runs past the card, panel or box around it (one with a background, border or shadow that does not clip): cut words, wrap earlier, or let the card grow with its text (no fixed height) |
| `W_MARK_OUTSIDE_CARD` | an SVG, image or plain box crosses the edge of its card: fit it inside with padding, or clip the card (`overflow: hidden`) if cropping is meant; keep it with a reason for pins, handles or marks meant to overhang |
| `E_OFF_CANVAS`, `E_COVERED_TEXT` | move it, fix stacking |
| `W_LOW_CONTRAST` | change a colour; over gradient, image or video the check is unreliable (false positives and misses), so judge in the still and add a scrim |
| `E_NONDETERMINISTIC`, `E_SCENE_SCRIPT_ERROR` | remove unseeded entropy or wall-clock use; fix the exception |
| `W_TEXT_HOLD_SHORT` | the line leaves before it can be read (it needs `max(1.2, 0.4 + 0.32 x words)` s fully legible): hold it longer or cut words to the count the fix gives; never slow the motion or shrink the type |
| `W_DEAD_SPAN` | nothing changes for over 3 s: add a new event (next word, counter, a mark arriving) or cut the frames the fix names |
| `W_FRAME_EMPTY_BAND` | the subject is too small for the vertical frame: scale the hero to 45-65% of the height, or split into two zones (`layout.md`); `band` gives the empty y range in px |
| `W_BLANK_FIRST_FRAME` | the poster frame is empty: have the hook on screen at frame 0, or fade it in within the first 0.5 s |
| `W_CAMERA_READ_TIME`, `W_CAMERA_TEXT_CUT`, `W_CAMERA_SAFE_ZONE` | the camera rests on text too briefly, cuts it, or parks it in the 9:16 platform bands: apply the fix's `hold`, `fit` or `offset` number (`references/camera.md`) |
| `W_CAMERA_MOVE_SPEED`, `W_CAMERA_MOTION_BEHIND_TEXT`, `W_CAMERA_SHAKE`, `W_CAMERA_EMPTY_EDGES` | the camera moves too fast or too often while text is readable, parallax moves behind text, or the frame shows past the stage: lengthen the shot, lower the parallax, shorten or drop the shake, keep `confine` on |
| `W_TEXT_NO_ID` | visible text no check can see (no `data-mosio-id` on it or an ancestor): run `mosio ids <project> --write` |
| `W_NO_AUDIO` | add a music bed or voice-over; for a muted-autoplay delivery with captions, keep the silence and say so in the hand-off record |

What it cannot see: a mark drawn inside a `<canvas>` past its card (`W_MARK_OUTSIDE_CARD` covers SVG, images and
plain boxes only), text close to an edge but not past it, flex rows
that wrapped, hyphen breaks, SVG text struck by a line, misplaced shapes, a mask edge showing, anything between the three
sampled frames, and every timing problem. Part 3 covers those.

## Part 3. Stills and measurements

### 3a. Choose frames

Frames are scene-local. `preview` defaults to the three sampled beats, which usually miss the interesting moments of a long
timeline, so choose from your `T` constants:

| Frame | Question it answers |
|---|---|
| frame 0 of the first scene | is the thumbnail meaningful |
| frame 0 of a scene reached by a hard cut | nothing empty after the cut |
| one third and two thirds through each entrance | masks, blur and eases look right mid-move |
| the settled hold | hierarchy, margins, accent placed once |
| the first frame of each exit | text did not leave before it could be read |
| last frame of each scene, first of the next | what the seam joins |
| 3 or 4 frames inside every transition | no empty or muddy blend, no doubled text |
| each caption change, zoom, the hero move, the payoff | the work that matters |
| each click, and each frame where an arrow or callout lands | the tip is on its target, not beside it |

`mosio preview P --scene S --frames 0,10,20,30,45,60,75 -o review/S > review/S.json` (one scene per call keeps the
contact sheet readable). The contact sheet is shrunk, which doubles as a small-size read: a line you cannot read there will
not survive a phone. For vertical video open one still at full size as well. If `ffmpeg` is on PATH:
`ffmpeg -i still.png -vf scale=360:-1 small.png`.

### 3b. Read each still

For each chosen frame write a one-line caption of what is there, using only words a viewer with no context would use.
List every element you could not name that way: each is a defect (label it, redraw it, or remove it). Then run these checks
over the set:

- hook at frame 0 and at 0.1 to 1 s; the thumbnail still works
- anything cut by the frame edge; anything in the platform bands
- anything that crosses the edge of the card, label, panel or frame it sits in (a barcode through a label's border, an
  icon over a card's corner): fit it inside with padding, or give the parent `overflow: hidden` if cropping is meant
- empty or one-corner frames, and what the empty part is for
- type that needs a larger size at phone width
- two neighbouring frames that look identical: what moves between them, what moves in the last second
- doubled text, a muddy blend or a jump at a seam; the same transition repeated
- variety: layouts, entrances and grounds change between scenes while palette and faces stay constant
- with the words covered the picture still tells the order of events; with sound off the argument holds
- against the brief, shot by shot: duration, numbers, wording, nothing left from the previous scene

### 3c. Measure

```sh
node $SK/scripts/boxes.mjs review/S.json --size 1920x1080 --margin 96   # text outside the margin, overflow, overlapping text boxes
mosio frames P --scene S --frames all -o h.json && node $SK/scripts/spans.mjs h.json   # static spans, first and last change
```
`boxes.mjs` reports un-clipped positions for words inside masks, so a finding at a frame before that word's entrance is
expected; judge settled frames. `spans.mjs` output is read with `references/timing.md`, section 9. Build a small table
from your code too: line, lands, leaves, words, hold, floor.

## Part 4. Fix and re-check

1. Write findings as records, then fix them in one batch:
   `{"frame": "hook@45", "where": "right edge, button", "issue": "right margin 45 px", "change": "left 70 % instead of 78 %", "keep": "button style, cursor path", "level": "fix-now"}`
   Levels: `stop` (cannot be read, is wrong, or breaks the render), `fix-now` (the video works but loses a viewer here: a dead
   span, a weak payoff, a jump at a seam), `note` (finishing touches).
2. Snapshot with `mosio commit P -m "before round 2"`, apply the batch, run `check` again, and re-open stills only for scenes
   that `mosio plan P` reports as changed. Put the old and new stills of one frame side by side to spot side effects.
3. If the same finding returns after a fix: run `mosio diff P` to see what the last edit actually changed by ID, preview the
   affected frame together with its neighbours, and run `mosio inspect P --scene S` on that scene. If the diff shows an
   unrelated change, `mosio rollback P REV` and redo the one edit; if the edit is right but the frame is not, the cause is in
   the timeline (a tween overriding it) or a shared CSS file, so check `mosio plan P` for which file the scene depends on.
4. Two rounds are normal. A third only for an open `stop`. For a deliverable that matters, hand the brief and the sheets (not
   your intent) to a fresh reviewer (the `mosio-review` skill) and ask for ranked, located records, not a score.
5. Run one-shot commands only; one or two renders at a time.
6. Final message: stills viewed, measurements, warnings kept and why, what was not checked.

## Generic-look audit (built from Mosio's own signals)

Run it on the stills and the code; each hit is a record in part 4.

| Signal | Where it shows | Replace with |
|---|---|---|
| `W_MOTION_SAME_MOTION`, or one ease on nearly every tween | code | entrance chosen by role, two eases per scene |
| `W_MOTION_TITLE_DRIFT`, `W_MOTION_LOOP_TITLE`, text that keeps breathing | code, `spans.mjs` shows change under a held title | a live background part |
| `W_MOTION_OVERSHOOT_TEXT`, bounce on a counter | code | `power3.out` or `expo.out` |
| `W_MOTION_NO_STAGGER`, everything on one beat | code | stagger and different offsets per element |
| a layout repeated in neighbouring scenes | stills at the settled hold | change three of: layout, scale, value, ground, motion |
| all scenes on a dark ground with a glow | stills | alternate grounds; use value change, not a halo |
| frame 0 empty, or a still last second | `spans.mjs`, frame 0 | something visible at 0, something moving at the end |
| every scene centred, one size | stills | asymmetric split, one dominant size |
| numbers with no source, UI nobody drew from a real screen | stills, copy | real assets or labelled samples |
| unchanged defaults: example palette, the first font in `prim.css`, the sample copy | `tokens.css`, text | your own tokens and words |
| copy made of buzzwords, "not X but Y", triple adjectives | text | plain sentence a person would say |
| small marks that follow nothing: stray dots, rings crossing text | stills at full size | remove or attach to a target |
