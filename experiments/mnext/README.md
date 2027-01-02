# mnext: a renderer without a browser (experiment)

This is a prototype, not part of the Mosio workspace, its CI or its releases. It asks one question: how close to
Chromium, and how fast, can a scene be rendered when the browser is replaced by parts put together in Rust?

- **V8** runs the page's own scripts (GSAP as shipped) against a small DOM (`src/shim.js`) that lives in the document.
  What `DOMParser` reads is a document of its own that is never drawn (`src/markup.rs`: html5ever for HTML, roxmltree for
  XML), made of the same nodes; they enter the page when a script puts them there.
- **Blitz** (Stylo for CSS, Taffy for layout, Parley for text) holds the document; the patches in `engine-fixes/` are what it
  took to make it agree with Chromium on the test scenes.
- **Skia** draws each frame; raw frames go to FFmpeg with the encoder settings Mosio uses.
- **Canvas 2D** is the same Skia: the page's context (`src/canvas2d.js`) writes its calls into a buffer that
  `src/canvas2d.rs` plays when the frame ends.
- **WebGL 1 and 2** go to ANGLE on SwiftShader, the software driver Chromium itself draws WebGL with
  (`src/webgl.js`, `src/gl.rs`), in ANGLE's WebGL mode, so shaders are checked as a browser checks them.
- **WebGPU** goes to wgpu (`src/webgpu.js`, `src/gpu.rs`): `navigator.gpu` keeps the page's objects and sends each
  call to wgpu, on SwiftShader's Vulkan or, with `--gpu`, the machine's.
- **CSS animations and transitions** are Stylo's, on a clock that is the time of the frame. One that a frame starts
  (a class added by the timeline) counts from the frame before, which is the rule of Mosio's runtime in Chromium.
  `element.animate` becomes a `@keyframes` rule and the element's `animation`. Where a page has any of these, a
  worker first goes through the frames before its own (script and style, nothing drawn), so that each animation
  starts when it would have.
- **Sound** is not the page's but the project's, as in Mosio: each `--audio file[,start frame[,gain dB]]` is resampled
  to 48 kHz stereo, delayed to its frame and summed, the mix is cut or padded to the length of the pictures, brought to
  -14 LUFS in two linear passes (`--loudness measure` skips that) and put under the pictures as AAC, the pictures
  copied. On a 2 s scene with two files the result has the level of Mosio's own mix of the same project (RMS within
  0.1 %; the samples differ by 1.2 % RMS after AAC).
  A clip takes the keys of a clip on Mosio's timeline after those three: `in=<seconds into the file>`,
  `rate=<1/4 to 8>` (the pitch is kept), `len=<frames it sounds for>`, `fadein=<frames>`, `fadeout=<frames>` and
  `curve=power` (equal power; linear without it), as in `--audio "music.mp3,30,-6,in=4,rate=2,len=90,fadeout=30"`.
  Measured on a tone that changes pitch at a known second: the clip starts, changes pitch, fades and ends on the
  expected tenth of a second at rates 1/4, 1 and 2. A value a key does not take is a finding. Ducking one track
  under another and crossfades between clips are not here.
- **3D transforms**: `perspective` on the parent with its origin, `perspective()`, `rotateX/Y/3d`, `translateZ`,
  `matrix3d`, the `rotate`/`translate`/`scale` properties with a third axis, `backface-visibility`. The element and
  what is in it are drawn flat and projected, so an element with a 3D transform inside another is flattened into
  its parent's plane, which is what `transform-style: flat` means. On `scenes/three-d.html` (six cases, four of them
  moving, 90 frames) the mean against Chromium is 0.9917 and the worst frame 0.9598, the frame where a turning
  card is edge-on. `getBoundingClientRect` of such an element answers as if it had no 3D transform.
- **`transform-style: preserve-3d`**: the children of such an element keep their place in space: their matrix is
  multiplied into their parent's, each is projected on its own, a back that is turned and hidden is left out, and
  the parent draws them from the farthest to the nearest by the depth of their middles. That order is right for
  boxes that do not cut through one another (a cube, a card with two sides, a ring); Chromium splits planes that
  intersect, which is not done. On `scenes/cube.html` (two turning cubes, a card flipping, a ring of eight, 90
  frames) the mean is 0.9914 and the worst frame 0.9898.
- **Floats** (`float`, `clear`): Blitz has them behind its `floats` feature, which is on. Seven pages (left, right,
  two floats, `clear`, a floated image, a clearfix, four boxes that wrap) have a worst frame of 0.9928 or more.
- **Text**: `-webkit-text-stroke` (drawn over the fill, or under it with `paint-order: stroke`), `text-overflow:
  ellipsis`, and line clamping in the spelling pages use (`display: -webkit-box; -webkit-box-orient: vertical;
  -webkit-line-clamp: N` in one rule, which is rewritten to `display: flow-root; line-clamp: N`): the box is as
  high as its N lines and the last one ends in an ellipsis. Shadows and decorations of a line that is cut are
  still drawn for the whole line.
- **Fonts of the machine** (`sans-serif`, `serif`, `monospace`, `system-ui`, emoji, a script the page has no font
  for): asked of fontconfig (`fc-match`) the way Chromium on Linux asks. A generic name is the one family fontconfig
  answers Arial, Times New Roman, Courier New or `system-ui` with; an emoji cluster takes the emoji font first; any
  other missing letter or sign takes the one file fontconfig gives for that character, thickened or slanted by Skia
  when the text is bold or italic and the file is not. Eight pages (emoji, emoji beside text signs, CJK, Arabic and
  Hebrew, Cyrillic, Greek, Thai, Devanagari, the four generic names in four styles) match Chromium on the same
  machine at 0.993 or more, worst part 0.84. As with Chromium, the picture then depends on the fonts installed: a
  machine without `fc-match` or without the font gets the finding as before, and a family the page names but
  does not bring (`Helvetica`) is still a finding. `MNEXT_SYSTEM_FONTS=0` turns it off.
- **`fetch`** reads files of the project (`Response`, `Blob`), `createImageBitmap` makes an image of one, and an
  element scrolls (`scrollTo`, `scrollLeft`, `scrollTop`; a smooth scroll is a finding).
- **ES modules** (`<script type=module>`, relative imports, import maps) are loaded by V8.
- **ICU's data** is in the binary (10 MB), so `Intl` formats and segments text as Chromium does.
- **One opened page, one copy of the process per core** (`--workers N`): the page is opened and its scripts run once,
  then the process forks and each copy seeks to its own range of frames. On macOS and Windows every worker opens the page
  itself, for any page: it is a process of its own, and the table of which piece of the video is next is in a file they
  all map. So it is for WebGPU and for WebGL on a graphics card.
- **A page with WebGL is opened once too** (Linux on x86-64). The driver has threads of its own, which a `fork()` leaves
  behind, so the process is copied with all its threads (`src/copy.rs`): a signal stops each while it waits for work,
  its registers go on its stack, and in the copy a new thread goes on from there. That takes about 20 ms. One copy goes
  ahead of the process that draws: it runs the scripts of the frames, draws nothing into the canvas, and leaves a copy
  of itself where the next worker is to begin, so that no worker goes through the frames before its own
  (`src/ahead.rs`). In a video of two pieces or more for each worker it does so whenever a worker is free, from two
  pieces on, and goes on until about as much is left as the last of them has before it: that it draws itself. In a
  shorter one each worker gets one run, and where that begins follows from what drawing a frame and going past one have
  taken so far. Later, a worker that is done does not go through the frames between to help with another's: the one with
  the most left makes a copy of itself for that, which goes on in the place of the first. This is done for pages whose
  video can be drawn in pieces: no CSS animation or transition, no `will-change` and no `<video>`. For others every
  worker opens the page itself, and so it does where a thread does not come to rest or the driver does not answer in the
  copy.
- **Threads for WebGL**: SwiftShader starts a thread for each core, and each looks for work for a while before it
  sleeps. In a video of two pieces or more for each worker, a worker gets its share of the cores instead (Linux,
  `src/gl/threads.rs`): one thread with a worker for each core. SwiftShader takes that number only from a file
  `SwiftShader.ini` in the folder ANGLE's libraries are loaded from, so a worker loads them from a folder of links with
  such a file, which is there until the first context is. A file of that name in the libraries' own folder is left alone.
  One worker keeps all the threads.
- **A worker goes through the frames before its own**: their scripts run in order, so what a page keeps from one frame
  to the next is as with one worker. Of a WebGL page only the drawing into the canvas itself is left out there, which is
  most of the time such a page takes; what is drawn into framebuffers and buffers of its own is drawn. The calls of a 2D
  canvas are kept there until somebody looks at it (the page draws it or reads it, or a frame is shown), and what was
  drawn before a call that covers all of the canvas (`clearRect`, `fillRect` with an opaque colour, `reset`) is then not
  drawn at all (`src/canvas2d/held.rs`). Calls that take a picture are played at once. So that little is
  gone through twice, each worker of a WebGL page draws a long run of frames and not every third or fourth piece
  (`src/share.rs`): who begins later in the video gets fewer, and who is done takes the second part of another's run, as
  long as it lies ahead, for a page cannot go back. The video is encoded in the same pieces as ever: frames that are
  drawn by another worker than the one that began their piece go to that one in files. A video of up to three pieces for
  each worker is drawn piece by piece in turn where each opens the page itself: a scene that keeps every core busy with
  one worker is done later when all draw to the end. The process that starts the workers is one of them, since it has
  the page open. Where two runs meet, the frame has to be the same from both workers, and so has every canvas that is
  shown later without having been cleared. Where they are not, or a script reads a canvas that lacks drawings, the video
  is made again with all of them.
- **`--workers auto`** (with `--max-workers N`, no more than N): where the process forks, one worker per core. Where a
  worker opens the page itself (`src/auto.rs`) the video begins with one process, which measures what opening the page
  took, what a frame takes, what a frame takes that is only gone through, and how many cores it keeps busy. Others start
  when they would end the rest sooner by more than opening the page once took, where the rest is taken to need no more
  than half the time drawn so far (an entrance is often a page's only heavy part), or twice that time for a page with
  WebGL. Copies have the page open, so they start as soon as they save a quarter of a second, and in a video of two
  pieces or more for each worker from the first frame on. They take the pieces that are left, or runs of a WebGL page,
  or, on a page with CSS animations or a canvas, one share each, shorter the more frames there are to go through before
  it. WebGL on a graphics card stays with one.
- **A render that is stopped leaves nothing behind** (`src/stop.rs`), whichever of its processes is stopped and however,
  `kill -9` too: scenes, workers and FFmpeg end with the process that started them (Linux: `PR_SET_PDEATHSIG`; macOS: an
  mnext looks every 0.2 s whether its parent is there; Windows: a job, `src/job.rs`). All files are made in
  `<out>.<process>.parts`, and the video is moved to `--out` when it is whole, so an earlier video there stays until then.
  On Linux and macOS a small process of its own waits for the last one and takes the folder away. When a worker dies the
  others are stopped and nothing is rendered. Not covered: on Windows a render that is killed leaves the folder, and on
  macOS an FFmpeg that joins the parts or adds the sound ends when it is done. `tests/stopped.sh <lib>` checks this.
  When every process is killed at once the folder stays too; `mosio render` takes such a one away before it renders into
  the same directory (`lifecycle::sweep_stale_temp`; a render that is still running holds a lock in its own).
- **The still layer**: the drawing of a frame is recorded first and compared with the last frame's. What the page
  draws first and draws the same way again (a background, cards that do not move) is kept as pixels, and only the rest
  is drawn. Nothing has to be marked in the page; `--no-layers` turns it off.
- **A whole project** (`mnext project <dir> --out f.mp4 [--workers N] [--output name] [--fallback cmd args...]`):
  reads `mosio.json`, checks every scene first, and only when all of them pass renders them (on Linux the first is
  checked by a copy of the process that then renders it, so that its page is opened once), joins them with the
  project's transitions (`crossfade`, `wipe-left`, `push-left`: Mosio's own blends, on the same frames) and adds the
  project's sound. A scene encodes its own frames; only the frames a transition blends are kept as drawn, blended
  and encoded apart (as soon as both scenes are drawn, beside the next one; the sound is made beside them all), and the
  pieces are joined without encoding anything twice. A scene gets what Mosio gives it:
  `Math.random` seeded from the project's seed and the scene's id (mulberry32, the same numbers), and no WebGPU.
  A project mnext does not do (media tracks, native captions, external renders, more than one video, project
  inputs, `timing.json`, a transparent background, an output that is not H.264 4:2:0) or a scene with a finding is
  not rendered: the reasons are printed and the exit code is 3, or with `--fallback` that command runs in its place
  (`--fallback mosio render <dir> -o f.mp4`), so one command always ends in a video. Against Mosio's Chromium render
  of the same projects on four cores: six scenes with five transitions at 1920x1080 (735 frames) mean SSIM 0.9913,
  worst frame 0.984, 10.3 s against 11.3 to 11.8 s; one 600-frame scene 0.992, 20.6 s against 30.0 s; one 300-frame
  scene 0.9989, 1.8 s against 3.1 s; the three kinds of transition and a sound track in one project 0.9914. At
  1080p most of the time is x264 in both, which is why the six-scene project is only a tenth faster.
  One project of seven effect scenes showed three things the one-feature pages had not: `backdrop-filter` with
  `filter` on one element spread past the rounded box (fixed), a canvas of random particles differed (the seed,
  fixed), and a scene that animates the attributes of an SVG filter from `__mosio.onSeek` differs from Mosio's
  render because that render stands still on its first frame while mnext's moves as the script says (worst 0.947,
  left as it is).
- **Pieces of an earlier render** (`mnext project ... --units DIR`, which is how `mosio render` uses its cache): the scenes,
  transitions and sound that DIR/have.json names are taken as they are, neither checked nor drawn, and the others are
  put in DIR when the video is whole. What the project itself holds is looked at every time. Which pieces still fit is
  Mosio's to know (`crates/mosio/src/cli/engine_cache.rs`): its keys hold all a scene is made of, this program, the WebGL
  libraries and FFmpeg. `tests/cache.sh <lib>` changes one thing after the other and compares with a render without.
- **Another size** (`mnext project --scale S`, which is how `mosio render --draft` and an output with a `scale` are
  rendered): the video is S times the size of the project, drawn at that size and not scaled afterwards. Only sizes that
  come out whole and even are made, and a media query about the resolution is refused. The page reads S as its
  `devicePixelRatio`, and its canvases have the size it gives them, as in Chromium. The page is laid out in the pixels of
  that size, as in Chromium: a line of text begins on a whole one, a border is at least one wide, and
  what is measured in pixels when it is drawn (dashes, underlines, list markers, scroll offsets) is measured in those. At
  half the size 570 of the 591 cases that are drawn have 0.99 or more against Chromium at half the size on their worst
  frame (of the 563 there were before the page was laid out so, 453 had, and 548 have now). The lowest are fine repeating
  gradients (0.90), where Chromium's picture changes at the edges of the tiles it draws in.
- **Draft** (`--draft`): the frame is drawn at half size and scaled up by the encoder, with a quicker encode
  (`ultrafast`, crf 23; `mnext project` takes the crf of the output). `--scale S` sets the size alone. A 2D canvas is drawn at the smaller size too.
- **WebGL in a smaller video** (`src/gl/small.rs`, `src/small.rs`): at a half, a third, ... of the size the drawing buffer
  of a WebGL canvas is made smaller by the same number, where that looks the same. The page does not notice: its canvas
  has the size it gave it, and the viewport, the scissor box, `gl_FragCoord` and `gl_PointSize` are translated. Whether
  it looks the same is tried, not guessed: the check of a scene draws frames both ways and compares each canvas (SSIM of
  0.98 or more on its worst frame). It does that after it has said what it found, beside the render, which waits for it
  only when it comes to draw into a WebGL canvas. A canvas stays whole where the two are not alike (detail as small as a
  pixel of the video: fine lines, a wall of small textured tiles), where the script reads it back, where the page shows
  it larger than it is, and where its size does not divide. If a script reads the canvas only in a frame that was not
  tried, all of the scene is rendered again with the canvas whole. Frames are the same with any number of workers
  (`tests/workers.sh`, at half the size).

Chromium stays the judge: a scene counts as rendered when every frame matches a Chromium render of it.

## Build and run

Linux, macOS and Windows (x64). Needs `curl`, GNU `patch`, FFmpeg on `PATH`, and the Rust toolchain.

```sh
scripts/vendor.sh                      # fetch the eight engine crates into vendor/ and patch them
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

On macOS ANGLE draws through Metal and needs `libEGL.dylib` and `libGLESv2.dylib`; on Windows (x64)
it draws through Direct3D 11, on Windows' own rasterizer (WARP) when there is no graphics card or with
`MNEXT_GL_DEVICE=cpu`, and needs `libEGL.dll`, `libGLESv2.dll` and `d3dcompiler_47.dll` (Windows has one of its own).
The same workflow builds them (`mnext-angle-macos-arm64`, `mnext-angle-macos-x64`, `mnext-angle-windows-x64`); the
npm packages take the files that `packaging/mnext-gl*.sha256` name. The files of a Chrome or
chrome-headless-shell install are stubs there too.

It prints one JSON line: time per phase, `rendered`, and `unsupported`. `webgl` says what drew the page's WebGL (`gpu`,
`swiftshader`, `none`, ...) and `webgl_renderer` is the name ANGLE gives it, with the graphics card in it; a page without
WebGL has no `webgl_renderer`. `mnext project` has both for each scene, in `scene_stats`. `MNEXT_GL_INFO=1` prints the
name to stderr as well. `tests/gl.sh <lib>` checks this.

`mnext gl-info [--gl <dir>] [--gl-adapter <text>]` says the same without a page: one line of JSON on stdout, exit code 0.

```json
{"adapters":[],"renderer":"ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)","webgl":"swiftshader"}
```

`adapters` are the graphics cards Windows lists, each with its `name`, whether it is `software` (Windows' own
rasterizer) and whether it is the one that draws (`chosen`); on Linux and macOS the list is empty. Where WebGL cannot
be drawn the line is `{"error":"...","webgl":"none"}`.

**Which graphics card, on Windows.** ANGLE draws on the first card Windows lists; on a laptop with two that is often the
one in the processor. `--gl-adapter <text>`, or `MNEXT_GL_ADAPTER`, chooses another by a part of its name, in any case of
letters: `--gl-adapter nvidia`, `--gl-adapter "rtx 3060"`; of several that fit, the first. When none fits, mnext lists
the cards and ends with exit code 2, and a card that does not start is an error too: another one is never taken in its
place. Two cards do not draw exactly the same frames. The option is refused on Linux and macOS. On Linux WebGL is drawn
on the processor unless `--gpu` or `MNEXT_GL_DEVICE=gpu` is given; the card is then one of the Vulkan driver's
(`VK_ICD_FILENAMES` names another driver, `ANGLE_PREFERRED_DEVICE` a card by its whole Vulkan name).

### A page it cannot draw right is not rendered

mnext draws less than Chromium does, and the danger is a video that looks finished and is wrong: a table that became
blocks, an animation that never ran, text in another font. So everything it knows it would draw differently is looked
for, and one finding ends the render: the list goes to stderr and into `unsupported`, no output file is left, and the
exit code is 3 (4 when a worker died). The caller renders that page with Chromium.

| Looked for | How |
| --- | --- |
| CSS the engine did not understand: a property, a value, a rule, a selector | Stylo's parse errors, which the patch now reports, `-webkit-` properties included. Properties no frame shows (`cursor`, `user-select`, scroll bars, other engines' prefixes) are let through |
| CSS it understands and does not draw: columns, `writing-mode`, `box-decoration-break`, `hyphens`, a table caption, a table whose collapsed borders are not the same on every cell, a `border-image` that is not a gradient stretched over the box, list markers outside the ones listed below, a tab after other text on its line in text that keeps its white space | The computed style of every shown element, on each frame whose document changed |
| `iframe`, `object`, `embed`, form controls | The same walk |
| Inside an `<svg>`: a `transform`, `filter`, `mix-blend-mode`, `clip-path` or mask set by CSS and not by the attribute; an inline `<svg>` that cannot be read; `getBBox` of an element that has no simple geometry (`<text>`, `<use>`) | The same walk, where the SVG is read, and where it is called |
| Canvas text in a family no font file was given for; canvas text drawn while the page loads by a page that did not wait for its fonts, and left as it is (Chromium shows a font of the machine there) | Where the text is drawn |
| A place scrolled to while the page loads, by a page that did not wait for its fonts, and not scrolled again (Chromium keeps what is in view in place when the font comes in, so it ends up somewhere else there) | Where it is scrolled |
| Text in a family the page names but did not bring, or a character neither its fonts nor the machine's have a glyph for | Each text node against the files of the page's `@font-face` rules, `--font`, and the machine's fonts for generic names, emoji and other scripts |
| A script that throws, a `TypeError` or `ReferenceError` the page caught and logged, a promise rejected with no handler, a script, module, image or style sheet that is not there, a URL outside the project | Where each is loaded |
| What the shim does not have (`canvas.toDataURL`, waiting for an `element.animate` animation to finish, ...) | Where each is called |

The first frame is looked at before anything is drawn or encoded, so most pages are refused in well under a second.
`--check` looks at nine frames across the video and renders nothing. `--allow <start of a line>[,...]` accepts
findings (`--allow "font:"`, `--allow all`), for a difference the author has looked at and does not mind.

Of 93 one-feature pages rendered in both engines, 12 are refused, each naming its feature, and the 81 that render
have a worst frame of SSIM 0.987 or more and no 64x64 part of a frame under 0.82. Before the checks, 20 of the 61
rendered wrong with an empty list. The walk costs under 0.2 ms a frame on the scenes here.

Five real videos (45 to 60 s each) and two recipe examples, rendered whole in both engines, found these, all
of them drawn wrong without a word, with every frame above SSIM 0.97. Each has a small page that shows it:

- a box with a transform, an opacity or a filter and no `position` was painted under the background of the box
  after it; it is painted with the positioned boxes now
- `vector-effect: non-scaling-stroke`: the stroke width and the dashes keep the size that was written, whatever
  the SVG is scaled by (not yet under a CSS transform of an ancestor)
- `clip-path` cuts the element's own outer shadow and outline, and they fade and blur with the element
- an element with `opacity` or `filter` (a `blur(0px)` that GSAP leaves behind too) no longer cuts off what
  reaches out of its box
- a box with `position: absolute` belongs to the element with `opacity` (a blend mode, a `clip-path`, a mask,
  `isolation`) it is in, also when that element is not what it is placed against and something between the two has
  `overflow: hidden`: it is drawn in that group and outside those clips (`tests/cases/w_fx/group_placed_*`)
- the place of an inline-block in a line of text took the letter spacing once more
- a hidden `<svg width="0" height="0">` that only holds definitions no longer refuses the page

Twenty agents then wrote about 200 scenes of what a video can hold (type, layout, effects, transforms, SVG,
canvas, WebGL, Pixi, animation libraries, media) and cut each difference down to a small page. Of the 637
scenes and pages they left, 172 matched Chromium (every frame at SSIM 0.99 or more) before the fixes of that
day and 270 after; none that matched stopped matching. 156 are still drawn wrong and 108 are refused. Fixed
from their reports:

- a gradient in a background with its own size or place was drawn around the centre of the box, not of the
  tile, so a grid of gradient lines was missing; `to top right` and its like point at the corner of the tile
- an element with an `id` is a global of that name, and `DOMContentLoaded`, `load` and `window.onload` fire
- `textContent = ""` clears the line that was drawn; a text node has `remove`, `before`, `after`, `replaceWith`
- `opacity` and `visibility` of an inline element (a word in a `<span>`) are drawn, on the boxes in it too; its
  `filter`, `mix-blend-mode`, `clip-path` and mask are refused
- `matchMedia` answers for the size of the video (`gsap.matchMedia` ran nothing)
- a WebGL texture or drawing buffer that nothing was written to is transparent black, not what was in memory
- `--allow` is heeded by `mnext project`

Bootstrap 5.3 and Bulma 1.0, as they ship, were refused for rules no element of the page matched (print,
autofill, touch) and are now drawn at SSIM 0.995 and 0.987 at worst; what still refuses them is a table with
collapsed borders:

- a declaration that is not understood counts only once an element matches its rule
- a table wider than its content gives the room to its columns in proportion to their content
- `font-weight: 100 900` in `@font-face` no longer draws regular text with a fake bold

More from the same reports, each with its page in `tests/`:

- a percentage in a transform is of the element's box in `getComputedStyle` (GSAP moved a box centred with
  `translate(-50%, -50%)` by 50px), and `transform-origin` is given in px
- a value a script gives a style that is not understood is left out, as a browser does, and said in `notes`
  (GSAP writes `inset(10% 0 0 4.2 round 5px)` between two shapes); it refused the whole video
- a picture a script writes into the page as a `data:` URL is read
- SVG text takes its font, size, weight, letter spacing and `text-anchor` from CSS
- `background-clip: text` on an inline element is cut to that element's text

Canvas text is shaped as Chromium shapes it (HarfRust, which the engine already carried): kerning, ligatures,
`letterSpacing`, a font of the machine for emoji and for the generic families, a slant or a bold the family has no
file for, `maxWidth`. `measureText` gives the ink box and the six baselines; 193 cases of it (four fonts, eight
texts, six baselines and alignments) were read from the Chromium Mosio pins and all agree to 0.06px. This is what
Pixi places its text by, so of the agent's 36 Pixi scenes and pages 31 now match where 9 did (`Assets.load` too: `canPlayType` answers as that Chromium does). A WebGL canvas keeps its
colours multiplied by alpha when it is put on the page, so a colour brighter than its alpha is added to what is
under it (Pixi with `backgroundAlpha: 0` over a video). `backface-visibility: hidden` hides an element turned
round without perspective, and `<table border>` draws its borders.

One page per row of Blitz's own list of what it does not support (181 pages) gave 85 that match Chromium, 8
near, 43 refused and 38 drawn wrong without a word. Of the 38 these are now refused: `direction: rtl` on an
inline element, `unicode-bidi`, `text-justify`, `text-overflow`
with a string, `font-size-adjust`, `font-variant-alternates`, `list-style-image`, `empty-cells`,
`overflow-clip-margin`, `contain: size` or `style`, `<q>`. Still drawn wrong: `backface-visibility: hidden`
outside `preserve-3d`, `subgrid`, an image as `content`, `<table border>`, `corner-shape`, planes that cut
through each other, some lines of `text-wrap: balance`, the "…" of a line clamp, small caps a font does not have, `content-visibility: hidden`.

`tests/` holds 525 of those scenes and pages as small projects, and `tests/run.sh` renders each in Chromium
and in mnext and fails when one got worse than `tests/expected.tsv` says it was.

`tests/film/` is a film of Mosio's own, 20 s at 1920x1080: five scenes with four transitions, WebGL canvases of three.js
and one by hand that draws into a framebuffer of its own, drops that run together, paths that are drawn, a 2D canvas,
twenty pictures that `tests/film/images.mjs` draws, and a `transform` that GSAP and the page both write. `tests/film.sh
<lib>` renders it with 1, 3, 4 and an automatic number of workers, which all have to have the same frames, and compares
it with Chromium's, at the whole size and at half of it: every scene at SSIM 0.99 or more. Work on speed is checked with it.

Every frame that is drawn is looked at for what would be drawn differently from Chromium (`src/check.rs`). After the first
look, only the elements are looked at again that were restyled, had an attribute set, or gave a finding, and those whose
answer hangs on other elements (a `<use>`, a `clip-path: url()`, a box placed against the one around it); when an element
comes, goes or moves, or a `<style>` gets other text, all of them are. `tests/quick.sh <lib>` makes each look a second
time at every element and wants the same findings: on every frame of the cases above, and of 696 pages that
`tests/quick/pages.mjs` writes, where what is found comes at frame 12 and goes at frame 24, or comes and goes at random.
It takes an mnext built for it, with the feature `check-both`; nothing of it is in the one that is used.

The worst frame of the five videos went from 0.974-0.996 to 0.978-0.997; the pages above from 0.91-0.97 to
0.994-0.9995. Render time did not change (old and new binary in turn, same machine).

Still refused: text in columns, vertical text, `::first-letter` and `::first-line`, `hyphens: auto`, form controls,
`box-decoration-break: clone`, `iframe`, and the two things above that Chromium itself does by the order its fonts
arrive in (canvas text and a scroll position set before the fonts are there).

#### What was taken off the refused list, and what that found

Each of these was made to match Chromium on its page and on a second page written afterwards, so that a fix is not
fitted to one picture:

- Underlines: `wavy`, `dashed`, `dotted` and `double`, with Blink's wave (its length and height come from the
  thickness in steps) and its gaps where a letter crosses the line (`text-decoration-skip-ink`). **A plain
  underline had been passing the walk and was wrong**: it sat about 6 px lower than Chromium's at 54 px text and ran
  through descenders. Blink does not use the font's underline position; it puts the line a gap under the baseline.
- List markers: roman, alphabetic, greek and zero-padded numbers, with tabular figures as in Chromium. **The plain
  bullets had been passing too, at the wrong size and place**: Blink draws `disc`, `circle`, `square` and the
  triangle of `details` as shapes sized from the font's ascent, not as glyphs.
- Outlines and borders that are dashed or dotted on a box with rounded corners: one stroke along the middle of the
  border, starting after the top left corner, with Blink's dash and gap.
- `border-image` with a gradient: the gradient is as large as the border box and its nine parts are stretched.
- `background-blend-mode`. **Found on the way: a `background-image: url(...)` on a page that stands still was
  never drawn.** The picture is fetched while styles are resolved and handed to the document at the start of the
  next resolve, which a still page never had. mnext now resolves once more when a file was asked for.
- `counter()` and `counters()` in `content`, with `counter-reset`, `counter-increment` and `counter-set` scoped as
  CSS Lists has it.
- `position: sticky`, against the nearest box that scrolls or the viewport, held inside its parent.
- Tabs at the start of a line in preformatted text, `tab-size` spaces each.
- Tables: a cell of a table with collapsed borders counted its border twice in layout, a border ran through a cell
  that spans columns or rows, and a `border-box` width was one border too wide.
- `:nth-child(odd of .x)` (a Stylo preference), which the page for nesting and `@layer` was refused for.
- Found by reading one real Mosio video (a newsprint promo) and trying what it is made of. **Five of these six
  had been passing the walk and were wrong**:
  - an inline box (`<span>` with padding, a border, rounded corners, a gradient, a shadow) was a bare rectangle
    behind the glyphs; it is now the element's own box, cut straight at a line break, and its padding, border and
    margin take room in the line;
  - text in a `position: relative` span was drawn under the positioned boxes before it (a highlight bar covered
    the phone number); it is drawn over them. Any `z-index` on such a span is refused;
  - an SVG used as a `background-image` was drawn once whatever `background-repeat` said, and a gradient tiled
    more than 500 times (a dot grid) was not drawn at all; both are one tile repeated as a pattern;
  - lines break around ASCII punctuation where Chromium breaks them ("ke-12", "0852-9292");
  - `getTotalLength` and `getPointAtLength` of SVG shapes (missing, and said so).
- SVG styled by CSS. **This had been passing the walk and was wrong**: a shape whose `fill` or `stroke` came from a
  class was drawn black, a line drawn in with `stroke-dashoffset` did not move, and GSAP moving a part of an SVG
  moved nothing. The painting properties CSS gives an SVG element (`fill`, `stroke` and its width, dashes, caps,
  joins, the opacities, `fill-rule`, `opacity`, `visibility`, `display: none`) now reach the SVG renderer, CSS
  animations included, and the shim has `getBBox`, `getCTM` and `transform.baseVal`, so GSAP writes the
  `transform` attribute as it does in a browser. A `transform`, `filter`, `mix-blend-mode`, `clip-path` or mask
  given to an element inside an `<svg>` by CSS is refused (the attribute is drawn, the property is not), and so is
  an inline `<svg>` that cannot be read, which used to be left out without a word.

#### The guard: frames next to Chromium's

What the walk cannot see is a difference nobody has found yet. For that, `--guard <dir>` takes pictures of a few
frames from Chromium (`mosio frames <project> --scene s --frames 0,45,89 --png-dir <dir>`; a PNG named by its
frame) and compares each of those frames as it is drawn. Two numbers, both on luma with FFmpeg's windows: the SSIM
of the frame (`--guard-min`, 0.97) and the lowest SSIM of a 64x64 part of it (`--guard-min-part`, 0.8). The second
is the one that finds things: a wrong list marker moves the frame's SSIM from 0.999 to 0.993 and the part's to 0.60.
A frame under either ends the render like any finding, and the result lists what was measured in `guard`.

Run on the 61 pages with everything allowed, the part number put every page then known to be wrong at 0.62 or
less, every page then known to be right at 0.86 or more, and eight pages that had passed the walk in between or
below: `position: sticky`, `border-image`, roman list markers, the marker of `details`, a tab in `pre`, a wavy
underline, a dashed outline, canvas text in a font of the machine. Those eight are now findings of the walk. The
cost is Chromium for the frames the caller picks, so a handful per scene, not the scene.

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
the start. WebGL scenes gain little from more processes: SwiftShader already uses every core.

Images and video, same machine (worst-frame SSIM against a Chromium render made by one browser; wall time with
`--workers auto` and Mosio's default settings):

| Scene | Frames | Worst-frame SSIM | mnext | Mosio (Chromium) |
|---|---|---|---|---|
| images: `<img>` with `object-fit`, a CSS background image, an `<img>` made by the script, `new Image()` drawn on a canvas | 60 | 0.992 | 0.7 s | 1.8 s |
| video: a full-screen `<video>` under animated text, two clips with `data-start`, `data-media-start`, `data-playback-rate` | 90 | 0.972 | 2.2 s | 5.1 s |
| a video and an image as canvas `drawImage` sources and as WebGL textures | 90 | 0.996 | | |

A `<video>` shows the frame its time says, by the rule of Mosio's runtime: a clip (`data-start`) is at
`data-media-start + (t - data-start) * data-playback-rate` inside its window and hidden outside, any other video is at
the time of the frame. One FFmpeg per video decodes in order and each worker starts it at its first frame; there is no
sound. In the video scene the two frames below 0.99 are the first frame of each clip, where Chromium had not painted
the video yet and mnext has. With three browsers Mosio's render of these scenes also showed a wrong video frame on the
first frame of the second and third browser; mnext with four processes gives the same frames as with one.

WebGPU. A page's `navigator.gpu` is wgpu 31 (Naga compiles the WGSL), where Chromium's is Dawn (Tint). Compared with
Chromium's WebGPU on the same SwiftShader, frame by frame, both sides through the same lossless 4:2:0 conversion:

| Scene | Frames | SSIM, mean / worst | mnext, 1 process / 4 |
| --- | --- | --- | --- |
| 1,600 instanced, textured, lit cubes and 600 additive particles, MSAA 4x into `rgba16float`, a post pass with tone mapping and grain; mip-mapped texture through `writeTexture` | 240 | 0.99992 / 0.99989 | 70 s / 56 s |
| a compute pass that fills a storage buffer, drawn as an instance buffer with a quad and an index buffer; `mappedAtCreation`, `mapAsync`, dynamic uniform offsets, an explicit pipeline layout, a PNG through `copyExternalImageToTexture`, blending, viewport and scissor, a `premultiplied` canvas over a CSS gradient and under a heading | 120 | 0.9938 / 0.9936 | 23.7 s / 9.3 s |
| three.js r180 `WebGPURenderer`: standard materials, two lights, twelve meshes, antialiasing | 120 | 1.00000 / 1.00000 | 11.8 s / 7.8 s |

The second scene is `scenes/webgpu.html`; it reads `scenes/webgpu-sprite.png` as `assets/img/sprite.png` of the project.
The first scene drawn by a program that calls wgpu directly gives the same frames as the page in mnext (SSIM 1.000000
on all 240), and takes 67 s: on this machine the time is SwiftShader's, not the bridge's. In the second scene the
difference from Chromium is the heading's text, as in the other scenes. Chromium's own WebGPU canvas loses its device on
this machine, so for these comparisons its `getContext('webgpu')` was given a texture that is read back after each
frame; the pages are the same. Not run on a graphics card.

How it works: an object of the page is a number on the Rust side; a description goes over as JSON, enum values by their
names in the specification (a name wgpu does not know is an error), bytes as they are. A pass is a list of commands
until its encoder is submitted, then replayed. Mapping happens on the page's side: a written range is sent at `unmap`,
a read copies the buffer out at `mapAsync`. A canvas is a texture read back at the end of each frame it was asked for,
and starts the next frame empty. Whatever wgpu rejects (a shader that does not compile, with the compiler's message;
a validation error) ends the render like anything else in `unsupported`; the page is not handed the error.
Missing: queries, render bundles, external textures, `copyExternalImageToTexture` from a canvas, canvas formats other
than `rgba8unorm` and `bgra8unorm`, a colour space other than sRGB, error scopes and `device.lost` (they never report).
It needs `vk_swiftshader_icd.json` and `libvk_swiftshader.so` in the `--gl` directory (and uses a `libvulkan.so.1` there
when the machine has none); wgpu adds 6 MB to the binary.

The still layer and draft, same machine, 4 processes, wall time:

| Scene | Without the still layer | With it | Draft | Worst-frame SSIM, full / draft |
|---|---|---|---|---|
| `moderncss` | 0.76 s | 0.62 s | 0.44 s | 0.986 / 0.975 |
| `cssfx` | 1.03 s | 0.85 s | 0.42 s | 0.991 / 0.982 |
| `canvas2d` | 2.35 s | 2.31 s | 1.11 s | 0.979 / 0.973 |
| `webgl` | 3.43 s | 3.46 s | 2.70 s | 0.994 / 0.992 |
| three.js | 11.5 s | 11.4 s | 11.0 s | 0.997 / 0.992 |
| PixiJS | 2.06 s | 2.14 s | 1.94 s | 0.984 / 0.980 |
| `still` (14 blurred shapes and 24 cards that do not move, one badge that does; 120 frames) | 3.11 s | 1.03 s | 0.64 s | not compared with Chromium |

These SSIM figures are of the crf 18 file, the table above is of a near-lossless one. The still layer changes the
frames by less than the encoder does (60 dB PSNR against the same render without it). It helps where something heavy
stays put: in `still` the time spent drawing falls from 7.1 s to 0.4 s in one process. Where everything moves, or the
frame is one canvas, it does nothing. Only what comes first in the drawing can be kept: a still element drawn above a
moving one is drawn again every frame.

With a graphics card (`--gpu`), on a rented NVIDIA RTX PRO 6000 with 8 cores, `--workers auto`, wall time:

| Scene | Processor | `--gpu` | `--gpu --draft` | Worst-frame SSIM on the card |
|---|---|---|---|---|
| `webgl` | 2.58 s | 1.46 s | 1.11 s | 0.994 |
| three.js | 14.6 s | 1.66 s | 1.37 s | 0.997 |
| PixiJS | 1.80 s | 1.04 s | 0.78 s | 0.984 |
| `cssfx`, `moderncss`, `still`, `canvas2d` | 0.47, 0.50, 0.59, 0.87 s | the same: they stay on the processor | | |

What `--gpu` does, and why no more than that:

- WebGL goes to the machine's Vulkan driver in place of SwiftShader. On a page that uses WebGL Skia draws there too
  (through the same ANGLE), the device being open already. Without a card it says so and uses the processor.
- A page without WebGL stays on the processor. Opening the device costs about 0.4 s, and at 1280x720 the card then
  draws CSS no faster than one core does: `cssfx` took 1.04 s on the card against 0.46 s on the processor with a
  process per core. `--skia-gl` puts Skia on the card regardless, which pays for large frames: at 3840x2160, one
  process, the drawing of `cssfx` fell from 2.3 s to 0.75 s and the canvas of `canvas2d` from 10.2 s to 1.0 s.
- One process (`--workers auto` picks it): four were slower in every scene, each opening the page and a device.
- The encoder stays x264. `--encoder nvenc` (or `auto`) uses the card's: it takes about a second to start and then
  encoded 720p no faster than x264 here, so it lost on these short scenes. It has not been tried on a long video.

In a container the NVIDIA Vulkan driver needs `libglvnd0 libgl1 libglx0 libegl1 libxext6 libx11-6` installed before
it loads.

Not there yet:

- Canvas 2D: no `Path2D`, `createPattern`, `drawImage` of an SVG image or an `ImageBitmap`, `filter`, `toDataURL`; text
  is drawn without shaping (no kerning, no ligatures, one font per string) and `maxWidth` is ignored.
- WebGL: compressed textures, queries, transform feedback and the WebGL 1 extensions
  that add functions (vertex array objects, instancing, draw buffers) are missing; a buffer drawn without
  `preserveDrawingBuffer` is not cleared between frames. Only the three scenes above have been run.
- ES modules: relative and absolute paths, and bare names through an import map; no dynamic `import()`, no top-level await across frames.
- An animation made with `element.animate` cannot be paused, reversed or waited for. The sound of a `<video>` or an `<audio>` element is not in the output, as in Mosio (the result has a note); `srcset`, `<picture>`, `<source>` inside a video,
  an SVG file as an image set by script or drawn on a canvas, and animated GIF or WebP (the first frame is shown) are missing. A video with a variable frame
  rate is read as if its rate were constant. Media files are read from the project only, not from the network.
- Subgrid only where the subgrid spans one track of its parent.
- Container sizes are read from the layout before the style pass, so an animated container is one pass behind.
- `min-height` with `max-width` and `aspect-ratio` in block layout still differs from Chromium.
- A WebGL canvas with detail as small as a pixel of the draft is not made smaller in a draft, and what it gains is little where the cost is the number of things drawn and not their pixels.
- WebGPU: only the three scenes above have been run, all on SwiftShader.
- Only these scenes, thirteen short ones and one of two minutes, have been run.

After four rounds of fixes across painting, inline SVG, layout, type, animation timing, Canvas 2D, media and
speed, the suite in `tests/` stands at 590 of the 604 cases that can run here matching Chromium (0.99 or more on the
worst frame), 11 refused and 3 drawn below 0.99; 15 more need files that are not in the repository. Both sides are
measured without loss: the reference is Chromium's PNG screenshots, mnext's output is lossless x264. With the JPEG
references and crf 18 output used before, the same build scored 450, because noisy pictures (`feTurbulence`) lost
up to 0.04 to the encoders alone. Cases with a video keep a JPEG reference: Chromium does not show the same video
frame on every page it opens, and its own check of that is exact with PNG. The scores are in `tests/expected.tsv`.
Drawn since the first round, where they were refused: subgrid across several tracks,
`::first-letter`, `offset-path`, 3D planes that cut through each other (split and drawn back to front), `DOMMatrix`
in 3D or from a CSS string, AVIF, animated GIF, WebP and APNG, `srcset`, `<picture>`, `image-set()`, a video poster,
collapsed table borders that differ, right-to-left text (`direction`, `unicode-bidi`), `text-wrap: pretty` and a
string `list-style-type`. Text is drawn without hinting, as Chromium draws it. Still refused by name: HTML inside
`<foreignObject>`, multi-column layout, vertical `writing-mode`, hyphenation, form controls, `box-decoration-break`,
`filter: url()` on HTML, `<legend>`, ruby text, `@container style()`, an SVG filter inside a drawing turned in 3D,
`will-change: transform` on an element scaled up after its first frame, and canvas text drawn once before a web
font has loaded. `Date` follows the frame clock like `performance.now()`: with the real clock a library's first tick,
and so the picture, depended on how busy the machine was.

Speed on seven real projects of 35 to 60 s (1080p, 30 fps), four cores and four workers, against Mosio's Chromium
renderer on the same machine: 104 s against 151 s in total, between level (12.1 against 12.4 s) and 1.9 times
faster. What made the difference: layers, blur and drop-shadow layers included, are bounded to what they hold instead
of the whole canvas; a tiled background that does not change is not drawn again; a drawing equal to the last one is
skipped; and on pages without CSS animations, canvases or WebGL the workers take small chunks from a shared counter
instead of one contiguous range each. Encoding is now most of the time on most of these projects. Bounding layers
is not pixel-exact against the unbounded drawing (a few hundred edge pixels per frame at most); scores against
Chromium did not move.

### Two minutes

`scenes/long.html` runs 120 s (3,600 frames at 1280x720): CSS transitions and animations started and taken away by
the timeline every few seconds, an animation that never ends, text that changes and wraps again, a 2D canvas drawn
every frame. With the encoder settings of the Chromium runs (x264 `ultrafast`, crf 0), on four cores:

| | Time | Against Chromium played in order |
| --- | --- | --- |
| Mosio, Chromium, 1 browser | 45.2 s | the reference |
| Mosio, Chromium, 3 browsers (its default here) | 25.8 s | 74 frames differ, the worst 0.880 |
| mnext, 1 process | 16.8 s | mean 0.9938, worst 0.9840 |
| mnext, 4 processes | 9.6 s | mean 0.9940, worst 0.9842 |

Memory stays where it starts: the largest process is at 198 MB after 600 frames and after 3,600 (87 MB with the
`ultrafast` encoder). The 74 frames of the three-browser render are transitions cut at the places where one browser's
part ends and the next begins: a browser that starts in the middle has not seen the class change that started the
transition. mnext has every worker go through the frames before its own for a page with transitions or animations
(script and style, nothing drawn), which is why four processes are not four times one.

The guard was run on five frames of this scene and stopped the first render: a box whose animation had been taken
away stayed on screen. That was the Stylo bug in the patch notes below.

## What the patch changes

- Stylo: `@container` and the `cq*` units are compiled for Gecko only; allowed here. `:has()`, container queries,
  `subgrid` and `text-wrap-style: balance` are switched on.
- Blitz: answers container size queries from the last layout; a way to restyle everything; `text-wrap: balance`
  (the narrowest width that keeps the line count, placed by the text's alignment); paint changes from the first
  prototype.
- Stylo and Blitz, for refusing a page: the page's style sheets and `style` attributes are parsed with an error
  reporter, an unknown `-webkit-` property is reported like any other, and the files of `@font-face` rules are kept
  with the family name of their rule.
- Blitz: `clip-path: circle(50%)` takes its percentage of the box's diagonal over the square root of two, and
  `inset(... round r)` has its rounded corners.
- blitz-dom, blitz-paint and anyrender_skia, for 3D transforms: the 4x4 matrix of an element (with its parent's
  perspective) reduced to the 3x3 that takes its plane to the screen; a layer around the element that carries that
  matrix as a mark (a path of two points, so that a recorded scene keeps it); and in the Skia painter a stack of
  such projections that every transform is put under.
- Stylo: `-webkit-text-stroke` and its two longhands are built for Servo too (they were Gecko only).
- blitz-dom: the preferences for `line-clamp`, `text-overflow` and `paint-order` are on; the legacy line-clamp
  rule is rewritten before parsing; a clamped box is as high as its lines; a `preserve-3d` element is a stacking
  context. blitz-paint: the stroke of text, the ellipsis (the glyph of the run's own font), lines after the clamp
  left out, and for `preserve-3d` the matrices of the open 3D scenes, the depth order and a second mark
  (`PROJECTION_OVER`) with which anyrender_skia puts a child's projection in the place of its parent's.
- blitz-paint: an element with a `backdrop-filter` shows what is behind it through its border box only, corners
  included; with a `filter` as well, the part of the wider layer outside the box is emptied before it is drawn.
- Parley (vendored for this one line): a cluster shown as emoji asks the emoji family before the page's families,
  not after. blitz-dom: a generic family is the one family mnext names for it (fontique always puts the machine's
  whole list after a generic family, so a missing sign came from whichever font had it). blitz-paint and
  anyrender_skia: a bold the family does not have is drawn with Skia's fake bold (a third mark, `FAKE_BOLD`).
- Stylo: an animation taken off an element after it finished with `fill-mode: forwards` or `both` left its last
  values on the element (the style was cascaded with them, and nothing asked for another cascade). The set is now
  marked when an animation is cancelled. The guard found this on the two-minute scene.
- stylo_taffy: a subgrid is stretched over its tracks and its aspect ratio does not size it.
- Taffy: a grid item's size that comes through `aspect-ratio` uses the other axis after its `min`/`max` clamp.
- blitz-paint, text decorations: where the line is (Blink's gap under the baseline, not the font's position), the
  cuts around glyph outlines, the wave; `draw_decoration_line` is told whether its line skips ink. blitz-paint,
  borders: the dashed stroke of a rounded box, `border-image` with a gradient, and no table border through a cell
  that spans. blitz-paint: list symbols as shapes, `background-blend-mode` (the background is a group of its own
  when a layer blends), and the shift of a sticky box when it is drawn.
- blitz-dom: more list marker styles and tabular figures for numbers; `counter()` and `counters()` for
  `::before` and `::after` (the document is walked in order up to the pseudo-element); leading tabs written out as
  spaces (`util::leading_tabs`, which the checker asks too); a table cell knows its spans; the Stylo preference for
  `:nth-child(... of ...)`. stylo_taffy: a cell of a table with collapsed borders has no border in layout.
- blitz-dom, inline boxes: `util::inline_box_edges` and `inline_box_margins`; the inline builder keeps their room
  with a no-break space of no size; Chromium's line break overrides are switched on; `mark` is yellow.
  blitz-paint: `text::inline_box_pieces` and their drawing in `draw_inline_layout`; `TEXT_LAYER` for text in
  positioned inline elements; SVG and many-tile gradient background layers as `anyrender::Pattern`.
- blitz-dom, inline SVG: the source handed to the SVG renderer carries, at the end of each element's `style`, the
  painting properties whose computed value is not the parent's (`Node::svg_css`; a paint server keeps its
  `url(#id)` as written), and a source that cannot be read is put in `util::SVG_ERRORS`.
