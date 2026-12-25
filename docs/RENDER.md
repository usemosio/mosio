# Rendering

`mosio render` has one render path, **master**: every frame of a scene is a BeginFrame JPEG screenshot (q95) of
headless Chromium, piped undecoded into FFmpeg and encoded with x264. It is the default on every platform (Linux,
macOS, Windows), with or without a GPU, on a laptop and in the cloud. Nothing is chosen per machine.

## Quality

| `--quality` | Capture | x264 | Use |
|---|---|---|---|
| `high` (default; old name `master`) | JPEG q95 | the project's preset (default `faster`, crf 18) | finals, archives, masters |
| `fast` | JPEG q85 | `veryfast` when the preset is slower | a draft while iterating; no warning is printed |
| `lossless` | PNG (`--capture png`) | the project's preset | the bit-exact reference for tests and measurements |

`$MOSIO_QUALITY` sets the default. `small` is an old name of `fast` and is accepted. `--capture png` and
`--capture jpeg:Q` name a capture directly and win over `--quality`. `--capture canvas` (and `canvas:match`, `auto`)
is an error: canvas capture is experimental and lives on the `canvas-experimental` branch.

Master captures every scene as JPEG q95; only `lossless` / `--capture png` gives PNG. A project with a transparent
background captures PNG too, because JPEG has no alpha. The capture of each scene and why is in
`execution.capture.scenes`; the result also reports `execution.capture.quality`, `requested` and `defaulted`.

## Pipeline

- The JPEG bytes go to FFmpeg through `image2pipe` (JFIF is BT.601 full range; the filter names the matrices:
  `colorspace` for the default `yuv420p` output, swscale for any other pixel format). The host does not decode them,
  so the frame hash is the hash of the JPEG bytes: hold-skip, the segment cache and transitions work as before.
- Scenes render as segments (a scene run in slices, and each transition) that are cached by content, so a re-render
  after an edit captures only what changed.
- Default workers: one fewer than the CPUs (at least 1, at most 8), fewer when memory is short (about 1.2 GB each at 1080x1920).
- The determinism canary is off for JPEG captures and on for `lossless`.

## Transitions

`transitions` in `mosio.json` (`crossfade`, `wipe-left`, `push-left`) render on master. A transition is a segment of
its own: the last `frames` frames of the outgoing scene and the first `frames` of the incoming one are blended on the
host with integer arithmetic (`export/stitch.rs::blend`), and the result is encoded with the rest. Only those edge
frames are decoded. An unknown effect name is a crossfade.

## Split and cloud renders

`mosio render --plan`, `--part N` and `render-assemble` use the same capture: the plan records the capture
(`jpeg:95`, `jpeg:85` or `png`) and the quality that was asked for, and every part captures its scenes that way. The
cloud entrypoint (`crates/mosio/src/cloudrun/`) defaults to `--quality master`; `MOSIO_QUALITY` or `--quality` on
the request changes it. A plan made for the removed `canvas` capture is refused with `E_SPLIT_PLAN`: make a new plan.
Chunking, balanced chunks and the single-or-split rule are in `docs/deploy/CLOUD-RUN.md`.

## Projects with native media

Captions over scenes alone stay on the JPEG pipe: libass burns them into the joined render. Projects with video tracks
render through the hybrid path (`docs/media/NATIVE-MEDIA-ARCHITECTURE.md`): the scenes are transparent layers
composited natively, captured as PNG (the render says so with `W_CAPTURE_FALLBACK`). `fast` there encodes the windows with x264
`veryfast`. Projects whose only native media is audio tracks take the scene pipeline, and the timeline's audio is mixed
as in the hybrid path.

## GPU

A GPU raster or GPU WebGL profile changes who rasterises the page (`renderer.raster`, `docs/3d/RENDERERS.md`), not the
quality: the default stays master. `--encoder auto|nvenc|vaapi|qsv|videotoolbox` moves the x264 encode to the GPU;
`--fast` does that when it can, and also skips the exact rounding where swscale converts to YUV, which no longer includes JPEG captures to the default `yuv420p` output (docs/CLI.md, "Fast renders").

## Measured

6-core hosts (shared, so +-15 % noise), 1155 frames 1080p30, 4 scenes with 15-frame crossfades: a photo project
rendered in 86 s and 20.2 MB at auto workers (105 s with 1 worker); a flat-graphics project in 64-80 s and 9.3 MB. Cloud
Run, 8 vCPU: 26-29 s on the photo project, 28-31 s on the flat one.
