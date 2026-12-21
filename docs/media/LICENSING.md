# Licensing and redistribution: native media

Engineering reading of licence texts and build configurations. **Not legal advice.** Nothing here changes the
distribution strategy. The project's policy stands (docs/DEPENDENCIES.md): internal PoC, FFmpeg as a separate,
version-pinned process, and a pre-distribution review before any release. Open items are escalated at the end.

## 1. What the native media code links and runs

| Component | How used | Licence of what Mosio ships | Notes |
|---|---|---|---|
| Mosio Core (`crates/mosio`) | our code | `MIT OR Apache-2.0` | **No new Rust dependency** was added by this component (same `Cargo.lock` crates: anyhow, base64, blake3, clap, jpeg-decoder, libc, png, regex, serde, serde_json, sha2) |
| FFmpeg / ffprobe 7.1.5 (Debian `7:7.1.5-0+deb13u1`, buildconf SHA-256 `651ad1c8…` pinned) | **separate process**, explicit argv, pipes; never linked | GPL-2.0-or-later as built | Build verified in the sandbox: `--enable-gpl`, libx264, **libx265**, libass, libvpx, libdav1d, libfreetype, libharfbuzz, libfribidi, rubberband, vidstab, xvid, soxr …; **no `--enable-nonfree`** |
| Filters/encoders the native path uses | via the CLI | see right | `scale`, `format`, `showinfo`, `trim`, `setpts`, `pan`, `aresample` (`resampler=soxr`, libsoxr LGPL-2.1), `atempo`, `aformat`, **`ass` (libass ISC, FreeType FTL/GPL-2, HarfBuzz MIT, FriBidi LGPL-2.1)**, libvpx-vp9 decoder (BSD-3), H.264/HEVC decoders (LGPL parts of libavcodec); x264 (GPL-2) encode as in M2. No GPL-only *filter* from LICENSE.md is used by the native path. |
| espeak-ng 1.52.0 (Debian `1.52.0+dfsg-5`) | fixture generation only (voiceover WAV) | GPL-3.0-or-later program | Its **output audio** is not a derivative of the program. Used only to generate test assets, never at runtime. |
| libx265 (via FFmpeg CLI) | fixture generation only (the HDR refusal test file) | GPL-2.0-or-later | Not used by any Mosio render path |
| Node.js v24.22.3 | dev/test tooling in the sandbox | MIT (+ bundled notices) | Pinned by SHA-256 (`scripts/bootstrap-node.sh`) |
| npm packages (UI) | bundled into the media apps when built | React 19.3.1 (MIT), @base-ui/react 1.9.0 (MIT), class-variance-authority 0.7.1 (Apache-2.0), clsx 2.1.1 (MIT), tailwind-merge 3.7.0 (MIT), Tailwind 4.3.5 (MIT), Vite 8.3.7 (MIT, dev) | Same set and versions as `@mosio/player-react`. A full SBOM (`npm ls --all`, licence scan) is part of the pre-distribution checklist; `package-lock.json` pins the transitive tree. |
| Fonts | Inter (SIL OFL 1.1) copied into fixtures; JetBrains Mono / Space Grotesk only named in CSS (not bundled) | OFL 1.1 | as in M0 |

All fixture media is **original and synthetic** (FFmpeg lavfi sources, a stdlib Python cube renderer, espeak-ng
speech, our own SRT). No third-party footage, music or voice.

## 2. Scenarios

| Scenario | Status with the current design | Why |
|---|---|---|
| Local development (this PoC) | OK | Internal use; GPL obligations attach to distribution |
| Cloud execution (Mosio renders on its own servers) | Not a distribution of FFmpeg/x264 to users. GPL distribution duties are generally not triggered by SaaS use. **Codec patents are a separate question** (H.264/AAC/HEVC encoding and decoding as a service) | Needs counsel + patent review before launch (pre-distribution checklist) |
| Redistribution to desktop users (Mosio desktop app bundling FFmpeg) | **Blocked** until the pre-distribution review. Bundling the GPL FFmpeg build next to a proprietary app as a separate executable is the commonly cited "mere aggregation" pattern, but it still carries GPL obligations for the FFmpeg binary itself (source offer, notices), and x264/x265 make it GPL. | Options: (a) ship an **LGPL FFmpeg build** (no `--enable-gpl`: no x264/x265/GPL filters; H.264 encode via a commercial x264 licence, OpenH264 or hardware encoders); (b) ask users to install FFmpeg; (c) keep GPL FFmpeg and comply with GPL for that binary. Patent licences apply in every option. |
| Container image or appliance given to customers (or published) | **This is distribution.** The image contains Debian's `ffmpeg` built with `--enable-gpl` (x264, x265, rubberband, vidstab, xvid, …): GPL-2 source and notice duties apply to FFmpeg and to every GPL library in the image | Ship a minimal pinned FFmpeg (`--disable-everything` + an allowlist of decoders/demuxers/filters, LGPL) with H.264 encode via a commercial x264 licence, OpenH264 or hardware encoders, or meet the GPL duties for the image. `mosio doctor` already records the buildconf hash; refusing an unpinned build at runtime is an open item |
| A persistent decoder worker linked to libav* | GPL program if it links Debian's libav*; source obligations apply as soon as it ships | Same choice as above (LGPL build or GPL compliance) |
| Linking libav* in-process (avio, rsmpeg, ffmpeg-next) | **Not done, not recommended** | Debian's `libavcodec61` is itself a GPL build. Linking it makes a GPL combined work, which conflicts with a proprietary Mosio licence on distribution. It would require our own LGPL build, dynamically linked. This would need a licensing-policy change and is not decided here. |

## 3. Codec patents (not resolved here)

H.264 (x264 encode, decode), AAC (encode), HEVC (decode of phone footage; the fixture HDR test) and their pools are
outside the scope of copyright licences. A pure-Rust decoder would not remove patent exposure either. This stays on the
pre-distribution checklist ("Codec patent obligations (H.264, AAC)"), and **HEVC is added** to it by this component because native
footage import makes HEVC decode a realistic path (smartphones).

## 4. Open decisions (not taken here)

1. Add **HEVC** (decode) to the codec-patent review item.
2. If a desktop distribution is planned, decide between an LGPL FFmpeg build (and an H.264 encoder strategy) and a GPL
   compliance path *before* the media engine is productised. The native media code works with either: it only uses
   filters that exist in an LGPL build, except that **x264** (GPL) is the H.264 encoder in M2's encoder too.
3. libass, soxr, FreeType, HarfBuzz and FriBidi notices must be in the NOTICE/SBOM if the ass filter ships.
4. The UI apps' bundled npm dependencies need the SBOM + notices step of the pre-distribution list before any external hosting.
