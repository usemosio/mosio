# Dependencies and distribution status

Exact versions and hashes live in `toolchain.lock.json`; `mosio doctor` verifies them on every machine.
**Mosio's own code is licensed `MIT OR Apache-2.0`** (see `LICENSE-MIT` and `LICENSE-APACHE`). The components below are
third-party and keep their own licences. None of them is vendored in Git: each is downloaded by the user at first run
(or on demand) from a pinned URL and verified by SHA-256, so none is relicensed or redistributed under Mosio's licence.
**Status: the open items below (browser redistribution terms, FFmpeg/codec obligations, SBOM) are still tracked, but the
choice of Mosio's own licence no longer blocks publishing.**

| Component | Version (pinned) | How it is used | Licence (as built) | Distribution status |
|---|---|---|---|---|
| chrome-headless-shell (Chrome for Testing) | 158.0.8127.88, zip + binary SHA-256 | external executable, downloaded on demand, unmodified | Chromium BSD-3-Clause + bundled third-party notices (`LICENSE.headless_shell`) | **Open:** CfT redistribution terms, CfT "trusted content / testing" limitation, Chromium security-update cadence (~4 weeks) |
| FFmpeg | Debian `7:7.1.5-0+deb13u1`, buildconf SHA-256 pinned | separate process, explicit argv, pipes | **GPL-2.0-or-later** (`--enable-gpl`, libx264, many GPL/LGPL libs) | **Open:** GPL obligations, LGPL+OpenH264 alternative, codec patents (H.264/AAC). Separate-process use does *not* by itself settle these |
| ONNX Runtime CPU (optional, cutout) | 1.32.0, official nuget package and library SHA-256 pinned | shared library loaded by the helper process `mosio __infer` | MIT (+ bundled third-party notices) | Downloaded on demand, unmodified, not in Git. Notices: `THIRD_PARTY_NOTICES.md` |
| wav2vec2 XLSR Indonesian CTC, 8-bit ONNX (optional, `mosio models pull align-id`) | `nauvalwastaken/wav2vec2-large-xlsr-indonesian-onnx` rev 6d49646, `onnx/model_quantized.onnx` (317,405,960 bytes), SHA-256 `5e40e9e6fb5c8a6fd672b1561e69dbb8d21d5491ec4e7019a961e53cae35fe73` pinned in `crates/mosio/src/models.rs` | model file read by the helper `mosio __ctc` on the ONNX Runtime library above | Apache-2.0 (declared by the conversion and by the original `indonesian-nlp/wav2vec2-large-xlsr-indonesian`; XLSR-53 base is Apache-2.0) | Never downloaded implicitly; only `mosio models pull`. **Open:** the conversion is a third-party community upload (the weights match the original: word times from this file and from the fp32 original agree to within 11 ms on the clips we checked); training data is Common Voice (CC0) and other public Indonesian speech sets, which we have not audited. Consider mirroring the file in the release packs |
| MODNet portrait ONNX (optional, cutout) | Xenova/modnet fa2fa54, SHA-256 pinned | model file read by the helper | Apache-2.0 | **Open:** training-data terms (some public matting data sets are research-only; benchmark mattes CC BY-NC-SA); community ONNX export of the official weights |
| BiRefNet_lite ONNX (optional download, cutout stills) | onnx-community rev de15b22, SHA-256 pinned | model file read by the helper | MIT | **Open:** trained on DIS5K (web images, academic data set) |
| Curated SFX pack (optional download, `mosio media sfx`) | `sfx` in the lock: zip SHA-256 and catalogue SHA-256 pinned; built by `scripts/sfx-pack.py` from the platform sound bank at a pinned commit | FLAC files copied into projects as audio assets; never executed | earshot MIT; Kenney audio packs CC0 1.0 (licences, `NOTICE` and `CREDITS.md` inside the pack) | Downloaded on demand from a **temporary URL** (permanent public location still to be chosen); no open licence items |
| FFmpeg static build (npm install) | 7.0.2 (John Van Sickle build, repackaged by eugeneware/ffmpeg-static b6.1.1); gz, binary and buildconf SHA-256 pinned in `ffmpeg.static` | separate process, downloaded by `mosio setup` into `$MOSIO_HOME/ffmpeg/bin`; **never inside the npm tarballs** | GPL-3.0-or-later (`--enable-gpl --enable-version3`, libx264, libx265, ...) | Downloading on the user's machine means Mosio does not redistribute it (FFmpeg's GPL does not attach to Mosio's MIT/Apache code, which only runs it as a separate process); the licence text is saved next to the binary. **Open:** the same GPL, codec-patent and LGPL-alternative review as the Debian build; bundling it in a Mosio tarball would make Mosio a distributor (source offer) and is deliberately not done |
| x264 | Debian `libx264-164 2:0.164.3108+git31e19f9-2+b1` | via FFmpeg | GPL-2.0-or-later | **Open:** not cleared for distribution |
| git (optional, `mosio git export` / `import`) | whatever `git` is on PATH (or `MOSIO_GIT`); no version is pinned | separate process (`git fast-import`, `rev-list`, `cat-file`, `ls-tree`, `update-ref`), run with the user's git configuration switched off | GPL-2.0-only | Not bundled or downloaded: the user's own git. No crate is added for the bridge (cargo feature `git-bridge`). `git lfs` is not needed to export or import; it is only needed to push the exported objects |
| GSAP | 3.15.1 (npm tarball + file SHA-256) | **optional** adapter, served at `/_lib/gsap@3.15.1/` only to projects that declare it | GSAP Standard "no charge" licence (Webflow) | **Cleared:** GSAP's Standard licence was reviewed and is fine for Mosio; only Webflow-like no-code builders are restricted, and Mosio is not one. The built-in camera may use its eases |
| Inter / Inter Display fonts | Debian `fonts-inter 4.1+ds-1` | copied into fixture assets by `gen-assets.sh` | SIL OFL 1.1 | fixtures only |
| espeak-ng | Debian `1.52.0+dfsg-5` | **fixture generation only** (voiceover WAV for the native-media demo) | GPL-3.0-or-later program; output audio is not a derivative | fixtures only |
| Node.js + npm packages | Node ≥ 22.12 (`engines`; E2B runs use the template's v22.23.5, `scripts/bootstrap-node.sh` pins v24.22.3 for other hosts), `package-lock.json` | media UI packages and apps (sandbox only) | Node MIT; React/Base UI/clsx/tailwind-merge MIT, cva Apache-2.0 (see docs/media/LICENSING.md) | **Open:** SBOM + notices before any hosting |
| Rust crates | `Cargo.lock` (anyhow, blake3, clap, hmac, serde, serde_json, sha2, similar, zstd + transitive) | linked | MIT / Apache-2.0 (blake3 also CC0) | needs an SBOM + notices file before release |

| Three.js | 0.187.0 (npm tarball + file SHA-256) | **optional**, served at `/_lib/three@0.187.0/` to 3D projects; the Mosio adapter `crates/mosio/src/adapters/mosio-three.js` is Mosio's own code and imports it | MIT | Downloaded on demand, never in Git or the npm tarballs |
| Registry items (`mosio registry`, optional download) | pack SHA-256 pinned in the lock | HTML + GSAP scenes, fonts and icons copied into projects | **per item** (MIT, Apache-2.0, ISC, SIL OFL 1.1 for fonts, CC0); each item carries its own licence and `NOTICES/` in the pack has the texts | Not covered by Mosio's licence; see `THIRD_PARTY_NOTICES.md` |
| Converted motion primitives (`primitives/`) | in Git | converted from MIT/Apache-2.0 catalogues | per-primitive `source` block, texts in `THIRD_PARTY_NOTICES.md` | Attribution and notices kept; compatible with MIT OR Apache-2.0 |

| zstd (Rust crate, `zstd` 0.13 and `zstd-sys`) | `Cargo.lock` | text blobs of a revision are stored compressed (`.z`) and packed records may be; statically linked | crate MIT; bundled Zstandard C library BSD-3-Clause (offered under BSD or GPL-2.0; Mosio takes it under BSD-3-Clause); `cargo deny` gates it | none; permissive |
| ureq (Rust crate, `ureq` 3.5.2 with `rustls`, default features off) | `Cargo.lock` (pinned `=3.5.2`) | blocking HTTP client of `mosio push`, `fetch`, `pull`, `clone` and `fsck --remote` against an `http(s)://` remote; also pulled in by the telemetry crate through sentry, so the lock gains no package | MIT OR Apache-2.0; rustls Apache-2.0 / ISC / MIT; webpki-roots CDLA-Permissive-2.0; `cargo deny` gates it | none; permissive |
| Content-defined chunking and pack format | `crates/mosio/src/chunk.rs`, `pack.rs` | Mosio's own code: a gear-hash chunker with normalized masks following the published FastCDC paper (no third-party code; gear table derived from BLAKE3 with a fixed key) and its own pack and index layout | MIT OR Apache-2.0 | none |

## Observed behaviour (pinned toolchain)
- CfT 158.0.8127.88 decodes both VP9 and **H.264** `<video>` (`canPlayType` "probably", 1920x1080 decoded). H.264 use still needs the patent/licence review.
- WebGL renders on SwiftShader, but Chromium logs that the *automatic* software-WebGL fallback is deprecated and asks for
  `--enable-unsafe-swiftshader` "for trusted content". Mosio sets it explicitly and records it in the renderer fingerprint; it lowers isolation, so untrusted
  compositions must run in an isolated environment.
- WebGPU: no adapter in this container (the W4 probe scene reports it visibly).
- Chromium runs with `--no-sandbox` by default (so it also starts as root); `MOSIO_SANDBOX=1` turns its sandbox on, which needs an unprivileged user.

## Pre-distribution review checklist (all must be closed before any public release)
- [ ] Browser binary redistribution and supported production use; CfT trusted-content limitation
- [ ] Chromium security update policy and Mosio's upgrade cadence
- [ ] FFmpeg and x264 compliance (or LGPL build + alternative encoder)
- [ ] Codec patent obligations (H.264, AAC, and HEVC decode for imported phone footage)
- [ ] libass/FreeType/HarfBuzz/FriBidi/soxr notices if native captions/resampling ship (docs/media/LICENSING.md)
- [x] GSAP and Webflow licence restrictions (reviewed: the Standard licence is fine for Mosio; only Webflow-like no-code builders are restricted)
- [ ] Third-party notices and SBOM
- [x] Mosio's own software licence: `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`)
