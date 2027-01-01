# Reproducibility guarantees

Mosio makes three different reproducibility claims. They have different strengths and are checked by different
tools. Identical encoder settings do **not** by themselves guarantee identical compressed bytes across hardware and
software environments, and nothing here claims that.

| Level | What is identical | Under which conditions | Checked by | Status |
|---|---|---|---|---|
| 1. Source fixtures | file bytes (SHA-256) of every generated fixture asset | same pinned FFmpeg build (`toolchain.lock.json` → `ffmpeg.buildconf_sha256`), same `fonts-inter` package, single-threaded encode | `scripts/gen-assets.sh` against `fixtures/assets.lock` | verified identical on 1, 2 and 8 CPUs (same host type, x86-64) |
| 2. Rendered pixels | raw RGBA of every frame (BLAKE3 per frame) and mixed PCM | same Chromium binary (SHA-256 pinned), same flags and page runtime (all in the renderer fingerprint), same inputs | `mosio oracle hash/compare`, `scripts/stress-frames.sh`, `mosio frames` | verified within the pinned toolchain on x86-64 sandboxes under load and in any frame order. **Not yet verified** across CPU microarchitectures or GPU raster (Phase 3 benchmark plan) |
| 3. Encoded bitstreams | bytes of the output video | same FFmpeg/x264/libvpx build, same preset (threads are part of the preset key, default 2), `+bitexact` flags | not a gate: the oracle compares decoded frames and PCM, never container bytes | expected on the same build; **no claim** across builds, distributions or architectures |

## Level 1: source fixtures
- Images and audio come from FFmpeg `lavfi` expressions. Video fixtures are encoded with libvpx-vp9 and libx264.
- `-threads` is positional in FFmpeg: before `-i` it sets decoder/filter threads, after `-i` encoder threads.
  `gen-assets.sh` pins both to 1, plus `-filter_threads 1`.
- Until 2026-11-24 only the input side was pinned, so x264 picked its thread count from the host CPU count.
  `demo-h264.mp4` then differed between a 2-CPU and an 8-CPU host. The lock was regenerated with single-threaded
  encoding, and the result is identical on 1, 2 and 8 CPUs.
- `gen-assets.sh` warns when the FFmpeg build differs from the lock and refuses `--update-lock` in that case. With
  another FFmpeg build, the encoded video fixtures are expected to differ, and possibly the `geq`-generated
  images too.
- Fonts are copied byte for byte from the pinned Debian package.

## Level 2: rendered pixels (the guarantee Mosio is built on)
- Time comes only from the frame number. Each scene renders under canonical history (one sequential run per page),
  every frame through `HeadlessExperimental.beginFrame`, with the compositor flags listed in `ARCHITECTURE.md`.
- The page sees a virtual clock: `performance.now()`, `Date.now()`, `new Date()`, `requestAnimationFrame` timestamps and
  timers all read the time of the frame being rendered (`performance.timeOrigin + performance.now()` equals
  `Date.now()`, from a fixed epoch). The clock does not move while a frame is drawn, so code that times itself inside a
  scene (`const t0 = performance.now(); draw(); performance.now() - t0`) always measures 0 ms. See "Profiling a slow
  scene" in TROUBLESHOOTING.md for how to time one.
- The renderer fingerprint covers the Chromium version and binary hash, every flag, the page runtime and the
  capture mode. It is part of every cache key, so a change to any of them can never reuse old pixels.
- JPEG capture (`--capture jpeg:Q`) is deterministic for the same toolchain but lossy, and it is a different
  fingerprint.
- **Open:** SwiftShader on a different CPU microarchitecture (e.g. AVX-512 vs AVX2 code paths) and any GPU raster
  path must be measured before they are claimed equal. GPU raster is expected to differ and would get its own
  fingerprint.

### Videos drawn by mnext
- mnext (`mosio render`'s default engine where it is installed) draws the same frames on every Linux machine only when
  it draws on the processor. WebGL is the exception: by default (`--gl auto`) it is drawn on the graphics card where a
  Linux machine has one that works, and there Skia draws the rest of such a page too. Two cards, or two drivers of one
  card, can give slightly different pixels, as a card and the processor do. A shader that makes noise of the last digits
  of a sine (`fract(sin(x) * 43758.5453)`) gives another pattern altogether, in any browser too. Pages without WebGL are never drawn on the
  card.
- `mosio render --gl cpu`, or `MNEXT_GL_DEVICE=cpu`, keeps WebGL on the processor (SwiftShader). Use it where the
  frames of one machine are compared with those of another. What is open above about processors of different
  generations is open here too.
- The result says which it was: `execution.renderer.webgl` is `gpu` or `swiftshader`, and `webgl_renderer` names the card and
  its driver.
- macOS (Metal) and Windows (Direct3D 11) draw WebGL on the card, and nothing is claimed across machines there.

## Level 3: encoded bitstreams
- Segments are encoded with explicit argv, `+bitexact`, a fixed thread count and closed GOPs, then concatenated by
  stream copy.
- Incremental renders are verified by comparing decoded frames and PCM with a clean render (the oracle), not file
  bytes. This is deliberate: bytes depend on the encoder build, and a correct incremental render must not fail
  because an encoder was upgraded.
- Cache keys include the FFmpeg build id, so an encoder change re-encodes instead of mixing segments from two
  builds.

## Determinism canary on a GPU
Each scene run re-renders one frame on a fresh page and compares it with the sequential run.
- CPU/SwiftShader profiles are exact: any differing byte fails with `E_NONDETERMINISTIC`.
- `renderer.canary: "auto"` (the default) on a hardware GPU profile compares bytes first. The tolerance is at most
  0.1% of pixels with a channel off by more than 2/255, PSNR at least 50 dB, no channel off by more than 32/255.
  - When no channel is off by more than 2/255 (driver noise such as a few dozen pixels 1/255 apart), the frame is
    accepted within the tolerance at once: such a difference is invisible whatever caused it.
  - A larger difference goes to a second fresh page: when it also disagrees with the first fresh page, the GPU is not
    repeatable and the frame is accepted within the tolerance. If it matches, the scene run is the odd one out (state
    carried across frames) and the render fails.
- A frame accepted within the tolerance adds `W_CANARY_WITHIN_TOLERANCE` to the render's `warnings` (and a `warning`
  progress event) with the measured numbers and the renderer identity.
- `renderer.canary: "tolerance"` applies the tolerance directly; `"exact"` never relaxes.
- The render report's `execution.determinism` says `within tolerance`, with the measured numbers per frame, the
  tolerance and the renderer identity (Chromium version, GPU name and driver). It never says bit-exact for such a frame.
- On failure the frames and diff are written to `<output file name>.canary/` (for example `out.mp4.canary/`).
