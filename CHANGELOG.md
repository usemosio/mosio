# Changelog

All notable changes to Mosio are listed here. The format follows [Keep a Changelog](https://keepachangelog.com/).

## [Unreleased]

### Fixed

- **`getClientRects`, `offsetLeft`, `offsetParent`, `scrollWidth` and `scrollHeight` answer as in Chromium**, for an element
  that goes over several lines too.
- **mnext no longer stops on a page that changes what is in a hidden element** (`layout_style() called on a node without
  computed styles`, `invalid SlotMap key used`).
- **mnext no longer stops on a page that makes an inline element of a block with text in it** and then changes that text.
- **mnext draws these as Chromium does, at any size:**
  - dashed and dotted borders round a corner where the sides have different colours
  - dotted borders of 1, 2 and 3 pixels, which were blurred on one side or another
  - an inline-block with more than one line in it stands on the last one
  - a block inside an inline element (`<a><div>`), which cuts the element in two
  - white space at the ends of inline elements, and inline elements with nothing in them
  - the text of a block over the background of the next one, and floats over the blocks beside them
  - the spacing and the collapsed lines of a table at half the size
  - cards and letters that are turned in 3D, which are softer there
  - labels beside layers that move and are scaled
  - scan lines and other fine repeating gradients at half the size
  - `background-repeat: space`
  - an empty `<li>`, and the ring of `list-style: circle`
  - a box with `display: table` and no cells in it, which was empty. Text beside the cells of a table was left out as well;
    such a page is left to Chromium now
  - a box with `display: table-cell` that is in no table
  - `clip-path` on a box that is not at a whole pixel, at half the size above all

  Of the test pages 628 of 636 now match Chromium at full size (0.99 or more on the worst frame), and 616 of 626 at half
  the size.
- **mnext renders pages it left to Chromium**, with:
  - `z-index`, `filter` and `mix-blend-mode` on an inline element, and a box placed against one (a marker behind a word, a
    tooltip)
  - `-webkit-line-clamp` on right-aligned text, and a `line-clamp` beside it
  - `border-image` with a picture, and all its ways to fill a side
  - `::marker` with a `content`, and one with its own colour inside the item
  - `clip-path` and `mask` on an inline element
  - a table with collapsed borders that are dashed, dotted or double
  - vertical text (`writing-mode: vertical-rl`) in one size, a label along the side of a card
  - a table with a `<caption>`
  - `-webkit-box-reflect`, with a gradient over the reflection or without one

## [0.2.5] - 2027-01-02

### Changed

- **mnext opens a WebGL page once for all its workers (Linux).** Every worker opened the page itself and ran the scripts of
  the frames before its own, because the threads of the WebGL driver are not there after a `fork()`. Now the process is
  copied with its threads: one copy runs the scripts ahead of the others and leaves a copy of itself wherever a worker is
  to begin. The frames are those one worker draws, as before, and so are the WebGL libraries. Pages with CSS animations,
  transitions, `will-change` or `<video>`, WebGL on a graphics card, macOS and Windows are rendered as before. A film of
  60 s (1920x1080) took 34 to 37 s on four cores with four workers, and 38 to 40 s before.
- **mnext keeps all workers busy in a long video with WebGL (Linux).** Those that begin later in the video had to wait
  until the process that runs the scripts ahead came there. Now that one leaves a copy wherever it is as soon as a worker
  is free, and no longer one for each worker. `--workers auto` does not draw the first frames alone in such a video. This
  is for videos with four seconds or more for each worker.
- **The workers of a long video share the cores for WebGL (Linux).** SwiftShader started a thread for each core in every
  worker, 64 on eight cores, and much of their time went into looking for work. Now each worker gets its share, one thread
  with a worker for each core. With one worker, and in shorter videos, all cores draw as before.
- **mnext opens the page of the first scene once and not twice (Linux).** Every scene was opened to be checked and again to be
  rendered, which took two to three seconds of a long video. Now a copy of the process checks the page, and the process
  itself renders it when all scenes have passed. A long scene with WebGL that is refused was refused 0.5 to 1 s later in
  most of the runs measured (6 to 9 s in all, on a busy machine with four cores); on a quiet one this is not proven.

  Together these four, for a film of 60 s (1920x1080) on eight cores: 15.6 to 16.9 s, and 26.5 to 28.5 s with 0.2.4. That
  was with an earlier form of the last one, which was 0.1 to 2.2 s quicker than this one but kept a refused scene waiting
  2 to 4 s longer. The processor works 110 s for the film and not 170 to 185 s.

- **`mosio render` lets mnext use every core.** Without `--workers` mnext may start one worker for each CPU, up to eight, and
  counts with less memory for each than a browser needs. Before, it was one fewer than the CPUs, and on a machine with 8
  GB of memory five at most. It still starts fewer where more do not help. The count for Chromium is as before.

### Fixed

- **A draft made with mnext looks like Chromium's.** mnext laid a page out at its whole size and drew that smaller, so
  lines of text stood between two pixels and thin borders faded. Now it lays the page out in the pixels of the video, as
  Chromium does, for `mosio render --draft` and for every output with a `scale`. What it measures in pixels when it draws
  (underlines, list markers, dashes, gradients, filters, scroll offsets) is measured in those as well. At half the
  size 548 of 563 test pages now match Chromium (0.99 or more on the worst frame), and 453 did before.
- **mnext no longer stops on a page that hides an element with a `::before`** (`invalid SlotMap key used`), and moves the
  text beside a float when the float is added, removed or animated.
- **A script reads the sizes in mnext that it reads in Chromium.** `getComputedStyle().width` and `offsetWidth` come from
  the box before it is rounded to pixels, and `clientWidth` leaves out the borders.
- **mnext draws these as Chromium does, at any size:**
  - a table: the widths of its columns, and its collapsed lines over the fill of its cells
  - a grid row with a picture of `height: 100%` in it, which was far too high
  - the unit `lh`, and the height of lines with `<sub>` and `<sup>` in them
  - lists with `start`, `reversed` and `value`, and the distance of a marker inside its item
  - `text-decoration` that is dotted, dashed or wavy, and a thickness with a fraction
  - corners whose radii are larger than half the box (`border-radius: 80% 20%`)
  - dashed and dotted borders of odd widths round a corner
  - pictures and backgrounds that cover a box, or are contained in one, of an uneven size
  - an inline SVG whose size is not whole pixels, and a blur that reaches over the edge of its SVG filter's region
  - a `<canvas>` shown at less than half its size

## [0.2.4] - 2027-01-02

### Fixed

- **`mosio render --draft` is rendered by mnext.** mnext refused every output preset with a `scale`, so Chromium rendered
  the draft, which is half the size, and a draft could take longer than the final. mnext now makes the video at the
  `scale` of the preset, drawn at that size, where the width and the height come out whole and even. Drafts use the cache,
  beside the pieces of the whole size, and after an edit only the scenes it concerns are drawn again. What a video at
  full size looks like is unchanged.

### Changed

- **A draft is encoded with x264 `ultrafast`** (`veryfast` before, and `faster` with `mnext project --draft`), at the same
  crf, by both engines, also where the project's own `draft` names a slower `preset`. It takes less processor time, and
  the files are bigger: `mosio render --draft` of the film in `experiments/mnext/tests/film` went from
  1.9 to 7.3 MB for 6 % less processor time, and `mnext project --draft` of it (crf 18) from 9 to 23 MB. Only the
  preset `draft` and `--draft` change; `--fast` and `--quality fast` stay at `veryfast`.
- **mnext's workers go through fewer frames of a WebGL page they do not draw.** To draw a frame a worker has to run the
  scripts of all frames before it, and with two seconds of the video each in turn every worker ran those of nearly the
  whole video. Now each draws a long run of frames, and who is done takes the second part of another's. The process that
  started the workers, which has the page open anyway, is one of them. The frames are those one worker draws, as before. A
  film of 60 s took about 8 % less processor time with four workers. Pages without WebGL are shared as before, and so
  are videos of up to three pieces for each worker (24 s with four). With `--workers auto`, which is what `mosio render` asks for,
  the others also start earlier on a page with WebGL.
- **mnext keeps more results of `querySelectorAll` from one frame to the next.** Setting an attribute threw away every
  result whose selector had its name anywhere in it: `d` of an SVG path that of `video`, for one. Now only where the
  selector asks for the attribute.

## [0.2.3] - 2027-01-01

### Added

- **A render with mnext uses the cache.** After an edit only the scenes it concerns and their transitions are rendered
  again, and the sound only when it changed; before, mnext made the whole video every time. The result has `segments`, and
  `--fresh` and `--cache-dir` no longer leave the video to Chromium. Another mnext, other WebGL libraries or another FFmpeg
  make everything again.
- **mnext is tested with a film of Mosio's own** (`experiments/mnext/tests/film`, 20 s at 1080p): it has to have the same
  frames with 1, 3, 4 and an automatic number of workers, and come as close to Chromium's as every test page.

### Changed

- **mnext looks at less of a page in every frame.** To find what it would draw differently from Chromium it went through
  every check for every element again; now only for those something happened to. What is refused, and with which words, is
  the same (`experiments/mnext/tests/quick.sh` compares the two on every frame of the test pages). On a film of 1,900
  elements the looking went from about 2 ms a frame to 0.8 ms; on a page of few elements nothing is gained.

### Fixed

- **An mnext render that is stopped leaves no processes and no files behind (Linux and macOS).** When only one of its
  processes was stopped, with `kill` or for want of memory, the workers drew on to the end, and even Ctrl-C left the parts
  of the video beside the output. Now everything ends with it, when `mosio render` is killed too. On Windows the processes
  already did; a render that is killed there still leaves its folder of parts.
- **`mosio render` takes away the folder an mnext render left beside the video** when that render was killed with all its
  processes at once (a container that was stopped, or Windows). One that is still running is left alone.
- **An mnext render stops at once when one of its workers dies** instead of drawing the rest first.
- **mnext writes its `--out` only when the video is whole.** A render that fails or is stopped leaves the file that was
  there before.
- **mnext draws a WebGL page with several workers as it does with one.** A worker went straight to its part of the video,
  past the scripts of the frames before it, so a page that sets something once, or goes on from the frame before, could
  have wrong frames. This was noticed only where it showed in the first frame of a part.
- **A canvas has the size its `width` and `height` say in mnext, as soon as a script sets them.** It kept the size of what
  it showed before: a script that measured it got the old size, and the canvas could stay stretched to it from then on.
- **A fade holds for everything in the element in mnext, also for boxes with `position: absolute` under
  `overflow: hidden`.** When the element had no `position` and it, or `<body>`, or anything else in between clipped its
  content, a placed box in it was drawn as if the element had no `opacity`, `mix-blend-mode`, `clip-path`, mask or
  `isolation`. The same goes for boxes in an inline element with `opacity` (a `<span>`).
- **mnext refuses `filter`, `mix-blend-mode`, `clip-path` and a mask on an inline element**, which it left out without a
  word. Chromium renders those pages.
- **In mnext a page without a background is white and not black**, a half see-through one lies on white, the `overflow`
  of `<body>` clips the page and not the body's box, and a visible element in one with `visibility: hidden` is drawn.

### Changed

- **mnext draws drops that run together (an SVG filter of a blur and an `feColorMatrix`) faster.** The blur is the one
  mnext already had for `filter: blur()`, and a filter that reads one blur several times makes it once. A filter that is
  built in another way is drawn as before.

## [0.2.2] - 2026-12-31

### Added

- **mnext runs pages that use `DOMParser`** (SVG loaders, icon sets, d3), `XMLSerializer`, `createHTMLDocument` and
  `createContextualFragment` instead of leaving them to Chromium.
- **mnext's report names the graphics card that drew a page's WebGL** (`webgl_renderer`, beside `webgl`).
- **`mnext gl-info` says what WebGL is drawn with on this machine**, and on Windows which graphics cards there are.
- **mnext can be told which graphics card to draw WebGL on, on Windows**: `--gl-adapter nvidia`, or `MNEXT_GL_ADAPTER`.
  Without it the card is the same as before.
- **The result of `mosio render` says what drew the WebGL when mnext rendered**: `webgl` and `webgl_renderer` (the card's
  name) in `execution.renderer`. `MNEXT_GL_DEVICE`, `MNEXT_GL_ADAPTER` and `MNEXT_GL_INFO` now reach mnext.
- **A graphics card asked for with `MNEXT_GL_ADAPTER` is used or `mosio render` stops** (`E_GL_ADAPTER`, with the cards
  there are), where it would have rendered with Chromium on another card.
- **`mosio doctor` says what mnext draws WebGL with** (`mnext.webgl`), and that `gpu.adapter` is Chromium's card: on a
  laptop with two cards they can differ.

### Changed

- **mnext renders with several workers on Windows too**; before, it always used one there. On Windows and macOS, and for
  WebGL on Linux, `mosio render` without `--workers` starts others only when the first frames show that it pays: a short
  video is drawn by one. `--workers N` is N, as before.

### Fixed

- **`W_ENGINE_FALLBACK` no longer says that nothing is wrong with a video Chromium has yet to render.** It names the files
  the project lacks (`missing_files`).
- **The Windows programs start on a Windows without the Visual C++ redistributable.** Nothing has to be installed first.
- **Every frame with a `<video>` shows the video's picture of that frame, on a busy machine too (Chromium engine on
  Linux and Windows).** The first frame of a clip could be captured empty, a later one could repeat the picture before
  it, and the first frame of a scene could show a clip that starts later. A frame is now captured only after its
  pictures reached the compositor, and a capture that Chromium gave up is taken again instead of repeating the last
  image. macOS is not covered: Chromium cannot be driven frame by frame there, so its frames are captured as before.
- **In the mnext engine a clip shows its own picture from its first frame on.** The second frame of a clip showed the
  first picture, and a clip with a `poster` showed the poster on its first frame, as Chromium used to.

## [0.2.1] - 2026-12-30

### Added

- **The macOS and Windows packages carry mnext too**, with the libraries it draws WebGL with (ANGLE, on Metal and on
  Direct3D 11), as the Linux package does: `mosio render` draws with it on a plain install, and Chromium renders what it
  refuses. On Windows mnext draws with one worker for now.

### Fixed

- **mnext is found when `mosio` is started through a link on macOS** (install.sh and Homebrew put one on the PATH).

## [0.2.0] - 2026-12-30

### Changed

- **`mosio render` draws with mnext, the renderer without a browser, wherever its program is installed.** `--engine auto`
  is now the default: mnext renders the video when it takes it, and Chromium renders, with the reasons
  (`W_ENGINE_FALLBACK`), when mnext refuses it or a sandbox is required. `--engine chromium` or
  `MOSIO_ENGINE=chromium` renders with Chromium as before. Without the mnext program nothing changes.

## [0.1.7] - 2026-12-30

### Added

- **`mosio render --engine auto` tries the experimental renderer without a browser** (`mnext`, a separate program named in
  `$MOSIO_MNEXT`) and renders with Chromium whenever mnext refuses or fails, saying why (`W_ENGINE_FALLBACK`).
  `--engine mnext` stops with the reasons instead, `$MOSIO_ENGINE` sets the default. mnext has no browser sandbox: for
  your own compositions only. Without the option nothing changes: Chromium renders.

### Fixed

- **A grain texture drawn as an inline SVG no longer fails with `E_UNDECLARED_READ`.** `filter='url(%23n)'` inside a CSS
  `data:image/svg+xml` image made Chrome ask for `/scenes/%23n`; that request is still blocked but no longer an error.

## [0.1.6] - 2026-12-29

### Changed

- **A render converts its JPEG captures to video about six times faster.** The 8-bit 4:2:0 output now goes through
  FFmpeg's `colorspace` filter, one integer matrix and range change, instead of swscale's detour through 16-bit RGB,
  which was the largest single cost of a render (19 against 3 ms per 1080x1920 frame; a 20 s video went from 16-20 s
  to 14-15 s on four cores). The picture is the same to within the JPEG's own loss (57.2 against 57.7 dB to the
  lossless route) and stays identical on every machine, but the bytes differ from 0.1.5, so the first render after
  the update starts from an empty cache. Other pixel formats keep the swscale route.
- **`--draft` is half size on projects with video tracks and captions too.** Such a project used to render its
  draft at full size, so the draft took nearly as long as the final (28-32 s against 11 s for 20 s of 1080x1920 on
  four cores, and 2.9 against 1.9 GB of memory). The pages keep their layout and are captured at half the device
  scale; decoding, compositing and encoding run at half size. Captions are laid out for the full size and drawn
  smaller, so their line breaks and positions are those of the final. Only a project whose width or height is not a
  multiple of 4 still drafts at full size.
- **Projects with video tracks render faster.** Each window worker now takes a run of consecutive windows instead of
  every other one, so a clip with a long GOP is decoded once: its decoder used to read through the other worker's
  windows too, decoding, converting and dropping those frames (a 600-frame render of a GOP-250 clip decoded 1080
  frames; now 600). 20 s of 1080x1920 with footage and four scenes went from 27-33 s to 24-29 s on four cores, and
  its `--draft` from 12 s to 10 s. The output is byte for byte the same, and a clip with a short GOP renders as fast
  as before.

### Fixed

- **An ASS/SSA caption track with `offset_frames` renders every frame.** On a project with video tracks the render
  stopped with `E_CAPTION_RENDER: failed to fill whole buffer`; on a project of scenes and captions it reported
  success but wrote 25 fps worth of frames (501 of 600 at 30 fps). The frame rate is now stated again after the
  offset, on whole-frame timestamps. Tracks without an offset, and SRT/VTT tracks, were not affected.

## [0.1.5] - 2026-12-24

### Fixed

- **The frame cache of renders with footage no longer grows without limit.** Every edit of a scene stored a whole new
  run of lossless frames and nothing removed the old ones, so a short video could fill several gigabytes. After each
  render the runs are cut back to 1 GiB per project, the current render's first; `MOSIO_FRAME_CACHE_MB` sets another
  budget (`0` keeps none). The report shows `frames_trimmed`. Encoded windows and revisions are not touched, so an
  unchanged video still renders from the cache. Update every `mosio` that renders the same project together: an older
  one does not wait for the trim, and a render of it that overlaps one can stop with a cache error (running it again
  works) (#42).

## [0.1.4] - 2026-12-23

### Fixed

- **Videos made from a single HTML file can be edited in the Studio.** `mosio import-hyperframes` now writes a
  composition with no scene boundary as a normal scene, `scenes/01-main.html`, instead of `index.html` at the project
  root, outside the folders the code editor may write. Every imported scene gets `data-mosio-id`s, so inline text
  edits work. A project imported the old way is moved by `mosio fix`, and once when the Studio opens it (recorded as a
  revision, only when it has no unrecorded changes). `mosio ids` no longer mistakes markup inside a script, a style or a comment for an
  element (#39).

## [0.1.3] - 2026-12-23

### Added

- **`mosio render --start S --end E`** renders one time range of the video. The output starts at 0, holds the audio of
  that range, and ranges that meet join cleanly. The MCP `render` tool takes `start_s` and `end_s` (#34).
- **Interrupted renders resume inside a scene.** Every finished piece (one GOP) of a long scene is stored in the cache
  atomically, so a render stopped by Ctrl-C, SIGTERM or a kill captures only the rest next time, with the same bytes.
  `mosio plan` shows `frames_cached` and `pieces_cached`, and the render report shows `frames_resumed` (#35).

### Changed

- **Hub uploads no longer need a long proxy timeout.** A file streamed to `mosio remote serve --hub` is hashed while
  it arrives, so the Hub answers as soon as the last byte lands instead of reading the whole file again; `mosio fsck
  --deep` asks a remote in batches of 32 files. A Hub behind nginx can go back to `proxy-read-timeout 60s`
  (`deploy/hub/README.md`).
- **Presigned uploads.** A Hub with S3-compatible storage (`MOSIO_HUB_S3_*`) lists `presign` in `GET /v1/limits`, and
  `mosio push` then sends big files straight to that storage; the Hub checks and stores them. Older Hubs and older
  clients keep the streamed upload.
- **Big downloads from storage.** On such a Hub a file of 8 MiB or more that came in through storage keeps a copy
  there, and downloading it answers `302` to a one-hour presigned GET; a render's video is uploaded at the end of the
  job and its links redirect the same way. The client keeps `Range` across the redirect and never sends its token to
  the storage. Files without a copy are streamed as before.
- The CLI sends `User-Agent: mosio/<version>` to remotes and the Hub, and the Hub logs one JSON line per request.

### Fixed

- **`mosio import-hyperframes` keeps the sound.** Each `<audio>` clip (and the sound of a `<video data-has-audio>`)
  becomes an audio track clip in mosio.json, with its start, duration, in-point, rate, volume and fades. The import
  notes name anything it could not carry. `mosio check` and `mosio render` warn (`W_SCENE_AUDIO_NOT_MIXED`) about
  sound in a scene that mosio.json does not mix, instead of rendering a silent video (#33).
- **`mosio plan` uses the capture `mosio render` uses by default**, so after a render it reports the units as cached
  instead of listing every unit as changed (#35).

## [0.1.2] - 2026-12-22

### Added

- **The local MCP server is in the official MCP Registry.** `@usemosio/cli` carries `mcpName`
  `io.github.usemosio/mosio`, so the registry entry lists the stdio server (`npx -y -p @usemosio/cli@0.1.2 mosio mcp`)
  next to the Cloud server at `https://mcp.mosio.me/mcp`.
- **Hub home page.** `GET /` on `mosio remote serve` and hub.mosio.me shows commands with the server's own address,
  links to the source, the installers and the recipes, and carries meta tags and a favicon.
- **Guide: voice-overs with the ElevenLabs MCP** (`docs/guide/elevenlabs-mcp.md`).
- **Add to Cursor** button in the README for Mosio Cloud.

### Changed

- **Install docs use the short installers:** `curl -fsSL https://mosio.me/install | sh` and
  `irm https://mosio.me/install.ps1 | iex`; the cloud connect steps agree everywhere.
- **npx:** the docs run the CLI as `npx -p @usemosio/cli mosio …`. Plain `npx @usemosio/cli` cannot pick between the
  package's two commands.
- The voice skill no longer asks for a key.

## [0.1.1] - 2026-12-21

### Fixed

- **`mosio` starts on every macOS from 13.3.** v0.1.0 imported `cblas_sgemm$NEWLAPACK$ILP64` from Accelerate, which
  only macOS 13.3 and later have; whisper now binds the classic `cblas_sgemm`. The docs said "macOS 13+" and now say
  13.3+, the minimum anyone has run.

### Changed

- **Dependencies:** blake3 1.8.9, clap 4.6.10, zip 9.10, tar 0.4.47, ureq 3.6, tokio 1.54.2, hyper 1.13.1, rmcp 3.16 and
  the npm and Actions groups. HTTPS stays on rustls with ring.
- **Release builds:** the macOS binaries can also be built on Linux (zig, framework stubs, rcodesign) and smoke-tested
  on a real Mac; the Mac jobs of CI and releases run on Namespace macOS runners when `MACOS_RUNNER=namespace`.

## [0.1.0] - 2026-12-21

### Security

- **Local servers answer only their own address.** The render asset server answers only `Host: 127.0.0.1:<port>` or
  `localhost:<port>` (421 otherwise), and `mosio remote serve` without `--token` answers only its loopback name and
  port. A request from a web page (`Origin` or `Sec-Fetch-*`) to `mosio remote serve` is refused with 403.
- **Output settings and the project name are checked before they reach FFmpeg.** `pix_fmt` and the x264 `preset` of
  an `output` entry must be names from a fixed list (`E_OUTPUT_FORMAT` in `mosio check` and before a render), and the
  project name becomes one plain file name under `out/<id>/` (path separators, `..`, control characters and Windows
  device names are replaced). A linked `out/` folder is refused (`E_OUTPUT`).
- **Chromium, FFmpeg and ffprobe no longer see your whole environment.** They get an allowlist (path, home, locale,
  temporary folders, fonts, display and GPU driver settings); API keys and tokens in your shell stay with mosio.
- **Symlinks are refused on every load, a render's included.** A media file that is a symlink or lies in a linked
  folder is `E_SYMLINK` before FFmpeg reads it, `mosio check` reports Windows paths that leave the project
  (`E_PATH`), and Studio's preview copies of media read only plain project files (no links, no playlists, media
  demuxers only). Downloads made by `mosio fix` also block cloud metadata addresses and stop after 120 s a run.
- **`MOSIO_REMOTE_TOKEN` goes only to a host you chose.** A project's `.mosio/remotes.json` travels with the
  project, so push, fetch and pull now send the environment token only to a host you typed in `mosio remote add` or
  `mosio clone`, a loopback host, or one in the new `MOSIO_REMOTE_TOKEN_HOST`; for another host mosio asks in a
  terminal and remembers a yes. Scripts that push to a remote added elsewhere set `MOSIO_REMOTE_TOKEN_HOST`.
- **Release files are signed.** Each GitHub release carries a Sigstore build attestation (`mosio.sigstore.json`) next
  to `SHA256SUMS`; `install.sh` and `install.ps1` verify it when `gh` or `cosign` is installed, and
  `MOSIO_REQUIRE_SIGNATURE=1` makes it required. The jobs that build release files no longer hold a write token.

### Changed

- **`mosio mcp` no longer lists Mosio Cloud's tools.** The 13 cloud tools it proxied while `mosio login` had a login
  (`render_composition`, `get_status`, `list_notes`, ...) are the `mosio-cloud` server's, which `mosio mcp install` adds
  next to it; two servers no longer offer the same names. `mosio cloud call` in a terminal is unchanged.
- **Review-note tools are renamed** to `list_review_notes`, `get_review_note`, `reply_review_note` and
  `resolve_review_note`, the names Mosio Cloud uses, so they no longer read like the workspace Notes. The earlier names
  (`notes_list`, `note_get`, `note_reply`, `note_resolve`) still work for one release, in `mosio mcp` and in the Agent
  Host, but are not listed.
- **`create_project` takes `starter`** (`blank` or `title_cards`) instead of `recipe`, which meant something else than a
  registry recipe; `recipe` is still accepted for one release, and the result names `starter`.
- **`mosio mcp` starts outside a project.** In `/`, the home directory or a folder that is not a Mosio project it used to
  exit, so a user-scope install showed "Failed to connect" in every other repository. It now lists only `get_project`,
  which says `usable: false` and why; other tools answer `E_NOT_A_PROJECT`, and nothing is written there.
- **`mosio mcp install` gives Codex and Antigravity the skills** in the shared `~/.agents/skills` (project scope
  `.agents/skills`), next to `~/.claude/skills` for Claude Code, and writes `"timeoutSeconds": 900` into Antigravity's
  entry (its default is 180 s).

### Fixed

- **Studio on Mosio Cloud names the recipe a video started from.** The project menu (the title at the top left) shows
  "Dibuat dari recipe …", as the video page does.

## [0.1.0-next.16] - 2026-12-17

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.15:

### Added

- **`mosio render --share` no longer overwrites edits made in Studio.** The link in `.mosio/cloud.json` now keeps the
  cloud version this project last shared or pulled. When the cloud video has newer edits (Studio, MCP, another machine),
  `--share` and `--cloud` stop before rendering with `E_SHARE_STUDIO_NEWER` and offer two ways on: `mosio pull P --cloud`
  or `--force` to overwrite. The upload also names its base version, so a save made in Studio while the render ran is
  refused by the cloud too. A link written by 0.1.0-next.15 has no version, so its first share asks once.
- **`mosio pull P --cloud`** downloads the files of the linked cloud video (with the edits made in Studio) into the
  project, after recording the local files as a revision (`mosio undo` goes back), downloads the workspace media it uses,
  and remembers the version so the next `--share` goes through. `E_PULL_NO_LINK` for a project that was never shared.
- **One-time telemetry notice.** The first interactive run of a build that reports errors prints one line on stderr saying
  what is sent and how to turn it off (`DO_NOT_TRACK=1` or `MOSIO_TELEMETRY=off`), then never again (marker
  `telemetry-notice` in the cache directory). Not shown in CI, without a terminal, for `--help`/`--version`/`mcp`/`--json`,
  or when reporting is off. See `docs/TELEMETRY.md`.
- **`mosio mcp install --client antigravity`.** Antigravity (IDE, app and `agy` CLI) gets the `mosio` server and the
  `mosio-cloud` server in `~/.gemini/config/mcp_config.json` (`--scope project`: `.agents/mcp_config.json`), and
  `--client all` includes it when Antigravity is installed.

### Fixed

- **The composition guide follows the user's language and rules out system fonts.** On-screen text and narration
  follow the language the request is written in (it used to say Indonesian for any Indonesian business, so English
  requests came out in Indonesian), system fonts such as Arial or Impact are named as unavailable (the render draws them
  in DejaVu Sans), and a sound's `data-start` is in seconds, not milliseconds.
- **The first-run toolchain download waits until the command can run.** A flag typo, a folder that is not a project,
  `render --cloud` (which renders in the cloud) and `mcp install --dry-run` no longer download about 200 MB before
  answering. When the first-run download fails (no network), the answer is the usual JSON document (`E_SETUP`, exit 2)
  instead of an empty stdout; when Chromium still lacks system libraries it no longer says "toolchain ready".
- **Signed-out answers are in English** like the rest of the CLI: `mosio login`'s prompt, `whoami`'s hint and
  `E_NOT_LOGGED_IN`, `E_LOGIN_EXPIRED` and `E_LOGIN_DENIED` were in Indonesian.
- **`mosio check` on a folder with no project fails** (`E_NOT_A_PROJECT`, exit 2) instead of answering ok with
  `"projects": 0`.
- **Windows without `HOME`** (PowerShell and cmd have none): `mosio login`, `whoami` and every cloud command failed with
  `E_LOGIN_STORE`, `mosio mcp install` with "cannot find the home directory", and the registry and skills commands
  could not find their folders. They now use the user profile folder when `HOME` is not set.
- **`mosio mcp install` on Windows writes plain paths** (`C:\...`) into the agent configs, not verbatim `\\?\C:\...`
  paths that cmd.exe-based launchers cannot start.
- **More errors say what to do next:** `mosio pull` on a project without a remote points to `mosio pull <dir> --cloud`
  for the copy in your workspace; `E_PROJECT_EXISTS` and `E_KIT_LOGIN` carry a `fix`.
- **A closed stdout is not a panic** (`mosio whoami | head -1` printed "thread panicked while processing panic").
- **Help that was wrong:** a render's video file is `output` in its answer (the help said `output.path`); the retired
  `--hub`, `--final` and `--hub-timeout` of `mosio render` and `mosio login --hub` are hidden from the help (they still
  work until they are removed). `mosio --help` lists `mosio studio` among the first steps.
- **The npm page** says macOS and Windows are supported (it said Linux only), puts the first-run download, the Linux
  libraries, Mosio Cloud, the agent setup and error reports in one page, and links https://mosio.me instead of a
  repository that is not public.
- **A first `mosio doctor` on a fresh Linux machine gives the whole fix.** Before the browser is installed, doctor could
  only say "run `mosio setup`", and a bare image (even `node:22`) then failed to render for missing Chromium libraries,
  which took a second and third round. The first report now adds a `chrome.system_libs` entry with `mosio setup` followed by
  the install command for this host (apt, dnf or apk). The npm README no longer says `mosio` refuses to run as root (it
  warns `W_NO_SANDBOX`) and gives the real download size (about 200 MB).
- **`mosio kit pull` after an approved push no longer needs `--merge`.** When a workspace requires approval, `mosio kit
  push` leaves a suggestion; once a person approved it, `kit pull` refused with `E_KIT_LOCAL_CHANGES` although the new
  revision was exactly the local document. The pull now moves on when the pulled revision equals `kit/kit.md`, and while
  the suggestion is pending `mosio kit status` says "pushed, waiting for approval" (JSON `pending_approval`) instead of
  "edited, not pushed". The lock records the proposed hash as `proposed_sha256`.
- **`mosio init` then `mosio kit use` now renders with the Kit.** The starter scene linked no stylesheet and hard-coded its
  colours, so a Kit changed nothing. `mosio init` now writes a neutral `shared/base.css` (declared in `mosio.json`), the
  scene links it and reads `--latar`, `--teks` and `--font-judul` with the old colours as fallbacks.
- **A Kit with only a primary colour gets a theme.** A Kit made in the dashboard with just a primary colour was refused on
  `mosio kit pull` and `mosio kit use` with "No theme written: no theme written". The CLI now gives it the background the
  cloud gives such a Kit (`#15212e`) and derives the rest of the theme, so `shared/base.css` gets a theme block and the
  video looks as it does in the cloud. The doubled message is fixed.
- **Studio on Mosio Cloud shows the video's title.** A video shared from the CLI was titled with its folder name (`p1`,
  the `mosio.json` name) in Studio, while the Video list showed its `--title`. Studio now keeps the title the host gives.
- **`W_MOTION_SCALE_FROM_ZERO` leaves chart bars alone.** A bar that grows from its baseline (`scaleY: 0` with
  `transformOrigin: "50% 100%"`) or a line drawn from one end (`scaleX: 0` from the left or right) is how a chart draws a
  value, not a pop, so it is no longer flagged; a uniform `scale: 0` entrance still is. The recipes' own chart examples
  no longer warn about themselves.

## [0.1.0-next.15] - 2026-12-16

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.14:

### Added

- **`mosio render --share` and `--cloud`: renders go straight into your Mosio Cloud workspace.** `--share` renders here
  like a plain `mosio render`, then uploads the project and the MP4 as a finished video (no credits) and prints the Studio
  link and the review link for your client. `--cloud` uploads the project, renders in Mosio Cloud (credits), waits and
  prints the same links; `-o` also downloads the MP4. Both need `mosio login` or `MOSIO_API_KEY` and check it before
  anything renders. `--title TEXT`, `--new` (a new cloud video instead of a new version of the linked one) and, for
  `--cloud`, `--timeout MIN` and `--draft`. The cloud project is remembered in `.mosio/cloud.json`. New errors:
  `E_SHARE_PATH`, `E_SHARE_TOO_LARGE`, `E_CLOUD_TIMEOUT`, `E_CLOUD_RENDER_FAILED`.
- **`mosio doctor` checks Chromium's system libraries on Linux.** The new `chrome.system_libs` check runs `ldd` on the
  pinned browser and, when a library is missing, fails with `E_BROWSER_LIBS` and the install command for this host (apt,
  dnf or apk, from `/etc/os-release`). A render whose browser cannot start for a missing library now fails with
  `E_BROWSER_LIBS` and points to `mosio doctor` instead of a bare launch error. `mosio setup` uses the same package names
  (the t64 names on Debian 13 / Ubuntu 24.04, the plain ones on bookworm).

### Deprecated

- **The Hub path is retired.** `mosio render P --hub REMOTE` now prints `W_HUB_RETIRED` and renders in Mosio Cloud
  (`--cloud`, a draft unless `--final`); `mosio remote add` with a `/sync/` URL and `mosio login --hub` still work and
  print the same notice. They go away in the next release.

## [0.1.0-next.14] - 2026-12-16

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.13:

### Changed

- **Kits are local first.** Making and using a Kit no longer needs Mosio Cloud or an account. New offline commands:
  `mosio kit init [NAME] [--template plain|bold|soft|elegant] [--from FILE] [--dir DIR] [--here]` (a valid `kit.md` from
  scratch or an embedded template), `mosio kit path NAME`, `mosio kit use NAME|PATH` (this project copies a Kit and applies
  it; run it again to refresh) and `mosio kit use --none` / `mosio kit drop` (the project stops using a Kit: the theme block,
  `kit/` and `assets/kit/` go, the rest of `shared/base.css` stays). Kits live in a library at `~/.mosio/kits`
  (`$MOSIO_KITS_DIR`) or in any folder. `mosio kit list` now lists the library (`--cloud` is the old cloud listing),
  `check` accepts a library name, a file or a folder, and `status` shows the local state with no login and no cloud lock.
- **A video uses a Kit only when one is picked.** `mosio kit pull` with no Kit named and no cloud link no longer pulls the
  workspace's default Kit (`E_KIT_NONE_NAMED`); `mosio kit pull default` still does, on request. The default Kit is shown as
  "suggested".
- **Cloud is sync and extras.** `push`, `pull`, `diff --rev`, `log`, `restore` and `list --cloud` need a login and answer
  `E_KIT_LOGIN` without one, before any network call; they take `--kit NAME` / `--dir DIR` to work on a library Kit.
  `mosio kit push` of a Kit made locally creates it in the cloud (`POST /v1/kits`). An `approval_required` answer (a
  workspace that requires approval) prints "Waiting for approval in the dashboard" and leaves the lock alone.
- `kit/kit.lock.json`: `kit_id`, `revision` and `issuer` are optional (a Kit never pushed has none), and a new `source`
  names the local Kit a copy was made from. Older locks still read. `mosio-tools` gains `kit::remove_css`.

## [0.1.0-next.13] - 2026-12-16

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.12:

### Fixed

- **Every Kit font is in the frozen copy, the bundled ones too.** Mosio Cloud bundles seven families (Space Grotesk,
  Noto Sans, Poppins, ...), but a local project has no copy of them, so an offline local render of a Kit that used one
  fell back to a system font. `mosio kit pull` (and `apply` while online) now copies those into `assets/kit/fonts/`
  like any other Kit font, and `apply` warns `W_KIT_FONT_MISSING` while one is missing. A variable font, which Google
  serves as one file for every weight, is downloaded and stored once.

## [0.1.0-next.12] - 2026-12-16

npm preview release (`npm i -g @usemosio/cli`): the Kit commands. What changed since 0.1.0-next.11:

- **Kit.** A project can carry its Kit: `kit/kit.md` (format `mosio.kit@1`, docs/KIT-FORMAT.md), its lock and its
  files under `assets/kit/`. `mosio kit check` and `mosio kit apply` (the theme block in `shared/base.css`) work
  offline, so a project renders from its frozen Kit with no network. With `mosio login`, `mosio kit list`, `pull`,
  `status`, `diff`, `log`, `push` and `restore` sync with Mosio Cloud: a push confirmed at a terminal becomes a new
  revision; a push from an agent or a script becomes a suggestion a person approves. `mosio-tools` gains the Kit
  reader, per-section diff and three-way merge, voices by role, seasonal variants, the scene rules check with a
  consistency score, and character slots with the rigo bridge snippet (docs/RIGO-BRIDGE.md).

### Added

- **Kit fonts offline.** `mosio kit pull` (and `mosio kit apply` while online) downloads a Kit font that Mosio does
  not bundle into `assets/kit/fonts/` (the Google Fonts stylesheet and its latin woff2 files, recorded in the lock's
  `fonts`), and the theme block imports that local copy, so a render needs no network. Nothing is downloaded twice;
  when offline the theme keeps the Google import and `W_KIT_FONT_IMPORT` now says to run `mosio kit pull` or `apply`
  online. `mosio-tools` gains `kit::theme_css_with` and `kit::external_fonts`.

### Fixed

- **Kit section edits touch only that section.** Adding a section after another no longer shows the previous section as
  changed in `kit::diff` (and the dashboard's per-section diff): sections that differ only in trailing blank lines are
  the same, in `diff` and in `merge3`.

## [0.1.0-next.11] - 2026-12-16

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.10, in short; the full entries are
under [0.1.0] below.

- **We now see it when the CLI fails.** Released binaries send one short error report when `mosio` or `mosio-agent`
  exits with an internal error or crashes: the error code, the command, the version and the OS, scrubbed of paths,
  secrets and project content (`docs/TELEMETRY.md`). Nothing is sent while things work, and it adds no measurable
  memory or start-up time. `MOSIO_TELEMETRY=off` or `DO_NOT_TRACK=1` turns it off.
- **Studio sounds**:
  - A long sound's length is read from its header, not by downloading the whole file a second time.
  - Sounds play in browsers that cannot decode AAC (an open-source Chromium, embedded browsers): the Studio asks for
    the original file when the lighter copy does not decode.
  - The local Studio serves `.flac`, `.ogg`/`.opus` and `.aac` with their audio types.

## [0.1.0-next.10] - 2026-12-15

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.9, in short; the full entries are
under [0.1.0] below.

- **`mosio render --fast`**: a faster local render that looks the same (a third to a half less CPU on our test
  videos; a hardware encoder when your machine has one that works). Without `--fast` the output is unchanged.
- **The same render writes the same bytes**, also on a busy machine (the encoder no longer depends on thread timing).
- **`MOSIO_API_KEY` is named where you need it**: `mosio media upload --help` and the "not logged in" error say that a
  workspace key (`ms_…`) works instead of `mosio login`, for agents and CI.
- **Studio**:
  - Compare shows older versions in the cloud Studio.
  - Each side of Compare says "Memuat versi…" while it loads instead of staying black, and says what went wrong
    when a version cannot be shown.
  - On a phone-sized window, "Cek" on a note opens Compare in view (it was pushed off screen and looked black) and
    closes the notes sheet.
  - The Review no longer reports its scenes as hung after Compare, and it redraws its frame when Compare closes.
  - Clicking a sound in the Review timeline selects it.
  - In the cloud Studio, the theme applies as soon as you pick it and is kept.
- **Error reports read better**:
  - An error names its code once ("E_NOT_FOUND: E_NOT_FOUND: …" is gone).
  - A scene that does not load in time is reported with its scene name.

## [0.1.0-next.9] - 2026-12-14

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.8, in short; the full entries are
under [0.1.0] below.

- **`mosio media upload FILE [--wait]`**: put a local photo, clip or sound into your Mosio Cloud media library in one
  command and get the `assets/media/<id>.<ext>` path to use. `MOSIO_API_KEY` (a workspace key, `ms_…`) works instead
  of `mosio login`, for agents and CI.
- **Re-renders reuse only unchanged scenes.** The per-scene render cache is on by default with a complete key (engine
  build, fonts, assets); `mosio render --fresh` renders everything again.
- **`mosio fix`** makes a project renderable offline (pins CDN libraries, downloads external files) and runs before
  every command that reads scenes.
- **`mosio inspect` is much faster**: stills seek straight to each frame (a heavy three.js video: 21 s instead of 212 s).
- **`mosio setup` resumes an interrupted download**; `mosio mcp install` runs setup.
- **Studio**: shows the agent at work (who edits which scene, a glow on its clip, compare after a save), a boot screen
  with real load progress, sounds drawn as long as their file, a one-line error chip, no other scene shown while a
  scene loads, 3D scenes play without WebGL, white text on primary buttons in light mode.
- **Player**: scenes load ahead of the playhead; the playhead no longer jumps back at a cut.
- **Fixes**: a script or stylesheet that does not load fails the scene with `E_SCRIPT_LOAD` / `E_STYLESHEET_LOAD`;
  a CSS `url()` built at run time is not a missing file; animations driven by their own `requestAnimationFrame` or
  timers render fast instead of stalling; `mosio import-hyperframes` splits a composition into scenes.

## [0.1.0-next.8] - 2026-12-11

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.7, in short; the full entries are
under [0.1.0] below.

- **Downloads work behind a company proxy.** Downloads trust your system certificate store (and `SSL_CERT_FILE`) as
  well as the bundled roots, so `mosio setup` and registry fetches no longer fail behind a proxy that re-signs TLS.
- **Only commands that need the toolchain download it.** `mosio search`, `registry`, `add`, `doctor` and `log` never
  start the browser download; `render`, `stills`, `preview`, `inspect` and `media` still do (`MOSIO_NO_FETCH=1` turns
  that off). `mosio search` without a query lists every item.
- **`mosio --version` shows the release** you installed. The Linux build runs on older systems (glibc 2.28).
- **Studio**: editing text saves once per edit, and a note's drawing is hidden outside the time it belongs to.
- **Docs**: a plain user guide (install, agents, registry, first video, troubleshooting).

## [0.1.0-next.7] - 2026-12-11

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.6, in short; the full entries are
under [0.1.0] below.

- **Chromium's sandbox is automatic.** It runs with its sandbox when it can; as root (agent sandboxes, Docker), under
  AppArmor on Ubuntu 23.10+, or without user namespaces it falls back to `--no-sandbox` and prints `W_NO_SANDBOX`.
  `MOSIO_SANDBOX=1` insists on the sandbox and stops with the fix when it cannot start; `MOSIO_SANDBOX=0` turns it off
  on purpose, without the warning.
- **GitHub mirror for the built-in registries.** When mosio.me cannot be reached, `@mosio`, `@gfonts` and the
  community directory are read from `raw.githubusercontent.com/usemosio/registry`, with `W_REGISTRY_MIRROR` on stderr.
  Item hashes are verified as before.
- **Skill `3d`** suggests `rust-blender-mcp` for building 3D models.

## [0.1.0-next.6] - 2026-12-11

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.5, in short; the full entries are
under [0.1.0] below.

- **Renders are faster and have one path.** `--quality master` captures every scene as JPEG q95 (PNG only with
  `--quality lossless`), a long scene is cut over the workers, and the render uses GPU raster when your machine has a
  hardware GPU (`MOSIO_RASTER=auto|gpu|cpu`). The in-page "canvas" capture of `--quality fast` is gone: `fast` is now a
  quick draft, and `--capture canvas` is an error.
- **More workers by default.** The render uses one worker per CPU minus one (at least 1, at most 8), held back by free
  memory; `--workers` still wins.
- **Local text looks like the cloud's.** `mosio setup` makes "Inter" resolve to the downloaded Inter, and a render
  warns with `W_FONT_FALLBACK` when text is drawn with a fallback font.
- **`mosio setup` is built into `mosio`** (no Node script behind it). It tries Chromium mirrors on
  github.com/usemosio/toolchain when Google's storage is blocked, and skips a blocked source at once.
- **Chromium's sandbox is off by default**, so renders work without `sudo`; `MOSIO_SANDBOX=1` turns it on (changed
  again in next.7).
- **`mosio --help` is grouped** with first steps and examples, and common errors name the next command to run.
- **Imported HyperFrames projects** that load three.js through an import map and ES modules no longer fail with
  `E_UNDECLARED_READ`.
- **Studio**: it now runs on one host on every OS (`--host node` is an error; `--host rust` is accepted and
  ignored); Compare shows again and keeps playing; the review got a second pass (fixed-in-version batches, "Cek" and
  "Belum berubah", notes are not versions, draggable ranges, element names on cards, Indonesian text); the cloud Studio
  is named "Mosio Cloud" and no longer flashes the video list before the video.

## [0.1.0-next.5] - 2026-12-09

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.4, in short; the full entries are
under [0.1.0] below.

- **Studio has a new review look.** Draw on the frame (boxes, arrows, lines), delete one drawing or undo with Ctrl+Z,
  leave notes on a time range, on audio or on a transition, and delete a note with "Urungkan" to bring it back.
  Versions are shown in words, there is a "Video kamu" page that lists your videos, and the layout works on a phone.
  Rollback and undo keep your notes. Notes also carry a timestamp and the version they were made on.
- **Hub review links** live at `/review/{share}` (old `/r/` links redirect), the review page is in Indonesian, and the
  Hub has a read API for projects and versions.
- **Recipes in scripts use their English ids.**

## [0.1.0-next.4] - 2026-12-08

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.3, in short; the full entries are
under [0.1.0] below.

- **Error reporting is leaner.** Nothing runs until a failure: one scrubbed event is sent on the error exit or panic
  (at most 2 s), and it honours the reporting service's rate limits. `MOSIO_TELEMETRY=off` turns it off
  (`docs/TELEMETRY.md`).
- **`mosio mcp install`** tells you to run `/mcp` in Claude Code (or `codex mcp login mosio-cloud`) once to sign in to
  Mosio Cloud.

## [0.1.0-next.3] - 2026-12-08

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.2, in short.

- **`mosio render --quality fast` falls back instead of failing.** If the in-page canvas capture fails (a blocked or
  stalled page, a timeout, a crash), the scene, or the whole project, is rendered with screenshots, and the render
  report says why (`execution.capture.fallback`). The canvas path waits less, so the fallback starts sooner. Only a
  cancel stops the render. (This canvas path was removed in next.6; `fast` is a draft preset since.)

## [0.1.0-next.2] - 2026-12-07

npm preview release (`npm i -g @usemosio/cli`). What changed since 0.1.0-next.1, in short.

- **`mosio login` asks for the Cloud scopes by default**, so one login works for the cloud tools and the Hub without
  `--resource` and `--scope`.
- **Cloud defaults point at the live service**: sign-in at `app.mosio.me` and the cloud MCP server at
  `mcp.mosio.me/mcp`, for `mosio login` and `mosio mcp install`.

## [0.1.0-next.1] - 2026-12-07

First npm preview of the 0.x line (`npm i -g @usemosio/cli`). It replaces the `1.0.0-next.*` versions, which were
published under a mistaken version number and are deprecated. What it does:

- **A video is a small project**: `mosio.json` plus one HTML file per scene. `mosio init`, `check`, `render`.
- **Deterministic frames**: time comes only from the frame number, rendered in a pinned Chromium and encoded with
  FFmpeg; the same project writes the same video.
- **Incremental render**: after an edit only the scenes it touched render again; every edit is a revision you can
  review and roll back (`mosio log`, `mosio rollback`).
- **Made for agents**: every command prints one JSON document with stable error codes and fix hints; `mosio inspect`
  reports overflow, off-canvas or covered text, contrast, font fallback and nondeterminism; `mosio mcp install` sets
  up Claude Code, Codex and Cursor and installs the `mosio-*` skills.
- **Studio**: `mosio studio DIR` opens a timeline editor, 3D inspector and agent panel in your browser.
- **Media and 3D**: footage, audio and captions on one timeline, Three.js and Blender scenes, local transcription
  (`mosio media transcribe`), `mosio import-hyperframes` for HyperFrames projects.
- **Sync and collaboration** (experimental): takes, merge, `push`/`pull`, a Hub and a git bridge.
- **Optional sign-in to Mosio Cloud** with `mosio login`; nothing local needs it.

## [0.1.0] - unreleased

First versioned release. Mosio is built from source on Linux x86-64 (Debian 13) and is not packaged; see
[`docs/INSTALL.md`](docs/INSTALL.md) and the open licence items in [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).

### Added

- **Error reporting is on in released binaries.** The npm builds carry the Sentry DSN of the project (set from a CI
  secret at build time, never committed), so a crash or an internal failure of `mosio` or `mosio-agent` is visible to
  us. Only the error code, the command, the version and the OS are sent, scrubbed of paths, secrets and project content
  (`docs/TELEMETRY.md`). Nothing runs until a failure: one event, sent on the error exit or panic, at most 2 s; the DSN
  is parsed only then. `MOSIO_TELEMETRY=off` or `DO_NOT_TRACK=1` turns it off.
- `mosio cloudrun serve` takes `POST /task`: one inspection or media copy of Mosio Cloud's worker on the warm
  render service instead of a fresh job execution (about 25 s less per call). Off unless `MOSIO_TASK_URL_PREFIX` is set.
- **`mosio render --fast`: a faster local render that looks the same.** Opt-in; without it the output stays bit-exact. The capture is unchanged; the conversion to YUV drops swscale's exact rounding (about 2x less CPU for that step), a slower x264 preset becomes `veryfast`, and the encode moves to a hardware encoder when one works here (as `--encoder auto`; libx264 otherwise, without a warning). On a 6-core laptop with an RTX 3060: kinetic type 18.7 s to 13.6 s (55 to 33 CPU-s), a three.js scene 30.2 s to 20.7 s, a 6-scene promo 501 to 315 CPU-s; SSIM 0.995 to 0.999 and VMAF 95 to 97 against the exact render; NVENC files are 0.9 to 2.1 times the exact size. Fast output is cached apart from exact output (`|fast` in the preset key); split renders refuse it. `--encoder` gains `vaapi` (`$MOSIO_VAAPI_DEVICE`), and projects with video tracks now encode with the chosen hardware encoder too. See `docs/CLI.md`, "Fast renders".

- **`mosio media upload FILE [--wait]`.** One command puts a local photo, footage or sound file into the signed-in workspace's Mosio Cloud media library (reserve, streamed PUT to the presigned URL, complete) and prints the `assets/media/<id>.<ext>` path a cloud composition uses; `--wait` waits until the cloud has prepared it. Needs `mosio login`, or a workspace key in `MOSIO_API_KEY` (agents, CI). See `docs/CLI.md`.
- **GitHub mirror for the built-in registries.** When mosio.me cannot be reached (DNS or connection failure, 403/407 or another 4xx), `@mosio`, `@gfonts` and the community directory are read from `raw.githubusercontent.com/usemosio/registry` for the rest of the process, with `W_REGISTRY_MIRROR` on stderr. Item hashes are verified as before. See `docs/INSTALL.md`.

### Fixed

- **The Studio downloads a project's sounds once when it opens.** The timeline read each sound's length by downloading
  the whole file next to the player's own download (a 75 s music bed is a 7 MB FLAC); it now reads the length from the
  file's header (a small range request) and downloads the file only when the browser cannot read it that way. The
  local Studio serves `.flac`, `.ogg`/`.opus` and `.aac` with their audio types. Renders are unchanged.
- **Sounds play in a browser without an AAC decoder.** The preview may answer a FLAC or WAV with a lighter AAC copy;
  an open-source Chromium or an embedded browser (CEF) cannot decode AAC, so that sound was silent there. The Studio
  now asks again for the original file (`?mosio_original=1`, served by the local and the cloud preview) when a sound
  does not decode, and reads its length from the original too.
- **A Compare pane says it is loading instead of staying black.** Each side of the Studio's Compare (Cek / Bandingkan)
  shows "Memuat versi…" ("Loading version…" in the English layout) until its version's first frame is drawn, and while
  a scene of it still loads; a version that cannot be shown keeps its error box instead.

- **"Cek" on a phone-sized window shows the comparison.** In the simple Review at phone width, "Cek" on a fixed note
  scrolled the note's card into view while the notes sheet slid away, and that scrolled the whole workspace sideways:
  Compare sat off screen and the page looked black. The workspace now clips instead of hiding its overflow (a clipped
  box cannot be scrolled from script), and opening Compare closes the notes sheet.

- **An error names its code once.** Wrapping an error again (the Studio's host errors read back as a `MosioError`, a
  Compare version that could not be loaded) printed its code two or three times: `E_NOT_FOUND: E_NOT_FOUND: E_NOT_FOUND:
  Versi ini tidak ditemukan…` in a Studio preview report. `MosioError`, the Studio's `HostError` and scene-edit errors
  now add the code only when the message does not already start with it, and the Studio's `preview_error` report sends
  the message without the code in front (the code is its own field).

- **A scene that misses its load barrier is reported with its scene.** When a scene document did not get its fonts,
  images or video ready in time while the preview loaded or reloaded (`E_BARRIER_TIMEOUT`), the Player's error had no
  scene, so the Studio's report could not say which scene it was. The scene now travels with the error.

- **The same render writes the same bytes on a busy machine.** x264's asynchronous lookahead (on with `-threads 2`) chose frame types by thread timing, so under CPU load the same frames could encode to different bytes (5 of 24 parallel encodes of one 1080x1920 segment differed; a footage project's MP4 changed in 2 of 9 renders with identical frames). Every libx264 encode now runs with `sync-lookahead=0`: 48 of 48 identical, equal to the common output before, at the same speed.

- **A re-render reuses only what really did not change, locally and in the cloud.** `mosio render` keeps its cache on by default and gains `--fresh` (render every scene and transition again, still store them and record a revision). The cache key now also holds the engine build (its version and the hash of the executable: the capture, blending and encoding code around Chromium), the system fonts a family can fall back to (each font file's path, size and time, plus `FONTCONFIG_FILE`), and the slice seek of `--quality high`; an opaque scene, which has no read gate, is keyed on every tracked project file instead of the declared ones only, so a file it fetches at run time that changed can no longer leave a stale scene. The Cloud Run entrypoint's whole render (`POST /render` with `cache_url`, `job` with `MOSIO_CACHE_URL`) now uses the shared segment cache: it pulls what the plan's keys name (scenes, transitions and the mixed audio track), renders the rest, and stores it while the video uploads; pulls and pushes run 8 at a time. See `docs/deploy/CLOUD-RUN.md`.

- **A 3D scene still plays in a Studio preview without WebGL.** In a browser whose GPU is off or blocklisted (Chrome no longer falls back to software GL), a scene that creates its renderer at the top of its script (`new THREE.WebGLRenderer()`) threw `Error creating WebGL context` before it built its timeline: the Studio showed `E_SCENE_SCRIPT_ERROR` and every title of the scene on top of the others. In the preview only, a scene whose WebGL request the browser cannot meet now gets a context that draws nothing, so the rest of the scene (its timeline, its text) runs; the 3D canvas reads "3D preview unavailable", and the Studio shows "3D preview unavailable in this browser (WebGL is off). The render shows it." (`W_WEBGL_UNAVAILABLE`). Renders are unchanged: a render without WebGL still fails. The preview also releases a scene's WebGL contexts when its document goes away.

- **A CSS `url()` built at run time is no longer reported as a missing file.** `"url(" + t + ")"` and `` `url(${src})` `` in a scene's script, or in a library kept under a name `mosio check` does not take for library code (Matter.js's renderer has the first), made the check report a read of `+t+` or `${src}` and fail with `E_ASSET_MISSING` on a file that cannot exist. The scene is now opaque instead (`W_OPAQUE_SCENE`, "builds a CSS url() at run time"): it renders, and the render gate admits any project file.

- **The Studio preview no longer shows another scene under the new time while a scene loads.** A jump into a scene whose document was still loading (a first visit, a heavy 3D scene) left the previous scene on stage, under the new timecode and playhead, until the new one was ready: seconds for a 3D scene. Side by side with the render it looked like the preview mapped time to the wrong scene. The mapping was right (a new test checks the player's scene and local frame against `mosio plan` on a video with overlapping transitions); the stage now takes a scene off after 120 ms when the requested frame does not show it, and shows "Loading scene …" until the right one is drawn. Scrubbing inside one scene is unchanged.

- **A scene whose script or stylesheet does not load now fails loudly.** A `<script>` that answers 404, a module whose import fails, a script served with a MIME type the browser refuses or blocked by the content policy, and a stylesheet that does not load used to throw nothing: no timeline ran and every frame showed the elements in their starting state, in render, `mosio inspect` and the Studio preview alike. The page runtime now fails the scene's ready and every seek with `E_SCRIPT_LOAD` / `E_STYLESHEET_LOAD`, naming each URL and why (`HTTP 404`, `served as text/html`, `blocked by the content security policy`), so `inspect` reports it as a finding (and Cloud's `inspect_composition` with it) and the Studio shows the error instead of a wrong frame. The preview agent also forwards these failures to the Studio's diagnostics.

- **A local render and a cloud render now draw "Inter" with the same font.** The Inter that `mosio setup` downloads
  (`InterVariable.ttf`) calls itself "Inter Variable", so on Linux Chromium found no family named "Inter" and drew
  DejaVu Sans, while the cloud image (Debian `fonts-inter`) drew Inter. `mosio setup` now writes a fontconfig alias so
  "Inter" resolves to the downloaded file (rerun `mosio setup` to refresh `$MOSIO_HOME/fontconfig/fonts.conf`).

### Changed

- **`--quality master` renders faster by default.** Every scene is captured as JPEG q95 (PNG only with `--quality lossless`). A long scene is cut over
  the workers with direct seeks (`MOSIO_SLICE_SEEK=replay` replays as before, `off` never splits a scene). A single long scene
  uses one worker per CPU but one, within free memory. A sliced scene can differ from a single
  page's frames in compositor detail (SSIM >= 0.9997) and its bytes depend on which page took which slice;
  `--quality lossless` keeps the replaying, bit-exact path.

### Added

- **`W_FONT_FALLBACK` on render.** When text asks for a family the browser did not draw with (a font file that did not
  load, a family nobody ships), the render reports a warning with the scene, family, weight and the font used, instead
  of swapping it silently. Screenshot captures (`--capture png`, the final render) check each scene once, on load.

- **`mosio render P --encoder auto|nvenc|qsv|videotoolbox`.** Local renders can encode H.264 on the GPU (FFmpeg found
  through `$MOSIO_HW_FFMPEG` or the system's), so x264 stops competing with Chromium for the CPU. Falls back to libx264
  with a warning; the encoder is part of the segment key. Never the default and not used by the cloud.

- **`mosio login`, `mosio logout`, `mosio whoami`.** Optional sign-in to Mosio Cloud with the OAuth device grant
  (RFC 8628, RFC 8414 metadata, PKCE when offered). The token lives in the existing credentials file (mode 0600) and is
  refreshed on use. Nothing local needs it.
  A plain `mosio login` asks for the Cloud MCP resource and the `videos:read videos:create` scopes, so its token
  works for the cloud tools and the Hub without `--resource` and `--scope`.
- **`mosio mcp` on the official Rust MCP SDK**, with the tool definitions in a new `mosio-tools` crate that other Mosio
  servers can share. Same tools, names, schemas and results; see the notes at the top of
  `crates/mosio-agent/src/direct.rs` for the three protocol-edge differences.
- **`mosio render P --hub REMOTE`.** Render on a Hub from the CLI: push the current take, render the pushed revision there
  (`--final` for a final), wait with `--progress jsonl` events, and get the share and review links (`-o` downloads the
  video). The Hub's segment cache is shared, so a revision whose scenes were rendered before comes back in seconds.
- **`mosio render P --draft`**, locally and with `--hub`: the built-in `draft` preset (half size, quick encode, about 3x
  faster) for previews while iterating. The Hub's render API takes `quality: "draft"`.
- **Skill `mosio-collab`.** Teaches agents the history and collaboration side: commit with the request, takes to try
  two directions and keep one, element-level merge and its conflicts, undo and rollback, remotes and the Hub, cloud
  renders with share and review links, `notes pull-review`, the git bridge and the render action. `mosio-engine` points to
  it; `mosio mcp install` ships it with the others.
- **Hub retention.** Finished renders and the throwaway `ci-*` takes the render action pushes expire after
  `MOSIO_HUB_RENDER_TTL_DAYS` (default 14; `0` keeps them), checked every hour; an expired take is an `expire` reflog
  line and its revisions stay in the store.
- **Browser playground and showcase gallery** (`apps/playground`, static, client-side only). Edit a scene's HTML and watch it play in
  the Mosio Player (play/pause, scrubber, hot reload while you type), pick an example (`showcase/product-launch`, plus Kinetic text,
  Caption word by word, Iris transition and Count-up cut from `primitives/`), browse a gallery with a looping preview, the
  description and the command to get the source per example, and download the current files as a `.zip` to continue with
  `mosio check` / `mosio render`. The preview runs the real scene HTML on the unchanged page runtime (a `preview.live` served from
  memory by the mock runtime, no network, srcdoc CSP). `npm run build:play` makes a static `dist/` (relative URLs, hash routing)
  for a path like `mosio.me/play`. GSAP is fetched at build time from the toolchain pin (sha256 verified; `MOSIO_GSAP_FILE` for
  offline); Inter is not embedded unless `MOSIO_FONT_DIR` is set. `showcase/speaker-qris` is a CLI-only card. Tests:
  `tests/playground` (vitest) and `npm run test:playground-browser` (Playwright). See [`apps/playground/README.md`](apps/playground/README.md).
- **Hub renders on Cloud Run.** `MOSIO_HUB_RENDER_EXECUTOR` hands each Hub render job to an executor;
  `deploy/cloudrun/hub-executor.py` runs it on the split render service (upload, plan against the shared GCS segment
  cache, parts in parallel, assemble, download). The Hub's API does not change.
- **Review links on the Hub (v0).** A done render has a `review_url` (`/r/{share}`): one self-contained page with the video, a
  frame-accurate time display, a comment form that pins a comment to the current frame, and the list of comments (a click
  jumps to the frame). No account: the unguessable share id is the capability. Comments (`GET` and `POST /r/{share}/comments`,
  name and text length checked, frame inside the video, text that looks like a credential refused, per-IP and per-share
  rate limits with `Retry-After`) are stored under the render and sent with a strict Content-Security-Policy. The owner reads
  them at `GET /api/v1/renders/{id}/comments`, and `mosio notes pull-review P --hub URL --render ID` adds them to the project as
  human review notes at the rendered revision, once each (re-running adds nothing). The public video link answers `Range`.
  Acceptance `hub-8`.
- **Render on the Hub.** `mosio remote serve ROOT --hub` takes render jobs: `POST /api/v1/projects/{o}/{p}/renders`
  (`preview` before `final`), `GET /api/v1/renders/{id}`, the video, and a public `/v/{share}.mp4` link. A job runs the
  split pipeline with one Hub-wide segment cache, so the video is byte-identical to a local `mosio render` and a
  revision rendered again comes from the cache. The GitHub Action gains `mode: hub` (push to a `ci-<sha>` take, render on
  the Hub, link the video in the pull request). Acceptance `hub-7`.
- **GitHub Action: render previews on pull requests** (`actions/render`, `uses: usemosio/mosio/actions/render@main`). Renders a
  project on every push, keeps `.mosio/cache` between runs so only changed scenes render again (byte-identical output),
  uploads the video and posts one pull request comment with the link, the length, segments rendered vs from the cache,
  the changed segments and the warnings, updated on later pushes. Dogfooded on `showcase/product-launch` by
  `.github/workflows/render-preview.yml` on a plain non-root Ubuntu runner. See [`actions/render/README.md`](actions/render/README.md).
- **A Hub for many projects: `mosio remote serve ROOT --hub`.** Projects at `/sync/{owner}/{project}`, each its own bare
  store; tokens kept as blake3 hashes in `ROOT/access.json` (`mosio remote hub-token` makes one and prints it once) with
  `read`, `write` or `admin` grants per project or owner; `401 E_REMOTE_AUTH`, `404 E_HUB_NOT_FOUND` (private names do
  not leak), `403 E_HUB_FORBIDDEN` (a forced push needs admin), `402 E_HUB_QUOTA` per owner and `429 E_HUB_RATE` with
  `Retry-After` per token; the reflog names the token's user. Phase 0 of the Hub;
  acceptance `scripts/acceptance/hub.sh`.
- **Sync client ready for a hosted remote.** `mosio remote serve` answers `GET /v1/limits` and `push` reads it, so a
  file over the server's limit is refused before any upload (a server without it keeps the defaults). The HTTP client
  retries `429`/`503` after `Retry-After` (capped, at most 5 times), sends the token only to the remote's own host on a
  redirect, and keeps the code of a coded `402`/`403` (`E_HUB_QUOTA`, `E_HUB_FORBIDDEN`) instead of reporting every
  `403` as `E_REMOTE_AUTH`. Phase 0 of the Hub.
- **Shared segment cache for split and cloud renders.** `render --plan --cache-dir DIR` marks the units and parts a cache directory already holds (`cached`, `parts[].keys`, `cache`), `--part N --cache-dir DIR` renders only the missing units and stores them, and `render-assemble --cache-dir DIR` reads every part whose units are all cached (no part file needed). The keys are the existing deterministic cache keys, so a re-render after one scene changed renders that scene's run and its transitions only, and the assembled MP4 is byte-identical to a fresh full render; a cached blob is re-hashed on every read, so a damaged one is a miss. The Cloud Run entrypoint adds `MOSIO_CACHE_URL` (`gs://`, `https://` or a directory; `cache_url` in service mode): `plan` marks cached parts, a cached `part` task exits at once, rendered segments are pushed create-only (blobs before entries, safe for concurrent writers) and `assemble` joins from the cache. No cloud SDK in the engine. New acceptance step `segcache`. See `docs/design/SEGMENT-CACHE.md`, `docs/CLI.md` and `docs/deploy/CLOUD-RUN.md`.
- **`mosio add` fetches the registry pack on first use.** When an add needs the pack (a scene with a GSAP plugin, or a bare id of the older pack) and it is not installed, `add` runs the same sha256-pinned download as `mosio registry fetch`, prints a progress line on stderr and reports it in the result as `registry_pack_fetched`. `MOSIO_NO_FETCH=1` keeps the old `E_REGISTRY_NOT_INSTALLED`; a failed download is `E_REGISTRY_OFFLINE`. What is downloaded and its hashes are unchanged. See [`docs/REGISTRY.md`](docs/REGISTRY.md).
- **Motion-physics checks in `mosio inspect --motion`.** Measured from the per-frame boxes the motion probe already
  samples: `W_MOTION_FAST_UNBLURRED` (moves more than 5% of the canvas per frame with no blur), `W_TEXT_MOVES_WHILE_READ`
  (a line never holds still for its reading time), `W_MOTION_OVERSHOOT_TEXT` with `"source": "measured"` (text passes
  its end by more than 5%), `I_MIXED_DIRECTIONS` (advisory: siblings enter the same beat from different sides) and
  `W_POINTER_MISS` (a cursor presses outside the element that reacts). See
  [`docs/CLI.md`](docs/CLI.md#motion-physics-checks); fixture `fixtures/inspect-physics`.
- **Split render: `mosio render --plan`, `--part N` and `mosio render-assemble`.** One render can now be divided across processes or machines. `render P --plan [--parts K | --max-frames N]` writes a deterministic plan that cuts the timeline at scene and transition boundaries (default about 300 frames per part, one part for a video of 450 frames or fewer), choosing cuts by estimated render cost so one heavy stretch does not hold up the rest; `render P --part N --plan FILE -o partN.mp4` renders only that part (video, same encoder settings, starts on a keyframe); `render-assemble P --plan FILE PART...` joins the parts by stream copy and mixes the audio once. The result decodes to the same frames and audio as a single render; the plan carries a content hash and mismatched, missing or altered parts are refused. New codes `E_SPLIT_ARGS`, `E_SPLIT_PLAN`, `E_SPLIT_MISMATCH`, `E_SPLIT_PART`, `E_SPLIT_UNSUPPORTED`. The Cloud Run image gains `plan`, `part` and `assemble` entrypoint modes (a job with N tasks renders N parts in parallel, through GCS), a Cloud Workflows definition, and `deploy/cloudrun/measure-split.sh`. See `docs/CLI.md` and `docs/deploy/CLOUD-RUN.md`.
- **Sync: `mosio push`, `fetch`, `pull`, `clone`, `remote`, `fsck --remote` and a reference server** (Experimental). A project's history can be copied to a remote and back: a bare store in a directory (a NAS, a USB disk, `file://`) or an `http(s)://` server that speaks the sync protocol; `mosio remote serve STORE` is that server (plain HTTP, std threads, optional bearer token) and the oracle the client is tested against. Transfers are chunk-level: `push` asks which revisions, trees, files and chunks the remote lacks and sends only those, so pushing a project whose large video was edited again sends the few chunks that changed; objects are re-hashed by the receiver (`E_SYNC_HASH`), a revision record is accepted only when everything it names is there, interrupted pushes are simply run again, and a remote take only moves by compare-and-swap and only forward (`E_SYNC_DIVERGED` with the current tip) unless `push --force`, which is recorded in the remote's reflog. `pull` is fast-forward only for now (a diverged take is `E_SYNC_DIVERGED`; merging waits for element-level merge). `clone --lazy-media` fetches revisions, trees and all files except the large chunked ones, which are downloaded when a render, checkout, export or preview reads them. A `RefStore` trait (read, compare-and-swap, list) sits beside `BlobStore`, with a directory implementation for local refs, remote-tracking refs (`refs/remotes/NAME/TAKE`) and bare remotes. Bearer tokens come from `MOSIO_REMOTE_TOKEN` or a private credentials file in the user config directory. New dependency: `ureq` 3.5.2 (blocking HTTP client; already in the tree through the telemetry crate). New codes `E_SYNC_DIVERGED`, `E_SYNC_HASH`, `E_SYNC_MISSING`, `E_SYNC_PROTOCOL`, `E_SYNC_FORMAT`, `E_SYNC_LIMIT`, `E_SYNC_EMPTY`, `E_SYNC_NO_REF`, `E_REMOTE_*`, `E_CLONE_TARGET`, `E_FSCK_REMOTE_*`, `I_FSCK_BLOB_LAZY`. See `docs/CLI.md`.
- **Sync: tags, big files as streams, parallel and resumable uploads** (Experimental). `push`, `fetch`, `pull` and `clone` now carry tags as well as takes. A push creates the tags the remote lacks, with the revisions they name; a tag the remote has at another revision is never moved: the push is refused before anything is sent (`E_SYNC_TAG_EXISTS`) unless `--force`, which writes a `push-force` line in the remote's reflog for the tag (`logs/refs/tags/NAME.jsonl`), as it does for a take. A fetch creates the tags the project lacks and reports, without changing them, the ones that differ (`tags.conflicts`); `--no-tags` on `push`, `fetch` and `pull` leaves tags out, and `fsck --remote` walks them. A single file that is not chunked and is 8 MiB or more is streamed in both directions, never held whole in memory, so the fixed 288 MiB limit is gone: the ceiling is `MOSIO_SYNC_MAX_BLOB` (default 8 GiB, `E_SYNC_LIMIT`), and the receiver still hashes the whole before it keeps it (`E_SYNC_HASH`, the partial copy is deleted). An interrupted transfer of such a file resumes: the server (`remote serve` and a bare store) keeps a partial copy under `objects/partial/` and takes the rest at its offset (`GET`/`PUT /v1/uploads/{id}`, `E_SYNC_OFFSET`), and a download asks for `Range: bytes=N-`; `bytes.resumed` in the result says how much did not have to be sent again. Objects now upload on a bounded pool of threads (`push --jobs N`, `MOSIO_SYNC_JOBS`, default 4); revision records and refs still go one at a time after every object is there, so the compare-and-swap and race rules of a ref are unchanged. New codes `E_SYNC_TAG_EXISTS` and `E_SYNC_OFFSET`. No new dependency. See `docs/CLI.md`.
- **`mosio merge`: element-level three-way merge.** `mosio merge P TARGET` merges a take, tag or revision into the current take: scenes element by element (text, each attribute, each style property, parent, order among siblings, existence; edits to different things combine, a move and an edit combine, a deleted element that the other side edited conflicts), `.json` by JSON pointer (arrays of objects by `id`), other text by lines, media and other binary files as a conflict when both sides changed them. Conflicts are listed as `{kind, file, id, field, base, ours, theirs, key}` with the exit code `E_MERGE_CONFLICT` and nothing written; `--dry-run` prints the same without writing, `--resolve FILE#ID.FIELD=ours|theirs|<json>` answers them, and a merge records one revision with both parents. A scene that cannot be keyed falls back to a line merge flagged `fallback`, and its result must still be well-formed and pass `mosio check`. Criss-cross histories merge through a virtual base (up to 4 levels). `mosio take keep` of a diverged take now merges it instead of `E_TAKE_DIVERGED`, and an agent proposal applied onto a project that has moved is merged file by file instead of `E_REVISION_CONFLICT` when the merge is clean (`mosio merge-file`). `mosio diff` reads scenes with an HTML reader instead of a regular expression: nested elements work and `element_changed` entries gain `fields`; the text of an element is now its own text with inline markup's text, white space collapsed. Experimental. New codes `E_MERGE_CONFLICT`, `E_MERGE_RESOLVE`, `E_MERGE_UNRELATED`, `E_MERGE_NO_REVISION`, `E_MERGE_TOO_BIG`; `E_TAKE_DIVERGED` is gone. New dependency: `similar` (Apache-2.0).

- **Chunked media, zstd text and packs in the blob store** (Experimental). A file a revision tracks is stored by what it is: text from 1 KiB is compressed with zstd (kept only when at least 10% smaller), a non-text file of 4 MiB or more is cut into content-defined chunks (`mosio.chunks/1`, algorithm `fastcdc-v1`, min 256 KiB, average 1 MiB, max 4 MiB, gear table pinned so chunk ids are the same on every machine) and listed in a manifest, so a trimmed, appended or edited file shares most of its chunks with the earlier revision. The blob id stays the BLAKE3 of the whole file, so revision records and render cache keys are unchanged, and a rollback or export assembles a chunked blob into a verified scratch file first (`mat/` beside `cas/`, swept by gc) and copies it, reflink-cloned where the filesystem supports it and copied otherwise. `mosio gc --pack` moves loose objects that are in use and older than the expiry into pack files (`cas/packs/pack-<name>.pack` and `.idx`), gc frees unlisted chunks and rewrites mostly dead packs under the same expiry and project-lock rules as blobs, and `mosio fsck` checks chunks and packs. New codes `E_FSCK_CHUNK_MISSING`, `E_FSCK_CHUNK_CORRUPT`, `E_FSCK_PACK_CORRUPT`, `E_FSCK_PACK_MISSING`; `W_FSCK_ORPHAN_CHUNK`, `W_FSCK_ORPHAN_PACK`. A store written with this version is not readable by an older mosio for the files it chunked or compressed. `scripts/dedupe-report.sh` measures the dedupe ratios of the edits users make. See `docs/PROJECT-FORMAT.md` and `docs/CLI.md`.

- **Git bridge: `mosio git export` and `mosio git import`.** `mosio git export P DIR [--ref NAME]... [--media lfs|exclude|inline] [--inline-cap BYTES] [--author-map FILE]` writes the history as a normal git repository (passes `git fsck`): one commit per revision with the same parents, takes as branches, tags as tags, deterministic author and date, a `Mosio-Revision` trailer, and prompts, model, author and edit ops as trailers. Media become git-lfs pointers with the objects in `.git/lfs/objects` (`lfs`), a `.gitignore` block and `media.manifest.json` (`exclude`), or stay in the repository up to a cap (`inline`). Exporting again adds only new revisions. `mosio git import P REPO` reads commits back into the revision store, recording git commit to revision in `.mosio/git-map.json`; an exported history returns with the same revision and tree ids, a re-import adds only new commits, an lfs pointer becomes the real file when its object is at hand and otherwise a placeholder that `mosio check` reports as `E_MEDIA_PLACEHOLDER`. It runs `git` as a subprocess behind the cargo feature `git-bridge` (on by default; without it both commands answer `E_GIT_DISABLED`). Experimental; lossy for take metadata and for prompts beyond their trailers. New codes `E_GIT_MISSING`, `E_GIT_FAILED`, `E_GIT_DISABLED`, `E_GIT_MEDIA`, `E_GIT_REF_UNKNOWN`, `E_GIT_AUTHOR_MAP`, `E_GIT_INLINE_CAP`, `E_GIT_EXPORT_DIR`, `E_GIT_EXPORT_SETTINGS`, `E_GIT_EXPORT_REVISION`, `E_GIT_EXPORT_BLOB`, `E_GIT_EXPORT_PATH`, `E_GIT_NOT_A_REPO`, `E_GIT_MAP`, `E_GIT_BLOB_TOO_LARGE`, `E_GIT_IMPORT_BLOB`, `E_MEDIA_PLACEHOLDER`. See `docs/CLI.md`.

- **Community directory.** `mosio add @ns/x`, `mosio registry get|show` and `mosio search` resolve a namespace that is not set up locally from the public community directory (`https://mosio.me/r/registries.json`, falling back to `raw.githubusercontent.com/usemosio/mosio-packs`; `MOSIO_REGISTRY_DIRECTORY` takes a URL, a local file or `off`), cached for 24 hours and served stale when offline. Order: `@mosio`, user `registries.json`, project, directory; reserved names are ignored and `@mosio` cannot be shadowed. `add` replies carry `source` and the registry's `registry` details. `mosio search` also searches directory namespaces (`@mosio` first, broken ones listed under `directory.skipped`); new flag `--official` limits it to `@mosio`. A revoked namespace is refused with the new `E_REGISTRY_REVOKED`; an explicit entry in `~/.mosio/registries.json` overrides it with a warning. See `docs/REGISTRY.md`.
- **`mosio add` and `mosio search`.** `mosio add NAME...` is a short `mosio registry add`: several names at once, a name without `@ns/` resolved as `@mosio/<name>`, then a bare id of the older pack, then (for `font-*`) `@gfonts/<name>`, with the namespace used reported (`namespace`, `resolved`); `@ns/name` stays exactly as written. `--to` defaults to the project found by walking up from the current directory to the nearest `mosio.json`; none is `E_REGISTRY_NOT_A_PROJECT` with a hint to run `mosio init`. With several names the result is `{ok, added, failed, results}`; a failure does not hide the others but the exit code is 1. Adding a recipe also returns its guide text (it already pinned it), so one command does what `registry get --to` does plus the example. `mosio search QUERY` is `mosio registry search`. `registry add` takes the same names and defaults, so without `--to` it no longer creates a project in an empty current directory; pass `--to DIR` for that.

- **Word alignment for `mosio media transcribe` (optional model).** `mosio models pull align-id` installs an Indonesian CTC forced aligner (wav2vec2 XLSR, 8-bit ONNX, about 317 MB, Apache-2.0, sha256-pinned) and, if missing, the ONNX Runtime library `mosio media cutout` already uses. With it installed, `transcribe` replaces Whisper's word times (about half a second off) with measured ones at 20 ms steps: words get `"timing": "ctc"`, segments snap to their first and last word, and `--srt`, `--vtt` and the filler flags use the aligned times. The document stays `mosio.transcript/1` and gains `alignment` (`"ctc"` or `"whisper"`), `alignment_detail` and a `timing.note`; without the model (or for a language that has none, or with `--no-align`) the words keep Whisper's times, the JSON says `"alignment": "whisper"` with the reason and the text output ends with a `note:` line. The model runs in a separate helper process (`mosio __ctc`), nothing is downloaded by `transcribe`, and `mosio models list` shows each model's `kind` and `language`. New codes `E_ALIGN_RUNTIME` and `E_ALIGN_INFER`. See `docs/CLI.md`.

- **`mosio media transcribe` and `mosio models`.** `mosio media transcribe FILE` transcribes speech locally with whisper.cpp (cargo feature `transcribe`, on in the npm release build) into `mosio.transcript/1`: segments, word times flagged `approx`, and for Indonesian a text-only `filler` flag (`yes` for hesitations, `maybe` for words such as `jadi` and `kayak`); `--srt` and `--vtt` write captions. Models are never downloaded implicitly: `mosio models list|pull|rm` is the only way to fetch one (sha256-pinned, resumable, in `$MOSIO_MODELS_DIR` or the user cache). New codes `E_MODEL_MISSING` (names the exact pull command), `E_MODEL_UNKNOWN`, `E_MODEL_HASH`, `E_MODEL_DOWNLOAD`, `E_MODEL_DIR`, `E_TRANSCRIBE_ARGS`, `E_TRANSCRIBE_UNAVAILABLE`, `E_TRANSCRIBE_MODEL`, `E_TRANSCRIBE_FAILED`. Building with the feature needs cmake and libclang. See `docs/CLI.md`.

- **Revisions v2: takes, undo, reflog, trees.** `mosio.revision/2` keeps a revision's files as `mosio.tree/1` objects (one per directory) in the blob store instead of a flat map in the record; the id is the hash of the root tree and the parents (still independent of message, time, prompt and model) and the working-tree token is unchanged. HEAD is a symref to a take; `mosio take new|list|switch|compare|keep|drop` runs named lines of work (a dirty switch refuses with `E_TAKE_DIRTY`, `compare` reports the merge bases and the semantic diff, `keep` is a fast-forward), `mosio tag add|list|delete` names approved revisions, `mosio undo` steps a take back over its latest moves, and `mosio reflog` lists them (`main@{2}` works wherever a revision is expected). Every ref move is logged before the ref is written, so a crash leaves a consistent store. A store in the older format is migrated once and automatically (every digest kept, old ids still resolve). `mosio fsck` checks trees, refs, reflogs and take records (`E_FSCK_TREE`, `E_FSCK_REF`); `mosio gc --prune-revisions` removes records nothing reaches any more once their reflog lines expire. Experimental; new codes `E_REF_NAME`, `E_TAKE_*`, `E_TAG_*`, `E_UNDO_NOTHING`, `E_REFLOG_SELECTOR`, `E_TREE`, `E_STORE_FORMAT`.

- **Prompt and model per revision.** `mosio commit --prompt "<request>" (repeatable) --model <id>` records the user requests that led to a revision and the model that made it, as optional `prompt` (array of strings) and `model` fields of `mosio.revision/1` (not part of the revision id; revisions without them load as before). `mosio log` and `mosio show` print them. The MCP write tools (`write_file`, `edit_file`, `registry_add`, `primitives_install`, `create_revision`, `propose_project_patch`) take optional `prompt` and `model`; the Agent host fills both from the user's turn and its provider when a proposal is applied. Experimental. New codes `E_PROMPT` and `E_MODEL`.

- **Secret refusal.** A revision message, a prompt entry and the text of a note (`notes add`, `notes reply`) that looks like a credential (API-key, JWT, GitHub, Slack, AWS and Google shapes, `Bearer` tokens, `token=` pairs, long mixed-case letter-digit strings) is refused with the new `E_SECRET_IN_TEXT`; the message says to write `[REDACTED]` and never repeats the value. Hex commit ids and ordinary text are not refused. The patterns are shared with the telemetry scrubber (`mosio-telemetry::secrets`).

- **Agent instructions on `mosio init`.** `mosio init` writes a marked block (`<!-- mosio:start -->` ... `<!-- mosio:end -->`) into the project's `AGENTS.md`, covering check, inspect, stills, commit with `--prompt`, rollback, registry add and the skills, and makes sure `CLAUDE.md` contains `@AGENTS.md`. Running it again replaces only the block; text outside it is kept. `--no-agents-md` skips it. Markers that do not pair up are refused with `E_AGENTS_MD` before anything is written.

- **Camera.** A scene can declare `<script type="application/mosio-camera">` with shots aimed at elements: `zoom-in`, `zoom-out`, `reveal`, `earth-zoom`, `zoom-through`, `tour` (with `hold: "auto"`), `pan`, `trace`, `orbit`, `ken-burns`, `whip`, `shake`, `handheld`, `parallax`, cut and blend styles, framing (fit, anchor, group, confiner, damping) and a `feel`. Frames stay a pure function of time. New codes `E_CAMERA_BAD_SHOT`, `E_CAMERA_UNKNOWN_TARGET`, `E_CAMERA_OVERLAP`. The page runtime changed, so every scene re-renders once. See `docs/PROJECT-FORMAT.md` (Camera) and the `mosio-engine` skill (`references/camera.md`).

- **Camera readability checks in `mosio inspect`.** A scene with a camera block is solved at every frame time (the runtime's own solver) and gets `W_CAMERA_READ_TIME`, `W_CAMERA_TEXT_CUT`, `W_CAMERA_MOVE_SPEED` (provisional caps: 3 octaves/s zoom, 1.5 frame widths/s pan), `W_CAMERA_MOTION_BEHIND_TEXT`, `W_CAMERA_SHAKE`, `W_CAMERA_EMPTY_EDGES` and `W_CAMERA_SAFE_ZONE` warnings, each with the shot, the time range and a numeric fix (`W_CAMERA_SKIPPED` if the pass fails). The page runtime gained `__mosio._cameraPlan()` and `__mosio._cameraSample()`, so every scene re-renders once. See `docs/CLI.md` (Camera checks).

- **`mosio fsck` and `mosio gc`** (Experimental). `fsck [--json] [--quick]` re-hashes every blob against its name and checks revision records (id, tree, blobs, parents), HEAD, the log, cache entries and the stat cache, with severity classes (error, warning, info), stable codes (`E_FSCK_BLOB_MISSING`, `E_FSCK_BLOB_CORRUPT`, `E_FSCK_REV_UNREADABLE`, `E_FSCK_REV_ID`, `E_FSCK_REV_TREE`, `E_FSCK_REV_PATH`, `E_FSCK_PARENT_MISSING`, `E_FSCK_HEAD`, `E_FSCK_LOG`, `E_FSCK_MIGRATION`; warnings and info use `W_FSCK_*` and `I_FSCK_*`), a fix hint per finding and exit code 1 on an error. `gc [--dry-run] [--json] [--expire AGE]` deletes blobs no revision and no in-use render-cache entry refers to once they are older than the expiry (default 14 days), under the project lock, and refuses on a damaged store (`E_GC_DAMAGED`); `--dry-run` reports the exact count and bytes the real run frees. The cache entries the current render uses are kept. The blob store is now behind a `BlobStore` trait (`FsBlobStore` is the `.mosio/cache/cas` directory as before): hashes, cache keys and the on-disk layout are unchanged, and reusing a blob refreshes its mtime.

- **`W_TEXT_NO_ID`** in `mosio inspect`: one warning per scene when visible text (HTML or SVG `<text>`) has no `data-mosio-id` on it or an ancestor, with the count, up to 5 samples and the fix `mosio ids <project> --write`.

- **`mosio media silences` and MCP media read tools.** `mosio media silences FILE [--threshold-db -35] [--min-ms 350] [--pad-ms 80]` prints the silent spans of a file's audio, the speech between them and summary statistics as `mosio.silences/1` JSON (deterministic, from the same decoded PCM as `waveform` and `beats`). New codes `E_SILENCE_ARGS` (a value out of range) and, for audio-less files, the existing `E_MEDIA_NO_AUDIO`. The MCP server gains `media_probe`, `media_silences`, `media_waveform` (size-bounded peaks) and `media_stills`, thin over the CLI, confined to the project like the file tools (Experimental). `media still` now creates the output directory. See `docs/CLI.md` and `docs/MCP.md`.

### Removed

- **The HTML-in-canvas render path.** `mosio render` has one path, master (BeginFrame JPEG q95 piped to FFmpeg/x264,
  docs/RENDER.md), and it is the default on every platform, with or without a GPU, locally and in the cloud entrypoint.
  The canvas workers, in-page WebCodecs encoder, direct mux, in-page transition blending, `execution.canvas_stages`
  and `canvas_encoder`, `MOSIO_CANVAS_*` and the `W_CAPTURE_CANVAS_*` / `E_CAPTURE_CANVAS_*` codes are gone.
  `--quality fast` stays as a draft (JPEG q85, x264 `veryfast`, no warning) and `small` is accepted as its old name;
  `--capture canvas`, `canvas:match` and `auto` are an error (`E_CAPTURE_MODE`) that points to the
  `canvas-experimental` branch, where the canvas code lives. A split-render plan made for the canvas capture is
  refused with `E_SPLIT_PLAN`. Transitions render on master as before.
- **Parameterised recipe starters.** In Mosio a recipe is a look from the registry, nothing else. The four generated project starters (`recipes/`: kinetic-typography, data-infographic, talking-head, product-ad), their applier (`scripts/recipe-apply.mjs`, `scripts/recipes-e2b.sh`), the `mosio.recipe/1` schema, `docs/RECIPES.md`, `tests/recipes/` and the `showcase/talking-head` project are gone, and so are the MCP tools `recipes_list` and `recipes_apply` (`create_project` stays; its `recipe` argument, `title_cards` or `blank`, is unrelated). The Studio host keeps `recipes` (empty list) and answers a recipe `create-video` with `E_UNKNOWN_RECIPE`, so the New video dialog offers Blank only until the picker is removed. The `E_RECIPE_*` codes are removed. `mosio mcp install --no-recipes` is still accepted and does nothing. The Cloud Run measurement project now lives in `deploy/cloudrun/bench-project/`.

### Changed

- **Faster renders at the same bytes.** Frames that do not change are no longer captured, decoded, hashed or converted again: an image byte-identical to the previous one reuses the decoded pixels and hash, and after a held frame the next one is first probed with a BeginFrame that asks for no screenshot (about 0.5 ms against about 25 ms), so a page with no damage keeps its image. For libx264 on yuv420p the encode is split into a converter and an encoder FFmpeg, so a held frame is repeated at the encoder without a conversion or an 8 MB pipe write; `MOSIO_ENCODE=single` restores the one-process path, and other codecs and pixel formats keep it. The determinism canary runs while the encoder drains, and the default worker count is `ceil(cpus * 3 / 4)` (2 at 2 vCPU, 3 at 4; it was `cpus - 1`) with the same cap of 4 and the same memory limit. Frames, hashes and output files are identical to before (cache keys unchanged); on a 15 s 1080x1920 project at 2 vCPU a cold render takes about 17 s instead of 31 s, and a footage-heavy 60 s project 152 s instead of 207 s. Scenes that are drawn every frame with WebGL gain little. `scripts/hpbench/` holds the measurement scripts.

- **Faster first attach of Three.js scenes on the CPU baseline.** `ctx.roomEnvironment()` no longer recomputes its PMREM cube on SwiftShader (about 0.9 s per page load): the cube for the pinned three and Chromium is shipped as `room-env-pmrem.json` and uploaded, with a live fallback for any other setup; rendered frames are byte-identical (`mosio oracle compare`). `mosio-three` marks its phases (`mosio3d:*`), `scripts/3d-attach-bench.mjs` measures them, and a preview document URL can opt in to `mosio_texmax=<px>` to downsize large glTF textures before upload.

### Fixed

- **Install on non-Debian hosts.** `STATIC_FALLBACK=1 scripts/install.sh` (or `scripts/bootstrap.sh`) on a host without the
  pinned Debian 13 packages (Ubuntu 24.04, for example) installs the unversioned apt packages and the pinned static FFmpeg
  and Inter into `$MOSIO_HOME` instead of stopping. `scripts/install.sh` now passes `SKIP_APT=1` through to bootstrap
  (it was overwritten). Acceptance step revisions-30 uses seeded bytes instead of `/dev/urandom`, so its chunk counts no
  longer vary between runs.

- **Revisions hardening.** Control directories are matched the way case-insensitive and NTFS/HFS+ filesystems match them: `.GIT`, `.Git`, `.git.`, `.git `, `.git::$INDEX_ALLOCATION`, `git~1` and `.MOSIO` are never tracked, served, imported by the agent as project files or restored from a revision (token, agent snapshot, media edit, Studio file server and hyperframes copy agree). `rollback` and `export` are now two-phase: every blob is checked (present, BLAKE3 matches) and every target path is checked (no symlink on the path, no hardlinked target, no `..` or absolute path) before the first file is written, so a failure leaves the tree and history untouched; files are then written atomically one by one. New codes `E_RESTORE_BLOB_MISSING`, `E_RESTORE_BLOB_CORRUPT`, `E_RESTORE_LINK`, `E_RESTORE_PATH` (an escaping or non-plain path stays `E_REVISION`). The stat cache's racy-clean rule uses the project disk's own clock instead of a fixed 2 s window (right on FAT, network shares and future-dated files); an index written by an older Mosio is re-hashed once. After a rollback the restored files' stats are recorded in the cache, so the next `status` does not read them again.

- `scripts/install.sh` run as root now installs apt packages as root and builds as a normal user (nothing root-owned in the checkout); it also finds a system Rust through `CARGO_HOME`.
- `import-hyperframes` errors name the element and line and say what to add. `mosio studio` on a busy port exits with `E_PORT_BUSY` (it printed `ok: true` before).
- A directory without `mosio.json` is now `E_NOT_A_PROJECT` for every project command (it was `E_INTERNAL`), and `commit`, `status`, `log`,
  `render` and the other revision commands no longer create `.mosio/` or a revision in it. An unparsable `mosio.json` is `E_MANIFEST` from
  every command, as `check` already reported.
- A command line the parser rejects prints one JSON document (`E_USAGE`, with the parser's usage text) instead of plain text.
- `--base-tree`, `--base-rev` and `--author` are accepted after the `edit` subcommand, as `docs/CLI.md` shows; `edit scene-meta` could not be
  given a base before.
- `mosio mcp` refusals carry a `code` (`E_MCP_ROOT`, `E_NOT_A_PROJECT`). A bad `--frames` value is `E_FRAME_RANGE`; an unwritable
  `render -o` directory is `E_OUTPUT` and an unwritable `MOSIO_HOME` for `registry fetch` is `E_REGISTRY_FETCH`, each naming the path.

### Added

- **Measured palette in `mosio stills`.** Every still and the output as a whole carry `palette` (`ground`, `accents` with a colour `family`, `chromatic_share`), computed in Rust from the captured frame with a deterministic k-means in OKLab, so a look can be reproduced from the real ground and accent hexes instead of CSS tokens; see [Measured palette](docs/CLI.md#measured-palette).
- **Cloud Run render image.** `deploy/cloudrun/` builds a slim, non-root image with the pinned Chromium, FFmpeg, fonts and libraries (hash-checked), a job and HTTP-service entrypoint, and measured sizing for 1, 2 and 4 vCPU. One instance renders one whole video: there is no chunked render yet.
- **A Storyboard in seconds: one call for stills of many scenes.** A still used to replay the scene from frame 0 with a PNG screenshot
  and a video seek on every skipped frame, one scene per call (10 to 48 s each). Skipped frames now render without a screenshot and
  without video seeks; the returned frame is still a full capture and equals the same frame of a sequential render (checked by
  `scripts/acceptance/stills.sh`). `mosio preview P --at hook=150 --at demo=60,90 [--progress jsonl]` renders several scenes in one run,
  scenes in parallel on a small pool of browsers, and with `--progress jsonl` prints one `still` event per finished still. Protocol:
  `preview.board {shots: [{scene_id, frames}], revision_id?, request_id?}` (SDK `preview.board`, feature `preview.board`) returns
  `{stills}` and streams a `preview.still {request_id, still, done, total}` event per still as its scene finishes. `preview.stills` and
  `preview.frame` get the faster replay too. Still results carry a `hash` of the raw pixels. Because the page runtime changed, the
  renderer fingerprint changed and render caches rebuild once.
- **Scene titles and roles, and read-only previews of older revisions.** A scene can carry an optional `title` (free text up to
  80 characters) and a `role` (a short lowercase token; suggested values cover teaching and storytelling as well as marketing:
  `intro`, `question`, `explain`, `example`, `step`, `compare`, `recap`, `answer`, `hook`, `problem`, `product`, `proof`, `price`,
  `cta`, `other`). They are stored in `extensions["mosio.scenes"]`, never change a render or a cache key, and a project without them is
  unchanged. `mosio edit P scene-meta SCENE --title T --role R` (protocol `media.edit` op `scene-meta`, SDK `media.setSceneMeta`)
  writes them as one revision; `scenes[]` of the snapshot and `media.clips` report them. To compare with an older revision without rolling
  back: `project.snapshot {revision_id}` (SDK `snapshotAt`), `preview.frame` / `preview.stills` with `revision_id`, and the CLI
  `mosio show P REV` and `mosio preview|stills P --revision REV`, all read-only.
- **Curated sound-effects pack.** `mosio media sfx list [--role R] [--tag T] [--json]`, `fetch` and `add ID [--take N] --to P`: 88 recorded
  sounds (193 files, about 6 MB of FLAC, 2 to 3 takes of the frequently used ones) for UI and text, motion, story foley and endings, from
  earshot (MIT) and Kenney (CC0). An optional download pinned by sha256 in `toolchain.lock.json` (not in Git), built by
  `scripts/sfx-pack.py`; `add` copies a take into the project's `assets/media/` ready for an audio clip. See `docs/media/SFX.md`.
- **Eleven more primitives.** `payment-methods-row`, `scroll-menu-phone`, `glass-price-card`, `before-after-wipe`, `split-screen-compare`, `step-explainer`, `chat-review-typed`, `flash-sale-burst` and `menu-price-board` (commerce), `hud-viewfinder` (structure) and `nested-zoom-words` (text): 70 primitives in all. Four are for education and storytelling beats: `step-explainer`, `split-screen-compare`, `nested-zoom-words` and `hud-viewfinder`.
- **Seven more commerce primitives.** `review-card-stack`, `loyalty-stamp-card`, `bundle-builder`, `product-grid-reveal`, `variant-picker`, `store-location-pin` and `open-sign-flip`: typed, capped vars, whole-rupiah prices formatted by hand, seeded patterns and frame-clock motion only (59 primitives in all).
- **Review notes return at once; the frame capture follows.** Adding a note in the Studio used to wait for a cold
  Chromium (7 to 11 s) before returning. `notes.add` now writes the note and returns in about 100 ms with
  `capture: "pending"`; the runtime takes the capture in the background, one project at a time in the order the notes
  were added, and announces it with a new `notes.capture` event (`attached` or `failed`, with the note). A capture that
  cannot be taken marks the note `capture_status: "failed"` with `capture_error`; the note stays. `notes.add` takes
  `wait_capture: true` for the old behaviour. Core: `mosio notes add --defer-capture` / `--wait-capture` (the CLI still
  waits by default, so agents are unchanged) and `mosio notes capture P ID` to take a pending or failed capture. The
  attach is an in-place update with no revision of its own, so HEAD and a client's revision base are untouched. See
  [`docs/REVIEW-NOTES.md`](docs/REVIEW-NOTES.md#capture-in-the-background).
- **`mosio studio DIR`.** Starts the local Studio on 127.0.0.1 with that project already open and prints
  `{ok, url, token, project}`, the URL ending in `?project=DIR`. The project is added to Recent at start-up, so the link
  opens it without the Open dialog (any other `?project=` path still waits for a click). `scripts/install.sh` now builds
  the Studio too (`--no-studio` to skip; it installs the pinned Node when none is on `PATH`), so the local flow is
  `mosio init` → `mosio studio` → edit → `mosio render`. The Studio host gains `--open DIR`. See
  [`docs/STUDIO.md`](docs/STUDIO.md#start-studio).
- **`edit text` keeps inline children.** A title such as `<h1>Make <span class="hl">videos</span> faster</h1>` can be
  edited in place instead of failing with `E_EDIT_TEXT`: pass one string per run (`--runs`, or `runs` in `edit.text`),
  or a plain text when each child's text is unchanged and occurs once. Child tags, attributes and IDs are kept, text is
  escaped, and a change that would restructure the element is refused with `E_EDIT_TEXT_STRUCTURE`. New read-only
  `mosio text-runs` and `edit.text_runs` return `has_children` and the runs so a UI can show the highlight.
- **Several videos in one project.** An additive `videos` block in format 1 (gated by `requires: ["videos>=1"]`) holds more
  videos that share the project's scenes, assets, params schema and revision history: a 9:16 cut next to the 16:9 one, or a
  15 s next to a 30 s. `mosio videos P list|duplicate|set-active`, `--video ID` on `render`, `plan`, `frames` and
  `cache explain`, output in `out/<id>/`, per-video render state, and the protocol methods `videos.list`,
  `videos.duplicate` and `videos.set_active` (feature `videos`, `video_id` on `render.plan|start`, `videos[]` in the
  snapshot). A project without the block is unchanged byte for byte. Commands that are not video-aware yet fail with
  `E_VIDEO_UNSUPPORTED` on a project with more than one video. See
  [`docs/PROJECT-FORMAT.md`](docs/PROJECT-FORMAT.md#videos).
  Studio's path follows the active video: `project.snapshot`, `timeline.get` and `preview.live` take an optional
  `video_id` (default: the active video), the snapshot reports which video it describes (`video_id`), and
  `mosio videos P resolve` returns one video as a plain manifest. Projects without a `videos` block are unchanged.

- **Three more primitives: `notification-stack`, `indonesia-map`, `slot-machine-roll`.** Phone-style notifications that
  slide in one after another and compress behind the newest (with an optional clear at the end), a map of Indonesia's 33
  provinces (simplified Natural Earth shapes, ISO 3166-2:ID ids) that draws in and lights chosen provinces in turn with
  optional pins and values, and a number or word as reels that spin and stop one after the other with a small settle.
  Typed vars throw `E_PRIM_VAR`; each has a gallery scene and golden frames. See
  [`primitives/README.md`](primitives/README.md#reels-stacks-and-maps) and [`primitives/indonesia-map/README.md`](primitives/indonesia-map/README.md).
- **Seven commerce primitives: `receipt-print`, `voucher-ticket`, `qr-pay-scan`, `order-tracker`, `product-callouts`, `rating-summary`, `price-drop`.**
  Shop-video blocks that build their own markup in a `.mp-com` box from typed vars (`E_PRIM_VAR` on a bad value). Rupiah and
  Indonesian numbers (`Rp45.000`, `4,8`, `1.248`) are formatted by hand, so they are locale independent; the only
  random-looking parts are seeded. The QR pattern is decoration and encodes nothing. Each has a gallery scene and golden
  frames. See [`primitives/README.md`](primitives/README.md#commerce).
- **Named time points.** Scene code names a moment with `__mosio.at("title-in", 0.8)`; `mosio scene times` lists the
  points each scene declares, and `mosio edit P time-point SCENE LABEL VALUE` stores a hand-tuned override in
  `timing.json` (one revision per edit, base required) without touching the scene code. Overrides reach render and
  preview through the same `__MOSIO_CFG.timing` and join the scene's cache key. Protocol `times.list` / `times.set`,
  SDK `project.times`. The runtime's bytes changed, so every cache key shifts once. Fixture `fixtures/time-points`.
- **Six kit primitives: `arrow-draw`, `focus-box`, `zoom-to`, `line-draw`, `ring-progress`, `device-frame`.** A leader
  line from a label to an element, an outline that frames an element and dims the rest, a zoom that fills a share of the
  frame with one element and returns, a line chart from one data array, a ring or gauge that fills to a value, and a
  phone, laptop or browser frame sized to the safe area. The aiming ones use the `cursor-click` `press` rule (the box is
  measured on the timeline built so far). Typed vars throw `E_PRIM_VAR`; each has a gallery scene and golden frames. See
  [`primitives/README.md`](primitives/README.md#aiming-at-an-element).
- **`mosio mcp install` installs every Mosio skill.** For Claude Code, each `skills/mosio-*` the kit ships (the core
  `mosio-engine` and companions such as `mosio-recipes`) is installed with its own marker, the same idempotent
  re-run, `--link`, `--force` and `uninstall` rules, and a marked skill the kit no longer ships is removed on
  re-install. An edited copy is kept with a note. `--no-recipes` leaves the recipes skill out (also on
  `scripts/install.sh`). The skill's metadata now follows the
  release version (`0.1.0`). See [`docs/MCP.md`](docs/MCP.md#what-install-writes).
- **Craft checks in `mosio inspect`.** Four warnings with a computed fix: `W_BLANK_FIRST_FRAME` (the film opens on one
  flat colour and is still empty after 0.5 s) and `W_NO_AUDIO` (over 15 s with no sound source), always on; and with `--motion`, `W_TEXT_HOLD_SHORT`
  (a line is legible for less than `max(1.2, 0.4 + 0.32 x words)` s) and `W_DEAD_SPAN` (nothing changes for more than
  3 s). See [`docs/CLI.md`](docs/CLI.md#craft-checks); fixture `fixtures/inspect-craft`.

- **Seeded entropy and a deterministic spring in scenes.** `crypto.getRandomValues` and `crypto.randomUUID` are
  seeded per scene like `Math.random`, and `performance.timeOrigin` is fixed. Live preview now uses the same per-scene
  seed as the render, so random values match between Studio, the Player and the export (before, preview seeded every
  scene with the raw project seed). `__mosio.spring({ stiffness, damping, mass, from, to, velocity })` is a
  closed-form spring that does not depend on the frame rate, with `.duration` and `.ease` for GSAP timelines.
  `mosio check` warns with `W_NONDETERMINISTIC_API` when a scene uses entropy or a clock the runtime cannot reach
  (workers, `document.timeline.currentTime`, performance timing entries, `Event.timeStamp`). The page runtime changed,
  so the renderer fingerprint changes and existing cache entries are re-rendered once. See
  [`docs/PROJECT-FORMAT.md`](docs/PROJECT-FORMAT.md#entropy-and-clocks).

- **Declarative Blender scenes (`mosio.blender-scene/1`).** A `*.blender.json` file replaces a hand-written bpy script:
  models (GLB), material presets, lighting rigs, a keyframed camera (orbit, dolly, crane, points) with depth of
  field, turntable, exploded view and keyframed object animation, a procedural world, and render settings. `mosio
  check` validates it with typed `E_BSCENE_*` errors and fix hints. It runs in the existing sandboxed Blender path with
  no project code, deterministically, and its spec hash is part of the render cache key. See
  [`docs/3d/BLENDER-SCENES.md`](docs/3d/BLENDER-SCENES.md) and `schemas/mosio.blender-scene-1.schema.json`.
- **Review sheet (`mosio review-sheet`).** One labelled image of every seam: the frames just before and just after each
  cut or transition, plus the first and last frame, each with its role, scene, frame and film time, and a
  `mosio.review-sheet/1` JSON manifest. `--phone` adds a sheet at phone width (390 px tiles) so small text shows up,
  `--ids` draws element boxes and IDs. Built on the stills pipeline; same project, same bytes. See
  [`docs/CLI.md`](docs/CLI.md#review-sheet).

### Breaking changes

These come from the Core freeze (project format 1 and revision format 1). Format-0 projects keep rendering, but the
steps below apply once you move to this release.

- **Project format 1.** New projects are created as format 1 (`"mosio": 1`). Upgrade an existing project with
  `mosio migrate P` (`--dry-run` prints the change first). Only the version number changes, in place, and the result
  is recorded as a revision. Uncommitted work is committed first, on its own.
- **Revision ids are rewritten once.** Revisions are now `mosio.revision/1`: the id hashes the schema, the tree and
  the parents. The first migration of a project rewrites its history under new ids. The migration validates first,
  works from frozen copies and resumes after a crash. Old ids still resolve through an id map, so `--base-rev` and
  `mosio rollback` accept them. Ids you stored elsewhere (notes, scripts) are not the ids shown by `mosio log` any more.
- **Rollback creates a new revision.** `mosio rollback P REV` restores the old tree as a new revision on top of HEAD
  instead of moving HEAD back. History is never shortened, and the result reports the new `head`. The Studio shows a
  rollback the same way.
- **Cache keys change once.** The cache key schema is `mosio-key/1`. Every scene is re-rendered once after the
  upgrade, then reused as before. `mosio cache explain P` shows each key component so a miss can be traced.

### Core

- Project format 1: `requires` constraints, `extensions`, rational fps and time, asset objects, transition
  parameters, replay, output colour and audio, `params` and `reads`. A JSON Schema ships in `schemas/` and is tested
  against both the Rust and TypeScript parsers.
- `mosio edit P scene-move SCENE --index N` and `scene-retime SCENE --duration D` reorder and retime HTML scenes, one
  revision each with a required base. A transition belongs to the scene it leads into and travels with it. Only the
  units whose own length or neighbouring transitions changed are re-rendered. The SDK exposes them as
  `media.moveScene` and `media.retimeScene` (`media.edit` ops), and `media.clips` lists the scene program with derived
  starts, so a timeline can drag scene blocks.
- `mosio init` creates a format-1 project with one starter scene and records its first revision.
- `mosio migrate`, `mosio cache explain` and `mosio edit P write-file` are new. `write-file` replaces one source file
  under the revision lock against a required base and records one revision.
- Revisions record the author (`agent`, `human` or `system`), the operations of an edit, and request-bound
  idempotency keys. A retry with the same key returns the revision the first attempt made.
- Audio loudness is measured by default; normalisation is opt-in.
- Render progress events and cancellation, and atomic writes under a project lock, are part of the frozen Core.
- Output presets with a `scale` above 1 capture at the scaled size.
- `mosio migrate P --quarantine ID` is the recovery when the revision store cannot migrate: an unreadable legacy
  revision record fails with `E_MIGRATE_RECORD`, and the flag moves only that record to `.mosio/quarantine/` (kept, never
  deleted). The revision that record described is then missing from the migrated history.
- `mosio check` warns with `W_MOTION_SAME_TRANSITION` when three or more scene changes are mostly one transition family
  (hard cuts and plain crossfades are excluded).
- `mosio inspect` findings are actionable: scene source `file:line`, a computed numeric fix with options, the element
  rect and a crop PNG (`--no-crops` skips the crops). `mosio inspect --motion` also plays each scene and reports
  `W_ONE_FRAME_POP` and `W_POSITION_JUMP` (tune with `--jump-px`), within fixed frame, element and time budgets.
  `mosio stills P --at ANCHORS` writes a contact sheet at anchors such as `scene.start`, `transition.end`, a frame or
  `2.5s`.
- Output files of `inspect`, `preview` and `stills` are written without following links, and the SDK id-map reader and
  template escaping are stricter.

### Native media

- **`mosio media cutout`.** Cuts a person out of a video as a WebM VP9 clip with alpha (BT.709 tags), or a PNG
  sequence, offline on the CPU: MODNet through a pinned ONNX Runtime in a separate helper process (`--model subject`
  adds an optional BiRefNet_lite download for single images). Subject selection, hole filling, erode, feather, edge
  colour decontamination, optional windowed smoothing and `--skip-empty`. Byte-identical alpha for the same
  fingerprint at one thread. The runtime and models are pinned by sha256 in `toolchain.lock.json`, installed by
  `--fetch` or `scripts/bootstrap.sh --cutout`, and reported by `mosio doctor`. `media.cutout` in the protocol and
  SDK is a long-running job with progress and cancel. See `docs/media/CUTOUT.md`.
- Typed probe, frame-accurate seek, filmstrip, waveform, proxy, strict integrity check and clip edits (trim, split,
  slip, move, speed, freeze, crop, fit, transform, opacity, gain, fade, mute, transition, track mix, caption text), all
  through `mosio media`.
- Hybrid compositing of footage, audio, captions, HTML and external renderer frames on one timeline.
- `mosio media import` copies a media file into the project without following symlinks, checks size and free space
  first, and verifies the copy through its descriptor.
- Hybrid renders size their window workers by available memory and release decoders outside the current window. A
  1080x1920 hybrid render now completes on 8 GiB with about 5 GB peak.
- Captions, render artifacts and child processes are hardened.

### 3D

- Three.js (WebGL) in the pinned Chromium through the `mosio-three` adapter, and Blender (EEVEE, Cycles) as an
  external renderer; `mosio inspect3d`, `mosio renders` and `mosio assets3d`.
- `mosio caps` probes the `webgl-gpu` and `webgpu-gpu` profiles and the Cycles GPU backends with a test render, and
  reports when a profile would fall back to software. WebGPU profiles fail with `E_GPU_FALLBACK` on software adapters.
  A project that uses both GPU profiles passes exactly one `--use-angle` flag.
- `mosio edit P transform3d` pins an object transform in a `data-mosio3d-overrides` block, written through the
  guarded revision path; `mosio check` validates the block.

### SDK and Player

- A versioned protocol, the mock, local-bridge and remote runtime adapters, the SDK client, and the framework-independent
  Player with a React binding.
- `media.*` protocol methods (`media.edit`, `media.import`, `media.frame`, `media.plan`), an SDK-backed `MediaClient`,
  per-asset proxies and render progress. `media.import` accepts only regular files physically inside an import root.
- Live preview of hybrid projects composites native footage: one muted video layer per footage clip, ordered with the
  scenes by track `z` and synced to the Player clock, with proxies cached per asset. `capabilities.liveMedia` reports the
  approximations and what is not drawn live, and `player.mediaLayers()` exposes per-clip drift.
- The Player reloads at the current frame after a project change and loads the Core-embedded libraries a project declares.

### Review notes

- `mosio notes add|list|show|reply|resolve`: notes on a frame or time range with a region (point, box, arrow,
  stroke) in composition pixels, the element under it and a capture of the frame with the region drawn. Stored in
  `review/` of the project (`mosio.notes/1`), every edit a revision. Agent tools `notes_list`, `note_get`, `note_reply`,
  `note_resolve`; SDK and bridge methods `notes.*`; Review mode overlay, Notes panel and timeline markers in the Studio.
  See [`docs/REVIEW-NOTES.md`](docs/REVIEW-NOTES.md).

### Studio

- A workspace with a project navigator, the Player, an inspector, history with diff and rollback, a command palette,
  three modes (Direct, Review, Storyboard) and a render panel with progress, cancel and retry.
- Home with a New video wizard: a blank video or a recipe, aspect ratio, fps, duration and a params form generated
  from the recipe schema.
- Add scene from any of the 20 primitives, recorded as a revision.
- A media Timeline over the SDK media methods: tracks, clips, filmstrips, waveforms, captions, trim, move and split,
  and proxy playback.
- A 3D inspector: pick an object in the Player, read its hierarchy, transform and materials, and edit its transform as
  a revision.
- A code editor for scene HTML, CSS and JS with inline `mosio check` findings, a Problems list and a Params panel for
  recipe projects. A change made outside the editor is reported as a conflict, never overwritten.
- Settings: theme, default render preset, agent host URL and an opt-in Core binary override.
- Remote mode: `--public-url`, `--public-subdomain-pattern`, `--auth-secret-file`, `--bind`, `--port-range` and
  `--trusted-proxy` let Studio, its bridges and previews answer only to configured public hosts behind a TLS reverse
  proxy, with a sign-in gate. Setup is in [`docs/studio/REMOTE.md`](docs/studio/REMOTE.md). Local mode is unchanged.
- The agent host URL in Settings must be on loopback.
- A Studio host that serves the app and one SDK bridge per opened project, on loopback with a token and Host, Origin and
  `Sec-Fetch-Site` checks.

### Agent

- `mosio-agent`: an Agent Host that runs ACP agents in a bubblewrap jail on a copy of the project, exposes Mosio tools
  over MCP and turns agent changes into revision proposals that a human approves.
- `create_project` builds a new project in an empty workspace. `list_files`, `read_file`, `write_file` and `edit_file` work
  on the agent workspace only, with no symlinks and a per-workspace quota. Tool results are smaller and carry no host paths.
- The Studio Agent panel: chat, streaming turns, tool activity, proposal cards with Approve and Reject, selection
  context and a contact sheet. The Studio server proxies the local agent host and keeps the agent token server-side.
- Proposals can be recovered and rolled back after a host restart, and `cancel_render` returns the final state of the render.

### Recipes and primitives

- Particle primitives: `confetti-burst`, `confetti-rain`, `sparks`, `snow`, `dust-drift`, `smoke-puff`. Canvas 2D effects computed in closed form from
  `(seed, vars, t)`, so every frame is seekable and renders the same in any order. Typed vars, colours from theme tokens, a hard cap of 4000
  particles per effect and a new `mosio check` warning `W_PARTICLES_BUDGET` above 2000 per scene. See `docs/PARTICLES.md`.

- `mosio.recipe/1` with four recipes: product ad, kinetic typography, data infographic and talking head. The talking
  head needs your footage, so the Studio shows it disabled in New video.
- 20 GSAP motion primitives with typed manifests, theme tokens, elastic duration, deterministic timelines and golden
  frames, installed with `scripts/prim.mjs`. An opt-in role-based default ease is available with `__mosio.roleEase = true`.
- Recipe examples and showcase projects are project format 1.
- Showcase projects: a 24.5 s product launch video (with a 9:16 layout) and a 1080x1920 talking-head video.

### Skill

- `skills/mosio-engine` is rewritten as a short router through the authoring flow, with references for planning,
  project format, timeline, timing, layout, checks, media and kits, numeric motion and layout rules, helper scripts and
  three example projects that pass `check` and `inspect`. Its references and examples use project format 1, and it
  covers choosing seams per beat and choosing primitives.
- `mosio check` lints GSAP misuse and motion taste (`W_GSAP_*`, `W_MOTION_*`) with file and line and a computed fix.
  These are warnings only, and the lint is bounded on hostile input.

### Tooling and CI

- `scripts/e2b.sh` runs builds and suites in a disposable sandbox; `scripts/ci.sh` runs the stages and writes timings
  and logs.
- CI runs lint, Rust tests, the acceptance suites, and the agent, Studio, SDK, native media and 3D suites as parallel
  shards in `debian:trixie` containers on sharded runners.
- Fixture generation for native media and 3D is part of the SDK verify mode.
- Install, CLI, capabilities, security and troubleshooting guides.
