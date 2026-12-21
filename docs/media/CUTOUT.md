# Cutout: `mosio media cutout`

Cuts a person out of a video (or an image) and writes the matte as a WebM clip with alpha, a PNG sequence, or, for an
image, a PNG. The result is an ordinary media track: put it on a track above a background and below or above HTML
scenes, and text can sit behind the person.

```sh
mosio media cutout talk.mp4 -o talk-cutout.webm
mosio media cutout talk.mp4 --png -o frames/            # numbered RGBA PNGs (frame_000001.png, ...) + cutout.json
mosio media cutout product.png --model subject -o product-cutout.png
mosio media probe talk-cutout.webm                      # video.alpha: true, bt709, no W_COLOR_ASSUMED
```

Everything runs offline on the CPU. Audio is not copied: a cutout is a picture track, the soundtrack stays on its own
track.

## Options

| Option | Default | What it does |
|---|---|---|
| `-o, --out` | `<name>-cutout.webm` | A `.webm` file; a directory with `--png` (it must be empty); a `.png` for an image input. |
| `--model` | `portrait` | A registry id or role: `portrait` (MODNet, people, video and stills) or `subject` (BiRefNet_lite, objects and products, **stills only**). |
| `--feather N` | 1 | Soften the edge: box blur of radius N (0 to 32). |
| `--erode N` | 1 | Pull the matte in from the edge by N pixels before feathering (0 to 16). Removes the rim of old background. |
| `--clamp LO,HI` | `12,243` | Levels clamp: alpha at or below LO becomes 0, at or above HI becomes 255. Kills the faint ghosting a soft matte leaves inside the body and in the background. |
| `--smooth N` | 0 (off) | Temporal smoothing: the mean of the mattes of the N frames either side (0 to 8). It is a window over neighbours with no state carried from frame to frame, so it stays deterministic. The first and last N frames use a shorter window. |
| `--keep x,y,w,h` | none | Static garbage matte: alpha **outside** the box becomes 0. Each number is pixels (`120`) or percent of the frame (`12.5%`, up to two decimals), for example `--keep 10%,0,60%,100%`. Repeat it to keep a union of boxes (up to 8). A box outside the frame is `E_CUTOUT_PARAM`. |
| `--drop x,y,w,h` | none | Static garbage matte: alpha **inside** the box becomes 0 (same units, repeatable up to 16, wins over `--keep`). Use it for a fixed object the model keeps, such as a desk edge or a sign. |
| `--keep-all` | off | Keep every foreground blob. By default only the subject is kept (below). |
| `--no-decontaminate` | off | Keep the source colour at the edge. By default edge colour is replaced (below). |
| `--skip-empty [PCT]` | off (PCT 3) | A frame where the subject covers less than PCT percent of the picture becomes fully transparent, and is reported in `skipped_frames`. |
| `--png` | off | Write a PNG sequence instead of a WebM. |
| `--threads N` | 1 | Inference threads. See "Determinism". |
| `--fetch` | | Download and verify the runtime and the chosen model, then exit. |
| `--offline` | | Never use the network (also `MOSIO_OFFLINE=1`). |
| `--no-cache` | | Do not read or write the cutout cache. |
| `--progress jsonl` | | Progress lines on stderr: `{"event":"progress","frames_done":N,"frames_total":M}`, between `start` and `done` events. SIGTERM/SIGINT cancels: exit 130, `E_CANCELLED`, no partial output. |

The result is one JSON document (`mosio.cutout/1`) with the output, `key`, `cache` (`hit` or `miss`), `frames`, the model
and runtime, the parameters, the fingerprint, `alpha_blake3`, `empty_frames`, `skipped_frames`, `timing` and warnings. A
`<output>.cutout.json` sidecar holds the same.

## What the clean-up does

A per-frame matte from a network is soft and has stray blobs. After the network, in this order and in integer code only:

0. **Garbage matte** (`--keep`, `--drop`): fixed boxes, the same on every frame. They are meant to be filled in by an agent (or a person) that looked at one still of the shot and saw what should never be part of the cutout; no model is involved, so it is deterministic and costs nothing.
1. **Levels clamp** (`--clamp`).
2. **Subject selection.** The matte is binarised at 128 and split into connected components (8-neighbourhood). Each
   component scores area times a centre weight; the best one and any other with at least 35 percent of its score are
   kept (two people stay, a plant or a flag in the corner goes). Components under 0.5 percent of the frame are dropped
   whatever they score. Soft pixels within a few pixels of a kept component stay, the rest is cleared.
3. **Hole filling.** Transparent holes inside the subject that do not touch the frame border and are under 0.2 percent
   of the frame are filled.
4. **Erode** and **feather** (`--erode`, `--feather`).
5. **Edge colour decontamination.** A partly transparent pixel takes the mean colour of the opaque pixels within a few
   pixels, so the old background does not leave a dark halo. Pixels with no opaque neighbour keep their colour.
6. Pixels with alpha 0 are written as transparent black.

`--smooth` runs before step 1, on the raw mattes.

## Models and licences

Models are rows of the registry in `toolchain.lock.json` (`cutout.models`): id, file, sha256, licence, output kind
(`prob` or `logit`), input size policy, normalisation, `still_only`, minimum RAM. A new model is a new row (plus the file);
no CLI or output format changes.

| Model | Role | Licence (code and weights) | Size | Use |
|---|---|---|---|---|
| MODNet photographic portrait | `portrait` (default) | Apache-2.0 | 25.9 MB | People, video and stills. About 1 s per 1080p frame on one thread. |
| BiRefNet_lite | `subject` | MIT | 224 MB (optional download) | Objects and products, **single images only**: about 27 s per 1024x1024 image on one thread, about 6.7 GiB of memory (it refuses to start on a machine under 7 GiB: `E_CUTOUT_MEMORY`). |
| ONNX Runtime CPU 1.32.0 | runtime | MIT | 34.8 MB | Official Microsoft build, pinned by sha256. |

**Training-data caveats.** A licence on the weights does not change the licence of the data they were trained on.
MODNet is trained on public matting data sets, some of which carry research-only terms, and its benchmark mattes are
CC BY-NC-SA 4.0 (evaluation data); the weights we pin are a community ONNX export of the official checkpoint. BiRefNet is
trained on DIS5K, an academic data set of web images. Neither the Apache nor the MIT grant resolves those terms. Mosio
ships neither model in Git or in its installers: they are downloaded on first use by the user, from the pinned location.
Whether you may use the output commercially is a question for your own review of those data terms. The same open item is
listed in [`../DEPENDENCIES.md`](../DEPENDENCIES.md). Third-party notices: [`../../THIRD_PARTY_NOTICES.md`](../../THIRD_PARTY_NOTICES.md).

MediaPipe selfie segmentation is not offered yet (a faster, rougher `fast` model is planned as a registry row). RVM and
MatAnyone are not used.

**Refiners (future).** A heavier second pass (a promptable segmenter plus a matting model, for hard clips) is not
part of this command. The registry and the output are ready for it: a refiner would be a further kind of registry row
selected by a `--refine NAME` option, and the sidecar already records the model, parameters and fingerprint as objects,
so adding a `refine` entry to them changes no format.

## Install and verify

Files live under `$MOSIO_HOME/cutout` (default `.mosio-home/cutout`): `runtime/onnxruntime-1.32.0/libonnxruntime.so`,
`models/<id>/<file>`. They are downloaded on first use, or ahead of time:

```sh
mosio media cutout --fetch                   # runtime + MODNet
mosio media cutout --fetch --model subject   # BiRefNet_lite (224 MB)
scripts/bootstrap.sh --cutout [--cutout-objects]
```

Every download is checked against the sha256 in the lock before it is moved into place; the files are checked again on
every use, and `mosio doctor` reports them (`cutout.runtime_sha256`, `cutout.model.<id>.sha256`, `cutout.encoder`). Nothing
installed is shown as `info`, a wrong hash as `fail`. Downloading needs `curl`, and `unzip` for the runtime archive.

## Determinism

What is guaranteed: with `--threads 1` (the default), the same input, model, parameters and **fingerprint** give a
byte-identical alpha, frame by frame. The fingerprint is the algorithm version, the ONNX Runtime version and library hash,
the CPU class that selects its kernels (`avx512`, `avx2`, `x86-base`) and the thread count; it is part of the cache key,
so a different machine class recomputes instead of mixing results. `alpha_blake3` in the result is the hash of all final
alpha planes. The encoded WebM is also identical on the same FFmpeg build.

How: one thread, sequential execution, basic graph optimisation, no spinning. The network output is quantised onto a
fixed grid (probability to 1/4096; logits to 1/64 through a checked-in sigmoid table). Everything after it (resize,
smoothing, clamp, components, erode, feather, colour estimate) is integer code.

What is not guaranteed: results across CPU classes are not verified to be identical (they should differ by at most one
step of the grid on rare pixels, which can flip an alpha value by one); with `--threads` above 1 the library may reduce in
a different order, so no promise is made; the VP9 bytes are only reproducible on the same FFmpeg build.

## Cache

Key: BLAKE3 of the input file, the model sha256, every parameter that changes the output, the fingerprint, the FFmpeg
build and the encoder settings. WebM outputs are cached under `$MOSIO_HOME/cache/cutout`; a repeat run copies the stored
file (`"cache": "hit"`). PNG sequences and images are not cached. `--no-cache` skips the cache.

## Speed and size

Measured in a sandbox (8 vCPU Intel Xeon with AVX-512, four processes at once with one inference thread each), 1080p
source, 30 fps, default options:

| | Figure |
|---|---|
| MODNet, whole pipeline (decode, inference at 896x512, clean-up, VP9 encode) | 1.4 to 1.5 s per frame, so about 45 s of compute per second of video per core; four clips in parallel use four cores. |
| Clean-up, decontamination and encode (everything except the network) | under 0.4 s per frame at 1080p. |
| A cached repeat | about as long as copying the file. |
| BiRefNet_lite, one 1024x1024 input (`--model subject`, an image) | 29 s, 6.4 GiB peak memory. |
| Output size (WebM, crf 24) | 0.26 to 0.33 MB per second of 1080p video. |
| Install | ONNX Runtime 34.8 MB, MODNet 25.9 MB (BiRefNet_lite 224 MB if you ask for it). |

Smaller sources are faster: the network input is 512 on the short side whatever the source, so only the clean-up and
the encode scale with the picture. `--threads 4` is about three times faster on the network, with the determinism
caveat above.

## Output

WebM, VP9 `yuva420p`, constant quality (crf 24), BT.709 limited range tags, one thread, no auto alt-ref. The frame rate is
the source's average rate (a variable-rate source gets `W_CUTOUT_VFR`). HDR sources are refused
(`E_MEDIA_HDR_UNSUPPORTED`).

## Errors

| Code | Meaning |
|---|---|
| `E_CUTOUT_PARAM` | A bad option, an unknown model, a stills-only model on video, an output directory that is not empty. |
| `E_CUTOUT_FORMAT` | The output name has the wrong extension, or FFmpeg has no `libvpx-vp9`. |
| `E_CUTOUT_MODEL_MISSING` | The model is not installed and downloads are off. |
| `E_CUTOUT_MODEL_HASH` | The installed or downloaded model does not match the pinned sha256. |
| `E_CUTOUT_RUNTIME` | The ONNX Runtime library is missing, has the wrong hash, or does not load. |
| `E_CUTOUT_OFFLINE` | A download failed (no network). |
| `E_CUTOUT_INFER` | The inference helper crashed, ran out of memory, or the model output has an unexpected shape. |
| `E_CUTOUT_MEMORY` | The machine has less RAM than the model needs. |
| `E_CANCELLED` | Cancelled by SIGTERM/SIGINT; the partial output is removed. |

Warnings: `W_CUTOUT_EMPTY_MASK` (frames with no subject), `W_CUTOUT_FRAME_SKIPPED` (`--skip-empty`), `W_CUTOUT_VFR`,
`W_CUTOUT_SOURCE_ALPHA`.

## Tests

`cargo test -p mosio cutout` runs the unit tests (quantiser, sigmoid table, resize, clamp, components, erode, feather,
decontamination, registry, parameters, errors). `scripts/cutout-acceptance.sh` runs in a sandbox: install and verify,
two runs with identical alpha, cache hit and miss, probe, PNG sequence, smoothing, skip-empty, a composite render, and the
error paths; `CUTOUT_STILL=1` adds the BiRefNet still. Test clips (public domain or CC0, downloaded and hash-checked, never
committed) are listed at the top of the script.
