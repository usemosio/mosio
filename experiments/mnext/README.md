# mnext: a renderer without a browser (experiment)

This is a prototype, not part of the Mosio workspace, its CI or its releases. It asks one question: how close to
Chromium, and how fast, can a scene be rendered when the browser is replaced by parts put together in Rust?

- **V8** runs the page's own scripts (GSAP as shipped) against a small DOM (`src/shim.js`) that lives in the document.
- **Blitz** (Stylo for CSS, Taffy for layout, Parley for text) holds the document; `engine-fixes.patch` is what it
  took to make it agree with Chromium on the test scenes.
- **Skia** draws each frame; raw frames go to FFmpeg with the encoder settings Mosio uses.
- **Canvas 2D** is the same Skia: the page's context (`src/canvas2d.js`) writes its calls into a buffer that
  `src/canvas2d.rs` plays when the frame ends.
- **WebGL 1 and 2** go to ANGLE on SwiftShader, the software driver Chromium itself draws WebGL with
  (`src/webgl.js`, `src/gl.rs`), in ANGLE's WebGL mode, so shaders are checked as a browser checks them.
- **ES modules** (`<script type=module>`, relative imports) are loaded by V8.
- **ICU's data** is in the binary (10 MB), so `Intl` formats and segments text as Chromium does.
- **One opened page, one copy of the process per core** (`--workers N`): the page is opened and its scripts run once,
  then the process forks and each copy seeks to its own range of frames. A page with WebGL cannot be forked (the
  driver has threads of its own): there every worker opens the page itself.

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

WebGL needs ANGLE's libraries in one directory, named with `--gl <dir>` or `MNEXT_GL` (default: `gl/` beside the
program): `libEGL.so`, `libGLESv2.so`, `libvk_swiftshader.so`, `vk_swiftshader_icd.json`. They must come from an ANGLE
build: the files of those names in a Chrome or chrome-headless-shell download are stubs, because Chrome links ANGLE
into its own binary. The workflow `.github/workflows/mnext-angle.yml` builds them (13 MB, about five minutes on a
32-core runner) at the ANGLE revision of the Chromium Mosio pins and keeps them as the artifact
`mnext-angle-linux-x64`; the WebGL results below are the same with that build. Without them a page that asks for WebGL gets `null` and the reason is in `unsupported`.

It prints one JSON line: time per phase, and `unsupported`, the list of things the page used that mnext does not have
(for example `canvas.toDataURL`). A scene with anything in that list is not rendered correctly and belongs to Chromium.

`scripts/cmp.sh <scene> <js>` evaluates one expression in mnext and in Chromium (needs Playwright), which is how the
layout differences were found. `scripts/ssim.sh <scene> <reference.mp4>` compares a render frame by frame with a
Chromium render of the same scene.

## Where it stands

Measured on a 4-core machine without a GPU, 1280x720, against a lossless Chromium render of each scene:

| Scene | Frames | Worst-frame SSIM | Wall time, 1 process | 4 processes | Mosio (Chromium) |
|---|---|---|---|---|---|
| `moderncss` (`:has()`, container query and units, subgrid, `oklch`, `@property`, `text-wrap: balance`, `clip-path`, conic gradient) | 60 | 0.987 | 1.2 s | 0.8 s | 2.3 s |
| `cssfx` (backdrop blur, `mix-blend-mode`, `mask-image`, filters) | 60 | 0.992 | 2.1 s | 1.1 s | 2.4 s |
| `canvas2d` (400 particles a frame: radial gradients, `shadowBlur`, `lighter`, text) | 90 | 0.981 | 3.9 s | 1.9 s | 60.1 s |
| `webgl` (a full-screen fragment shader, WebGL 1) | 90 | 0.995 | 3.4 s | 2.9 s | 5.4 s |
| three.js r187 (standard materials, lights, shadow maps, WebGL 2, loaded as ES modules) | 120 | 0.998 | 10.0 s | 8.1 s | 12.5 s |
| PixiJS 8 (graphics, and text drawn on a 2D canvas and uploaded as a texture) | 60 | 0.985 | 2.4 s | 2.0 s | 3.4 s |

The three.js and PixiJS scenes are not in `scenes/` (they need the libraries). In the PixiJS scene the remaining
difference is the text: Chromium drew it before the page's font had loaded and used a fallback, mnext has the font from
the start. WebGL scenes gain little from more processes: SwiftShader already uses every core, and every worker opens
the page again.

Not there yet:

- Canvas 2D: no `Path2D`, `createPattern`, `drawImage` of anything but another 2D canvas, `filter`, `toDataURL`; text
  is drawn without shaping (no kerning, no ligatures, one font per string) and `maxWidth` is ignored.
- WebGL: textures from images or video, compressed textures, queries, transform feedback and the WebGL 1 extensions
  that add functions (vertex array objects, instancing, draw buffers) are missing; a buffer drawn without
  `preserveDrawingBuffer` is not cleared between frames. Only the three scenes above have been run.
- ES modules: relative and absolute paths only; no import maps, no dynamic `import()`, no top-level await across frames.
- No `element.animate`, no `<video>`, no images loaded by script.
- Subgrid only where the subgrid spans one track of its parent.
- Container sizes are read from the layout before the style pass, so an animated container is one pass behind.
- `getBoundingClientRect` ignores transforms; CSS `float` is off in this build of Blitz.
- `min-height` with `max-width` and `aspect-ratio` in block layout still differs from Chromium.
- Only these six short scenes have been run.

## What the patch changes

- Stylo: `@container` and the `cq*` units are compiled for Gecko only; allowed here. `:has()`, container queries,
  `subgrid` and `text-wrap-style: balance` are switched on.
- Blitz: answers container size queries from the last layout; a way to restyle everything; `text-wrap: balance`
  (the narrowest width that keeps the line count, placed by the text's alignment); paint changes from the first
  prototype.
- stylo_taffy: a subgrid is stretched over its tracks and its aspect ratio does not size it.
- Taffy: a grid item's size that comes through `aspect-ratio` uses the other axis after its `min`/`max` clamp.
