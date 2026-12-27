# mnext: a renderer without a browser (experiment)

This is a prototype, not part of the Mosio workspace, its CI or its releases. It asks one question: how close to
Chromium, and how fast, can a scene be rendered when the browser is replaced by parts put together in Rust?

- **V8** runs the page's own scripts (GSAP as shipped) against a small DOM (`src/shim.js`) that lives in the document.
- **Blitz** (Stylo for CSS, Taffy for layout, Parley for text) holds the document; `engine-fixes.patch` is what it
  took to make it agree with Chromium on the test scenes.
- **Skia** draws each frame; raw frames go to FFmpeg with the encoder settings Mosio uses.
- **One opened page, one copy of the process per core** (`--workers N`): the page is opened and its scripts run once,
  then the process forks and each copy seeks to its own range of frames.

Chromium stays the judge: a scene counts as rendered when every frame matches a Chromium render of it.

## Build and run

Linux only (it forks). Needs `curl`, `patch`, FFmpeg on `PATH`, and the Rust toolchain.

```sh
scripts/vendor.sh                      # fetch the six engine crates into vendor/ and patch them
cargo build --release

target/release/mnext scenes/moderncss.html \
  --project <dir with assets/fonts/Inter-Bold.otf> --lib <Mosio library dir, holds gsap@3.15.1/> \
  --font <that font file> --size 1280x720 --fps 30 --frames 60 --workers 4 --out out/moderncss.mp4
```

It prints one JSON line: time per phase, and `unsupported`, the list of things the page used that mnext does not have
(for example `canvas.getContext`). A scene with anything in that list is not rendered correctly and belongs to Chromium.

`scripts/cmp.sh <scene> <js>` evaluates one expression in mnext and in Chromium (needs Playwright), which is how the
layout differences were found. `scripts/ssim.sh <scene> <reference.mp4>` compares a render frame by frame with a
Chromium render of the same scene.

## Where it stands

Measured on a 4-core machine without a GPU, 1280x720, 60 frames, against a lossless Chromium render of each scene:

| Scene | Worst-frame SSIM | Wall time, 1 process | 4 processes | Mosio (Chromium) |
|---|---|---|---|---|
| `moderncss` (`:has()`, container query and units, subgrid, `oklch`, `@property`, `text-wrap: balance`, `clip-path`, conic gradient) | 0.987 | 1.2 s | 0.8 s | 2.3 s |
| `cssfx` (backdrop blur, `mix-blend-mode`, `mask-image`, filters) | 0.992 | 2.1 s | 1.1 s | 2.4 s |

Not there yet:

- No `<canvas>` (2D or WebGL), no ES modules, no `element.animate`, no `<video>`, no images loaded by script.
- Subgrid only where the subgrid spans one track of its parent.
- Container sizes are read from the layout before the style pass, so an animated container is one pass behind.
- `getBoundingClientRect` ignores transforms; CSS `float` is off in this build of Blitz.
- `min-height` with `max-width` and `aspect-ratio` in block layout still differs from Chromium.
- Only these two short scenes have been run.

## What the patch changes

- Stylo: `@container` and the `cq*` units are compiled for Gecko only; allowed here. `:has()`, container queries,
  `subgrid` and `text-wrap-style: balance` are switched on.
- Blitz: answers container size queries from the last layout; a way to restyle everything; `text-wrap: balance`
  (the narrowest width that keeps the line count, placed by the text's alignment); paint changes from the first
  prototype.
- stylo_taffy: a subgrid is stretched over its tracks and its aspect ratio does not size it.
- Taffy: a grid item's size that comes through `aspect-ratio` uses the other axis after its `min`/`max` clamp.
