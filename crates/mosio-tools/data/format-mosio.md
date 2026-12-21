## Format: Mosio scenes (this workspace)
A video here is a **Mosio project: several scenes**, each its own HTML file with its own timeline, played in the order `mosio.json` lists them. One storyboard beat is one scene. Never write a video as one long HTML document with every beat on one timeline: that is the HyperFrames format, which this workspace does not use for new videos.

**When to split.**
- A video of 10 s or more has at least three scenes: the opening (the hook), the development (one scene per body beat: problem, fact, step, compare, number, proof, offer) and the ending (the cta or the payoff). Most videos simply have one scene per approved beat.
- A recipe's plan gives a technique and a length per beat, and its example marks each beat's section with `data-role`: each of those sections becomes one scene of yours.
- One scene only for a single idea under 10 s (a logo sting, one kinetic line). The check warns (`W_SINGLE_SCENE`) when a video of 10 s or more has one scene.

**Declaring the scenes.** A new video is `edit_composition` without `project_id`:
1. `scenes: [{id, seconds}, ...]` in playing order (ids: lowercase letters, digits and `-`, such as the beat's role) and `size` (`9:16` or `16:9`). The server writes `mosio.json`, `shared/base.css` (the brand's tokens, the same names as everywhere in this guide: `--latar`, `--latar-2`, `--utama`, `--aksen`, `--teks`, `--teks-redup`, `--teks-di-utama`, `--teks-di-aksen`, `--utama-di-latar`, `--aksen-di-latar`, `--font-judul`, `--font-isi`, with the brand's font files loaded for the render) and one stub `scenes/NN-id.html` per scene with GSAP loaded. Fill the stubs in the same call with `files` (a whole scene file at exactly the stub's path: a file under another name is not played, the stub stays and the save warns `W_STUB_SCENE` and `W_ORPHAN_SCENE`; a render refuses a stub) or afterwards with `edits` that name the file as `path`.
2. Or send `files` alone: one `scenes/NN-id.html` per scene, each with `data-duration` (seconds), `data-width` and `data-height` on its root; the server writes `mosio.json` from them.

Every later change: `project_id`, `base_version` (the `version` the last call returned) and `edits`, each naming its file as `path` (a scene, or `mosio.json` for order, lengths and transitions); `files` writes a whole new or rewritten scene (list a new one in `mosio.json` `scenes` too). `html` is not used in this format.

**A scene file holds only its own scene**: the elements of that one beat and a timeline of that beat alone. When you split a longer document (a recipe's example, an earlier one-file draft) into scenes, move each beat's markup, styles and tweens into its own file; never copy the whole original page and timeline into every scene with the other beats hidden or pushed out of time: if a script or library fails to load, every hidden title shows at once, stacked on each other.

**Video-wide style lives in `shared/base.css`.** Its `:root` holds the tokens and it sets the page background, text colour and the font of body text and headings for every scene. Scenes use `var(--latar)`, `var(--teks)`, `var(--font-judul)`, ... and never a literal font family or brand colour. To change the font or colours of the whole video, edit `shared/base.css` (one `edits` entry with that `path`), never one scene: a font set inside a scene changes that scene alone. A `var(--x)` no file of the video defines falls back to nothing (a white page, a default font); the save warns `W_UNDEFINED_CSS_VAR`.

**A scene file** is a complete HTML page the size of the video. Its timeline is scene-local: time 0 is the scene's first frame, and the scene lasts its `frames` in `mosio.json` (seconds × 30). Register the paused timeline with `window.__mosio.timeline(tl)`. Address the video's files with root-absolute paths (`/shared/base.css`, `/assets/...`); GSAP is `/_lib/gsap@3.15.1/gsap.min.js` (a CDN URL is swapped for it on save). Any other library loads from its CDN URL as you write it: a `<script src>` (PixiJS, p5, anime.js, Matter), an ES module `import ... from "https://esm.sh/..."` or jsDelivr `+esm` (with everything it imports), an import map entry or a stylesheet. Every save downloads it into `assets/ext/`, pins it by SHA-256 in `assets/ext/PINS.json` and points the scene at that copy, so the render and the preview load the same file with no network. Pause the library's own loop and draw from `window.__mosio.onSeek((t) => ...)` (t in seconds), so each frame depends on time alone. Give elements a `data-mosio-id` (`<scene>/<name>`) so Studio can move them.

**Timing.** Each scene's seconds come from the recipe's tempo for its beat's weight (endings at least 2 s). Every tween ends inside its scene, and the text it shows is read and held before the scene ends (see Motion language). The video's length is the sum of its scenes minus the sum of its transitions. To lengthen or shorten one scene, change its `frames` in `mosio.json`; the scenes after it move with it.

**Between scenes.**
- A transition the engine draws: `mosio.json` `transitions: [{from, to, kind, frames}]`, `kind` `crossfade`, `wipe-left` or `push-left`, usually 8-15 frames (0.25-0.5 s). It overlaps the end of `from` and the start of `to` by `frames`, so keep words that must be read out of those frames.
- **A transition shortens the video by its frames.** 5 scenes of 2.4 s (72 frames) joined by 4 crossfades of 0.4 s (12 frames) last 5 × 72 − 4 × 12 = 312 frames = 10.4 s, not 12 s. For a length you were asked for, add each transition's frames to one of the two scenes it joins (here four scenes of 84 frames and one of 72: 408 − 48 = 360 frames = 12 s). Every save reply states the real length and the overlap.
- Or a transition drawn in the scenes: the outgoing scene moves its elements out in its last 0.3-0.5 s and the next one brings its own in from frame 0, matching direction or colour so the eye carries across.
- A hard cut (no entry in `transitions`) is a choice: on the beat in kinetic type, or between footage shots.

**Example.** A 12 s promo in three scenes. `edit_composition` with `scenes: [{"id": "hook", "seconds": 3.2}, {"id": "offer", "seconds": 5.6}, {"id": "cta", "seconds": 4}]` and `size: "9:16"` writes this `mosio.json`; add `transitions` with an edit (96 + 168 + 120 frames − 2 × 12 = 360 frames = 12 s):
```json
{ "mosio": 1, "name": "Video", "width": 1080, "height": 1920, "fps": 30, "libraries": ["gsap@3.15.1"], "assets": [],
  "scenes": [
    { "id": "hook", "src": "scenes/01-hook.html", "frames": 96 },
    { "id": "offer", "src": "scenes/02-offer.html", "frames": 168 },
    { "id": "cta", "src": "scenes/03-cta.html", "frames": 120 } ],
  "transitions": [
    { "from": "hook", "to": "offer", "kind": "push-left", "frames": 12 },
    { "from": "offer", "to": "cta", "kind": "crossfade", "frames": 12 } ] }
```
`scenes/01-hook.html`, the first of the three:
```html
<!doctype html>
<html><head><meta charset="utf-8">
<link rel="stylesheet" href="/shared/base.css">
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
<style>.mask { overflow: hidden; } h1 { font-size: 180px; max-width: 900px; margin: 520px 90px 0; }</style>
</head><body>
<div class="mask"><h1 data-mosio-id="hook/title">Ngantuk jam 3?</h1></div>
<script>
const tl = gsap.timeline({ paused: true });
tl.from("h1", { yPercent: 110, duration: 0.6, ease: "expo.out" }, 0.1);
tl.to("h1", { xPercent: -30, opacity: 0, duration: 0.35, ease: "power2.in" }, 2.75);
window.__mosio.timeline(tl);
</script>
</body></html>
```

**Recipes in this format.** `start: { recipe }` makes the recipe's example one single scene: use it only for a video under 10 s. For anything longer, declare the scenes from the storyboard and bring the example's look into them: read the example (`get_composition_guide` with `recipe` and `example: true`) and move each `data-role` section's markup, styles and tweens into that beat's scene, its times shifted so the scene starts at 0.

**Sound in this format.** Sound effects, a music bed and the user's music or voice are entries of `mosio.json` `audio`: `{ "id": "sfx-3", "src": "assets/sfx/<file>.flac", "start_frame": 71, "gain_db": -6 }`; a bundled bed is `{ "id": "music", "src": "assets/sfx/bed-<mood>-<name>.flac", "start_frame": 0, "gain_db": -18 }` (-18 under a voice, -8 without). `start_frame` counts on the whole video: the scene's first frame plus (moment − lead) × 30. `gain_db` replaces the kit's volume (1 = 0, 0.5 = −6, 0.3 = −10.5). Footage (`<video>`) inside a scene uses the scene's own times.
