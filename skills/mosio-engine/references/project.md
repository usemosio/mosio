# Project format, scenes, fonts, frame math

Authoritative spec: `docs/PROJECT-FORMAT.md`. This page is what an author needs day to day.

## Layout

```text
mosio.json          manifest (size, fps, scenes, transitions, assets, audio)
scenes/*.html       one self-contained document per scene; the unit of caching and re-rendering
shared/*.css|js     files several scenes import; list them in "shared"
assets/...          images, video, audio, fonts; list every file in "assets"
data/*.json         hand-written inputs; list them in "assets"
```

Project files must be regular files (a symlink is `E_SYMLINK`). Never touch `.mosio/` (revisions and cache).

## `mosio.json`

```json
{ "mosio": 1, "name": "promo", "width": 1920, "height": 1080, "fps": 30, "seed": 7,
  "background": "#f4efe6",
  "libraries": ["gsap@3.15.1"],
  "shared": ["shared/brand.css"],
  "assets": ["assets/fonts/Inter-Bold.otf"],
  "scenes": [ { "id": "hook", "src": "scenes/01-hook.html", "frames": 90 },
              { "id": "cta",  "src": "scenes/02-cta.html",  "frames": 96 } ],
  "transitions": [ { "from": "hook", "to": "cta", "kind": "wipe-left", "frames": 12 } ],
  "audio": [] }
```

- `mosio` is the format version: write `1` in new projects. A format 0 file still loads; `mosio migrate P` rewrites it
  as format 1 (a revision, so `mosio rollback` undoes it). Format 1 fields are an error in a format 0 file
  (`E_FORMAT_FIELD`). The list below is what differs; the full spec is `docs/PROJECT-FORMAT.md`.
- `width` and `height` are even; `fps` is an integer from 1 to 120. Pick them from the destination first:
  landscape 1920x1080, vertical 1080x1920, square 1080x1080; fps 30 unless the brief says otherwise.
  Recompose for each aspect; never letterbox or centre-crop a landscape film into portrait.
- `libraries` is empty for plain CSS/WAAPI/JS. For GSAP write exactly `gsap@3.15.1` (a version is required,
  `E_LIBRARY_PIN`) and load `/_lib/gsap@3.15.1/gsap.min.js`. Only libraries the toolchain pins are served; there is no
  network for anything else.
- `background` is `#RRGGBB[AA]` or `transparent` (overlay work). Set the scene's own `body` background as well.
- Scene ids are unique, short and stable; they prefix the semantic ids.
- `renderer` picks the Chromium profile; leave it out for 2D work. `"renderer": { "webgl": "gpu" }` renders WebGL
  (three.js) on the machine's GPU: seconds per frame where the CPU baseline (`"swiftshader"`, the default) takes
  minutes for a heavy 3D scene. `webgl` is `"swiftshader"` or `"gpu"`, `webgpu` is `"off"` (default), `"swiftshader"`
  or `"gpu"`, `canary` is `"auto"` (default), `"exact"` or `"tolerance"`. A GPU profile needs a GPU (`mosio caps`
  reports `gpu_present`; otherwise `E_CAPABILITY_UNAVAILABLE`) and is exact only on the same GPU and driver.
  `mosio check` and `mosio caps --project P` say `W_WEBGL_ON_CPU` when a three.js project would render on the CPU on
  a machine that has a GPU. On a machine with several GPUs the engine picks the one with the most VRAM and verifies it
  (`"adapter": "auto" | "integrated" | "<vendor>" | "<index>"`, or `MOSIO_GPU`); `W_GPU_NOT_SELECTED` when it could
  not. Details: the `mosio-3d` skill and `docs/3d/RENDERERS.md`.
- A scene may say `"seek": "direct"`: single frames (`stills`, `preview`, `frames`, `media frame`) then seek straight
  to the frame instead of replaying the scene from frame 0. Only for a scene whose picture is a pure function of the
  frame number (heavy 3D or canvas scenes drawn in `onSeek`); a scene that uses the clock, rAF, timers or RNG after
  load is replayed anyway. Renders always replay, and the field is never part of a cache key. `--direct` on those
  commands does the same for one call.

## Frame math

`total = sum(scene frames) - sum(transition frames)`. A transition overlaps the end of `from` with the start of `to`.
Solve for scenes from the length you want:

| Target | Scenes | Transitions | Scene frames |
|---|---|---|---|
| 6 s at 30 fps = 180 | 2 | one of 15 | 90 + 105 |
| 10 s = 300 | 4 | three of 12 | 78 + 84 + 84 + 90 = 336, minus 36 |
| 9 s = 270 | 3 | two of 12 | 98 x 3 = 294, minus 24 |

Transition kinds are `crossfade`, `wipe-left`, `push-left` (also written `mosio.crossfade` and so on; a namespaced
`vendor.name` is for tools). `params` and `easing` are reserved: the built-in kinds take none and are linear, and
anything else fails `check` with `E_TRANSITION_UNSUPPORTED`. In-scene effects such as iris or dip-to-color are not
manifest kinds; they come from primitives (`references/kit-primitives.md`). Length 9 to 18 frames (0.3 to 0.6 s); the frames must fit
inside both neighbours (`E_TRANSITION_FRAMES`). Hard cut = no entry in `transitions`, and it is the default: most seams are hard cuts, a soft one marks a change of
story, and the kinds vary (`timing.md` section 8). Use `wipe-left` or `push-left` between scenes whose text would ghost
in a crossfade, but never one kind on every seam (`W_MOTION_SAME_TRANSITION`).
Every scene's clock starts at 0. A scene that appears after a transition shows its first 9 to 18 frames sliding in, so
its own frame 0 matters only after a hard cut. Lay out each scene so that its text lands after the transition ends
(start entrances 0.4 to 0.5 s in).

## Format 1 in one place

- `fps`: an integer (30), `"30000/1001"` or `{"num":30000,"den":1001}`. This engine renders integer rates only; a
  fractional one fails `check` with `E_FPS_UNSUPPORTED`. Use 30 unless the brief says otherwise.
- `assets`: a path, or an object `{ "path", "sha256", "role" }`; with `sha256` `check` verifies the file (`E_ASSET_HASH`).
  A plain path list is still right for most projects.
- `params`: typed inputs (`schema` plus `values`) a scene reads as `__mosio.params`; `reads` on a scene narrows what it
  sees. Use it only when a person will edit values from a panel; literal text in the scene is still the default.
- Scene title and role: `mosio edit P --base-rev R scene-meta SCENE --title "Pertanyaan" --role question` labels a scene
  for people and tools (Studio, `media clips`) without changing a frame. Roles are free short tokens; for lessons and
  stories: `intro`, `question`, `explain`, `example`, `step`, `compare`, `recap`, `answer`. Set them before a project gets
  several cuts: `scene-meta` is refused on a multi-video project.
- Several cuts of one video (16:9 and 9:16, long and short) and output presets (transparent MOV or WebM, twice the size,
  loudness normalisation): `references/delivery.md`.
- `requires`, `extensions`: version constraints and tool data; an unknown top-level key is a `W_UNKNOWN_FIELD` warning,
  so a clean `check` also means no typo in a field name.

## Scene document skeleton

```html
<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<link rel="stylesheet" href="/shared/brand.css">
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
<style> body { background: var(--paper); } /* scene layout here */ </style></head>
<body>
  <div class="scene" data-mosio-id="hook/scene">
    <h1 data-mosio-id="hook/title">Words go here, literally</h1>
  </div>
  <script>
    const tl = gsap.timeline({ paused: true });
    tl.fromTo('[data-mosio-id="hook/title"]', { opacity: 0, y: 40 }, { opacity: 1, y: 0, duration: 0.6, ease: 'power3.out' }, 0.5);
    __mosio.timeline(tl);
  </script></body></html>
```

- Set `html, body { width: <W>px; height: <H>px; overflow: hidden }` and `* { margin:0; padding:0; box-sizing:border-box }`
  in the shared CSS. Lay out with absolute positions or flex; the page is a fixed-size stage, not a responsive site.
- Copy, brand colours and sizes live in shared tokens (`:root { --accent: ... }`). Text sits literally in each scene next
  to its id, so changing one word re-renders one scene. Do not read one JSON of copy from every scene.
- Mark timed elements in markup and tween them from script; do not create the elements from script.
- `mosio ids P --write` adds missing ids; `mosio edit P text hook/title "New words"` edits by id (only for elements with
  text and no child elements).
- Other time-driven code (canvas, rAF, WAAPI, CSS keyframes) works; see `docs/PROJECT-FORMAT.md` for `__mosio.onSeek` and
  `__mosio.delayFrame`. Prefer GSAP for everything you write by hand so one timeline owns the timing.

## Fonts: source, naming, weights

The classic failure is text that silently renders in a fallback face. The recipe that works:

1. **Get a file.** The pinned toolchain installs Inter and Inter Display (all weights, `.otf`) in
   `/usr/share/fonts/opentype/inter`, and DejaVu Sans, Serif and Mono in `/usr/share/fonts/truetype/dejavu`.
   `$SK/scripts/fonts.sh PROJECT FILE...` copies files to `PROJECT/assets/fonts/` and prints each file's internal family and
   style. Any other face comes from the registry (below) or as a file the person supplies. Do not point at a font on the web.
   System fonts are not guaranteed to exist on the renderer; never rely on them.
2. **Declare it** in `mosio.json` `assets`, and in CSS: `@font-face { font-family: "Inter Display"; font-weight: 800;
   src: url("/assets/fonts/InterDisplay-ExtraBold.otf") format("opentype"); }`.
3. **Match the internal name.** The inspector compares the family you request with the family the browser reports for the
   file. A family called `InterDisplay` for a file whose name is `Inter Display` gives `E_FONT_FALLBACK`. Read the name
   from `fc-scan --format '%{family[0]}\n' FILE` (what `$SK/scripts/fonts.sh` prints). One family may span several files
   (`Inter` 300, 400, 700 as three `@font-face` rules with different `font-weight`).
4. **Use only weights you declared.** An undeclared weight is synthesized (faux bold) and looks wrong. Check glyph coverage
   for every unusual character (arrows, subscripts, accented letters); a missing glyph falls back for that character.
5. `font-family: "Name", sans-serif`; a generic fallback is allowed but the first name must be the declared one.

Pairing: one family, or a display face plus a text face, with a wide weight gap (300 against 800). Pick the face for
the subject and the look (a lab notebook, an old print, a child's lesson), not Inter by habit; a recipe's look sheet
names its faces.

**Faces from the registry** (open-licence families, Latin Extended, so Indonesian accents render):

```sh
mosio search --type font "hand-drawn friendly"     # category, mood, era, use; e.g. serif, mono, condensed
mosio add font-caveat --to P --weights 400,700      # only the weights you use; --dry-run to preview
```

`add` works in an existing project: it writes the files to `assets/fonts/`, declares them in `assets`, writes the
`@font-face` rules to `shared/fonts.css` (added to `shared`), and pins the version. Its reply gives the exact
`font-family` to use. In each scene: `<link rel="stylesheet" href="/shared/fonts.css">`, then that family. Do not edit
the marked blocks in `fonts.css` by hand; re-run `add` to change weights. A weight you did not add is faux bold: add it.

Search shows the curated `@mosio` faces first. `@gfonts/font-<family>` (all of Google Fonts, about 1,900 families)
appears when you name a family or nothing in `@mosio` fits; it installs the same way, as larger `.ttf` files, so prefer
`@mosio` when both have the face. `@mosio` faces have no true italics: stress with weight or colour, or take a family
with a real italic from `@gfonts` (its `add` reply lists a face with style `italic`). Keep the licence file `add` copies next to the fonts.

## Assets and root

`mosio fix` declares the files under `assets/` (a read of an undeclared file is `E_UNDECLARED_READ`, of a missing one `E_ASSET_MISSING`). Images: PNG/JPEG/SVG as files; keep sizes near the display size
(a 4000 px photo costs render time). Video and audio normally go through native media (the `mosio-media`
skill) rather than `<video>` in a page.

With `MOSIO_SANDBOX=1`, `mosio` refuses to run as root (`E_ROOT_SANDBOX`). In a sandbox that runs everything as root use
`scripts/as-user.sh '<command>'`, which runs as user `mosio` with `/home/mosio` as the working directory. The project
directory must be readable and writable by that user (copy or create it under `/home/mosio`, or `chown` it); otherwise
render and revisions fail on permissions. The browser sandbox is off by default (`MOSIO_SANDBOX=1` turns it on, and then root is refused); leave it as it is.

## Errors seen at check time

`E_MANIFEST`, `E_FPS`/`E_SIZE` (odd size), `E_DUPLICATE_SCENE`, `E_UNDECLARED_READ`, `E_REMOTE_URL`,
`E_UNDECLARED_LIBRARY`, `E_LIBRARY_PIN`, `E_LIBRARY_MISSING` (declared but not installed: run `mosio setup`), `E_TRANSITION_*`, `E_SYMLINK`, `E_ASSET_MISSING` (a declared file does not
exist: run `$SK/scripts/fonts.sh` or add the file). Full table: `docs/TROUBLESHOOTING.md`.
