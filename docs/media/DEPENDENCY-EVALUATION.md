# Native media dependency evaluation and decision

Inputs: a review of each candidate (versions and licences) and decode measurements (median of 3 runs, §"Criteria").

## Candidates (inspected 2026-11-24)

| Candidate | Inspected | Licence | FFmpeg | Verdict |
|---|---|---|---|---|
| **FFmpeg CLI subprocess** (as built in M2) | Debian `7:7.1.5-0+deb13u1`, buildconf SHA-256 pinned | GPL-2.0+ binary, run as a separate process | 7.1.5 | **Selected** |
| avio `ff-decode` / `ff-render` | `itsakeyfut/avio@453c67b`, 0.18.4 | MIT OR Apache-2.0 | 7.x–8.x, dynamic link only | Not adopted: links system libav* (GPL on Debian); 8 months old, one maintainer, 211 open issues. Its `ff-decode` primitive is usable without the editing state and is a good **API reference** (exact SeekMode, pooled frames, `Timestamp{pts,time_base}`) |
| rsmpeg | `larksuite/rsmpeg@b21fcfd`, 0.18.0+ffmpeg.8.0 | MIT | ≤ 8.0 | Not adopted: no commits since 2025-08, no interrupt callback wrapper |
| ffmpeg-next | `zmwangx/rust-ffmpeg@a1d6fed`, 9.1.0 | WTFPL (not OSI) | 3.4–9.1 | Not adopted in the Core; **the candidate for a future out-of-process decoder worker** (interrupt callbacks, zero-copy frames, active ports; README says maintenance-only) |
| FilmCraft / craft-libs | `storytold/filmcraft@ba6fe10`, `storytold/craft-libs@249a41b` | MIT OR Apache-2.0 | none (pure Rust) | Watch: `unsafe_code = "forbid"` is the only in-process crash-safety story, but the libraries are 6–8 weeks old with no tags, H.264 is 8-bit 4:2:0 progressive only, and codec patents are unchanged |
| wgpu | `gfx-rs/wgpu@183f1a5`, 30.0.2 | MIT OR Apache-2.0 | n/a | The GPU compositor layer when one is built (software fallback via lavapipe; `pollster`, no tokio). Not added now |
| libass | `libass/libass@841c525`, 0.17.5 | ISC | via FFmpeg `ass` (enabled in Debian; the `subtitles` filter is not used because it opens caption files with a demuxer) | Used out of process through FFmpeg; no direct binding (0.17.5 fixed two OOB CVEs, another argument for process isolation) |

## Criteria, measured where possible

| Criterion | CLI subprocess (selected) | In-process binding (ffmpeg-next experiment) |
|---|---|---|
| Frame-accurate seek | **Verified per frame** (showinfo pts vs index): 0 mismatches in NM-A4 (160 seeks) and the benchmark (360 seeks) | Possible, but the naive loop mis-picked 1 frame per run on VFR; needs the same verification |
| VFR | Packet-index + sample-and-hold; parity-tested with the browser rule | Same work needed |
| Alpha | VP9 alpha (forced libvpx), ProRes 4444, PNG; tested | Same decoders |
| Audio sample accuracy | Decoded to f32 and placed by sample in Rust; NM-A8, NM-A11 | Same |
| Latency | +30–40 ms per decoder start (measured) | Lower (measured) |
| Throughput | 166–399 fps at 1080p/720p sequential (single decoder) | Not comparable in the experiment |
| Memory / copies | One pipe copy per frame (decoder child ~125–165 MB RSS) | Zero-copy possible |
| Cancellation | Kill the process; render cancellation proven | Cooperative (interrupt callbacks) |
| Process isolation | A crash or hang in libavcodec/libass kills a child only | Takes down the Core |
| Licence | Unchanged: separate process | Debian libavcodec61 is GPL: combined work → needs our own LGPL build and a policy change |
| Cross-platform | Ship/locate one binary | libclang, pkg-config/vcpkg, ABI pinning per FFmpeg major |
| Integration | std-only Core, no new crates | New C toolchain dependency in the Core build |

## Decision

1. **Keep FFmpeg as a separate process** for decode, encode, captions and audio decode. It is the only option that
   keeps the documented distribution policy (docs/DEPENDENCIES.md) without a licensing change, isolates crashes (malformed user footage is the normal input of a media
   engine), and cancels by kill. Frame accuracy is achieved by verification, which the in-process path would need too.
2. **The measured cost is latency (30–40 ms per decoder start)**, which matters for interactive scrubbing, not for
   export (decoders are reused within a window). If the Studio needs faster random access, the next step is a
   **persistent decoder worker process** (Mosio-owned, possibly on ffmpeg-next) speaking a frame protocol over a pipe.
   That removes the spawn cost and keeps crash isolation. Linking Debian's libav* makes that worker itself a GPL
   program, with source obligations as soon as it is distributed (docs/media/LICENSING.md).
3. **No new Rust dependency in the Core.** The compositor, mixer, captions parser and artifact contract use only
   crates already in `Cargo.lock`.
4. **Compositor on CPU now, wgpu later.** Measured 1.8× slower than an FFmpeg filter graph doing the same layer work;
   the optimisation order (bit-identical fast paths first) is tracked separately. No GPU dependency is mandatory.

