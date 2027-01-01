# Command-line reference

`mosio` is the Core. Every command prints **one JSON document** on stdout. On failure the document is
`{"ok": false, "code": "E_...", "error": "...", "fix": "..."}` (`fix` where one is known). Codes are stable and are
listed in [`TROUBLESHOOTING.md`](TROUBLESHOOTING.md).

Exit status: `0` success, `1` the command ran and reported a failed result (for example `check` found errors, or
`oracle compare` found a difference), `2` an error, `130` cancelled (`E_CANCELLED`, also for SIGTERM).

`P` below is a project directory (one containing `mosio.json`). Global options: `--lock FILE`, and `--version`/`--help`. `--lock FILE` (default: found by
walking up from the current directory, or `$MOSIO_LOCK`).

Error reporting to Sentry is **on** in released binaries (a DSN is built in) and off in builds from source unless
`MOSIO_SENTRY_DSN` is set. `MOSIO_TELEMETRY=off` or `DO_NOT_TRACK=1` turns it off; nothing personal is sent. See
[`TELEMETRY.md`](TELEMETRY.md).

## Render options (shared)

Used by `frames`, `plan`, `render`, `preview`, `inspect`, `inspect3d`, and `media frame`.

| Flag | Meaning |
|---|---|
| `--encoder NAME` | `mosio render` on this machine: `libx264` (default, deterministic; `auto` with `--fast`), `auto` (the first hardware H.264 encoder that works here), `nvenc`, `vaapi`, `qsv` or `videotoolbox`. A missing one falls back to libx264 with `W_ENCODER_FALLBACK`; the result's `encoder` says which ran. Mosio's own FFmpeg has no hardware encoders: the encode runs in `$MOSIO_HW_FFMPEG`, else the system's `ffmpeg` (e.g. Ubuntu's, built with NVENC), while the frame conversion stays on Mosio's. VAAPI opens `$MOSIO_VAAPI_DEVICE` (default `/dev/dri/renderD128`). Hardware output differs per GPU and driver, so its segments are cached apart (the encoder is in the key); only H.264 yuv420p presets, not split renders, and never the cloud's default. Projects with video tracks (the hybrid path) encode their windows with it too. It frees the CPU for Chromium: useful on a laptop with a GPU. |
| `--engine chromium\|mnext\|auto` | `mosio render` on this machine only; see [Render engines](#render-engines). `auto` (default: mnext when its program is installed and takes the video, else Chromium), `mnext` (the renderer without a browser; stops with its reasons when it does not take the video) or `chromium`. `$MOSIO_ENGINE` sets the default. mnext runs page scripts without the browser's sandbox: use it for your own compositions only. |
| `--gl auto\|cpu` | `mosio render` on this machine, with mnext: what draws WebGL. `auto` (default): on Linux the graphics card where there is one that passes a test, else the processor. `cpu`: the processor, for the same frames on every machine (Linux). `$MNEXT_GL_DEVICE` sets the default. See [Render engines](#render-engines). |
| `--fast` | `mosio render` on this machine: a faster encode that looks the same but is not bit-exact (see [Fast renders](#fast-renders)). The capture is unchanged; where swscale converts to YUV it skips the exact rounding (JPEG captures to the default `yuv420p` output convert the same with and without it), x264 runs `veryfast`, and the encode moves to a hardware encoder when one works here (`--encoder auto`, libx264 otherwise without a warning; an explicit `--encoder` wins). The result says `"fast": true`. Not for split renders (`E_SPLIT_ARGS`). |
| `--preset NAME` | Output preset from `mosio.json` `output` (default `default`). `draft` is built in when the project defines none: half size, quick encode. |
| `--draft` | `mosio render` only: the same as `--preset draft` (half size, quick encode) at the default quality, a quick preview while iterating; the result says `"draft": true`. It takes about 45 % of a full-size render at `high` (the page's paint does not shrink with the output size); a project with video tracks or captions is halved too (captions keep the line breaks of the full size), unless its width or height is not a multiple of 4, which drafts at full size; with `--cloud` the cloud renders the draft. Render the final once, at the end. |
| `--workers N` | Number of parallel render workers. |
| `--timeout-ms N` | Frame-ready barrier timeout per frame (default 15000). |
| `--quality high\|fast` | `mosio render` only; docs/RENDER.md. `high` (the default on every platform and in the cloud worker; `master` is its old name): BeginFrame JPEG captures (q95, `optimizeForSpeed`) piped undecoded into FFmpeg, x264 `faster`, crf 18, aq-mode 3, cached per scene. `fast`: a draft, master with cheaper settings (JPEG q85, x264 `veryfast`); `small` is its old name. `lossless` (= `--capture png`): lossless captures, the reference for archives, tests and measurements (a bit-exact master; bigger work: PNG encode and decode). `$MOSIO_QUALITY` sets the default. Projects with video tracks or captions render through the hybrid path at every quality; at `fast` their windows encode with x264 `veryfast`. |
| `--capture png\|jpeg:Q` | Overrides `--quality`. `png` is lossless and the reference (the project's output preset applies: add one with `crf 0` for a lossless file). `jpeg:Q` (Q 1 to 100) is lossy and a different cache fingerprint; `--quality high` is `jpeg:95`. A transparent project and the hybrid path capture png. `canvas`, `canvas:match` and `auto` are an error: canvas capture lives on the `canvas-experimental` branch. |
| `--render-quality final\|proxy` | Quality of external render artifacts (Blender) shown by scenes. `proxy` is preview only. |
| `--delay PATH=MS` | Test hook: delay serving one path. |

## Toolchain and checks

| Command | Purpose |
|---|---|
| `mosio doctor [--mosio-home DIR]` | Verify the pinned toolchain (Chromium, FFmpeg, libraries, fonts) and print the renderer fingerprint. On a machine with graphics cards, `gpu.adapter` is the card Chromium would use and `mnext.webgl` what mnext draws WebGL with; they can differ. |
| `mosio init P [--name N] [--width W] [--height H] [--fps F] [--seconds S] [--no-agents-md]` | Create a format-1 project with one starter scene and record its first revision. The scene links `/shared/base.css` (written empty of rules, declared in `shared`) and reads its colours and heading font from the Kit variables (`--latar`, `--teks`, `--font-judul`) with its own colours as the fallback, so `mosio kit use NAME` themes it at once. Refuses a directory that already holds a project (`E_PROJECT_EXISTS`). It also writes a marked block (`<!-- mosio:start -->` ... `<!-- mosio:end -->`) into `AGENTS.md` that tells an agent how to work with the project (check, inspect, stills, `commit --prompt`, rollback, registry add, the skills), and makes sure `CLAUDE.md` contains `@AGENTS.md`; both files are created if missing and are part of the first revision. A second run replaces only the block and keeps everything else; markers that do not pair up are `E_AGENTS_MD`. `--no-agents-md` skips it. |
| `mosio migrate P [--dry-run \| --quarantine ID] [--base-tree T] [--base-rev R]` | Upgrade `mosio.json` from format 0 to 1. Only the version number changes, in place; the result is recorded as a revision (uncommitted work is committed first, on its own). `--dry-run` prints the change. `--quarantine ID` is the recovery for a revision store that cannot migrate (`E_MIGRATE_RECORD`): it moves the unreadable `.mosio/revs/ID.json` to `.mosio/quarantine/` (kept, never deleted) and changes nothing else. |
| `mosio cache explain P [--scene S]` | Every unit's cache key with the digest of each key component (key schema `mosio-key/1`), so a miss can be traced to what changed. |
| `mosio check PATH... [--no-files]` | Lint and dependency scan without rendering, for every `mosio.json` below each path (not inside a project's `reference/` folder, where `mosio registry add` puts recipe examples to read). `--no-files` does not require referenced files to exist. |
| `mosio caps [--project P] [--blender-render-test] [--no-webgpu] [--gpu-profiles]` | Report what this machine can render (host, Chromium WebGL/WebGPU profiles, Blender). With `--project`, check its `requires`. `--blender-render-test` also renders one tiny EEVEE and Cycles frame (about 20 s), plus one Cycles frame per GPU backend with devices. `--no-webgpu` skips the WebGPU probe. GPU profiles are probed on a GPU host; `--gpu-profiles` forces them (each reports whether it would fall back to software). |
| `mosio fix P` | Make a project renderable offline, so nobody has to know the plumbing. A known library (gsap, three, lottie, d3) loaded from any URL (jsDelivr, unpkg, cdnjs, any version) or vendored copy becomes the pinned `/_lib/` file and is declared in `libraries`; a scene that calls `gsap.` or `d3.` without loading it gets the script tag; every other external file (any library's `<script src>`, an ES module an inline module script or an import map names, with every module it imports in turn, stylesheets with the fonts they name, images) is downloaded into `assets/ext/<hash>.<ext>`, pinned in `assets/ext/PINS.json` (URL → path, SHA-256, bytes) and linked from there; a relative path that names a project file becomes root-absolute; a font file the video names and does not have (`Poppins-800.woff2`) is fetched from Google Fonts; a missing `mosio.json` is written from `scenes/*.html` (`data-duration`, `data-width`, `data-height`); files under `assets/` and `data/` are declared in `assets`, files under `shared/` in `shared`. Downloads take public http(s) hosts only (never loopback, private, link-local or cloud metadata addresses, every address a name resolves to is checked and the connection goes to the one checked; every redirect is checked), at most 20 MB a file, 50 MB and 150 files a run, 20 s each and 120 s a run; a URL that cannot be fetched is `E_FETCH` and names the URL. It is idempotent: a fixed project is not touched and a file downloaded once is never downloaded again. It runs by itself before `check`, `render`, `preview`, `stills`, `inspect`, `frames`, `plan`, `review-sheet` and `studio`; each change is a warning with a code and a `fix` line (`W_NORMALIZED_LIBRARIES`, `W_NORMALIZED_DOWNLOADED`, `W_NORMALIZED_FONTS`, `W_NORMALIZED_PATHS`, `W_NORMALIZED_MANIFEST`), on stderr and in the `warnings` of `mosio check`. Result: `{ok, changed, written, warnings}`. |
| `mosio ids P [--write]` | List semantic IDs and report text elements without one. `--write` adds the missing IDs to the sources. |

## Rendering and preview

| Command | Purpose |
|---|---|
| `mosio plan P [--video ID]` | Dry run: which units are reused or re-rendered, and why. It uses the capture `mosio render` would use with the same flags (its default quality), so after a render every unit is `hit`. `{total_frames, frames_to_render, frames_cached, units_cached, units_to_render, capture, units: [{id, status, frames, reason, frames_cached?, pieces_cached?}]}`: a unit with `pieces_cached` was cut short by an interrupted render, and the next render captures only the frames after them (see [Interrupted renders](#interrupted-renders)). |
| `mosio render P [--video ID] [-o FILE] [--fresh \| --no-cache] [--no-canary] [-m MSG] [--progress jsonl] [--base-tree T] [--base-rev R]` | Incremental render and export, recorded as a revision. The cache is on by default (`.mosio/cache`): a scene or transition whose cache key did not change since a render that stored it is reused, so a re-render after editing one scene renders that scene and its transitions only (`segments[].status` says `hit` or `miss` and `reason` why). The key covers the scene document and every file it reads (stylesheets and what they import, fonts, images, data, modules; an opaque scene: every project file), its params, timing overrides, seed, size, fps, capture, the libraries and their versions, the transition settings, the encoder, the Chromium build and runtime, the engine build (`engine`) and the system fonts (`system_fonts`); `mosio cache explain` lists them. `--fresh` renders every unit again but still stores the results and records a revision. `--no-cache` ignores and does not touch the cache (a clean reference render). `--no-canary` skips the per-scene determinism check. `--progress jsonl` streams progress events as JSON lines on stderr. |
| `mosio render P --start S [--end E] [-o FILE]` | Render only the part of the video from `S` to `E` seconds (default: to the end). The output starts at 0 and holds the audio of that range; ranges that meet at a time join cleanly. See [Time ranges](#time-ranges). Not with `--plan`, `--part`, `--cloud` or `--share` (`E_SPLIT_ARGS`). |
| `mosio render P --plan [FILE] [--parts K] [--max-frames N] [-o plan.json]` | Split render, step 1 (no revision is recorded, no frame is rendered). Writes a plan that divides the timeline into parts and prints it: `{ok, plan_path, content_hash, units, parts: [{index, units, first_frame, frames, est_cost, halo}], estimate, warnings}`. The plan never depends on the cache. See "Split render" below. |
| `mosio render P --part N --plan plan.json -o partN.mp4 [--workers W]` | Split render, step 2: renders only part `N` (0-based): video only, no audio. Writes `partN.mp4` and, next to it, `partN.frames.json` (the raw frame hashes) and `partN.part.json` (plan hash, index, size, BLAKE3). The report is the usual render report for that part, plus `part`. |
| `mosio render P --plan --cache-dir DIR` / `--part N --cache-dir DIR` / `render-assemble --cache-dir DIR` | Segment cache (see "Segment cache" below): the plan marks the units and parts DIR already holds (`cached`), a part reads and writes its segments there, and the assembler takes the parts it covers from there, so a part file is optional for them. |
| `mosio render P --share [--title TEXT] [--new] [--force] [--draft] [-o FILE] [--progress jsonl]` | Render on this machine exactly like a plain `mosio render` (presets, `--draft`, `-o`, progress), then put the video in your Mosio Cloud workspace as a finished video (no credits; needs `mosio login` or `MOSIO_API_KEY`, checked before anything renders): packs the project tree (the tracked files without `review/`, `.mosio/` and `out/`, at most 48 MiB of files; `E_SHARE_TOO_LARGE` names the 5 biggest, `E_SHARE_PATH` lists file names the cloud refuses: only `A-Za-z0-9._@ -` and `/`, 240 characters), uploads it with the MP4 (`POST /v1/cli/uploads`, `/v1/cli/projects`, `/v1/cli/projects/{id}/videos`) and answers the local render's document plus `share: {project_id, video_id, created, studio_url, review_url, video_url}`. Stderr ends with `Studio: URL` and `Review link (for your client): URL` (anyone with the review link can comment on a frame). The cloud project is remembered in `.mosio/cloud.json` (`{links: {HOST: {project_id, version, updated_at}}}`), so the next `--share` or `--cloud` adds a version to the same video; `--new` makes a new one, `--title` names it (default: the manifest's `title` or `name`, else the folder). A linked project deleted in the cloud is replaced by a new one with a notice. **Edits made in Studio are never overwritten unasked:** `version` is the cloud version this project last shared or pulled; when the cloud video has moved on since (a save in Studio, MCP or from another machine), `--share` stops before rendering with `E_SHARE_STUDIO_NEWER` (and the upload names its `base_version`, so the cloud refuses a save made in between with `409 studio_newer`). Get those edits with `mosio pull P --cloud`, or overwrite them with `--force`. A link written by 0.1.0-next.15 has no version, so its first share stops once the same way. `--share`, `--cloud` and `--hub` exclude each other. |
| `mosio render P --cloud [--title TEXT] [--new] [--force] [--draft] [--timeout MIN] [-o FILE] [--progress jsonl]` | Render in Mosio Cloud instead of here (costs credits like any cloud render, a 402 from the cloud keeps its code when short of credits; needs a login, checked first): uploads the tree as `--share` does (with the same `E_SHARE_STUDIO_NEWER` check and `--force`), starts the render (`POST /v1/cli/projects/{id}/renders`, `draft: true` with `--draft`), polls every 3 s until it is done (`--timeout`, default 30 minutes: `E_CLOUD_TIMEOUT` says the render keeps going and gives the Studio link; `E_CLOUD_RENDER_FAILED: CODE: MESSAGE` for a failed one) and answers `{ok, cloud: {project_id, video_id, status, studio_url, review_url, video_url, output_url?}, output?}`; `-o` downloads the MP4 (at most 300 MiB). Not with `--no-cache`, `--fresh`, `--no-canary`, `--plan` or `--part`. `--progress jsonl` prints `upload`, `project` and `cloud` (status) events on stderr. |
| `mosio render P --hub REMOTE [--final] [--hub-timeout MIN]` | Retired. Prints `W_HUB_RETIRED` on stderr and runs `--cloud` (a draft unless `--final`); `REMOTE` is ignored. Goes away in the next release. |
| `mosio render-assemble P --plan plan.json [-o FILE] PART...` | Split render, step 3: joins the parts by stream copy, mixes and encodes the audio once over the whole timeline, writes the video and its `.frames.json`. Result: `{ok, output, frames_manifest, total_frames, parts, content_hash, audio_pcm, loudness, profile}`. |
| `mosio preview P [--scene S] [--frames F,...] [-o DIR]` | Stills at given scene-local frames (default: scene beats), a contact sheet and element boxes. |
| `mosio preview P --revision REV ...`, `mosio stills P --revision REV ...` | The same, for an older revision (an id, a unique prefix or `HEAD`) instead of the working tree. Read-only: the revision's files are copied to a temporary directory, so the working tree, HEAD and the index never change; images go to `out/revisions/REV/` unless `-o` is given; the result adds `revision: {id, head, read_only}`. Cost: the revision's files are copied from the blob store on every call (nothing is cached between calls, so a project with large media pays that copy each time), then the same render cost as the working tree; at most 64 frames per call. A project with a `videos` block is refused (`E_VIDEO_UNSUPPORTED`), in `show` too. |
| `mosio show P REV` | A revision's record (`id`, `parent`, `tree`, `message`, `created_unix`, `files`, `head`) and its `mosio.json` as it was then, without restoring it. |
| `mosio edit P scene-meta SCENE [--title T] [--role R] --base-tree T` | Set or clear (empty value) a scene's label and role. `--title` is free text up to 80 characters; `--role` is a lowercase token up to 32 characters (suggested: `intro`, `question`, `explain`, `example`, `step`, `compare`, `recap`, `answer`, `hook`, `problem`, `product`, `proof`, `price`, `cta`, `other`). Format 1. One revision; never changes a render. `E_SCENE_TITLE`, `E_SCENE_ROLE`, `E_UNKNOWN_SCENE`. See [PROJECT-FORMAT](PROJECT-FORMAT.md#scene-title-and-role). |
| `mosio stills P --at ANCHORS [--scene S] [--direct] [-o DIR]` | A contact sheet at time anchors instead of the beats. `ANCHORS` is a comma list of `scene.start`, `scene.end`, `transition.start`, `transition.end`, a scene-local frame number, or scene-local seconds such as `1.5s` (these apply in every scene), or a moment of the whole film, `@12.4s` or `@372` (only in the scene that shows it; inside a transition, the incoming one). See [Anchored stills](#anchored-stills). |
| `mosio review-sheet P [-o DIR] [--ids] [--phone [--phone-width N]] [--tile-width N] [--columns N]` | One labelled image of every seam: the frames just before and just after each cut or transition, plus the first and last frame, and a JSON manifest. `--phone` adds a phone-size sheet, `--ids` draws element boxes and IDs. See [Review sheet](#review-sheet). |
| `mosio inspect P [--scene S] [-o DIR] [--no-crops] [--motion] [--jump-px N]` | Visual QA at the beats of each scene: overflow, off-canvas and covered text, contrast, font fallback, script errors, nondeterminism, craft checks (blank first frame, silent film), and with `--motion` a bounded frame-by-frame motion check (pops, jumps, short text holds, dead spans, and the motion-physics checks: fast unblurred moves, text moving while read, measured text overshoot, mixed entrance directions, pointer misses). Findings are actionable: source `file:line`, a computed numeric fix and a crop PNG. See [Inspect findings](#inspect-findings). |
| `mosio frames P [--video ID] [--scene S] [--frames LIST\|all] [--order seq\|random] [--pages N] [--png-dir DIR] [--direct] [-o FILE]` | Render individual frames of one scene to raw-RGBA hashes (and PNGs), requested in any order, on N pages. Used for determinism tests. `LIST` is a comma list with `a..b` ranges. Each frame is the one a render produces: the page replays the scene from frame 0 up to it (an earlier frame than the last reloads the page), so frame 90 runs 91 seeks. `--direct`, or the scene's `"seek": "direct"`, seeks straight to each frame in the order asked (a scene that turns out to use the clock, rAF, timers or RNG after load is replayed anyway, with a line on stderr); the JSON says `"seek": "direct"` or `"replay"`. A replay longer than a few seconds prints a progress line on stderr every 3 s. Single frames of `stills`, `preview` and `media frame` follow the same rule. |
| `mosio import-hyperframes SRC DST [--fps N]` | Convert a HyperFrames project (`index.html` with `window.__timelines`) into a Mosio project. Default fps 30. `<audio>` clips (start, duration, in-point, rate, volume, fades) become mosio.json audio tracks; the output's `notes` name any clip that could not be carried. |
| `mosio add NAME... [--to P] [--as SCENE] [--duration D] [--var name=value]... [--weights W] [--dry-run]` | The short way to install: same as `mosio registry add`. Each name is installed in turn; `mosio add blueprint font-caveat`. A name without `@ns/` is tried as `@mosio/<name>`, then as a bare id of the older scene pack, then (names starting with `font-`) as `@gfonts/<name>`; the first that exists is used and the JSON says which (`namespace`, `resolved`). `@ns/name` and `owner/repo/name` are used exactly as written. Without `--to` the project is the nearest `mosio.json` at or above the current directory; none is `E_REGISTRY_NOT_A_PROJECT` (run `mosio init`). A recipe is pinned (manifest, lock, snapshot) and its guide text is returned, so `add` does what `registry get --to` does and also copies its example. One name answers with the item's own result; several answer `{ok, added, failed, to, results: [...]}`, one entry per name: a failure does not hide the others, but `ok` is false and the exit code is 1. `--as` takes one name only. When the registry pack is needed and not installed, `add` downloads it first (the same verified download as `registry fetch`), prints a line on stderr and adds `registry_pack_fetched` to the result; `MOSIO_NO_FETCH=1` keeps `E_REGISTRY_NOT_INSTALLED`, a failed download is `E_REGISTRY_OFFLINE`. |
| `mosio search [QUERY] [--type T] [--ratio R] [--ns @ns \| --official] [--limit N] [--page N]` | Same as `mosio registry search`. With no QUERY it lists every item (of `--type`, `--ns`, `--ratio`), `--limit` (default 10) per `--page`; `total` and `has_more` in the result say how many there are. Also reads the community directory (`@mosio` first; `--official` skips it; `MOSIO_REGISTRY_DIRECTORY` overrides or turns it off). See [`REGISTRY.md`](REGISTRY.md#community-directory). |
| `mosio registry search\|get\|show\|add @ns/name` | Open registries of recipes, guides and scenes (`search "<q>" [--type recipe] [--ratio 16:9] [--ns @mosio]`, `get @ns/name [--to P]` (read-only unless `--to`), `show`, `add NAME... [--to P]`). See [`REGISTRY.md`](REGISTRY.md). |
| `mosio registry fetch [--from FILE]` | Install the pinned motion registry pack (sha256-verified; `add` runs it for you on first use unless `MOSIO_NO_FETCH=1`). See [`REGISTRY.md`](REGISTRY.md). |
| `mosio registry search QUERY [--category C] [--limit N] [--page N]` | Find registry items by words, best first. |
| `mosio registry list [--category C] [--page N]` | Page through the catalogue (40 per page). |
| `mosio registry show ID` | One item: variables, licence and source. |
| `mosio registry add NAME... [--to P] [--as SCENE] [--duration D] [--var name=value]...` | Add items to a project as scenes (one revision each); then `check` and `inspect`. Takes the names and `--to` default of `mosio add` above. |

### Render engines

`mosio render` draws the video with mnext, the renderer without a browser (`experiments/mnext`), wherever its program
is installed: `$MOSIO_MNEXT`, else `mnext` next to the `mosio` executable. That is `--engine auto`, the default.
The packages for Linux x64, macOS and Windows x64 carry it, with the libraries it draws WebGL with.
Without `--workers`, mnext on macOS and Windows (and for WebGL on Linux) begins with one worker, times the first frames
and starts others only when that ends the render sooner; the result's `workers` says how many a scene had at most.
`--engine chromium` renders with Chromium whatever is installed. mnext runs the page's scripts in its own process,
without the browser's sandbox: where a sandbox is required (`--sandbox`), Chromium renders. A project can not choose
the engine.

On Linux mnext draws WebGL on the graphics card by itself where there is one: a card with a Vulkan driver that draws a
small test picture right, and not a driver that draws on the processor (llvmpipe, SwiftShader). Where an NVIDIA driver
lacks the file that tells Vulkan of it (an ICD file; common in containers), mnext makes one for the time of the render. A page without WebGL
never asks. Everywhere else, and when the driver fails, hangs for more than five seconds or stops in the middle of the
video, it draws on the processor (SwiftShader). Cards do not all draw the same: `--gl cpu` (or `MNEXT_GL_DEVICE=cpu`)
keeps to the processor, where the frames must be the same on every machine. Frames drawn on the card come from one
worker. On macOS WebGL is always drawn through Metal. On Windows it is Direct3D 11 on the card, and `--gl cpu` is
Windows' own rasterizer on the processor; which card, where there are two, is another setting (`MNEXT_GL_ADAPTER`).
Chromium does not read these options: there the project's `renderer.webgl` decides.

mnext refuses a page that uses something it would not draw as Chromium does. `auto` then renders with Chromium and says why: `W_ENGINE_FALLBACK` on stderr and in `warnings`, with every reason in
`reasons`. `mnext` stops instead (`E_ENGINE_REFUSED`, or `E_ENGINE_FAILED` when it broke off). Without the program,
`auto` is Chromium with no notice and `mnext` is `E_ENGINE_MISSING`. The result's `engine` says which one rendered.

The warning comes before Chromium starts, so it does not say that the video is fine. Its `fix` goes by the reason: mnext
refused the video, or it broke off. When the project names files it does not have, `missing_files` lists them (as
`mosio check` does, `E_ASSET_MISSING`): Chromium fails on a page that needs one.

What drew the WebGL is in the result of a video mnext rendered, under `execution.renderer`:

- `webgl`: `gpu` when any scene was drawn on a graphics card; else the word of the first scene that used WebGL
  (`swiftshader` is the processor); `none` when no scene used it. Other words are possible.
- `webgl_renderer`: the renderer's own name, which names the card. A list when the scenes had different ones; absent
  when no scene used WebGL.

An mnext that does not report them leaves them out. On Linux `execution.stats.webgl_probe` is what the test of the card
found and how long it took; `null` when nothing was tested. Without a card its `what` is a sentence that says why;
`mosio doctor` prints it too (`mnext.webgl`).

- **What it takes:** `-o FILE.mp4`, `--workers`, `--preset` (h264 yuv420p at full size; `crf` and `preset` of the output
  are used), `--no-cache`, `--no-canary` (it has no canary), `-m`, `--video`, `--base-tree`, `--base-rev`, `--share`.
- **What is always Chromium's:** `--draft` (unless the project's own `draft` is full size), `--quality` other than `high`,
  `--capture`, `--fast`, `--encoder` other than `libx264`, `--start`/`--end`, `--plan`/`--part`, `--cache-dir`, `--fresh`,
  `--progress`, `--timeout-ms`, `--delay`, `--render-quality proxy`, `--sandbox`; projects with media tracks, captions,
  external renders, params, `timing.json` or a transparent background.
- **What differs:** nothing is read from or written to the segment cache, no `.frames.json` or `.trace.json` is written,
  and the result has no `segments`. The revision is recorded as usual.

### Fast renders

`mosio render P --fast` gives up bit-exact output for speed on this machine. The frames are captured exactly as
without it; only the conversion and the encode change:

- **Conversion from RGB to YUV without exact rounding.** swscale's `accurate_rnd` keeps it on its C code; without it
  the SIMD code runs. It stays `bitexact`, so one machine repeats its own bytes. This applies where swscale converts:
  RGB frames (lossless captures among them) and JPEG captures to an output other than 8-bit 4:2:0. JPEG captures to
  the default `yuv420p` output go through FFmpeg's `colorspace` filter, which is exact and just as quick, so `--fast`
  does not change their conversion.
- **x264 `veryfast`.** A project preset slower than `veryfast` takes it (as `--quality fast` does): about 40 % less x264
  CPU than the default `faster`, and a 9 % smaller file at the same crf.
- **A hardware encoder when one works here.** `--fast` without `--encoder` is `--encoder auto` (NVENC, VAAPI, QSV, then
  VideoToolbox, through `$MOSIO_HW_FFMPEG` or the system's FFmpeg), and libx264 without a warning when none works. An
  explicit `--encoder` wins: `--fast --encoder libx264` keeps the encode on the CPU. NVENC aims at x264 `veryfast`'s
  file size (cq = crf + 8 with spatial AQ): 0.9 to 2.1 times the exact render's bytes in the table below, where cq = crf
  wrote 1.8 to 4.9 times.
- **Cached apart.** The preset key gains `|fast` (and the encoder's name), so fast and exact segments never mix: an exact
  render after a fast one renders again, and the other way round.
- **Not everywhere.** A split render stays exact (`E_SPLIT_ARGS`): its parts join from any machine. The cloud never
  uses it. Video clips (the hybrid path) still decode with the exact conversion to RGBA: the fast one lost 8 to 11 dB.

Measured on a shared 6-core laptop under load from other jobs (load 15 to 30; medians of 3 interleaved runs, one run
for the promo), wall time and CPU seconds of the whole process tree:

| Composition | exact | `--fast --encoder libx264` | `--fast` (NVENC, RTX 3060) |
|---|---|---|---|
| Kinetic type, 300 frames 1080x1920 | 18.7 s, 55 CPU-s | 16.9 s, 42 CPU-s | 13.6 s, 33 CPU-s |
| three.js scene over a photo, 300 frames | 30.2 s, 98 CPU-s | 26.2 s, 85 CPU-s | 20.7 s, 69 CPU-s |
| Footage with overlays (hybrid), 240 frames | 17.3 s, 64 CPU-s | 18.0 s, 56 CPU-s | 17.0 s, 48 CPU-s |
| 6-scene promo, 1800 frames 1920x1080, preset `medium` | 143 s, 501 CPU-s | 110 s, 345 CPU-s | 127 s, 315 CPU-s |

It looks the same: against the exact render of the same project, SSIM 0.995 to 0.999 and VMAF 95 to 97 (two identical
files score 98 to 99). In the promo every frame but one stretch of 44 is at least 36 dB from the exact render; that
stretch starts CSS transitions from `requestAnimationFrame` and caught a different phase in each fast render, a capture
timing race that `--fast` does not touch (its capture is the same code). The encode stops being the bottleneck; what is left is Chromium's capture (and, on the hybrid
path, decoding and compositing the clips), so the gain is largest where x264 was busiest and on a machine with a GPU.

### Time ranges

`mosio render P --start S --end E` renders the part of the video from `S` up to `E` seconds, as HyperFrames' `--start`
and `--end` do. Either may be left out (`--start` defaults to 0, `--end` to the end of the video).

- **Frames.** `S` and `E` are rounded to the nearest frame. The range holds the frames `[S, E)`, so `--start 0 --end 4.5`
  and `--start 4.5` together hold every frame of the video once.
- **Output.** The MP4 starts at time 0. Its audio is the project's audio over the range: the whole timeline is mixed as
  a full render mixes it, then cut to the range at the sample. Without `-o` the file is `out/NAME-Ss-Es.mp4`. The report
  adds `range: {start_frame, end_frame, frames, start_s, end_s, units_frames, cut}`.
- **Cache.** A range renders only the scenes and transitions it touches, through the same cache as a full render: units
  already cached are reused, and the units it renders are stored for the next render. When `S` and `E` fall on unit
  edges (`cut: false`) the output is those cached units joined by stream copy, the same frames as the full render.
  Otherwise (`cut: true`) the touched units are joined and re-encoded at the cut, so the frames match the full render
  visually (SSIM about 0.99) but are not bit-exact.
- **Joining chunks.** Ranges that meet at the same time join with `ffmpeg -f concat` into the full video's frames and
  audio. Each chunk's AAC stream starts with the encoder's usual priming (about 21 ms).
- **Revision.** Like any render, a range render snapshots the working tree and reports that revision. It does not
  update `.mosio/last-render.json`, so the reasons of the next full render still compare against the last full render.
- **Limits.** Not for split renders, `--cloud` or `--share` (`E_SPLIT_ARGS`). Projects with video clips on tracks and
  burned-in captions are refused (`E_RANGE_UNSUPPORTED`); a project whose tracks hold only audio is fine. A range with no
  frame (`S >= E`, or `S` past the end) is `E_RANGE`.

The MCP `render` tool takes the same range as `start_s` and `end_s`.

### Interrupted renders

A render stores its work in the cache as it goes, so a render that is stopped (Ctrl-C, SIGTERM, a crash, a killed
process or machine) starts again from what it finished:

- Every scene run and transition is stored when it finishes.
- Inside a long scene, every finished piece (one GOP, 2 s at the default settings) is stored too, written to a temporary
  file and renamed into place, so a piece is either whole in the cache or missing.
- The next render of the same project and settings reuses the finished units and captures only the frames after the
  stored pieces. The result is byte-identical to an uninterrupted render. The report says `frames_resumed`, and
  `mosio plan` shows `frames_cached` and `pieces_cached` for the unit before you render.
- Once the scene is stored whole, its pieces are removed; `mosio gc` collects the blobs nothing refers to any more.

### Split render

`mosio render P --plan`, `--part N` and `mosio render-assemble` divide one render across processes or machines. The result is **identical in frames and audio to a
single `mosio render`**: every part is made of the render's own cache units (a scene run or a transition), each already
an independently encoded closed-GOP segment with the same encoder settings, so the final join is a stream copy.

- **Plan.** `--parts K` aims for K parts (at most one per unit). `--max-frames N` is the most output frames a part may
  hold (a scene is never split inside, so a unit longer than `N` is a part of its own and the plan says so in `warnings`).
  With neither, the plan targets about 300 frames per part (10 s at 30 fps; each part pays its own browser start, so
  small parts cost more than they save) and a video of 450 frames or fewer stays one part. Cuts are placed by
  estimated render cost, not frame count: a scene frame counts 1 (3 when the scene loads a 3D library, which renders
  on the CPU), a transition frame 0.2, and a part that owns a transition whose neighbour belongs to another part also
  pays for that neighbour's edge frames (its `halo`). The split minimises the most expensive part. `estimate` reports the
  serial and heaviest-part cost and the speed-up they imply: a relative figure from frame counts, not a timing.
- **Identity.** `content_hash` covers every unit's cache key (renderer fingerprint, encoder settings, the content of
  every file a scene reads), frame counts, the preset, size, and the audio inputs by content. `--part` re-plans the
  project and refuses a plan made for anything else (`E_SPLIT_MISMATCH`); `render-assemble` refuses a part rendered for
  another plan, a part changed after it was written, a missing or repeated part (`E_SPLIT_PART`), and a different FFmpeg
  build.
- **Part.** Needs Chromium; render each part from the same project files and the same toolchain as the plan. A part
  renders its own units, plus the edge frames of the neighbouring scene for a transition at its edge (only those frames; a scene
  whose code depends on earlier frames is replayed up to them). Workers default as for `render`; pass `--workers` to match the
  CPUs of the machine.
- **Assemble.** Needs FFmpeg only (no Chromium). The audio is mixed and loudness-normalised once over the whole
  timeline, never per part, so a part boundary cannot click.
- Not supported: native media (hybrid) projects and projects with Blender render artifacts (`E_SPLIT_UNSUPPORTED`).
  `--no-cache` is accepted by `--part`; neither step records a revision.

#### Segment cache

`--cache-dir DIR` makes the cache of a split render a directory you choose (the layout of `.mosio/cache`: `ac/` and
`cas/`), so it can be shared between machines or runs. The cache units are the ones `mosio cache explain` lists and
their keys are unchanged, so a cached segment is what a render would produce.

- `--plan --cache-dir DIR` adds `units[].cached`, `parts[].cached` (every unit of the part is in DIR; nothing to
  render), `parts[].keys` (the cache keys a worker needs: the part's units plus the scene runs its transitions blend)
  and `cache: {checked, units_cached, parts_cached}`. Without `--cache-dir` the plan never looks at a cache, and
  `content_hash` never depends on it.
- `--part N --cache-dir DIR` renders only the units DIR lacks and stores them there.
- `render-assemble --cache-dir DIR [PART...]` reads every part whose units are all in DIR from it (the report says
  `parts_from_cache`) and takes the rest from the part files. When all parts come from DIR the join is the one a
  single `render` does, so the output is byte-identical to it; a missing part whose segments are not all cached is
  `E_SPLIT_PART`. A cached blob is re-hashed on every read; a damaged one is a miss.

A render service can sync the cache directory with object storage (`MOSIO_CACHE_URL`, GCS).

Verify a split render the same way as any render: `mosio oracle hash` the normal and the assembled video and
`mosio oracle compare` them (equal), `mosio oracle probe` the result.

### Videos

A project can hold several videos that share its scenes and assets (PROJECT-FORMAT.md, "Videos"). `--video ID` on `render`,
`plan`, `frames` and `cache explain` picks one (else the active video, `videos.default`, the primary video). Their JSON
results carry `video` (`id`, `name`, `width`, `height`, `fps`, `frames`). A project with a `videos` block renders to
`out/<id>/`. Other commands refuse a project with more than one video with `E_VIDEO_UNSUPPORTED`.

| Command | Purpose |
|---|---|
| `mosio videos P list` | The videos: `id`, `name`, `primary`, `active`, `default`, size, `fps`, `frames`, `scenes`; also `active` (recorded), `default`, `selected` (what a command without `--video` uses) and `tree`. A project without a block has one video, `main`. |
| `mosio videos P duplicate ID --as NEW [--name N] [--ratio A:B \| --size WxH] --base-tree T \| --base-rev R [--author KIND:ID]` | Copy a video's program, transitions, audio and param values under a new id; scene documents are shared, not copied. `--ratio 9:16` keeps the source's pixel count with both sides even (1920x1080 becomes 1080x1920); `--size` is exact (even sides). Adds the `videos` block and `requires` entry the first time. One revision. A base is required (`E_BASE_REQUIRED`). `E_VIDEO_EXISTS`, `E_VIDEO_ID`, `E_VIDEO_UNKNOWN`. |
| `mosio videos P resolve [--video ID]` | What `list` reports plus `video` (`id`, `name`, `primary`) and `manifest`: that video (default: the selected one) as a plain single-video manifest, without a `videos` block. Studio's snapshot, timeline and live preview read a video this way. `E_VIDEO_UNKNOWN`. |
| `mosio videos P set-active ID [--expect ID]` | Record the active video in `.mosio/active-video`. Not content: no revision, not in the tree token, in no cache key. `--expect` makes it a compare-and-set against the video a command would use now (`E_REVISION_CONFLICT`). |

### Inspect findings

`mosio inspect` prints `{ ok, errors, warnings, findings, stills, contact_sheet }`. Every finding has `code`, `severity`,
`scene`, `id`, `frame`, `detail` and `fix`, as before. These fields are additive; a consumer that ignores them keeps working.

| Field | On | Meaning |
|---|---|---|
| `at`, `src` | any finding with a `scene` and an `id` that is in the scene source | `at` is `scenes/title.html:12`; `src` is `{ file, line, column }` of the tag that carries `data-mosio-id`. Absent when the ID is not found in the source (for example one added by a script). |
| `fix` | geometry and readability findings | A sentence with computed numbers, for example `reduce font-size to 64px (from 96px) or widen the box to 820px (from 640px)`, `move the element right 24px and up 12px`, `raise contrast to 4.5:1 (text #9aa9b6 -> #c4c8d0 on #0b1020), or change the background`. |
| `fix_options` | same | The same fixes as data: `[{ "action": "set", "property": "font-size", "from": 96, "to": 64, "unit": "px" }, ...]`. Actions: `set` (a CSS property, optionally on a `target` element ID), `move` (`dx`, `dy` in px; positive is right and down), `hold` and `tween` (motion findings), and for the craft checks `hold` (`min_frames`, `from_frames`), `cut_words` (`from_words`, `to_words`), `animate` and `cut` (frame ranges), `show` (`frame`) and `add_audio`. |
| `rect` | same | The element's box joined with its text, in canvas CSS px: `{ x, y, width, height }`. |
| `crop_image` | findings with a `rect`, unless `--no-crops` | A PNG of that box (16 px padding) cut from the finding frame, under `<out>/crops/`, named `<scene>-<id>-<code>-<hash>.png` (unique, length-limited). At most 60 per run. |
| `time_s` | frame findings | The scene-local time of `frame`. |
| `covered_by`, `clipped_by` | `E_COVERED_TEXT`, `E_TEXT_CLIPPED` | The ID of the other element. |
| `card`, `overflow_px` | `E_TEXT_OUTSIDE_CARD`, `W_MARK_OUTSIDE_CARD` | The ID of the card (the nearest ancestor that has a background, border, shadow or backdrop-filter) and how far the text (or the mark) goes beyond it. |
| `ratio`, `needed` | `W_LOW_CONTRAST` | Measured and required contrast ratios. |

A fix is left out when it would be a no-op or unreadable (font-size under 10 px); widening a centred box counts both sides; `z-index` fixes name the `position` they need. A contrast `from`/`to` is the opaque colour the text has once blended over the background. The numbers are single-step estimates (font-size scales with the box or text width; contrast moves the text colour toward
white or black until the ratio passes with a small margin). Apply one, re-run `mosio inspect`, and check again.

#### Text outside its card

`E_TEXT_OUTSIDE_CARD` (error) is reported at the same sample frames as the other geometry checks. For each visible text it finds the
nearest ancestor that is visually a box (a non-transparent background colour, gradient or image, a visible border, a box-shadow or a
backdrop-filter) and checks every rendered line against that ancestor's border box. A line that goes beyond it by more than a
small tolerance (2 px at 720 px, scaled with the canvas, plus 0.15 em vertically for glyph ink) is reported with the card ID, the
frame and the overflow in px, for example a third title line hanging out below a glass card that has no `overflow: hidden`. Fix by
shrinking the text, shortening or wrapping it, or growing the card. Not reported: a card that clips (`E_TEXT_CLIPPED` covers it), a
box that fills the canvas (the scene), hidden text, and text that does not overlap the card at all (placed outside it on purpose).

#### Marks outside their card

`W_MARK_OUTSIDE_CARD` (warning) reports the same defect for things that are not text: a row of bars (a barcode), a rule, a chip, an `svg`, `img` or
`canvas` that runs past the card that holds it. A mark is an outer `svg`, `img` or `canvas`, or a leaf element (no child elements, no
text of its own) with a visible background colour, gradient, image or border. It uses the card, the tolerance and the sample frames
of `E_TEXT_OUTSIDE_CARD` (the nearest ancestor that is a box and does not clip; 2 px at 720 px, scaled with the canvas). Marks are grouped by the
`data-mosio-id` that owns them, so a barcode of forty bars is one finding with the card ID, the widest overrun in px and the union rect.
A mark that lies wholly outside the card counts when another mark of the same element is inside it (the later bars of the same barcode).
It is a warning, not an error: on the 260 recipe example projects of the @mosio registry it flagged intentional overhangs (magnet pins on a card, pen-tray items, selection handles) as often as real slips, so judge it in the still. Fix by growing the card, moving the element back inside, or making the marks smaller (the `fix_options` carry numbers).
Not reported: anything under an ancestor that clips (`overflow` other than `visible`, `clip-path`, `mask`), a mark as big as its card or one that covers it
(a backdrop or wash), `position: fixed` layers and absolute layers with a negative `z-index`, marks at 50 % opacity or less, a card that fills
the canvas (the scene), box shadows and glows, and an element that holds text (the text check owns it). Pixels painted into a full-frame
`<canvas>` are not seen: the canvas is the scene, not a mark inside a card.

#### Motion check (`--motion`, opt-in)

With `--motion`, `inspect` plays each scene frame by frame on a fresh page and reports these warnings, plus the two frame-by-frame
[craft checks](#craft-checks) and the [motion-physics checks](#motion-physics-checks). Scene edges, cuts and transitions are never judged by the pop and jump checks. It is off by default because a scene page is sequential: frame N exists only after frames
0..N-1 were played, so there is no sparse seeking and the cost is proportional to the frames covered.

| Code | Meaning | Fix |
|---|---|---|
| `W_ONE_FRAME_POP` | An element is visible for exactly one frame between two hidden ones, or hidden for exactly one frame between two visible ones (the `detail` says which). Usually a stray `set()` or a toggle undone one frame later. | Hold it for at least `max(3, fps/10)` frames, or remove the one-frame toggle. `frames` lists up to 8 occurrences, `count` the total. |
| `W_POSITION_JUMP` | An element's centre moves more than `--jump-px` (default 200) between two adjacent frames, and more than 3 times the move just before or after. A fast ease is continuous and is not reported. A size change (a text swap) also moves the centre. | Tween the move over at least `distance_px / 60` frames. |

Hard bounds: the first 900 frames of a scene, 4500 frames per run, 1000 tracked elements per scene and a 150 s wall-clock
budget for the whole pass, shared between the scenes (each gets an equal share of what is left, and time a scene does not
use goes to the next), so every scene is probed even when one is slow. Only the motion probing draws on it, not the beat
stills. Whatever is not covered (frames, or elements past the element cap) produces an `I_MOTION_CAPPED` finding (severity `info`, not counted in
`warnings`; the count is in the `info` field) with `frames` and `frames_probed`, so a quiet result on a long scene is never
mistaken for full coverage. Run `--scene S --motion` to check one scene alone. If the pass itself fails, the scene gets a
`W_MOTION_SKIPPED` warning and the beat checks are unaffected.

#### Craft checks

These warnings are about how the film reads and sounds rather than whether it renders. They never fail `inspect`
(`ok` counts errors only) and never change the output. Two are always on; two need every frame and run with `--motion`,
within the same bounds as the motion check.

| Code | When | Meaning | Fix |
|---|---|---|---|
| `W_FRAME_EMPTY_BAND` | always, vertical canvases (height at least 1.2x the width) | Measured on the captured pixels at the beats: the frame is cut into square blocks (1/80 of the height); a block holds content when its luminance range is above 64 (flat colour, gradients and fine grain stay below). The band is the longest run of block rows with no content inside the safe area (11.5% from the top, 22% from the bottom). Reported per scene when at least half its beats leave a band of 25% of the height or more. `band` gives the tallest band `[y0, y1]` in canvas px, `beats_flagged` and `beats` the counts, `evidence_image` that beat. Not judged in a scene where a video or image clip is composited (the HTML capture is not the whole picture). A textured but bare background (a patterned floor) counts as content, so a pass is not proof the frame is full. | Fill the vertical frame: scale the hero to 45-65% of the height, split the frame into two zones, or move the caption or a supporting element into the band. |
| `W_BLANK_FIRST_FRAME` | always | The film's first frame (frame 0 of the first scene) is one flat colour (every pixel within 3 levels per channel of the first one), and the frame 0.5 s later still is. A first element that fades in from the background within that grace period is a deliberate opening and is not reported. Players, feeds and link previews show the first frame as the poster. Not judged when a media clip is composited at frame 0, since the HTML capture is not the whole picture there. `grace_s` gives the grace period. `color` gives the colour; `evidence_image` the frame. | Have the title or key visual on screen at frame 0: set its settled state before the timeline starts, or begin the entrance part-way through. |
| `W_NO_AUDIO` | always | The film is longer than 15 s and has no sound source: no `audio` entry, no unmuted audio-track clip and no unmuted video clip that plays its own sound (whether a video file has an audio stream is not probed, so such a clip counts as sound; still images and external-renderer artifacts never do). Short stings and loops are often silent; past 15 s silence usually means the sound was forgotten. `duration_s` and `threshold_s` give the numbers. Project-level: no `scene`. | Add a music bed or a voice-over. If silence is intended (muted autoplay with captions), ignore it. |
| `W_TEXT_HOLD_SHORT` | `--motion` | A line of text is fully legible for less time than it takes to read. See the reading-time rule below. A hold that runs to the end of the film is never reported: players hold the end card. `words`, `hold_s` and `needed_s` give the numbers; `frames` lists up to 8 short holds of the element, `count` the total. | Hold it longer (`fix_options`: `hold` with `min_frames`), or cut it to the word count the current hold can carry (`cut_words` with `to_words`, when at least one word fits). Do not slow the motion or shrink the type to make room. |
| `W_DEAD_SPAN` | `--motion` | Nothing on screen changes for more than 3 s: that many consecutive frames capture identically. Frames under a moving media clip (a video or render-artifact clip that is not frozen with `speed` 0 or fully transparent) always count as changing, since the HTML capture does not include media. One finding per scene; `spans` lists up to 8 spans (`from`, `to`, `seconds`), `count` the total, `seconds` the first one. | Give the span a new event before 3 s pass (the next line or word, a counter, a mark arriving, one quiet ambient layer; a slow push under everything does not count), or `cut` the extra frames. |

**Reading-time rule.** A viewer needs a moment to find a line and a little more for each word, and never less than a
floor: a line of `w` words needs `max(1.2, 0.4 + 0.32 * w)` seconds with the whole line legible. Two words need 1.2 s,
seven need 2.64 s, ten need 3.6 s. Legible means the element's own text is shown at an effective opacity of at least 0.9
with its whole box on the canvas; a hold is the run of frames on which that same text stays legible, so it starts once an
entrance has faded in and a typewriter has finished. Words are whitespace-separated tokens with at least one letter or
digit. A hold is judged when the text leaves or the scene ends. It is not judged when it is still running where the
probe stopped (a capped scene), when a number is replaced by another number (a count-up), or when the text is replaced in
place within 0.25 s (typing or a ticker).

#### Motion-physics checks

With `--motion`, the same per-frame probe also measures how things move: each element's box centre, size, scale (its box
width over its layout width, so a transform counts and a text swap does not) and whether a blur filter applies. No extra
frames are captured. All are warnings except `I_MIXED_DIRECTIONS`, an advisory (severity `info`, not counted in `warnings`).
None of them fails `inspect` or changes the output.

| Code | Meaning | Fix |
|---|---|---|
| `W_MOTION_FAST_UNBLURRED` | An element moves more than 5% of the canvas's longer side per frame (64 px at 1280x720, 96 px at 1920x1080) for at least two frames in a row, with no `blur()` or `url()` filter on it or an ancestor. At that speed the eye sees separate copies (strobing). One fast frame alone is `W_POSITION_JUMP`'s. A child that moves with a reported named parent is not reported again; cursor parts (`data-mp="cursor"`/`"ripple"`) are never judged. `frame`/`to_frame` give the first span, `speed_px_per_frame` its peak, `limit_px_per_frame` the limit, `spans` up to 8 spans. | Blur it while it moves (`fix_options`: `set` `filter` to `blur(Npx)` over the span, N about peak/8, at most 12), or slow the move (`tween` with `duration_factor`). |
| `W_TEXT_MOVES_WHILE_READ` | A line of text is legible for at least its reading time (the [reading-time rule](#craft-checks)), but within that hold it never stays still for the reading time. A frame counts as moving when, over the last `fps/10` frames, the box centre moved faster than 2% of the canvas width per second (25.6 px/s at 1280 px) or the scale changed faster than 3% per second. A hold shorter than the reading time is `W_TEXT_HOLD_SHORT`'s; a hold still running where a capped probe stopped is not judged. A crawl or ticker is reported too: ignore it when the crawl is the point. `still_s`, `needed_s` and `peak_px_per_s` give the numbers. | Let the line settle before it has to be read: finish the move or scale, then hold it still for `min_frames` (`hold` with `still: true`). |
| `W_MOTION_OVERSHOOT_TEXT` | Measured (`"source": "measured"`): text passes its final position or scale by more than 5% of the move before it settles. A move runs from rest (or from the frame the element appears) to the first run of `max(3, fps/5)` still frames; moves under 8 px (or 0.02 in scale) and overshoots under 2 px (or 0.005) are not judged. `overshoot_pct` is the peak past the end as a percentage of the move, `axis` is `position` or `scale`, `peak_frame` and `settle_frame` locate it. `mosio check` reports the same code for a `back`/`elastic` ease it can read in the source; this one also catches function eases, CSS keyframes and springs. | An ease that stops at its end on text (`power3.out`, `expo.out`), or a spring damped to at most 5%. |
| `I_MIXED_DIRECTIONS` | Siblings (elements with the same parent element, other than the body) whose entrances start within 0.25 s of each other (chained, so a stagger is one beat) come from more than one side. An entrance is the first move that starts within `max(3, fps/5)` frames of the element appearing and travels at least 16 px relative to its named parent (an element riding its parent's move has no direction of its own); a move whose box width or height changes by more than 10% is a draw or a wipe (a rule growing, a bar scaling) and has no direction. Its side is the dominant axis. `id` is the parent's `data-mosio-id` when it has one (also in `parent`), else the first member; `directions` maps each member to `left`, `right`, `top` or `bottom`. | Enter the group from one side (`fix_options` names the most common one), or give the odd ones their own beat. Mirrored entrances that meet in the middle are a choice and can stay. |
| `W_POINTER_MISS` | For a cursor (`[data-mp="cursor"]`, as the `cursor-click` primitive draws it), at each press (its scale dips below 0.97 of its size at rest within 6 frames), the tip (its `transform-origin`, which `cursor-click` sets to `hotspot`) is outside the box of the element that reacts to the press by more than 1 px. The target is the tracked element that dips at the same time (below 0.995 of its size), the outermost one nearest the tip; a press with no reacting element that has a `data-mosio-id` is not judged. `distance_px`, `tip`, `rect` and `pointer` give the numbers. | Move the tip onto the target (`move` with `dx`/`dy` to its centre). With `cursor-click` and `press`, the click point is measured when the primitive is called: add the target's own tweens (entrance, layout changes) before the call; if the cursor artwork's tip is not at `hotspot`, set `hotspot` to it. |

Output safety: every file `inspect`, `preview` and `stills` write (stills, crops, the contact sheet) goes through the same
no-symlink writer as the rest of Mosio: the output directory is created without following links, files are staged under a
random name and renamed into place, and a link in `out/` is refused with `E_PATH`. Crops are cut in process; ffmpeg only
works inside a private temporary directory. A failed crop sets `crop_error` on its finding; `crops_truncated` counts crops
skipped past the 60 per run; a failed contact sheet is a `W_CONTACT_SHEET_FAILED` warning.

#### Text without an ID

| Code | Meaning | Fix |
|---|---|---|
| `W_TEXT_NO_ID` | Always on, one finding per scene (checked at the last beat). Visible text (an HTML text node or SVG `<text>`) has no `data-mosio-id` on its element or on any ancestor, so the per-element checks cannot see it. An ID on an HTML element or an SVG `<g>` covers all the text inside it. `count` is the number of elements, `samples` up to 5 selectors with a snippet. | Run `mosio ids <project> --write`. |

#### Camera checks

A scene with an `application/mosio-camera` block gets seven readability checks, always on. `inspect` solves the camera with
the runtime's own solver at every frame time from the start to the end of the camera (at most 600 frames per scene; a
longer camera is sampled every n-th frame), measures the text inside each target in the stage's own coordinates, and judges
the result. Frames are a function of their time, so the findings are the same on every run. Each finding names the `scene`,
the camera `shot` (its index in the block) and `shot_kind`, the `range_s` it covers, the target text `id` when there is one,
the source `at` (the element, else the camera block) and `camera_at` (the block), and a `fix` with numbers plus
`fix_options` as data. They are warnings and never fail `inspect`. If the pass fails for a scene, that scene gets
`W_CAMERA_SKIPPED` and the other checks are unaffected.

In a scene with a camera block `E_OFF_CANVAS` is not reported: the camera frames part of the stage on purpose, so what lies
outside the frame is not a defect (`W_CAMERA_TEXT_CUT` judges the text the camera aims at).

| Code | Meaning | Fix |
|---|---|---|
| `W_CAMERA_READ_TIME` | A hold (a tour stop, or the time a `zoom-in`, `zoom-out`, `reveal`, `earth-zoom` or `pan` to a target rests on it until the next shot or the end of the scene) shows the target's text for less than `max(0.8 s, characters / 15)`. A hold that runs to the end of the last scene is the end card and is not judged. | Hold longer: for a tour stop the fix names the `hold` to set; otherwise the time to start the next shot at. |
| `W_CAMERA_TEXT_CUT` | Text inside the target reaches past the frame for at least 0.1 s of the hold (shorter blips, such as an overshoot, are ignored). `overflow_px` is the worst case. | Lower `fit` to the number given (the zoom at which the text box fits), or move the text inwards: the confiner keeps the frame inside the stage, so a target at the stage edge cannot be centred. |
| `W_CAMERA_MOVE_SPEED` | While readable text is on screen (opaque to at least 0.5, at least 12 px tall on screen, at least half inside the frame), the zoom rate exceeds 3 octaves per second or the pan speed exceeds 1.5 frame widths per second. `whip` shots are exempt: they are cuts. | Lengthen the shot (or the move into a tour stop) to the duration given. |
| `W_CAMERA_MOTION_BEHIND_TEXT` | Layers that move relative to readable text cover more than 10% of the central field (the middle 60% of the frame). | Put the text on the same `data-mosio-depth` as the layers behind it, lower the parallax `strength` to the number given, or end the parallax before the text is read. |
| `W_CAMERA_SHAKE` | One `shake` runs longer than 0.6 s, or more than 2 start within 5 s (`reason`: `long` or `repeated`). | Shorten it to 0.6 s, or keep two and drop or move the rest. |
| `W_CAMERA_EMPTY_EDGES` | The frame shows more than 1 px past the edge of the stage, so the page background is visible (`cause`: the confiner is off for the shot, a shake or handheld pushes the frame out, or an overshoot or a stage that is too small). | Set `confine` to true, keep the zoom at the number given while a shake runs, or enlarge the stage. |
| `W_CAMERA_SAFE_ZONE` | In a 9:16 film, target text sits for at least 0.1 s of a hold inside the platform bands: the top 250 and bottom 400 px of a 1920 px tall frame (scaled to the film's height). | Move the framed text out of the band with `offset` as given, or zoom out if it is taller than the safe band. |

**Provisional numbers.** The move-speed caps (`ZOOM_MAX_OCTAVES_PER_S` = 3, `PAN_MAX_WIDTHS_PER_S` = 1.5), the
readable-text thresholds, the central field and the 9:16 bands are named constants in `crates/mosio/src/camera_inspect.rs`.
They are conservative first values, not published numbers: there is no market standard for camera speed, so they will be
tuned from measurements on real projects. The read-time rule (12 to 17 characters per second is the usual subtitle reading
speed) and the shake limits follow common practice.

**Approximations.** The camera moves the whole page, so text and its background move together; the only content that moves
relative to text is a parallax layer at another `data-mosio-depth`. `W_CAMERA_MOTION_BEHIND_TEXT` therefore measures
exactly those layers (their screen boxes on a 24 x 24 grid over the central field, at each sampled frame) and does not see
motion inside a video, canvas or CSS animation behind text. Text and edge checks use the flat camera: samples with an
`orbit` turn (yaw or pitch) are skipped, and a shake's rotation counts only as a margin at the frame corner. Speeds are
measured between sampled frames (every frame unless the camera runs longer than 600 frames).

### Anchored stills

`mosio stills P --at scene.start,scene.end,transition.end,45,2.5s` renders, for each scene, the frames its anchors resolve
to, and tiles them into `contact-sheet.png` in scene order, then frame order. The output has `stills` in that same order
(each with `scene`, `frame`, `time_s`, `image`, `boxes` and `anchors`, the anchors that produced the frame; a frame named
by several anchors is rendered once), `anchors`, and `unresolved` (anchors that applied to no scene, such as `@90s` in a
60 s film), plus a measured
`palette` per still and one for all stills together (see [Measured palette](#measured-palette)).

| Anchor | Frame in each scene |
|---|---|
| `scene.start`, `scene.end` | The first and the last frame. |
| `transition.start` | In the outgoing scene of a transition: the first frame of the overlap. |
| `transition.end` | In the incoming scene of a transition: the first frame after the overlap. |
| `N` | Scene-local frame `N`, clamped to the scene. |
| `T` followed by `s` | Scene-local time `T` seconds, rounded to a frame. |

At most 32 anchors and 64 stills per `stills` run (`E_ANCHOR`, `E_STILLS_LIMIT`; default `preview` is not capped); Unknown anchors, or a list where none resolves (a transition anchor in a project without transitions), fail with `E_ANCHOR`.
Output goes to `out/stills` unless `-o` is given.

#### Measured palette

Take the ground and the accent hexes of a look you reproduce from `palette`, not from CSS tokens (tokens can differ
from what is on screen) and not by eye. Every still has a `palette`, and the output has one more at the top level
computed over all stills together (every still weighs the same). `preview` reports it too.

```json
"palette": {
  "ground": [{"hex": "#eae8e3", "share": 0.9778}],
  "accents": [{"hex": "#6a9f9f", "share": 0.6, "family": "teal/cyan"}, {"hex": "#e87a1e", "share": 0.4, "family": "orange"}],
  "chromatic_share": 0.022
}
```

| Field | Meaning |
|---|---|
| `palette.ground` | Up to 3 neutral (low-chroma) colours, largest first. `share` is the fraction of the whole frame. |
| `palette.accents` | Up to 5 chromatic colours, largest first. `share` is the fraction of the chromatic area; `family` is one of `red/pink`, `orange`, `gold/yellow`, `green`, `teal/cyan`, `blue`, `violet`, `magenta`. Empty when the frame is neutral. |
| `palette.chromatic_share` | The fraction of the frame that is chromatic (0 for an all-grey frame). |

How it is measured: the frame is averaged down to at most 96 px on its long side (96x54 for 16:9) and converted to
OKLab. A pixel is neutral when its OKLCH chroma is below 0.04 (warm paper and greys are 0.005 to 0.03; a muted teal such
as `#6a9f9f` is about 0.05), so very pale tints count as ground, and a strongly tinted dark ground (deep navy, for example) is chromatic: it shows as an accent with a large share. The neutral and the chromatic pixels are each clustered
by a k-means with a fixed seed and 12 fixed iterations (the same frame always gives the same palette); clusters closer
than 0.03 (ground) or 0.05 (accents) in OKLab are one colour, and a cluster under 1% of its group is dropped. `hex` is the
cluster mean in sRGB; anti-aliased edges can add a lighter tint of an accent. `family` comes from the OKLCH hue:
`red/pink` 345 to 40 degrees, `orange` 40 to 75, `gold/yellow` 75 to 115, `green` 115 to 170, `teal/cyan` 170 to 225,
`blue` 225 to 285, `violet` 285 to 315, `magenta` 315 to 345. Shares are rounded to 4 decimals. A still whose capture
does not match the project size has no `palette`.

### Review sheet

`mosio review-sheet P` renders one image, `review-sheet.png`, for looking at the places a film most often breaks: the
seams between scenes. For every pair of adjacent scenes it shows the last clean frame before the seam and the first
clean frame after it, and it adds the first and the last frame of the film. Tiles are in film order, `--columns` per
row (default 4), `--tile-width` px wide (default 480) with the film's aspect ratio.

| Seam | Before (outgoing scene) | After (incoming scene) |
|---|---|---|
| cut | its last frame | frame 0 |
| transition of `N` frames | the first frame of the overlap (`transition.start`) | the first frame after the overlap (`transition.end`) |

Each scene is captured on its own page, so a transition's mixed frames are not on the sheet; the two clean frames on
either side of it are. Native media clips composited over the HTML capture are not on the sheet either.

Each tile has two label lines: its number and roles (`first`, `seam 2 before`, `seam 2 after`, `last`; a frame with
several roles is one tile), then `scene  f<scene frame>  #<film frame>  <film time>s`. The header names the project,
size, fps, length in frames and the number of seams.

- `--phone` also writes `review-sheet-phone.png`, with every tile at the width a phone shows the film
  (`--phone-width`, default 390 px, a phone held upright). The tiles are area-averaged down to that size, so text that
  is too thin or too small to read on a phone looks that way on the sheet. Labels keep their size.
- `--ids` draws a box around each visible `data-mosio-id` element and its ID on a tag at the box's corner (at most 200
  per tile; the manifest lists them all).

The output directory (default `out/review-sheet`, or `-o DIR`) holds the sheet(s), the stills they were made from
(`<scene>-<frame>.png`, as `mosio stills` writes them) and `review-sheet.json`:

| Field | Meaning |
|---|---|
| `format` | `mosio.review-sheet/1` |
| `project` | `name`, `width`, `height`, `fps`, `frames` (film length) |
| `sheet`, `phone_sheet` | `file`, `width`, `height`, `tile_width`, `tile_height`, `columns`, `blake3` of the PNG; `phone_sheet` also has `phone_width` and is `null` without `--phone` |
| `seams[]` | `index` (1-based), `from`, `to`, `kind` (`cut` or the transition kind), `overlap_frames`, `film_frame` and `time_s` where the incoming scene starts, and `before`/`after` as `{ scene, frame, tile }` |
| `tiles[]` | `index`, `scene`, `frame` and `scene_time_s` (scene-local), `film_frame`, `time_s` (film), `roles`, `image`, `rect` (where the frame sits on the sheet, px), `phone_rect` with `--phone`, and `elements` (visible element IDs with their boxes in canvas CSS px) |

The command prints `{ ok, sheet, phone_sheet, manifest, tiles, seams, blake3 }`. The sheet is composed in process (an
area-average resample, a built-in bitmap font and a PNG encoder with fixed settings) and the manifest uses relative
file names, so the same project gives byte-identical files on the same toolchain. At most 128 tiles per sheet
(`E_STILLS_LIMIT`); `E_ARGS` for a tile width outside 96 to 1920, columns outside 1 to 12, or a `--phone-width` outside 160
to 1280. Files are written with the same no-symlink writer as `stills`.

## Revisions

| Command | Purpose |
|---|---|
| `mosio status P` | HEAD, HEAD's tree (`head_tree`), the working-tree token and changed files, without creating a revision. The tree is clean when the token equals `head_tree`. |
| `mosio log P [--take NAME]` | The history of the current take (or of take NAME, read only), oldest first (its tip and the first-parent chain behind it), with the current working-tree token. An entry carries `take`, `prompt` (array) and `model` when the revision was made with them. |
| `mosio commit P [-m MSG] [--base-tree T] [--base-rev R] [--author KIND:ID] [--idempotency-key K] [--prompt TEXT]... [--model ID]` | Snapshot the project as a revision (`mosio.revision/2`: id from the root tree object and the parents; moves the tip of the current take). A retry of the same request (message, author, preconditions) with the same key returns the revision the first attempt made (`replayed: true`) while it is HEAD or in its history; the same key with another request fails with `E_IDEMPOTENCY_CONFLICT`. The newest 1000 keys are kept. `--prompt` (repeatable, at most 20 entries of 2000 characters) records the user requests that led to the revision and `--model` the model that made it; both show in `mosio log` (Experimental). The message, every prompt and the model are checked first: a credential-shaped string is `E_SECRET_IN_TEXT` (write `[REDACTED]`), a bad prompt list `E_PROMPT`, a bad model id `E_MODEL`; nothing is committed. |
| `mosio fsck P [--json] [--quick]` | Check the revision store and the blob store (Experimental). Every blob is re-hashed against its name (`--quick` only checks that blobs exist); every revision record is checked (its id recomputes, its tree objects (`mosio.tree/1`) are intact, its tree token matches its files, its blobs exist, its parents have records); HEAD, every take and tag (`.mosio/refs/`) name revisions that have records and every take's tip has a line in its reflog (`.mosio/logs/`); take records and `id-map.json` are checked; action-cache entries and the stat cache (`.mosio/index.json`) are checked. Takes the project lock, so it never sees a half-written commit. Output is a short report for a terminal, or with `--json` one document `{ok, schema: "mosio.fsck/1", summary: {errors, warnings, info}, findings: [{severity, code, object, message, fix}], totals, stats}`; at most 50 findings are listed per code (`totals` has the full counts). The exit code is 1 when there is an error, 0 otherwise (warnings and info never fail it). Errors: `E_FSCK_BLOB_MISSING`, `E_FSCK_BLOB_CORRUPT`, `E_FSCK_CHUNK_MISSING` and `E_FSCK_CHUNK_CORRUPT` (a chunked blob's chunk is gone or does not hash to its id; `--quick` only looks for presence), `E_FSCK_PACK_CORRUPT` (a pack or its index does not verify; `--quick` checks the index and the pack's length and trailer, a full run every record) and `E_FSCK_PACK_MISSING`, `E_FSCK_REV_UNREADABLE`, `E_FSCK_REV_ID`, `E_FSCK_REV_TREE`, `E_FSCK_TREE`, `E_FSCK_REF`, `E_FSCK_REV_PATH`, `E_FSCK_PARENT_MISSING`, `E_FSCK_HEAD`, `E_FSCK_LOG`, `E_FSCK_MIGRATION`. Warnings: `W_FSCK_ORPHAN_BLOB` and `W_FSCK_ORPHAN_CORRUPT` (nothing refers to the blob; `gc` collects it), `W_FSCK_ORPHAN_CHUNK` (a chunk no stored blob lists) and `W_FSCK_ORPHAN_PACK` (a pack file without an index: an interrupted `gc --pack`), `W_FSCK_DANGLING_REVISION` (a record no take, tag or HEAD reaches: left by an interrupted commit or a dropped take), `W_FSCK_NO_HEAD`, `W_FSCK_TAKE`, `W_FSCK_IDMAP`, `W_FSCK_CACHE_ENTRY` and `W_FSCK_CACHE_BLOB` (a cache entry that will miss), `W_FSCK_INDEX` (delete `.mosio/index.json`). Info: `I_FSCK_STALE_TMP`, `I_FSCK_INDEX_STALE`, `I_FSCK_LEGACY`. |
| `mosio gc P [--dry-run] [--json] [--expire AGE] [--pack] [--prune-revisions [--reflog-expire AGE]]` | Delete blobs that nothing refers to (Experimental). A blob is kept when any revision record names it, directly or through its tree objects (all records, not only the ones a take reaches), when a cache entry in use names it (the entry's blob, its edge frames, and the frames a scene run's manifest lists), or when it is younger than the expiry (`AGE` is `30s`, `15m`, `12h`, `14d` or `0`; default **14d**). A cache entry is in use when the current render of a video (`.mosio/last-render.json`, `.mosio/videos/*/last-render.json`) names its key or it was written less than the expiry ago; other entries are dropped, which lets their blobs go (the next render recomputes them). Leftover `.tmp-*` files of dead writers older than 10 minutes are removed. It takes the project lock that commits take, and a blob reused by a writer has its mtime refreshed, so a blob a writer staged before taking the lock is never collected. It refuses on a damaged store (`E_GC_DAMAGED`: any `fsck` error found without re-hashing) and never sweeps one. `--dry-run` changes nothing and reports exactly what the real run would free: `{ok, schema: "mosio.gc/1", dry_run, expire_secs, reachable: {blobs, bytes}, would_free \| freed: {blobs, bytes}, kept_young, cache_entries, stale_tmp, failed}`. Large tracked files are stored as chunks: a chunk is kept while a stored blob lists it, and an unlisted chunk older than the expiry is freed (report key `chunks`). `--pack` also moves loose objects that are in use, older than the expiry and at most 8 MiB (chunks, chunk manifests, compressed text, small blobs) into pack files of about 64 MiB, so a remote store sees a few large objects instead of one per chunk; reads and `fsck` treat a packed object exactly like a loose one, and a loose copy wins. A pack at least as old as the expiry whose records are less than half in use is rewritten without the dead ones (or removed). The report gains `chunks: {reachable, would_free \| freed, kept_young}` and `packs: {count, bytes, would_rewrite \| rewritten: {packs, records_dropped, freed_bytes}, would_pack \| packed: {objects, packs, bytes}}`; as for blobs, `--dry-run` reports what the real run does. Scratch copies of packed or chunked blobs (`mat/` beside `cas/`) older than 10 minutes are swept with the temp files. Do not run it while a render of the same project is in flight. `--expire 0` removes unreachable blobs of any age and is only safe when nothing else writes. `E_ARGS` for a bad `--expire`. `--prune-revisions` also deletes revision records that no take, tag, HEAD or reflog line younger than `--reflog-expire` (default **90d**) reaches, and that are older than `--expire`, then reflog lines past the expiry (a take's tip keeps its line) and dropped takes' reflogs that are wholly expired; the blobs and tree objects only those records named are then collectable. The result gains `revisions: {kept, pruned \| would_prune}` and `reflog: {dropped \| would_drop}`. Without the flag every record is kept. |
| `mosio diff P [FROM [TO]]` | Semantic diff between two revisions (default: HEAD's parent to the working tree). Scenes are read with an HTML reader, so nesting works: an `element_changed` entry per `data-mosio-id` carries `before` and `after` (the element's own text, then its attributes and style in brackets) and `fields`, the fields that differ (`text`, `attr:NAME`, `style:PROP`, `tag`, `parent`, `order`, `exists`). |
| `mosio rollback P REV [--base-tree T] [--base-rev R]` | Restore a revision's tree as a new revision on top of HEAD (`head` in the result). A dirty tree is snapshotted first. Unchanged units are then cache hits. |
| `mosio take new P NAME [--from REV] [--title T] [--goal G] [--switch]` | Start a take (a named line of work) at a revision, tag or take (default HEAD) (Experimental). It becomes the current take only with `--switch`. `E_REF_NAME` (lower-case letters, digits, `.`, `_`, `-`; at most 64; not 16 hex digits), `E_TAKE_EXISTS`, `E_TAKE_NO_REVISION`. |
| `mosio take list P` | Every take: `{name, state (open, kept), tip, base, base_take, ahead, behind, updated_unix, current, title, goal}`; ahead/behind count revisions against the take it forked from. |
| `mosio take switch P NAME [--snapshot \| --discard]` | Make a take current and its tree the working tree. With uncommitted changes it refuses and lists up to ten (`E_TAKE_DIRTY`, nothing touched); `--snapshot` commits them on the take being left, `--discard` drops them. Every blob is verified before the first file is written (`E_RESTORE_BLOB_MISSING`, `E_RESTORE_BLOB_CORRUPT`). `E_TAKE_NOT_FOUND`. |
| `mosio take compare P A B` | Where two takes (or tags, or revisions) diverged: `{a, b, base: [merge bases], a_only, b_only (revision ids, newest first, at most 100 each, with counts), merge: same \| ff \| merge \| unrelated, diff: <semantic diff of the tips>}`. More than one base means a criss-cross history. Read-only; renders are not made. |
| `mosio take keep P NAME [--into TAKE] [--resolve KEY=CHOICE]...` | Move the take it forked from (or `--into`) up to this take's tip and mark the take `kept`. When that take has not moved it is a fast-forward; when it has moved on (the two diverged) the takes are merged with the rules of `mosio merge`: the result is one revision with both tips as parents (`merged: true`, `parents`, `clean`), or `E_MERGE_CONFLICT` with the conflicts and nothing moved (`--resolve` answers them). A take already contained in the target is only marked kept. If the target is the current take its working tree moves too (refused over uncommitted changes). Other takes are left alone. |
| `mosio merge P TARGET [--dry-run] [--resolve FILE#ID.FIELD=ours\|theirs\|JSON]... [-m MSG] [--base-tree T] [--base-rev R]` | Merge a take, tag or revision into the current take, element by element (Experimental). All or nothing under the project lock; the working tree must be clean (`E_TAKE_DIRTY`; `--dry-run` has no such need). Per file: a change on one side only, or the same change on both, is taken; when both sides changed a file it is merged by what it is. A scene (`.html`) is parsed into the elements that carry `data-mosio-id` and compared element by element: text, each attribute, each style property, parent and position among siblings, existence. Edits to different fields or different elements combine (a move and an edit of the same element combine), identical edits merge, and what a scene has outside its keyed elements (head, styles, scripts, unkeyed markup) is merged by lines. A `.json` file is merged by JSON pointer, arrays of objects by their `id` (its path names such an element `[id=<id>]`; the result is written with the key order and layout `serde_json` gives, 2-space indented when ours was multi-line). Any other text file is merged by lines. Media, fonts, models and other binary or oversized files changed on both sides are a `binary` conflict, never merged. A scene with no ids, an id used twice, or markup a browser would repair is merged by lines and listed in `fallback`; the result must still be well-formed, and the project must still pass `mosio check` (no new errors), or it is a `parse` conflict. Conflict markers are never written. The merge base is the best common ancestor; for several (criss-cross histories) they are merged into a virtual base first, at most 4 levels deep, then `E_MERGE_CONFLICT`. A resolved or clean merge records one revision with `parents: [ours, theirs]` and `merge: {base, resolved, fallback}`; when one side already contains the other it is `up_to_date` or a `fast_forward`. Result: `{ok, merge: clean \| conflict \| up_to_date \| fast_forward, dry_run, take, ours, theirs, base: [revision ids], conflicts: [...], clean: [...], fallback: [files], revision, parents, tree, files}`. With conflicts and no `--dry-run` it fails with `E_MERGE_CONFLICT` (exit 2) and the same `ours`, `theirs`, `base`, `conflicts`, `clean`, `fallback` fields at the top level; `--dry-run` prints the same document with `merge: "conflict"` and exit 0, writes nothing and takes no lock. A **conflict** is `{kind, file, id, field, base, ours, theirs, key, fallback?}`: `kind` is `edit_edit` (both changed the same field), `delete_edit` (one deleted what the other changed), `add_add` (both added different things under one id), `move_edit` (one moved what the other deleted), `binary` or `parse` (the merged result would not be well-formed, or a structure the merge cannot place); `id` is the element's `data-mosio-id`, the JSON path, or `""` for the whole file; `field` is `text`, `order` (siblings), `parent`, `exists`, `element`, `tag`, `attr:NAME`, `style:PROP`, `value` (JSON), `file` or `structure`. `base`, `ours` and `theirs` are the three values (a string for an attribute, style property, text or JSON scalar; `null` when absent; an element summary `{tag, attrs, text, parent}` for `exists` and `element`; `{digest, bytes}` for a whole file; the ids for `order`). `key` is the text to pass to `--resolve`. **Resolutions:** `--resolve FILE#ID.FIELD=ours` or `=theirs` takes that side's value (for `exists` and `element` the whole element); `=<json>` sets a value (a JSON string for text, attributes, style properties and JSON values, `null` to remove an attribute or style property; for `text` with several conflicting hunks only `ours`/`theirs`). A resolution that answers no conflict is `E_MERGE_RESOLVE` and nothing is written. `E_MERGE_UNRELATED` when the two have no common ancestor. |
| `mosio take drop P NAME` | Remove a take's ref; its record and reflog move to `.mosio/takes/dropped/` and `.mosio/logs/dropped/`. The revisions stay until `gc --prune-revisions` and the reflog expiry. `E_TAKE_CURRENT` for the current take. |
| `mosio tag add P NAME [REV]` / `tag list P` / `tag delete P NAME` | Names for approved revisions (Experimental). A tag never moves (`E_TAG_EXISTS`) and keeps its revision from `gc --prune-revisions`. Tag and take names resolve wherever a revision is expected (`rollback`, `show`, `diff`). `E_TAG_NOT_FOUND`. |
| `mosio undo P [--take NAME]` | Move the current take back to where it was before its latest move (a commit, a rollback, a snapshot, a keep) and restore the working tree like `rollback` (uncommitted work is snapshotted first). Repeat to go further back; a move that was undone is not undone again. `E_UNDO_NOTHING` at the start of a take. With `--take` only that take's ref moves. |
| `mosio reflog P [NAME] [-n N]` | The moves of a take, newest first: `{n, old, new, event (commit, snapshot, rollback, undo, merge, take-new, take-keep, migrate), author, at, msg}`, plus `unapplied` (log lines whose ref write never happened). `NAME@{n}` (`main@{2}`, `HEAD@{1}`) names an entry wherever a revision is expected; `E_REFLOG_SELECTOR`. |
| `mosio git export P DIR [--ref NAME]... [--media lfs\|exclude\|inline] [--inline-cap BYTES] [--author-map FILE] [--json]` | Write the project's history as a normal git repository in `DIR` (Experimental; needs `git` on PATH, or `MOSIO_GIT`; the cargo feature `git-bridge`, on by default). Walks the revisions of the selected takes and tags (default all; `--ref` is repeatable and names a take or a tag, `E_GIT_REF_UNKNOWN`) parents first and makes one commit per revision with the same parents, so merges stay merges. Takes become branches, tags become tags, HEAD is the current take, and the working tree is checked out. Commits are deterministic: author and committer are the mapped identity (default `Mosio <mosio@localhost>`; `--author-map` is a JSON object from `kind:id`, or `*`, to `Name <email>`, `E_GIT_AUTHOR_MAP`) at the revision's `created_unix` in UTC, so the same revisions and options give the same commit ids. The message is the revision message plus trailers: `Mosio-Revision: <id>`, and when present `Mosio-Author: kind:id`, `Mosio-Take`, `Mosio-Model`, one `Mosio-Prompt: "<json string>"` per prompt and one `Mosio-Op: <json>` per edit op, `Mosio-Merge`. Media are the files with an image, audio, video or `.glb` extension (png, jpg, gif, webp, avif, mp4, mov, webm, mkv, mp3, wav, ogg, m4a, flac, glb, hdr, exr and the like): `--media lfs` (default) commits git-lfs pointers, writes the objects to `DIR/.git/lfs/objects` (where `git lfs push` looks) and a `.gitattributes` block; `--media exclude` leaves them out, lists them in a `.gitignore` block and in `media.manifest.json` (`mosio.media-manifest/1`: path, BLAKE3 digest, size); `--media inline` commits them as they are but only up to `--inline-cap` bytes each (default 5 MiB; a larger file is `E_GIT_INLINE_CAP`). The generated blocks sit between `# >>> mosio git-bridge` markers, so a project's own `.gitignore` or `.gitattributes` is kept. Exporting again to the same `DIR` writes only revisions it has not exported (`.git/mosio/export.json` maps revision to commit) and never deletes a branch; other `--media`, `--inline-cap` or `--author-map` values on an existing export are `E_GIT_EXPORT_SETTINGS`, and a non-empty directory that is not an export is `E_GIT_EXPORT_DIR`. The repository passes `git fsck`. Lossy: take metadata (title, goal, state) and everything of a prompt beyond its trailer text are not exported, and every file is mode 100644. Result: `{ok, dir, media, revisions, new_commits, branches, tags, head, lfs_objects_written, lfs_bytes_written, lossy}`. Other errors: `E_GIT_MISSING`, `E_GIT_FAILED` (git's own message), `E_GIT_MEDIA`, `E_GIT_EXPORT_REVISION`, `E_GIT_EXPORT_BLOB`, `E_GIT_EXPORT_PATH`, `E_GIT_DISABLED` (a build without the feature). |
| `mosio git import P REPO [--json]` | Read the commits of a git repository into `P` as revisions (Experimental; same requirements). `P` is a project, or an empty or new directory, or the repository's own directory (a `.mosio/` is created there). Every commit reachable from a branch or tag that is not in `.mosio/git-map.json` (`mosio.git-map/1`: git commit id to revision id, git ref to take or tag) becomes a `mosio.revision/2` record with the same tree and parents in the same order, so an exported history comes back with the same revision and tree ids, and the trailers above restore author, model, prompts and ops; a commit without them gets author `human:<git author name>`. A second import adds only the commits made since (one new commit is one new revision). Branches become takes (names are lower-cased and `/` and other characters become `-`; a name nothing valid can be made of is skipped with `W_GIT_REF_SKIPPED`), tags become tags; an existing take moves only forward (`W_GIT_REF_DIVERGED` otherwise) and a tag never moves; when the project has no HEAD it takes the repository's HEAD branch. A git-lfs pointer becomes the real file when its object is in the repository's `.git/lfs/objects` and matches; otherwise the pointer file stays as a placeholder (`W_GIT_LFS_MISSING`). A `media.manifest.json` entry whose BLAKE3 blob is already in the project's store gets the file back, else a `mosio-placeholder/1` file (`W_GIT_MEDIA_EXCLUDED`); `mosio check` reports every such file as `E_MEDIA_PLACEHOLDER`. Generated `.gitignore` and `.gitattributes` blocks and the manifest are removed again. Symlinks, submodules and paths that are not project paths are skipped with `W_GIT_PATH_SKIPPED`. The working tree is not touched. Result: `{ok, repo, commits, new_commits, new_revisions, refs, head, lfs_resolved, placeholders, warnings}`. Errors: `E_GIT_NOT_A_REPO`, `E_GIT_MISSING`, `E_GIT_FAILED`, `E_GIT_MAP`, `E_GIT_BLOB_TOO_LARGE`, `E_GIT_IMPORT_BLOB`, `E_GIT_DISABLED`. |
| `mosio remote add P NAME URL`, `remote list P`, `remote rm P NAME` | The remotes of a project, kept in `.mosio/remotes.json` (Experimental). `URL` is a directory (a bare Mosio store, for example on a NAS or a USB disk), a `file:///abs/path` URL, or an `http://` / `https://` URL of a server that speaks the sync protocol (`mosio remote serve` is one). A URL with a user name or password in it is `E_REMOTE_URL`; the token goes in `MOSIO_REMOTE_TOKEN` or the credentials file (below). `E_REMOTE_NAME`, `E_REMOTE_EXISTS`, `E_REMOTE_UNKNOWN`. `rm` also removes the remote-tracking refs. |
| `mosio remote serve STORE [--listen ADDR] [--token T]` | The reference server of the sync protocol over a bare store (created when `STORE` is an empty directory), on plain HTTP (default `127.0.0.1:7878`; `:0` picks a free port; put a TLS proxy in front for the internet). Prints one JSON line `{ok, listening, store, auth}` when it is up and then serves until it is stopped. With a token (`--token`, else `MOSIO_REMOTE_TOKEN`) every request needs `Authorization: Bearer <token>`; listening on a non-loopback address without a token is `E_REMOTE_AUTH`. Without a token the server answers only Host `127.0.0.1`, `localhost` or `[::1]` with its port (`421`, so a web page cannot reach it by DNS rebinding; behind a proxy, give a token), and a request from a web page (it carries `Origin` or `Sec-Fetch-*`) is refused with `403`, token or not. The server re-hashes every object it receives (`E_SYNC_HASH`), accepts a revision only when its parents and everything its tree names are present (`E_SYNC_MISSING`), and moves a ref only by compare-and-swap and only forward unless the request says `force`. Endpoints, all below `/v1/`: `GET refs` (`{refs, tags}`), `GET limits` (`{protocol, max_blob, stream_min, max_object, max_json, batch, features}`: a client refuses a file over the server's `max_blob` before uploading it; a server without this path answers 404 and the client keeps its defaults), `POST negotiate`, `POST missing`, `POST stat`, `PUT/GET objects/{rev\|blob\|manifest\|chunk}/{id}`, `POST refs` (`kind: "tag"` for a tag), `POST check`, and for big files `GET/PUT uploads/{id}`. An unchunked file of 8 MiB or more is never one request in memory: `GET objects/blob/{id}` streams it (and answers `Range: bytes=N-` with `206` and `Content-Range`, so a download resumes), and `PUT uploads/{id}` takes it with `Content-Range: bytes START-END/TOTAL`, appending to a partial copy (`objects/partial/<id>.part` in the store) at `START`, which must be what `GET uploads/{id}` (`{offset}`) says the server holds (`E_SYNC_OFFSET` otherwise; `START` 0 starts over); when the copy reaches `TOTAL` bytes it is hashed and published only if it is the file (`E_SYNC_HASH`, and the copy is deleted). A single unchunked file may be at most `MOSIO_SYNC_MAX_BLOB` bytes (default 8 GiB, `E_SYNC_LIMIT`). The client asks a busy server (`429` or `503`) again after its `Retry-After` (seconds, capped at 60; else 1, 2, 4 ... s), at most 5 times; it sends the token only to the remote's own host (a redirect to another host, such as a signed object-store URL, is followed without it); and a `403` that carries its own code (a hosted service's role or quota rule, for example `E_HUB_FORBIDDEN`) keeps it, while a bare `401`/`403` is `E_REMOTE_AUTH`. The tag rules are the same for a bare store: a tag is created once and moves only when the request says `force` (`E_SYNC_TAG_EXISTS`, `details: {ref, current, reason}` with `reason` `exists`, `moved`, `take-exists` or `tag-exists`), a tag never shares its name with a take, and every move is a line in `logs/refs/tags/<name>.jsonl`. |
| `mosio remote serve ROOT --hub [--listen ADDR]` | Many projects behind one server (phase 0 of the Hub): each project is a bare store in `ROOT/projects/{owner}/{project}`, reached at `http://ADDR/sync/{owner}/{project}` (the URL to give `remote add` and `clone`), with the same protocol and rules as above. Access is `ROOT/access.json`, re-read when it changes: a list of tokens (only their blake3 hashes), each with a user and grants (`owner/project`, `owner/*` or `*` to `read`, `write` or `admin`), plus optional `quota_bytes` per owner (`*` for the rest) and `rate_per_minute` per token. A missing or unknown token is `E_REMOTE_AUTH` (401); a project the token cannot read, existing or not, is `E_HUB_NOT_FOUND` (404, so private names do not leak); reads need `read`, uploads and ref moves `write`, a forced move `admin`, short of that `E_HUB_FORBIDDEN` (403); an upload past the owner's quota is `E_HUB_QUOTA` (402, `details: {owner, used, limit, needed}`); more requests than the rate is `E_HUB_RATE` (429, `Retry-After`). A project is created by the first request of a token that may write to it. The reflog of a ref moved through the Hub names the token's user (`push by hub:<user>`). Plain HTTP: put a TLS proxy in front. A malformed `access.json` is `E_HUB_CONFIG` at start. **Render API** (same tokens): `POST /api/v1/projects/{owner}/{project}/renders` `{revision, priority: preview\|final}` (write; the revision must be on the Hub, else `E_RENDER_REVISION`; at most 20 open per owner, `E_RENDER_LIMIT`) answers `202 {job}`; `GET /api/v1/renders/{id}` (read) gives `state` (`queued`, `running`, `done`, `failed` with `error_code`), `segments_total`, `segments_cached`, `frames`, `bytes`, `sha256`, `video_url` and `share_url`; `GET /api/v1/renders?limit=&cursor=` (any valid token, read-only ones too) lists the renders of every project the token can read (a Cloud bearer: its workspace's), newest first, as `{items, next_cursor}`: each item is the job of `GET /api/v1/renders/{id}` plus `comment_count`; `limit` is 1 to 100 (default 20), `cursor` the previous page's `next_cursor` (`null` on the last page), anything else `E_SYNC_PROTOCOL` (400); expired renders are not listed; `GET /api/v1/renders/{id}/video` (read) is the MP4 (`E_RENDER_STATE` before it is done); `GET /v/{share}.mp4` serves it to anyone with the unguessable link. Previews run before finals. A job renders the revision with the split pipeline (plan, the parts the Hub-wide segment cache under `ROOT/render-cache` does not hold, assemble), so the video is byte-identical to `mosio render` of the same tree; `MOSIO_HUB_RENDER_WORKERS` (default 1) sets how many jobs run at once. `MOSIO_HUB_RENDER_EXECUTOR` hands each job to another executor instead of rendering here, for example a split render service. Retention: every hour the Hub forgets finished renders (their video and share link) and removes `ci-*` takes with no push for `MOSIO_HUB_RENDER_TTL_DAYS` days (default 14, `0` keeps everything); a removed take is an `expire` line in its reflog and its revisions stay in the store. A done job also has a `review_url` (`/review/{share}`, below). Jobs live in `ROOT/renders/{id}/` (a queued job survives a restart). **Review links** (no account; the unguessable share id of a done render is the capability): `GET /review/{share}` is one self-contained page (no external script, font or image; a strict Content-Security-Policy) with the video, a frame-accurate time display (the job's fps), a comment form that pins the comment to the current frame, and the list of comments (a click jumps to the frame). `GET /r/{share}/comments` lists them and `POST /r/{share}/comments {name, text, frame}` adds one (`201`): name 1 to 60 characters, text 1 to 2000, frame inside the video, else `E_HUB_INVALID` (400); text or a name that looks like a credential is `E_SECRET_IN_TEXT` (422); at most 10 comments per minute per address and 60 per hour per share (`E_HUB_RATE`, 429, `Retry-After`; `MOSIO_HUB_REVIEW_IP_PER_MINUTE` and `MOSIO_HUB_REVIEW_SHARE_PER_HOUR` change them; behind a reverse proxy the address is the proxy's) and 300 per render (`E_HUB_QUOTA`, 402). Comments are appended to `ROOT/renders/{id}/comments.jsonl` and fsynced. The owner reads them with `GET /api/v1/renders/{id}/comments` (read) or imports them with `mosio notes pull-review`. `/v/{share}.mp4` and the video endpoint answer `Range`, so the page can seek. The renders run project code on the Hub's machine as the Hub's user, with the Chromium sandbox on: serve only projects you trust, or use the hosted Hub, whose renders run on isolated Cloud Run workers. |
| `mosio remote hub-token ROOT --user U --grant OWNER/PROJECT=ROLE...` | A new random token (`mhub_` + 64 hex) for user `U` with the given grants (repeatable; `ROLE` read, write or admin): its hash is added to `ROOT/access.json` (written atomically, mode 600) and the token is printed once, in `token`. It is never stored. Revoke a token by removing its entry; the server notices the change on the next request. `E_HUB_CONFIG` for a bad name, pattern or role. |
| `mosio push P [REMOTE] [TAKE] [--force] [--jobs N] [--no-tags] [--json]` | Send a take (default: the current one) and the project's tags to a remote (default: `origin`, or the only one) (Experimental). It asks the remote which revisions, tree objects, files and chunks it lacks and sends only those: files that are 8 MiB or more and not chunked first (as a stream), then trees and small files, the chunk lists and the chunks of large files, then the revision records (parents first), and last moves the remote take by compare-and-swap and creates the tags. The objects go up on a bounded pool of threads (`--jobs N`, 1 to 16, else `MOSIO_SYNC_JOBS`, default 4); the revision records, the take and the tags are sequential and come only after every object is on the remote, so the compare-and-swap and the race rules of the take are exactly those of a single worker. Every object is re-hashed by the remote; a revision on a remote is always complete, and an interrupted push is run again and skips what arrived. A remote take that is not an ancestor of the one pushed is never overwritten: `E_SYNC_DIVERGED` with `details: {ref, current, reason}` (`reason` is `not-fast-forward` or `moved`, when another client updated it first; the revisions already sent stay on the remote, so nothing is lost). `--force` overwrites it anyway; every move of a remote take, forced or not, is a line in the remote's reflog, forced ones marked `push-force`. Tags: every local tag the remote lacks is created there (with the revisions it names, even when the take does not reach them); a tag the remote has at another revision is never moved: the whole push is refused before anything is sent with `E_SYNC_TAG_EXISTS` (`details: {ref, current, reason, tags: [{name, local, remote, reason}]}`), and so is a tag named like a remote take (or a take named like a remote tag, `reason` `take-exists` / `tag-exists`, also with `--force`). `--force` moves such a tag, written to the remote's reflog for it (`logs/refs/tags/NAME.jsonl`) as `push-force`; a tag created by a push is a `push` line. `--no-tags` sends the take only. A tag that changed on the remote after the push read it is `E_SYNC_TAG_EXISTS` with `reason` `moved` (the take has already moved by then). Files: an unchunked file of 8 MiB or more (a chunked file is already pieces of at most 4 MiB) is streamed, never held whole in memory, and an interrupted upload resumes from the bytes the remote already holds (the remote keeps a partial copy and publishes it only when the whole hashes to the file's id, `E_SYNC_HASH` otherwise); `MOSIO_SYNC_MAX_BLOB` (default 8 GiB; a number with an optional `K`, `M`, `G` or `T`) is the largest such file (`E_SYNC_LIMIT`, before anything is sent; it was a fixed 288 MiB). Updates `refs/remotes/NAME/TAKE`. Result: `{ok, remote, ref, old, new, forced, up_to_date, jobs, revisions: {sent}, objects: {total, sent, skipped, streamed}, chunks: {total, sent, skipped}, bytes: {sent, resumed}, tags: {total, sent, skipped, forced: [name]}}` (`objects` are tree objects, files and chunk lists, `streamed` the files that went up as a stream; `bytes.resumed` is what a resumed upload did not have to send again; a second push sends only the chunks that changed). Needs a project in the `mosio.revision/2` format (`E_SYNC_FORMAT`). Test hooks for the acceptance suite: `MOSIO_SYNC_DIE_AFTER=N` exits after N uploads (exact with `--jobs 1`), `MOSIO_SYNC_TAMPER=1` corrupts one upload, `MOSIO_SYNC_HOLD_MS=N` waits before the ref update, `MOSIO_SYNC_STREAM_DELAY_MS=N` pauses after every MiB of a streamed upload. |
| `mosio fetch P [REMOTE] [--no-tags] [--json]` | Download what the remote has that the project lacks (Experimental): its revisions, trees, files and chunks (every object verified; a chunked file is checked as a whole before its chunk list is stored), and record its takes as `refs/remotes/NAME/TAKE`. The remote's tags come in as tags of the project (`--no-tags` leaves them): a tag this project does not have is created; one it has at the same revision is left; one it has at another revision, or a tag named like one of its takes, is kept as it is and listed under `tags.conflicts` (a tag is never overwritten; `mosio tag delete` it first to take the remote's). A big unchunked file streams into a partial copy that an interrupted fetch resumes from (a byte range request), and is kept only when the whole hashes to its id (`E_SYNC_HASH`, the partial copy is deleted); a file over `MOSIO_SYNC_MAX_BLOB` is `E_SYNC_LIMIT`. No take of yours moves and the working tree is not touched. Result: `{ok, remote, refs: [{name, old, new, updated}], up_to_date, revisions: {fetched}, objects: {fetched}, chunks: {fetched}, bytes: {received, resumed}, lazy_files, tags: {total, created: [name], unchanged, conflicts: [{name, local, remote, reason}]}}`. In a partial clone (`clone --lazy-media`) the large files stay on the remote. |
| `mosio pull P --cloud [--json]` | Bring the edits made in Studio back: downloads the current files of the Mosio Cloud video this project was shared to (`render --share`/`--cloud`, `.mosio/cloud.json`; `GET /v1/cli/projects/{id}`). The local files are recorded as a revision first (`before pull from Mosio Cloud`; `mosio undo` goes back), then the tracked files become the cloud's (files the cloud no longer has are removed; `review/`, `.mosio/` and `out/` are left alone), the workspace media the video uses are downloaded to their paths, the result is a revision, and the link remembers the cloud version so the next `--share` goes through. A project that was never shared is `E_PULL_NO_LINK`. Result: `{ok, project_id, version, written, removed, media, before, revision, changed, studio_url}`. |
| `mosio pull P [REMOTE] [TAKE] [--no-tags] [--json]` | `fetch` (tags included), then move a take (default: the current one) forward to the remote's tip and update the working tree when it is the current take (Experimental). Fast-forward only: a take that has diverged is `E_SYNC_DIVERGED` and nothing moves (merging diverged takes is not available yet; keep your work on another take and combine by hand), a dirty working tree is `E_TAKE_DIRTY`, and a take the remote does not have is `E_SYNC_NO_REF`. Result: `{ok, remote, take, action: created\|fast-forward\|up-to-date, from, to, fetched}`. |
| `mosio clone URL DIR [--lazy-media] [--json]` | Copy a remote into a new project directory (it must not exist or be empty, `E_CLONE_TARGET`): `origin` is set to `URL`, the take `main` (else the first) is checked out, the other takes are `refs/remotes/origin/*` (Experimental). With `--lazy-media` the large files (non-text files of 4 MiB or more, stored as chunks) are left on the remote: the clone has revisions, trees and every other file, and `.mosio/lazy.json` lists the files it has not downloaded. Those files count as present for `status`, `commit` and `push` (a commit that does not touch them keeps them), and are downloaded when something reads them: `render`, `plan`, `preview`, `stills`, `inspect`, `review-sheet` and `check` fetch them all into the working tree first; `rollback`, `undo`, `take switch`, `pull` and `--revision` previews fetch the ones they need (`pull` keeps new large files lazy). `fsck` reports them as `I_FSCK_BLOB_LAZY` (info). The remote's tags are created in the clone. Result: `{ok, url, dir, take, tip, lazy, lazy_files, fetched}`. |
| `mosio fsck P --remote REMOTE [--quick] [--json]` | Check a remote instead of the project (Experimental). `REMOTE` is a name from `remote list`, a URL or a path. Walks the remote from its takes and tags: every revision record (its id recomputes), tree object, file and chunk must be there and, unless `--quick`, hash to its name (the remote re-hashes; over HTTP the server does it). Same document as `fsck` (`schema: mosio.fsck/1`, `findings`, `totals`) with `remote: {name, url}` and `stats: {refs, tags, revisions, trees, files, chunks}`; exit code 1 when there is an error. Codes: `E_FSCK_REMOTE_REV`, `E_FSCK_REMOTE_TREE`, `E_FSCK_REMOTE_BLOB_MISSING`, `E_FSCK_REMOTE_BLOB_CORRUPT`, `E_FSCK_REMOTE_CHUNK_MISSING`, `E_FSCK_REMOTE_CHUNK_CORRUPT`. |
| `mosio edit P text ID TEXT` | Replace the text of an element by semantic ID. An element with inline children (`<h1>Make <span class="hl">videos</span> faster</h1>`) keeps them: TEXT is accepted when each child's text is unchanged and occurs once, in order; otherwise pass `--runs '["Bikin ","video"," lebih cepat"]'` (one string per run, instead of TEXT). Text is escaped. Child tags, attributes and IDs are never changed. `E_EDIT_TEXT`, `E_EDIT_TEXT_STRUCTURE` (inline children only: span, b, i, em, strong, mark, u, s, small, sub, sup, code, a and the like; block, nested or void children are refused). |
| `mosio text-runs P ID` | The element's text runs (`has_children`, `editable`, and per run its kind, text and, for a child, tag, ID and class). Read-only; what Studio uses to edit a title in place with the highlight kept. |
| `mosio edit P style ID PROP VALUE` | Set an inline style property. |
| `mosio edit P asset ASSET FILE` | Replace a declared asset's bytes with another file. |
| `mosio edit P transform3d SCENE ID position\|rotation\|scale X,Y,Z` | Pin a local transform of a `mosio-three` object in the scene's `data-mosio3d-overrides` block (metres, XYZ Euler degrees, or scale factors). `reset` instead of the values removes the pin. |
| `mosio edit P scene-move SCENE --index N` | Put an HTML scene at zero-based position N of the scene order (its entry transition travels with it; later scenes ripple) and record a revision. `--base-tree` or `--base-rev` is **required** (`E_BASE_REQUIRED`): an index only means something against the timeline you read. `E_UNKNOWN_SCENE`, `E_SCENE_INDEX`, `E_REVISION_CONFLICT`. See [Scene order and duration](PROJECT-FORMAT.md#scene-order-and-duration). |
| `mosio edit P time-point SCENE LABEL VALUE` | Override a named time point (`__mosio.at(LABEL, …)` in the scene) in `timing.json` and record a revision (base required, as above). `VALUE` is seconds (`1.25`, `1.25s`), frames (`38f`) or `reset`. The scene code is not changed. `E_TIME_RANGE` outside `0..=frames/fps` (the message names the range), `E_TIME_LABEL`, `E_UNKNOWN_SCENE`, `E_REVISION_CONFLICT`. See named time points in [PROJECT-FORMAT.md](PROJECT-FORMAT.md). |
| `mosio scene times P [--scene ID]` | Load each scene to frame 0 in Chromium and list the time points its runtime declared: `label`, `default`, effective `value`, `overridden`, plus `unknown` overrides and the warnings `W_TIME_LABEL_UNKNOWN`, `W_TIME_FAR`, `W_TIME_REORDER`, `W_TIME_LATE` (first declared in seek code). Uses cached render artifacts only: a scene whose render has no frames yet is `"complete": false` with a `reason`. `E_TREE_CHANGED` if the project changed while loading. |
| `mosio edit P scene-retime SCENE --duration D` | Set an HTML scene's length and record a revision (base required, as above). `D` is frames (`90`, `90f`) or seconds (`3s`, `1.5s`, `3/2s`), rounded to whole frames at the project rate as `floor(s * num / den + 1/2)`. A result the format refuses (`E_TRANSITION_FRAMES`, `E_SCENE_FRAMES`) is not written. Seconds are digits with at most one `.` or `/`, no sign or spaces; at most 1,000,000 frames; anything else is `E_DURATION`. Only errors the edit introduces refuse it (compared by code and message), so a project with an unrelated existing problem can still be edited. A failed commit puts `mosio.json` back and leaves no pending note for the next revision. |
| `mosio edit P write-file REL [--message M]` | Replace one source file with the content on stdin (at most 1 MiB, UTF-8) and record a revision, in one transaction under the project lock. `--base-tree` or `--base-rev` is **required** (`E_BASE_REQUIRED`). REL is below `scenes/`, `shared/` or `assets/` with the extension `.html`, `.css`, `.js` or `.mjs`, or an existing `recipe.lock.json` (which must stay a `mosio.recipe-lock/1` document). Hidden names and names the revision store ignores (`node_modules` at any depth) are refused, and so is any symlink on the path (`E_PATH`). `E_TOO_LARGE`, `E_ENCODING`, `E_PARAMS`, `E_REVISION_CONFLICT`. |

`edit`, `commit`, `rollback` and `render` accept `--base-tree TOKEN` (the working-tree token from `status` or `log`),
`--base-rev ID` (`none` for no revision yet; an id from before the revision-record migration still works) and
`--author KIND:ID` (`agent`, `human` or `system`, recorded in the revision; `edit` records it with its op). The check runs under the project lock. A mismatch fails with
`E_REVISION_CONFLICT`. Values that start with `-` are accepted (`--` also works).

## Review notes

`mosio notes add|list|show|reply|resolve` keep review notes (`mosio.notes/1`) in `review/notes.json` and
`review/captures/` of the project; every edit is a revision. See [`REVIEW-NOTES.md`](REVIEW-NOTES.md).

| Command | Purpose |
|---|---|
| `mosio notes add P (--frame N \| --time S) [--end-frame N \| --end-time S] [--shape JSON \| --point X,Y \| --box X,Y,W,H \| --arrow X1,Y1,X2,Y2] --text T [--wait-capture \| --defer-capture \| --no-capture]` | Add a note on a frame or time range with a region in composition pixels. Captures the frame with the region drawn on it and resolves the element under it, waiting for it by default; `--defer-capture` returns `capture: "pending"` and `mosio notes capture P ID` takes it later. `--element ID --element-rect X,Y,W,H` and `--capture-file PNG` (up to 1 MB) supply the element and the capture image yourself, so no browser is started. |
| `mosio notes list P [--status open\|resolved\|wont-fix\|all] [--full]` | Notes, open first, with counts. |
| `mosio notes show P ID` | One note with its capture file, the element's source line now and whether the video changed since. |
| `mosio notes reply P ID --text T` | Answer a note. |
| `mosio notes resolve P ID --revision REV [--status resolved\|wont-fix] [--text T]` | Close a note; `--revision` is required and must exist. |
| `mosio notes pull-review P --hub URL --render ID` | Add the comments left on a Hub review link (`/review/{share}` of render `ID`, see `remote serve --hub`) as notes: one human note per comment, authored by the commenter's name, on the comment's frame, at the rendered revision (which the project must have: `E_RENDER_REVISION`, pull first), all in one revision. The token (read on the project) is `MOSIO_REMOTE_TOKEN` or the credentials file, as for `push`. Idempotent: the comment id is kept on the note (`review.comment`), so a repeat adds nothing and records no revision; a comment that cannot be a note (a frame past the video, text with a credential, the 500-note limit) is listed in `skipped`. Prints `added`, `skipped`, `already_imported` and `commit`. |

`add`, `reply`, `resolve` and `pull-review` accept `--base-tree`, `--base-rev` and `--author KIND:ID` like `commit`. Codes:
`E_NOTE_TIME`, `E_NOTE_SHAPE`, `E_NOTE_TEXT`, `E_NOTE_CAPTURE`, `E_NOTE_NOT_FOUND`, `E_NOTE_REVISION`, `E_NOTE_CLOSED`,
`E_NOTE_STATUS`, `E_NOTES_DIRTY`, `E_NOTES_NO_REVISION`, `E_NOTES_FORMAT`, `E_NOTES_SCHEMA`, `E_NOTES_LIMIT`, `E_REVISION_CONFLICT`.

## Studio focus

| Command | Purpose |
|---|---|
| `mosio focus P [--json] [--stale-after S]` | What the person is looking at in Studio (`mosio.focus/1`, read from `P/.mosio/focus.json`): the selection (`mosio.selection/1`), the playhead frame and time, the active scene and the open review note, with `age_s`. `status` is `fresh`, `no_selection`, `stale` (older than `S`, default 1800) or `not_open` (no focus file, or the Studio host that wrote it has exited). Without `--json` it prints a short summary instead of the JSON document. Code: `E_FOCUS_INVALID`. See [`agent/CLI-AGENTS.md`](agent/CLI-AGENTS.md). |
| `mosio agent status P [--json] [--stale-after S]` | Whether an agent CLI is connected to the project through `mosio mcp` (`mosio.agent/1`, read from `P/.mosio/agents/*.json`): `connected`, `count`, the most recently seen `client`, `last_seen`, `last_tool`, and every `agents[]` entry with `age_s`. An agent not seen for more than `S` seconds (default 30) is not connected. Without `--json` it prints a short summary. See [`agent/CLI-AGENTS.md`](agent/CLI-AGENTS.md). |

## Oracle

| Command | Purpose |
|---|---|
| `mosio oracle hash INPUT [--raw WxH] [-o FILE]` | Hash every frame of a media file (decoded to RGBA), or of a raw RGBA stream (`--raw WxH`, `-` for stdin). |
| `mosio oracle compare A B` | Compare two hash manifests. Exit code 1 on any difference. |
| `mosio oracle probe INPUT --fps N [--frames N]` | Check container timing: frame count, monotonic timestamps on the fps grid, audio/video duration. |

## 3D

| Command | Purpose |
|---|---|
| `mosio inspect3d P [--scene S] [--frames LIST] [--pick X,Y]... [--all] [--render ID] [--dispose] [--direct]` | Inspect a `mosio-three` scene at frames (hierarchy, transforms, camera, materials, lights, clips, picks). `--pick` raycasts at canvas CSS pixels and is repeatable. `--all` includes objects without a semantic ID. `--render ID` inspects a Blender render's cached snapshot instead. `--dispose` reports leaked GPU resources. `--direct` seeks in the given order without replay or capture. |
| `mosio renders P [--render ID] [--frames LIST] [--quality final\|proxy] [--status] [--timeout-s N] [--retries N] [--threads N]` | Render the external render sources (Blender): all, one, or selected frames. `--status` only reports hit, partial or miss. Default timeout is each source's `timeout_s`, else 3600. |
| `mosio assets3d P [--asset PATH] [--prefix P]` | Static analysis of glTF/GLB assets: dependencies, identity hash, hierarchy, semantic IDs, bounds, clips, diagnostics. |

## Native media

| Command | Purpose |
|---|---|
| `mosio media probe FILE [--index]` | Typed metadata: streams, time bases, frame count, VFR, GOP, rotation, colour, alpha, audio layout. `--index` adds the frame index. |
| `mosio media still FILE (--time T \| --frame N) [--width W] -o OUT` | One source frame as PNG or JPEG. The decoded timestamp is verified. |
| `mosio media filmstrip FILE [--count N] [--height H] -o OUT` | Evenly spaced thumbnails in one image (defaults 10, 90). |
| `mosio media waveform FILE [--samples-per-pixel N] [-o FILE]` | Waveform peaks as audiowaveform v2 JSON (default 480). |
| `mosio media silences FILE [--threshold-db -35] [--min-ms 350] [--pad-ms 80] [-o FILE]` | Silent spans of the audio and the speech between them as `mosio.silences/1` JSON, measured from the decoded PCM (the decode `waveform` and `beats` use, mixed to mono, RMS over 10 ms frames). `silences` and `speech` hold `{start_s, end_s, dur_s, rms_db}`; `summary` has the counts, totals, speech ratio, longest pause, leading and trailing silence and the noise floor. A frame is silent below `--threshold-db`; loud blips under 50 ms inside a silence do not split it; a silence is kept when it lasts at least `--min-ms`, then shrunk by `--pad-ms` on each side that touches speech (not at the file ends), so a cut keeps a breath of room tone and short pauses inside a word never split it. `--pad-ms` must be under half of `--min-ms`. Deterministic. Errors: `E_MEDIA_NO_AUDIO` (no audio stream), `E_SILENCE_ARGS` (a value out of range), and the `E_MEDIA_*` codes of a missing or undecodable file. |
| `mosio media transcribe FILE [--model turbo-q8] [--language auto] [--threads N] [--no-align] [--json] [-o FILE] [--srt FILE] [--vtt FILE]` | Speech to text with a local Whisper model (whisper.cpp, CPU, no network). Prints one line of text per segment, or with `--json` the `mosio.transcript/1` document: `language`, `model`, `duration_s`, `segments` `{start_s, end_s, text}` and `words` `{start_s, end_s, text, timing}`, plus `alignment` (`"ctc"` or `"whisper"`), `alignment_detail` `{model, aligned_words, total_words, note}` and `timing` (`segments`, `words`, `note`). Without an aligner, word times are Whisper token times (`timing: "approx"`), typically about half a second off, so cut at measured silences, not at word times. With the optional aligner installed (`mosio models pull align-id`, Indonesian), a CTC forced aligner places every word on the audio with about 20 ms steps (`timing: "ctc"`, `alignment: "ctc"`), the segment times snap to their first and last word, and `--srt`, `--vtt` and the filler flags use the aligned times; a word with no letters the aligner knows (a digit string, a symbol) keeps its Whisper time and `"approx"`. When the aligner cannot run (language without an aligner, model or ONNX Runtime library not installed, `--no-align`, a helper failure), the document says `"alignment": "whisper"` with the reason in `alignment_detail.note`, and the text output ends with a `note:` line; transcribing still works. The audio is aligned one Whisper segment at a time (about 1 s extra per 8 s of speech on 8 cores), in a separate helper process (`mosio __ctc`) so a model crash never ends the command. For Indonesian (`--language id`, or auto-detected `id`) words get a text-only `filler` flag: `"yes"` for hesitations (`eee`, `emm`, `hmm`, `eh`, `anu`), `"maybe"` for words that are fillers only in some uses (`jadi`, `kayak`, `gitu`, `nah`, `terus`, `apa namanya`); no acoustic detection. Decoding runs without context carry-over. `-o`, `--srt` and `--vtt` also write the JSON or captions to a file. **A model must be installed first with `mosio models pull`; this command never downloads one.** Errors: `E_MODEL_MISSING` (its message names the exact pull command and size), `E_MODEL_UNKNOWN`, `E_TRANSCRIBE_ARGS`, `E_TRANSCRIBE_UNAVAILABLE` (a build without the `transcribe` cargo feature), `E_MEDIA_NO_AUDIO`. `mosio media capabilities` reports `transcribe.supported` only when the engine is compiled in and the default model is installed, and `transcribe.word_timing` as `ctc` when an aligner model is installed. |
| `mosio media tighten WORDS (--fps N \| --project P) [--src PATH] [--max-pause 0.45] [--pad 0.08] [--keep-fillers] [--keep-repeats] [--drop-index I,J] [--from S] [--to S] [--max-s S] [--words-out FILE] [-o FILE]` | Cut plan for someone talking to camera, from word timings (`mosio.transcript/1`, a `{"words": [...]}` list, or a Deepgram response) as `mosio.tighten/1` JSON. It drops hesitation fillers (`uh`, `um`, `eee`, `anu`, or words flagged `filler: "yes"`), the first of a word said twice in a row and of a two-word phrase said twice, and the words named by `--drop-index`. It also cuts pauses longer than `--max-pause`. Each run of kept words becomes a clip that starts on a whole project frame of the source (`source_in` an exact rational) and lasts whole frames. Clips are laid end to end, and each cut edge is padded by `--pad` but never past the middle of the gap to the next word. `clips[]` hold only project clip fields (`id`, `start`, `frames`, `source_in`, `src` with `--src`) and can be placed on a video track as they are (add `fit`, `crop`, `transform`); `segments[]`, in the same order, give each clip's first and last word index, source end and the margin between each edge and its nearest word. `words[]` are the kept words retimed onto the edit, with the punctuation a dropped filler left behind tidied ("I, uh, think" becomes "I think"); `--words-out` writes them for a `word-highlight` caption track. `dropped[]` gives each removed word and the reason. `joins[]` gives each cut's frame and `listen: true` where an edge is under 40 ms from a word. Deterministic. Errors: `E_TIGHTEN_WORDS`, `E_TIGHTEN_ARGS`, `E_TIGHTEN_EMPTY`. |
| `mosio media beats FILE [--project P \| --fps N] [--beats-per-bar N] [--write-markers [--base-tree T] [--base-rev R]] [-o FILE]` | Music beats as `mosio.beats/1` JSON: tempo, beat times, a downbeat guess and onset strengths, with project frames when `--project` or `--fps` is given. Audio without a pulse (silence, tones, hum, noise) gives no tempo and no beats. `--write-markers` writes beat markers to the project's `extensions."mosio.markers"` and records a revision. See [media/BEATS.md](media/BEATS.md). |
| `mosio media proxy FILE [--height H] -o OUT` | Low-resolution editing proxy with the same frame timestamps (default 540). |
| `mosio media bench FILE [--seeks N] [--seed N] [--width W]` | Decode benchmark: first frame, sequential throughput, random-seek p50/p95, CPU and memory. |
| `mosio media verify FILE` | Strict integrity check by full decode. Concealed corruption becomes `E_MEDIA_CORRUPT`. |
| `mosio media captions FILE` | Parse SRT or VTT into cues. |
| `mosio media import P FILE [--as PATH] [--max-gib N]` | Copy a media file into the project's assets and declare it. The directory of `FILE` is resolved once, so directory links on the way are followed (system links like `/home` → `/var/home`, but also links planted by others: the CLI trusts the directories its operator types; untrusted callers must go through the SDK import resolver). `FILE` itself must be a regular file, not a symlink (`E_PATH`), at most `--max-gib` (default 8, `E_MEDIA_TOO_LARGE`), and must fit on the project's disk (`E_DISK_FULL`). Linux with `/proc` only. Formats are detected from content, not the extension. The copy is what gets probed and fully decoded. Replacing an existing asset reports `W_ASSET_REPLACED`. |
| `mosio media clips P` | List clips with their resolved source ranges, and `scenes[]`: the HTML scene program with each scene's `id`, `index`, derived `start`, `frames`, `end`, `transition_in`, `transition_out`, `min_frames`, `movable` and `retimable` (what a timeline needs to let scene blocks be dragged; the edits are `edit scene-move` and `edit scene-retime`). |
| `mosio media track P CLIP --box x,y,w,h [--anchor 0.5,0.42] [--scale S] [--smooth 0.4] [--every 6] [--apply]` | Follow a subject through a clip and plan the `transform_keys` that keep it in frame: reframing landscape footage to 9:16 on a speaker who moves, a product that drifts. `--box` is the subject on the clip's first frame in source pixels (pick it from `mosio media still FILE --time SOURCE_IN`). The clip is decoded once at 320 px wide in grey; each frame the box is found again by normalised cross-correlation near its last position, with the template adapting slowly. A match under 0.35 holds the last position and is counted in `lost_frames` (`W_TRACK_LOST`). The path is Gaussian-smoothed (`--smooth` seconds). A key every `--every` clip frames puts the box centre at `--anchor` (fractions of the canvas), clamped so the picture always covers the canvas; `W_TRACK_NO_ROOM` when the picture cannot move at this scale (use `fit: cover` or `--scale` above 1). Prints `mosio.track/1` (`keys`, `summary`); `--apply` writes the keys as one revision. Errors: `E_TRACK_ARGS`, `E_TRACK_DECODE`, `E_UNKNOWN_CLIP`. |
| `mosio media frame P --frame N [--direct] -o OUT` | One exact composited frame of a hybrid project. A scene with no cached run is rendered from frame 0 to its end first (cached for the next frame and the render; a line on stderr says so). With `--direct` or the scene's `"seek": "direct"` only the scene frames this frame shows are rendered, seeked straight to and not cached; the result then says `"exact": false` and lists them in `scene_frames_seeked`. |
| `mosio media mix P -o OUT.wav` | Mix the project's audio only, and report placement, crossfades and the PCM hash. |
| `mosio media artifact MANIFEST [--shallow] [--seal \| --upgrade]` | Validate an external-renderer artifact. `--shallow` skips re-hashing files. `--seal` fills in hashes and the content key and writes v2 `artifact.json`. `--upgrade` rewrites a v1 manifest as v2. |
| `mosio media cutout INPUT [-o OUT] [--model portrait\|subject] [--feather N] [--erode N] [--clamp LO,HI] [--smooth N] [--keep x,y,w,h]... [--drop x,y,w,h]... [--keep-all] [--no-decontaminate] [--skip-empty [PCT]] [--png] [--threads N] [--no-cache] [--progress jsonl]` | Cut a person out of a video as a WebM VP9 clip with alpha (or a PNG sequence with `--png`); an image input writes a PNG. MODNet by default, offline, deterministic at one thread. `mosio media cutout --fetch [--model M]` installs and verifies the pinned ONNX Runtime and model. Prints `mosio.cutout/1`. See [media/CUTOUT.md](media/CUTOUT.md). |
| `mosio media sfx list [--role R] [--tag T] [--json]` / `fetch [--offline] [--force]` / `add ID [--take N] --to P [--as PATH] [--offline]` | The curated recorded sound-effects pack (earshot MIT, Kenney CC0), an optional sha256-pinned download. `list` shows the embedded catalogue (id, role, duration, lead, tags, source, licence, takes); `fetch` installs and verifies the pack under `$MOSIO_HOME/sfx` and prints every path; `add` copies one take into the project's `assets/media/` and declares it, ready for an audio clip. See [media/SFX.md](media/SFX.md). |
| `mosio media capabilities` | Native media capabilities of this build. |

### `mosio media edit P [--base-tree T] [--base-rev R] OP`

Each operation is one transaction that records a revision. Clip arguments are clip IDs.

| Operation | Purpose |
|---|---|
| `trim CLIP [--head N] [--tail N]` | Move the clip's edges in frames. Negative values extend. |
| `split CLIP --at FRAME [--new-id ID]` | Cut a clip in two at a global frame. |
| `slip CLIP --by SECONDS` | Move the source under the clip (decimal or `a/b`, may be negative). |
| `move CLIP --to FRAME` | Move the clip to a new start frame. |
| `speed CLIP RATE [--keep-source-range]` | Playback rate as an exact rational. `0` freezes. The flag changes the length instead. |
| `freeze CLIP --at FRAME --frames N` | Hold the frame at a global frame for N frames. |
| `crop CLIP [--left N] [--top N] [--right N] [--bottom N]` | Remove source pixels from each edge. |
| `fit CLIP contain\|cover\|fill\|none` | Set the fit mode. |
| `transform CLIP [--x PX] [--y PX] [--scale S] [--rotation DEG]` | Offset from centre, scale, clockwise rotation. |
| `opacity CLIP VALUE` | Set opacity. |
| `gain CLIP DB` | Clip gain in dB. |
| `fade CLIP [--in N] [--out N]` | Fades in frames (picture opacity on video tracks, gain on audio). |
| `mute CLIP`, `unmute CLIP` | Mute or unmute the clip's audio. |
| `transition CLIP KIND [--frames N]` | Entry transition: `crossfade`, `wipe-left` or `none` (default 15 frames). |
| `track TRACK [--gain-db DB] [--mute BOOL] [--solo BOOL]` | Track mix. |
| `caption-text CAPTIONS INDEX TEXT` | Replace the text of one caption cue. Timing is kept. |

## Speech models

`mosio models` manages the models `mosio media transcribe` runs. **Models are downloaded only by `mosio models pull`.** No model ships in the binary or the npm package, and no other command fetches one.

| Command | What it does |
|---|---|
| `mosio models list [--json]` | Known models with id, `kind` (`speech` or `aligner`), `language` (aligners), size, sha256, licence, whether each is installed and its path. Downloads nothing. |
| `mosio models pull ID [--json]` | Downloads one model into the models directory with a progress bar (resumable), checks it against the pinned sha256 and only then makes it visible. Pulling an aligner also fetches the ONNX Runtime library it runs on (the one `mosio media cutout` uses, pinned in `toolchain.lock.json`) when it is not installed yet; this is the only time it is downloaded for the aligner. A hash mismatch deletes the file and fails with `E_MODEL_HASH`; a runtime that cannot be located or fetched fails with `E_ALIGN_RUNTIME`. `MOSIO_OFFLINE=1` refuses the download (`E_MODEL_DOWNLOAD`). |
| `mosio models rm ID [--json]` | Deletes an installed model and any partial download. |

Models: `turbo-q8` (Whisper large-v3-turbo, 8-bit, about 874 MB, the default) and `turbo-q5` (5-bit, about 574 MB, for less RAM). Both are MIT-licensed weights from the `ggerganov/whisper.cpp` repository. Aligners: `align-id` (Indonesian word aligner, wav2vec2 XLSR CTC, 8-bit ONNX, about 317 MB, Apache-2.0; pinned to a fixed revision on Hugging Face). It is optional and never downloaded implicitly; `mosio media transcribe` uses it automatically for Indonesian when it is installed. The directory is `$MOSIO_MODELS_DIR`, else `$XDG_CACHE_HOME/mosio/models`, else `~/.cache/mosio/models`.

## Studio

| Command | Purpose |
|---|---|
| `mosio studio [DIR] [--port N] [--workspace W] [--kit K] [-- HOST_ARGS...]` | Start the local Studio on 127.0.0.1 with project DIR open (a folder with `mosio.json`; without DIR, the Home screen). Prints the host's one JSON line `{ok, url, token, project}`, where `url` ends in `?project=DIR`, and runs until Ctrl-C. The host runs inside this binary (Linux, macOS and Windows; no Node). Needs the built Studio page in the kit (`scripts/install.sh` builds it; the npm package ships it). Errors: `E_NOT_A_PROJECT`, `E_NOT_FOUND`, `E_KIT_NOT_FOUND`, `E_STUDIO_NOT_BUILT`. Host options after `--` are passed through. `--host rust` is accepted and ignored; `--host node` is an error (the Node host was removed). See [`STUDIO.md`](STUDIO.md#start-studio). |

## MCP for agent CLIs

| Command | Purpose |
|---|---|
| `mosio mcp [--project P] [--allow-new]` | Stdio MCP server for a project directory (default: the current directory; it must hold a mosio.json, or be empty with `--allow-new`; `/` and the home directory are refused). Replaces itself with `mosio-agent mcp-direct`. Not a one-JSON-document command: it speaks JSON-RPC until stdin closes. See [`MCP.md`](MCP.md). |
| `mosio mcp install [--client claude\|codex\|cursor\|all] [--scope user\|project] [--dry-run] [--project P] [--home H] [--link] [--no-skill] [--kit K] [--force] [--no-allow-new] [--cloud-url URL] [--no-cloud]` | Merge a `mosio` server entry into the client configs (backed up, idempotent) and install the Claude Code skill. Also adds `mosio-cloud`, the remote Mosio Cloud MCP server (`/mcp` on the origin of `$MOSIO_ISSUER`, else Mosio Cloud; the client signs in to it with OAuth itself), unless `--no-cloud`. `all` means the clients found here. Prints the actions as JSON. |
| `mosio mcp uninstall [same options]` | Remove the `mosio` entry and a skill `install` made. |

## Cloud sign-in (optional)

Everything local works without signing in; only features that talk to Mosio Cloud need it and say `jalankan \`mosio login\` dulu, atau set MOSIO_API_KEY (agents/CI)`.

| Command | Purpose |
|---|---|
| `mosio login [--issuer URL] [--client-id ID] [--scope S] [--resource URL]` | OAuth 2.0 Device Authorization Grant (RFC 8628) against the issuer's RFC 8414 metadata (`device_authorization_endpoint`, `token_endpoint`; PKCE S256 when the issuer lists it). Without `--resource` it asks for the issuer's Cloud MCP URL (the one `mosio mcp install` writes), and the default scope includes `videos:read videos:create`, so a plain `mosio login` gives a token the cloud tools and the Hub accept. The issuer is `--issuer`, else `$MOSIO_ISSUER`, else Mosio Cloud; it must be https (http only for localhost). The code and the URL to open go to stderr; stdout is `{ok, issuer, account, scope, expires_at, refreshable}`. The token is stored in `~/.config/mosio/credentials.json` (mode 0600) under the issuer's host and refreshed when it is about to end. Errors: `E_LOGIN_METADATA`, `E_LOGIN_UNSUPPORTED`, `E_LOGIN_INSECURE`, `E_LOGIN_DENIED`, `E_LOGIN_EXPIRED`, `E_LOGIN_TOKEN`, `E_LOGIN_NETWORK`. |
| `mosio whoami [--issuer URL]` | The signed-in account (`sub`, `email`, `name` from the issuer's `userinfo_endpoint`, else the claims of a JWT token), or `{logged_in: false}`. Never prints a token. |
| `mosio cloud status [--issuer URL]` | Offline: whether there is a login, and the cloud tools it turns on (`{ok, logged_in, issuer, tools}`). Used by `mosio mcp` to decide what to list. |
| `mosio cloud call TOOL --args JSON [--issuer URL]` | Runs one cloud tool against Mosio Cloud's REST `/v1` with the login token (refreshed when about to end, never printed) and prints the cloud's JSON. Tools (the cloud's own names and input shapes): `render_composition` (`POST /v1/compositions`), `get_status` and `cancel_video` (`/v1/videos/{id}`; `get_status` carries the download link once done), `list_media` (`/v1/media`), `inspect_media` (`/v1/media/{id}`, or the transcript route with `words`), `make_cutout` (`POST /v1/media/{id}/cutouts`), `import_reference` (`POST /v1/media/links`), `list_notes`, `add_note`, `update_note`, `delete_note`, `promote_notes` (`/v1/notes`). Without a login: `E_NOT_LOGGED_IN` (`jalankan \`mosio login\` dulu, atau set MOSIO_API_KEY (agents/CI)`). Cloud refusals keep the cloud's error as the suffix of an `E_CLOUD_` code (the cloud's `not_found` becomes the not-found code, `invalid_input` the invalid-input code), network failures are `E_CLOUD_NETWORK`. |
| `mosio media upload FILE [--wait] [--issuer URL]` | Puts a local photo, footage or sound file into the signed-in workspace's Mosio Cloud media library in one command: reserves an upload (`POST /v1/media/uploads`), streams the file to the presigned storage URL it returns (no token is sent there), and completes it (`POST /v1/media/{id}/complete`). The type comes from the extension: `jpg`/`jpeg`, `png`, `webp` (up to 8 MB), `mp4`/`m4v`, `mov` (up to 300 MB), `mp3`, `m4a`, `wav`, `flac` (up to 50 MB; MB = 1024 × 1024 bytes); another extension is `E_INVALID_ARGUMENT`, a file over its limit `E_MEDIA_TOO_LARGE`, both before anything is sent. Prints `{ok, upload_id, filename, kind, content_type, size_bytes, status, path, next}`: `status` is `ready` with `path` (`assets/media/<id>.<ext>`, the `src` to write in a Mosio Cloud composition) once the cloud has prepared its edit copy, else `processing` without `path`, and `next` says to look it up later with `mosio cloud call list_media`. `--wait` asks `GET /v1/media` every 3 s for up to 5 minutes until the file is listed; a file the cloud could not prepare is `E_CLOUD_MEDIA_FAILED`, a failed list request ends the wait with a `warning`. When `MOSIO_API_KEY` holds a workspace API key (`ms_…`), it is sent as `x-api-key` instead of the login token (also by `mosio cloud call`), for agents and CI that cannot finish the browser step of `mosio login`. The token, the key and the presigned URL are never printed. Errors: `E_NOT_LOGGED_IN`, `E_CLOUD_UPLOAD` (the storage refused or the transfer broke; run it again for a new slot), and the cloud's refusals as `E_CLOUD_*` (the cloud's `upload_invalid` adds its `max_bytes`). |
| `mosio logout [--issuer URL]` | Remove the stored credentials and ask the issuer to revoke the tokens (RFC 7009, best effort). |

For a self-hosted Mosio Cloud, use the exact OAuth issuer from its
`/.well-known/oauth-authorization-server` document. For example, when the
issuer is mounted at `/api/auth`, request the resource advertised at
`/.well-known/oauth-protected-resource/mcp`:

```sh
export MOSIO_ISSUER=https://cloud.example/api/auth
mosio login --resource https://cloud.example/mcp \
  --scope 'openid profile email offline_access videos:read videos:create'
mosio cloud call render_composition --args '{"project_id":"prj_0123456789abcdef","quality":"draft"}'
```

The same issuer setting enables the cloud tools served by `mosio mcp`, including
`list_recipes` without filters.

The same login (or `MOSIO_API_KEY`) is what `mosio render --share` and `mosio render --cloud` use to put a render in
your workspace's Video list and Studio (see `mosio render` above); a workspace API key is sent as `x-api-key`, a login
token as a bearer. The Hub is retired: `mosio login --hub`, `mosio remote add` with a `/sync/` URL and
`mosio render --hub` still run for one more release and print `W_HUB_RETIRED`.

## Kits

A Kit (`mosio.kit@1`, a `kit.md` document) is what a video is made as: a brand, a creator or a person. Kits are local
first: `mosio kit init` writes one (from scratch or a template), you edit it by hand, `check` validates it, several can
live in `~/.mosio/kits` (`$MOSIO_KITS_DIR`) or any folder, and `use` picks one for a project, with no account and no
network (Google Fonts are fetched while online). A video uses a Kit only when one is picked; with none, scenes use the
recipes' own defaults, and the workspace's default Kit in Mosio Cloud is only a suggestion. Mosio Cloud is sync and
extras: `push`, `pull`, `diff --rev`, `log`, `restore` and `list --cloud` use the login of `mosio login` or
`MOSIO_API_KEY` and answer `E_KIT_LOGIN` without one; they work on a project or, with `--kit NAME` / `--dir DIR`, on a
library Kit. Only a person at a terminal (stdin and stdout both a TTY, after a y/N question or with `--yes`) saves a
revision with `push` or `restore`; anything else leaves a suggestion that waits for approval in the dashboard. Every
command takes `-p, --project DIR` and `--json` (default: a short report). The format, the lock and every command are
in [KIT-FORMAT.md](KIT-FORMAT.md#cli).

```sh
mosio kit init demo --template bold   # ~/.mosio/kits/demo/kit/kit.md, no account
mosio kit path demo                   # where to edit it by hand
mosio kit check demo
mosio kit list                        # the Kits on this machine
mosio kit use demo -p ./my-video      # this video uses it (theme block, offline renders)
mosio kit use --none -p ./my-video    # stop using a Kit: plain recipe defaults
mosio kit status                      # edits since the copy; cloud state only when linked and logged in

mosio login                           # only for what follows
mosio kit push --kit demo             # create it in Mosio Cloud (a revision, or a suggestion to approve)
mosio kit pull brd_1a2b               # copy a cloud Kit into the project; `mosio kit list --cloud` lists them
mosio kit diff                        # your edits, by section
```

## Environment variables

| Variable | Meaning |
|---|---|
| `MOSIO_LOCK` | Path to `toolchain.lock.json`. |
| `MOSIO_SANDBOX` | Unset = auto: Chromium runs with its sandbox, and falls back to `--no-sandbox` with the warning `W_NO_SANDBOX` (and `execution.browser.sandbox` = `"off (root)"`, `"off (apparmor)"` or `"off (userns)"`) when it cannot start it: root, AppArmor on Ubuntu 23.10+, no user namespaces. `1` requires the sandbox (same as the global `--sandbox` flag) and stops with the fix when it cannot start (`E_ROOT_SANDBOX`, `E_BROWSER_SANDBOX_USERNS`); server images set it. `0` is off on purpose, no warning (same as `--no-sandbox`). |
| `MOSIO_HOME` | Install directory of the browser and libraries (default `<repo>/.mosio-home`). |
| `MOSIO_CHROME` | Use this Chromium binary. It must match the lock's SHA-256. |
| `MOSIO_BLENDER` | Use this Blender binary. |
| `MOSIO_ENGINE` | The `--engine` of `mosio render` when none is given: `auto` (default), `mnext` or `chromium`. |
| `MOSIO_MNEXT` | The mnext program for `--engine mnext` and `auto` (default: `mnext` next to `mosio`). `MNEXT_GL` is passed on to it: the folder of the ANGLE libraries that WebGL pages need. |
| `MNEXT_GL_DEVICE` | The `--gl` of `mosio render` when none is given: `auto` (default) or `cpu`; also `gpu`, on Linux the machine's Vulkan driver without the test. |
| `MNEXT_GL_ADAPTER` | Passed on to mnext only: which graphics card it draws WebGL on (Windows; a part of its name). A card that is asked for and cannot be used stops the render with `E_GL_ADAPTER`: Chromium is not tried, because it would draw on another one. |
| `MNEXT_GL_INFO` | Set: `mosio render` prints what mnext writes to stderr, with the WebGL renderer among it, also when the render succeeds. |
| `MOSIO_KIT` | The Mosio kit (checkout or `<prefix>/share/mosio`) that `mosio mcp` uses for primitives, recipes and the skill, and `mosio studio` for the built Studio. |
| `MOSIO_NODE` | The `node` that `mosio mcp` runs for primitives (absolute path). `mosio studio` does not need Node. |
| `MOSIO_STUDIO_HOST` | Ignored when `rust`; `node` is an error (the Node Studio host was removed). |
| `MOSIO_AGENT_BIN` | The `mosio-agent` binary `mosio mcp` starts (default: next to `mosio`, then `PATH`). |
| `MOSIO_LOCK_FD` | A descriptor of an already-held project lock, so "write then commit" is one transaction. For tools that write project files. |
| `MOSIO_SYNC_JOBS` | Upload workers of `mosio push` when `--jobs` is not given (1 to 16, default 4). A bad value is `E_ARGS`. |
| `MOSIO_SYNC_MAX_BLOB` | The largest single unchunked file a push, fetch, clone or `remote serve` takes (default 8 GiB; bytes, or a number with `K`, `M`, `G` or `T`); over it is `E_SYNC_LIMIT`. |
| `MOSIO_REMOTE_TOKEN` | Bearer token for an `http(s)://` remote (`push`, `fetch`, `pull`, `clone`, `fsck --remote`), and the token `mosio remote serve` requires when `--token` is not given. Without it the credentials file is read: `$XDG_CONFIG_HOME/mosio/credentials.json` (else `~/.config/mosio/credentials.json`), a JSON object from `host[:port]` to token, which must not be readable by anyone else (`chmod 600`, else `E_REMOTE_AUTH`). The token is never printed or logged. For the remote a project names in `.mosio/remotes.json` (`push`, `fetch`, `pull`, `fsck --remote`), `MOSIO_REMOTE_TOKEN` goes only to a host you chose: one you typed in `mosio remote add` or `mosio clone` (recorded in `mosio/remote-token-hosts.json` of the same config directory), a loopback host, or one named in `MOSIO_REMOTE_TOKEN_HOST`. For another host mosio asks in a terminal (a yes is remembered); without a terminal the token is not sent, and a refusal is `E_REMOTE_AUTH` saying so. The credentials file is per host, so its entries are used as before. |
| `MOSIO_REMOTE_TOKEN_HOST` | Comma-separated `host[:port]` list `MOSIO_REMOTE_TOKEN` may be sent to without asking, for scripts and CI that push to a remote they did not add in the same environment. |
| `MOSIO_FRAME_CACHE_MB` | The lossless scene frames a render with video tracks keeps in the project cache, in megabytes (default 1024). After such a render the oldest scene runs that do not fit are removed (the current render's first stay); `0` keeps none. The trim is skipped, without a warning, while another render of the project is running or another command holds the project lock, and when a scene run or the revision records cannot be read completely; a later render trims instead. The render result's `frames_trimmed` says what was removed (`null`: skipped). Encoded windows and revisions are never removed by it, and a `--cache-dir` is never trimmed. |
| `MOSIO_FAULT` | Test hook that injects a cancel or crash at a stage. Inert unless set. |

## `mosio-agent`

The Agent Host is a separate binary. See [`agent/ARCHITECTURE.md`](agent/ARCHITECTURE.md).

| Command | Purpose |
|---|---|
| `mosio-agent serve P [--port N] [--token-file F] [--ui-dir D] [--allow-origin O]... [--mosio-bin B] [--lock F] [--policy F] [--turn-timeout-s N] [--sandbox bwrap\|auto\|none]` | Run the Agent Host for one project on loopback (default port 7421). Without `--token-file` the generated token is printed once on stdout. `--sandbox` defaults to `bwrap`, which is required. |
| `mosio-agent providers` | List providers and whether they can run on this machine. |
| `mosio-agent probe PROVIDER [--cwd D]` | Start a provider, run the ACP `initialize` handshake, print the negotiated capabilities, stop it. |
| `mosio-agent mock-agent` | A deterministic ACP agent on stdio, for tests. |
| `mosio-agent mcp-direct [--project D] [--allow-new] [--mosio-bin B] [--lock F]` | The direct MCP server for agent CLIs (what `mosio mcp` runs). See [`MCP.md`](MCP.md). |
| `mosio-agent mcp-stdio --url URL` | An MCP stdio proxy to a host endpoint. The token comes from `MOSIO_MCP_TOKEN`. |
