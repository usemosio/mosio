# Native media and hybrid compositing (as built)

The Rust Core stays the single authority for the
project, the timeline, rendering, caching and revisions. This adds native media to it. Nothing here is a second
project format, a second timeline, a second player or a second clock.

## What already existed (and is reused, not reimplemented)

| Existing Core piece | How native media uses it |
|---|---|
| `mosio.json` v0 + `project.rs` validation | Extended **additively** with `tracks`, `captions`, `html_layer` (docs/media/PROJECT-FORMAT-MEDIA.md). A project without them is byte-for-byte the old format and takes the old path. |
| Canonical-history scene runs (`render.rs` `ScenePage`, `export.rs` keys) | HTML scenes are rendered exactly as before (one sequential run per scene, BeginFrame control). The only difference is a transparent page background. The scene-run key is the existing `scene_key_inputs`. |
| Segment encoder, closed GOP, concat by stream copy (`encode.rs`) | Every hybrid window is a segment from the same `SegmentEncoder` and goes through the same `concat_mux`. |
| Action cache + CAS (`cache.rs`) | Hybrid windows, scene frame lists and stream-copied segments are ordinary `Entry`s with verified blobs. Corrupt blob = miss. |
| Revisions (`revision.rs`) | Media edits write `mosio.json` and record a revision like `mosio edit`. Rollback is a checkout and every window hits. |
| Oracle (`oracle.rs`) | Hybrid exports write the same `frames.json` manifest (per-frame BLAKE3 + PCM BLAKE3). `mosio oracle compare` verifies incremental against clean. |
| Planner reasons (`export.rs` `explain`) | Hybrid windows report which layer changed (`layer cam changed`, `captions in this range changed`). |
| Transition blend (`export.rs` `blend`) | Reused unchanged for HTML scene transitions inside hybrid windows. |

## Modules added (crates/mosio/src)

| Module | Milestone | Responsibility |
|---|---|---|
| `media.rs` | NM1 | Typed probe (`mosio.media-info/1`), packet-level frame index, VFR/GOP/rotation/colour/alpha, verified decoder, frame-accurate seek, bounded LRU frame cache, filmstrip, still, proxy, strict verify, decode benchmark |
| `audio.rs` | NM2 | Decode to 48 kHz stereo f32, sample-exact placement on the frame clock, tempo, gain/mute/solo, fades, equal-power crossfades, mixing, audiowaveform-v2 peaks, WAV |
| `composite.rs` | NM3 | CPU compositor: premultiplied f32 canvas, fit/crop/scale/rotation affine, bilinear with clamp-to-edge, opacity, wipe mask, straight/premultiplied/opaque inputs, row-parallel |
| `captions.rs` | NM4 | SRT/VTT parsing, per-window cue selection, a Mosio-generated ASS script (validated user ASS), libass rendering through FFmpeg's `ass` filter (no demuxer reads caption files) onto transparent RGBA with declared fonts only |
| `media_edit.rs` | NM4 | Clip edits by id with OTIO semantics: trim, split, slip, move, speed, freeze, crop, fit, transform, opacity, gain, fade, mute, transition, track mix, caption text; import with strict verify |
| `hybrid.rs` | NM3/NM5 | Timeline resolution, layer stacks, window planner with keys and reasons, stream-copy eligibility, scene runs, window rendering, native audio mix, progress, cancellation, single-frame preview |
| `artifact.rs` | NM6 | `mosio.render-artifact/1` contract: validate, seal, frame mapping |
| `media_cli.rs` | all | `mosio media …` commands (one JSON document each) |

## Data flow of a hybrid export

```text
mosio.json ──► resolve(): clips (probe + frame index, or artifact manifest), captions (cues), scene layout
            ──► plan(): for every output frame f, the ordered layer stack
                  [ clip c @ source frame i (placement, opacity, wipe) | HTML scene s @ frame k | HTML blend | captions t ]
               windows of gop_frames frames; key = H(every frame's stack, captions cues in range, size, fps, bg,
                                                     encoder, stream_copy decision)
               status hit | miss | dedup;  path reuse | stream_copy | composite;  reason
            ──► phase 1 (Chromium): scene runs needed by missed windows, transparent page, frames → PNG blobs
            ──► phase 2 (native, N workers), running at the same time as phase 1 and the audio mix: per missed
                window, in timeline order; an HTML frame of a scene still rendering is waited for (`Shared::live`)
                  stream_copy: ffmpeg -ss <keyframe> -c copy -frames:v n  → decode once to hash the frames
                  composite:   per frame: decoders (one per clip per worker, sequential within the window)
                               + PNG decode of HTML frames + libass overlay → Canvas.over(...) → RGBA → SegmentEncoder
                  N (auto) = min(cores / 2 within 1..4, what fits in 70 % of MemAvailable − 768 MB at the per-worker
                               estimate `hybrid::window_worker_bytes`: encoder + compositor + captions at the output
                               size, plus one decoder per video clip overlapping the window at its decode size, × 1.5;
                               ~900 MB per scene worker still rendering is taken off MemAvailable first);
                               `--workers` overrides; the choice and its inputs are in the report (`windows_why`).
                               A worker keeps only the decoders of clips in its current window.
            ──► audio (beside phases 1 and 2): native mix of the whole timeline (cheap, every time, as in M2) → s16 WAV, PCM hash
            ──► concat by stream copy + mux → written to a temp name, renamed (never a partial output)
            ──► frames.json manifest, report, .mosio/last-render.json (for reasons)
```

## Time model: one clock

- **Project frames** are the timeline clock. Format v0 has integer fps. That limitation is unchanged; see Limitations.
- **Source time** is an exact rational in seconds (`source_in`, `speed`) and is converted to the stream's own time base
  once. Frame `k` of a clip samples source time `source_in + (k + ½) · speed / fps`. This is the **middle of the output
  frame**, the same rule as the page runtime's `<video>` seek (`runtime.js`) and the SDK protocol's `mediaSeekSeconds`.
  So the browser preview, the TS helpers in `@mosio/media` (parity-tested against the Core) and the export pick the
  same source frame. The chosen frame is the **last frame whose pts ≤ that time** (sample-and-hold), which is correct
  for VFR and for 29.97 → 30 without any drift.
- **Audio samples**: a clip placed at frame `f` starts at sample `f·48000/fps`. The source offset is
  `source_in/speed·48000`, rounded once. There is no float accumulation anywhere; NM-A8 measures 5 minutes of 29.97 fps
  footage with a maximum A/V offset under one frame and no slope.
- **Media time zero** is the first video frame's pts (container edit lists are honoured: discarded packets are dropped
  from the index). The audio stream's own start offset is applied as silence or pre-roll removal.

## Decoding (NM1)

- FFmpeg runs as a **separate process** (docs/DEPENDENCIES.md); the decision and its measurements are in
  DEPENDENCY-EVALUATION.md. Every child goes through `ffjob.rs` on the Core lifecycle: PR_SET_PDEATHSIG, an
  address-space limit, drained stderr, deadlines, cancel; untrusted media opens only via the local-file protocol and
  a demuxer allowlist (`E_MEDIA_UNSUPPORTED` otherwise).
- Probe = `ffprobe -show_streams -show_format -show_data` + a **packet scan** (demux only, no decode) that yields
  display-order pts, keyframe flags, frame count, max GOP and the VFR verdict (frame durations that differ by more than
  one tick).
- Decoder = `ffmpeg [-c:v libvpx-vp9 for alpha] -copyts [-ss <floor_us(pts_i)>] -i … -vf showinfo=checksum=0,<rgba conversion> -fps_mode passthrough -f rawvideo`.
  Every frame's pts is read from `showinfo` and looked up in the index. A frame that is not the expected one is
  `E_MEDIA_SEEK`, a missing frame is `E_MEDIA_DECODE`. Seeks are therefore **verified, not trusted**. NM-A4 does 160
  random seeks on CFR/B-frame, 29.97, VFR+rotation and VP9-alpha sources with zero mismatches.
- RGBA conversion states the source matrix and range (`in_color_matrix`, `in_range`) with bit-exact scaler flags.
  Missing colour tags are read from the first decoded frame. If they are still missing, they are assumed (BT.709 for
  ≥720 lines, else BT.601; TV range) and reported as `W_COLOR_ASSUMED`. HDR (PQ/HLG) is refused with
  `E_MEDIA_HDR_UNSUPPORTED`: the baseline does not tone-map.
- Rotation metadata is applied by FFmpeg's autorotate. The probe reports the display size and the clockwise rotation.
- `VideoSource` keeps one running decoder per clip per worker. Requests within one GOP ahead read forward. Anything
  else restarts with a verified seek. A shared byte-bounded LRU (`FrameCache`, 256 MiB in exports) serves repeats
  (crossfades, freezes).
- Typed errors: `E_MEDIA_MISSING`, `E_MEDIA_CORRUPT` (unreadable, truncated, fails `-xerror` full decode),
  `E_MEDIA_NO_STREAMS`, `E_MEDIA_NO_VIDEO`, `E_MEDIA_NO_AUDIO`, `E_MEDIA_UNSUPPORTED` (codec, rotation),
  `E_MEDIA_HDR_UNSUPPORTED`, `E_MEDIA_DECODE`, `E_MEDIA_SEEK`, `E_MEDIA_TIMESTAMP`. Warnings: `W_VFR`,
  `W_COLOR_ASSUMED`, `W_INTERLACED`, `W_SOURCE_OVERRUN`, `W_CLIP_OVERLAP`.

## Compositing (NM3)

- Layer order: ascending `z`. At equal z the order is media tracks (in declaration order), then the HTML program, then
  captions.
- Placement: crop (source pixels) → fit (`contain`, `cover`, `fill`, `none`) → `transform.scale` → `transform.rotation`
  (clockwise, about the layer centre) → offset of the centre by `transform.x/y`. The compositor evaluates the inverse
  affine per destination pixel centre and samples bilinearly. Coverage is decided by the sample point, and neighbours
  clamp to the source rect, so `cover`/`fill` layers reach the canvas edge without a seam.
- Large downscales are delegated to FFmpeg's bicubic scaler: clips shown at < 0.95× are decoded at their display size,
  and the decode size is part of the key.
- Alpha: `straight` (decoded media, PNG, Chromium PNG capture), `premultiplied` (artifact-declared), `ignore` (opaque
  sources). The canvas is premultiplied f32 and the output is straight RGBA8.
- **Colour**: everything is SDR BT.709/sRGB RGB and blending is on the non-linear values. This is deliberately what
  Chromium and CSS do, so footage under a transparent HTML overlay looks the same in the browser preview and in the
  export. Linear-light blending is a documented future option and would change pixels (and keys).
- No GPU dependency. wgpu is the evaluated path for a later GPU compositor (DEPENDENCY-EVALUATION.md).

## Smart rendering (NM5)

The planner classifies each window and says why:

| Path | When | What happens |
|---|---|---|
| `reuse` | key hit in the cache (or `dedup`: identical stack to an earlier window in the same render) | Segment from the CAS, nothing decoded or encoded |
| `stream_copy` | Every frame of the window is one untouched video clip; every condition below holds | Packets copied, then decoded once to hash the frames for the manifest |
| `composite` | Everything else | Decode, composite, encode |

Stream-copy conditions are checked one by one and the first failing one is reported: H.264 source and preset; same
pix_fmt; same size and no rotation; integer-identity placement (no crop, fit or transform change); CFR at exactly the
project fps (no VFR, no speed); the window starts **and** ends on source keyframes; BT.709 TV-range tags that are not
assumed; **SPS/PPS byte-identical to the Mosio encoder's own** for this preset and size (concat by stream copy needs one
decoder configuration); preset scale 1. **Scope, stated plainly:** stream copy applies only to footage encoded exactly like Mosio's own segments (in practice
a previous Mosio export reused as footage; the benchmark fixture was built that way on purpose). Camera and phone
footage never matches the byte-identical SPS/PPS check and is always composited; the plan says why ("codec
configuration (SPS/PPS) differs from the Mosio encoder's"). Each copied window is also checked frame by frame against the
source index (presentation times), not only by its frame count.
NM-A5 proves the copied frames decode bit-identically to the source. The copy decision is part of the key, so a copied
and a composited window never share a cache entry.

Audio is mixed for the whole timeline every time (milliseconds), so an audio-only edit re-renders **zero** video windows
and only remuxes (NM-A7 `e2-music`: 0/11).

## External renderers (NM6)

See EXTERNAL-RENDERER-CONTRACT.md. A clip whose `src` is an `artifact.json` composites a validated image sequence at its
own rational rate (24 fps into a 30 fps project in the fixtures). Partial, failed, cancelled, tampered or mis-sized
deliveries are typed errors before any pixel is used.

## Cancellation, progress, memory

- `mosio render --progress jsonl` writes one JSON event per stage, window and 30 frames on stderr.
- `frames_total` counts frames of *work*, not frames of video: every HTML scene frame rendered in a scene run plus
  every frame composited into a window. A cold hybrid render of a 1948-frame timeline whose frames all come from HTML
  scenes therefore reports `frames_total: 3896` (1948 scene-run frames + 1948 composited frames); a warm cache counts
  only what is left. The `plan` event splits it: `scene_run_frames` and `composite_frames`.
- Hybrid projects capture their scenes as png at every quality; `execution.capture.scenes` records it per scene.
- The video is published first, then `<name>.frames.json`: a sidecar that cannot be written never costs the render;
  the error (`E_PUBLISH`, or `E_PATH_TOO_LONG` past Windows' 259-character limit) names the source and destination.
- SIGTERM/SIGINT on a hybrid render: workers stop at the next frame, finished units stay cached (atomic writes), the
  work directory is removed, the output is written only by rename, the result is `E_CANCELLED` with exit 130, and a re-run
  resumes (NM-A10: 4 windows reused after a mid-render SIGTERM, output identical to a clean render).
- Backpressure: encoder input is a pipe (a full pipe blocks the producing worker). Decoders are pull-based. The frame
  cache is bounded. Peak memory is dominated by Chromium during scene runs and by x264/decoder processes during
  windows (see `scripts/nm-bench.sh`).

## Fast path for talking-head edits (opt-in, `MOSIO_HYBRID_FAST=1`)

Today's hybrid export puts the camera footage through the compositor as RGBA frames and captures every overlay frame from Chromium
at full size. For a talking-head edit (real footage, cuts, punch-in zooms, captions and a few overlays) most of that work is waste. The
fast path is an alternative per-window executor inside the same hybrid pipeline: the plan, windows, cache and concat are unchanged,
and the default behaviour is untouched when the variable is not set.

- **Footage stays out of Chromium and out of RGBA.** One FFmpeg filter graph per run (cuts, pre-crop, static or per-frame `scale` for
  zooms, final canvas crop) decodes and transforms in YUV. `SegmentEncoder::start_yuv` feeds the same x264 arguments, so segments
  still concat by stream copy.
- **Overlays are stickers.** `hybrid/fast/stickers.rs` drives a freely running (not BeginFrame) page per scene slice. A DOM probe
  (`render/sticker.js`) hashes what is visible; an unchanged signature reuses the previous stickers with no capture. A changed frame
  is captured once per layer, clipped to the overlay's bounding box, with alpha. Blending happens only inside that box
  (`fast/blend.rs`, BT.709 limited range YUV 4:2:0).
- **Effects that need the video are done natively.** `backdrop-filter: blur()` is a three-pass box approximation of a gaussian on the
  video pixels under the glass shape; `mix-blend-mode: multiply|screen` is computed in RGB inside the box. Other video-dependent
  effects make that window fall back to the hybrid executor, with a `W_FAST_FALLBACK` warning naming the effect and the window.
- **Windows with no overlay never start Chromium.**

Finding: in the hybrid path `backdrop-filter` and `mix-blend-mode` do not see the footage. Overlays render on a transparent page, so
the glass panel is an unblurred tint and a screen-blended title is a flat colour. The fast path renders both correctly, so its output
differs from hybrid on those frames by design.

Measured on a 61 s, 1920x1080 source reframed to 1080x1920 (1781 frames, 30 windows; ~10 jump cuts, 3 punch-ins), cold render, one
host, both runs back to back (`scripts/talkinghead/`):

| variant | path | wall | CPU | Chromium captures | peak RSS |
|---|---|---|---|---|---|
| full (captions, title, lower third, glass, blend) | hybrid | 133 s | 606 s | 1276 | 3.8 GB |
| full | fast | 123 s | 542 s | 1337 | 5.9 GB |
| captions only | hybrid | 120 s | 554 s | 1224 | 3.9 GB |
| captions only | fast | 77 s | 325 s | 988 | 5.6 GB |

Fast against hybrid: SSIM 0.988 (full) and 0.990 (captions), VMAF 92.6 and 94.5. Stage breakdown, fast path: scene stickers 98 s
(full) and 46 s (captions) of parallel wall; native blend 35 s CPU; x264 encode 140 s and 182 s of encode-thread time; audio mix 42 s
and 50 s. Hybrid: Chromium scene render 111 s and 92 s, RGBA PNG decode 149 s and 103 s, composite 98 s, FFmpeg decode 111 s.

What limits the speed-up today: Chromium still does about as much CPU work in the sticker pass as in hybrid (each seek runs the
runtime barrier and produces a compositor frame; screenshots of large glass and blend regions are costly), every frame is still
encoded by x264, and each window starts its own decoder seek. Ideas, not built: fewer and longer sticker pages, a lighter seek barrier
for sticker pages, persistent decoders across windows, and caching stickers across renders.

## Limitations (honest list)

- Project fps is an integer (format v0). Sources can be any rational or VFR rate, but a 29.97 *output* needs a format
  version change across Core, protocol and Player. That is a cross-component decision.
- The mixer holds the whole timeline in memory: at least 69 MB per timeline minute (f64 accumulator + f32 mix + PCM),
  plus 23 MB per minute of *used* source audio (decode is bounded to the used range; while a source decodes its PCM
  briefly exists three times). A preflight estimate (3× the largest source + 1× the others + the mix) refuses
  (`E_AUDIO_MEMORY`) before any frame renders when it would not fit. A streaming, windowed mixer is the next step (P2).
- **Slow-motion audio leads the picture.** Speed changes use FFmpeg's pitch-preserving `atempo` (WSOLA), which moves
  transient onsets earlier: measured 34–44 ms at ½× and 98–118 ms at ¼× (at 30 fps that is about 1 and
  3 frames). Mosio places the stretched audio exactly (within 0.02 ms of FFmpeg's own stretch), so the offset is the
  stretcher's. Speech and music sound natural; beat-exact sync at slow speeds would need a different stretcher (for
  example rubberband, with a licence review) or a pitch-shifting resample. The stretch also
  decodes the source from its start.
- Stream copy is H.264 only and needs a Mosio-identical codec configuration.
- No linear-light blending, no HDR, no wide-gamut primaries (refused with typed errors).
- Rotated layers have hard (aliased) edges. Supersampled edge AA is not implemented.
- Captions: SRT/VTT are converted to a Mosio ASS script; user ASS/SSA must start with `[Script Info]` and may not embed
  `[Fonts]`/`[Graphics]`. Rendered by libass with declared fonts only. SRT/VTT `<i>`/`<b>`/`<u>` are kept, other tags
  dropped; `{`, `}` and `\` in cue text are shown as look-alike characters (they cannot start ASS overrides).
  Word-level animated captions stay HTML scenes.
- The hybrid window size equals the encoder GOP (default 2 s). An edit invalidates at least one window.
- Chromium is still the only HTML renderer. External renderers deliver frames; Mosio does not run them.
