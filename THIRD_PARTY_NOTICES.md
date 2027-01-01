# Third-party notices

Mosio's own code is covered by the licence in the repository. The components below are downloaded by the user, never
stored in Git, unless a section says that they are part of a released package. Exact versions and hashes are in
`toolchain.lock.json`. Dependency and distribution status is tracked in
[`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md).

## Revision merge (`mosio merge`)

### similar

Linked Rust crate (`similar` 2.x, Apache-2.0): the sequence diff under the three-way merge of scene bodies, JSON arrays
and text lines. Copyright (c) Armin Ronacher and contributors. Licensed under the Apache License, Version 2.0
(`LICENSE-APACHE` in this repository carries the text); the crate has no dependencies of its own in this build.

## Speech to text (`mosio media transcribe`)

whisper.cpp (MIT, Copyright (c) the ggml authors) is compiled into the release binary through the `whisper-rs` crate
(Unlicense). The Whisper model weights (MIT, Copyright (c) OpenAI), in the ggml conversions published in
`ggerganov/whisper.cpp`, are not bundled: the user downloads one with `mosio models pull`, and the sha256 is pinned in
`crates/mosio/src/models.rs`.

### Word aligner model

The optional Indonesian aligner (`mosio models pull align-id`) is `indonesian-nlp/wav2vec2-large-xlsr-indonesian`
(Apache-2.0; fine-tuned from Facebook's XLSR-53 wav2vec2, Apache-2.0, on Common Voice, CC0), in an 8-bit ONNX conversion
published as `nauvalwastaken/wav2vec2-large-xlsr-indonesian-onnx` (Apache-2.0). It is not bundled; the file is
pinned by sha256 and revision in `crates/mosio/src/models.rs` and runs on the ONNX Runtime library below.

## Cutout (`mosio media cutout`)

### ONNX Runtime

Microsoft ONNX Runtime 1.32.0, CPU build for Linux x86-64, from the official `Microsoft.ML.OnnxRuntime` package on
nuget.org. Licence: MIT, Copyright (c) Microsoft Corporation. The package carries `LICENSE` and `ThirdPartyNotices.txt`
for the libraries bundled in it. Used as a shared library loaded by a separate helper process.

### MODNet

MODNet, "Is a Green Screen Really Necessary for Real-Time Portrait Matting?" (Ke et al.). Code and models: Apache-2.0
(https://github.com/ZHKKKe/MODNet). The pinned file is the ONNX export of the photographic portrait matting weights
published as `Xenova/modnet` (licence field: apache-2.0), revision fa2fa546. Apache-2.0 requires the licence text and this
notice to be kept with any redistribution. Training-data caveat: see `docs/media/CUTOUT.md`.

### BiRefNet_lite (optional download)

BiRefNet, "Bilateral Reference for High-Resolution Dichotomous Image Segmentation" (Zheng et al.). Code and weights: MIT
(https://github.com/ZhengPeng7/BiRefNet). The pinned file is the ONNX export published by `onnx-community`
(`BiRefNet_lite-ONNX`, MIT), revision de15b22. Trained on DIS5K; see `docs/media/CUTOUT.md`.

## Renderer without a browser (`mosio render --engine`, `mnext`)

The packages for Linux x64, macOS (Apple silicon and Intel) and Windows x64 carry the `mnext` program (`experiments/mnext`,
`mnext.exe` on Windows) and, in `bin/gl`, the libraries it draws WebGL with. Everything below except the libraries in `bin/gl` and the Visual C++ runtime is compiled into the program. The full licence and notice texts
are in `packaging/mnext-licenses/` in this repository and in `bin/mnext-licenses/` in the package.

### V8

The JavaScript engine, version 12.9.202.13, in the prebuilt library of the `v8` crate 0.106.0 (the bindings are MIT,
Copyright the Deno authors). V8: BSD-3-Clause, Copyright the V8 project authors. It contains code under other terms:
fdlibm (Sun Microsystems, permissive), the Strongtalk assembler (Sun Microsystems, BSD-3-Clause), a UTF-8 decoder
(MIT, Bjoern Hoehrmann), HalfSipHash (CC0 1.0), the Valgrind client header (BSD-style), FP16 (MIT), Abseil (Apache-2.0),
libc++ and libc++abi (Apache-2.0 with LLVM exceptions), zlib (zlib licence) and ICU (Unicode licence).

**LGPL code.** V8's sine and cosine routines come from the GNU C Library (`v8/third_party/glibc`), Copyright Free
Software Foundation, Inc., LGPL-2.1-or-later, and are statically linked into `mnext`. The licence text, and where the
source is and how to rebuild with a modified version, are in `packaging/mnext-licenses/`.

### ICU data

`icudtl.dat` from the `deno_core_icudata` crate 0.73.0 (MIT, the Deno authors), compiled into the program. The data is
ICU's, under the Unicode licence, Copyright Unicode, Inc.

### Skia

The 2D graphics library, milestone 157, in the prebuilt library of the `skia-bindings` and `skia-safe` crates 0.157.0
(MIT, rust-skia). Skia: BSD-3-Clause, Copyright Google Inc. Compiled into that library: libpng (PNG Reference Library
licence), libjpeg-turbo (IJG, BSD-3-Clause and zlib licences; this software is based in part on the work of the
Independent JPEG Group), zlib (zlib licence), Expat (MIT), Wuffs (Apache-2.0) and skcms (BSD-3-Clause, with its own notice). FreeType and
Fontconfig are the system's shared libraries on Linux and are not bundled; on macOS and Windows Skia uses the system's
own font libraries instead.

### Blitz and the other modified engine crates

Eight crates from crates.io are distributed in modified form: `blitz-dom`, `blitz-paint` and `stylo_taffy`
0.3.0-beta.8 (Blitz, DioxusLabs), `anyrender_skia` 0.14.0 and `anyrender_svg` 0.17.0 (AnyRender, DioxusLabs), `taffy`
0.17.0 (block, flex and grid layout), `parley` 0.14.0 (text layout, the Linebender authors) and `stylo` 0.26.0 (CSS, the
Servo project). The modifications are the patch files in `experiments/mnext/engine-fixes/`, applied by
`experiments/mnext/scripts/vendor.sh`; `engine-fixes/README.md` says what each does. `taffy` is MIT; `stylo` is MPL-2.0;
the others offer MIT OR Apache-2.0 (`stylo_taffy` also MPL-2.0) and are taken under MIT.

### Stylo, selectors and other MPL-2.0 code

`stylo`, `stylo_atoms`, `stylo_dom`, `stylo_static_prefs`, `stylo_traits`, `selectors`, `cssparser`, `to_shmem`,
`app_units`, `dtoa-short` and `uluru`, Copyright the Servo project and the other authors of each crate, and the default
style sheet and bullet font of `blitz-dom` (from Mozilla's Gecko), are under the Mozilla Public License 2.0. Their source
is published on crates.io at the versions in `Cargo.lock`. The modified files are in `stylo` and in `blitz-dom`'s
`assets/default.css`; the modifications are `experiments/mnext/engine-fixes/stylo.patch` and `blitz-dom.patch`, and stay
under the MPL 2.0.

### Hyphenation dictionaries

The files in `experiments/mnext/engine-data/hyb/` are the ones Chromium ships, unchanged, compiled into the program.
They come from the TeX hyph-utf8 patterns; each has its own permissive licence (Unicode, MIT, BSD-3-Clause and similar).
Their copyright holders and texts are in `engine-data/hyb/LICENSE.txt`, copied into the package as `HYPHENATION.txt`.

### ANGLE and SwiftShader

On Linux `bin/gl` holds ANGLE (BSD-3-Clause, the ANGLE project authors), SwiftShader (Apache-2.0, the SwiftShader authors)
with LLVM inside it (Apache-2.0 with LLVM exceptions) and the Khronos Vulkan-Loader (Apache-2.0).
`bin/gl/LICENSE.angle`, `bin/gl/LICENSE.swiftshader` and `bin/gl/LICENSE.llvm` carry the first three licences. ANGLE and
SwiftShader are modified: the changes are the patches in `experiments/mnext/gl-driver/` of https://github.com/usemosio/mosio.

On macOS and Windows it holds ANGLE alone, which draws through the system's Metal and Direct3D 11. Compiled into those
libraries: zlib (zlib licence), Abseil (Apache-2.0), libc++ and libc++abi (Apache-2.0 with LLVM exceptions). The licences
are the `bin/gl/LICENSE.*` files. Microsoft's `d3dcompiler_47.dll` is not in the package: Windows has it.

### Visual C++ runtime (Windows)

`bin/msvcp140.dll`, `bin/vcruntime140.dll` and `bin/vcruntime140_1.dll`, Copyright Microsoft Corporation, unmodified, from
the `VC/Redist` folder of the Visual Studio that linked `mnext.exe`. They are Distributable Code under the Microsoft
Software License Terms for Visual Studio (https://visualstudio.microsoft.com/license-terms/) and may be passed on only
with a program that needs them, as here with `mnext.exe`. They are not under Mosio's licence.

### Other Rust crates

The Rust standard library (MIT OR Apache-2.0, the Rust project contributors) and these crates are linked into the
program, grouped by the licence each declares (the crates above are included). Copyright holders are in their licence
files, gathered in `packaging/mnext-licenses/RUST-CRATES.txt`. The list is that of the Linux program; the crates that only
the macOS and Windows programs have (`objc2` and its framework crates; `windows`, `windows-sys` and the crates they are
made of, `glutin_wgl_sys` and `wgpu-core-deps-windows`; all MIT, Apache-2.0 or a choice with one of them) are in
`packaging/mnext-licenses/RUST-CRATES-MACOS-WINDOWS.txt`.

- MIT OR Apache-2.0 (138): `accesskit`, `allocator-api2`, `anyrender`, `anyrender_skia`, `anyrender_svg`, `arrayvec`,
  `ash`, `ash-window`, `atomic_refcell`, `base64`, `bit-set`, `bit-vec`, `bitflags`, `blitz-dom`, `blitz-html`,
  `blitz-paint`, `blitz-traits`, `cfg-if`, `color`, `concurrent-queue`, `core_detect`, `cpufeatures`, `crc32fast`,
  `crossbeam-deque`, `crossbeam-epoch`, `crossbeam-utils`, `data-url`, `debug_timer`, `dtoa`, `either`, `equivalent`,
  `euclid`, `fdeflate`, `fearless_simd`, `filtra`, `filtra_core`, `filtra_kernels`, `filtra_types`, `flate2`,
  `font-types`, `fontique`, `form_urlencoded`, `gif`, `gpu-allocator`, `half`, `hashbrown`, `html5ever`, `http`,
  `idna`, `idna_adapter`, `image`, `image-webp`, `image_filters_types`, `indexmap`, `itertools`, `itoa`,
  `keyboard-types`, `kurbo`, `libc`, `linebender_resource_handle`, `lock_api`, `log`, `markup5ever`, `memmap2`,
  `mime`, `naga`, `naga-types`, `num-integer`, `num-traits`, `num_cpus`, `oaty`, `once_cell`, `parking_lot`,
  `parking_lot_core`, `parlance`, `parley`, `parley_data`, `parley_engine`, `parley_web`, `peniko`,
  `percent-encoding`, `pin-project-lite`, `png`, `pollster`, `polycool`, `presser`, `profiling`, `quick-error`,
  `rand`, `rand_core`, `rayon`, `rayon-core`, `read-fonts`, `renderdoc-sys`, `resvg`, `roxmltree`, `rustc-hash`,
  `scopeguard`, `serde`, `serde_core`, `serde_json`, `servo_arc`, `simdutf8`, `simplecss`, `siphasher`, `skrifa`,
  `smallbitvec`, `smallvec`, `smol_str`, `stable_deref_trait`, `static_assertions`, `string_cache`,
  `stylo_malloc_size_of`, `svgtypes`, `tendril`, `thin-vec`, `thiserror`, `unicode-bidi`, `unicode-script`,
  `unicode-vo`, `unicode-width`, `url`, `usvg`, `utf8_iter`, `utf_types`, `uuid`, `web_atoms`, `weezl`, `wgpu`,
  `wgpu-core`, `wgpu-core-deps-linux-android-bsd`, `wgpu-hal`, `wgpu-naga-bridge`, `wgpu-sync`, `wgpu-types`,
  `xml5ever`
- MIT (35): `bytes`, `color_quant`, `core_maths`, `deno_core_icudata`, `derive_more`, `dlib`, `float-cmp`, `harfrust`,
  `html-escape`, `imagesize`, `libm`, `new_debug_unreachable`, `ordered-float`, `parley_emoji`, `phf`, `phf_shared`,
  `pico-args`, `precomputed-hash`, `rgb`, `simd-adler32`, `skia-bindings`, `skia-safe`, `strict-num`, `strum`,
  `taffy`, `tracing`, `tracing-core`, `v8`, `void`, `wayland-sys`, `wuff`, `x11-dl`, `xmlwriter`,
  `yeslogic-fontconfig-sys`, `zmij`
- Unicode-3.0 (21): `icu_casemap`, `icu_casemap_data`, `icu_collections`, `icu_locale_core`, `icu_locale_fallback`,
  `icu_locale_fallback_data`, `icu_normalizer`, `icu_normalizer_data`, `icu_properties`, `icu_properties_data`,
  `icu_provider`, `icu_segmenter`, `icu_segmenter_data`, `litemap`, `potential_utf`, `tinystr`, `writeable`, `yoke`,
  `zerofrom`, `zerotrie`, `zerovec`
- MPL-2.0 (11): `app_units`, `cssparser`, `dtoa-short`, `selectors`, `stylo`, `stylo_atoms`, `stylo_dom`,
  `stylo_static_prefs`, `stylo_traits`, `to_shmem`, `uluru`
- Apache-2.0 (6): `codespan-reporting`, `gl`, `glutin`, `glutin_egl_sys`, `glutin_glx_sys`, `spirv`
- MIT OR Apache-2.0 OR Zlib (5): `cursor-icon`, `macro_rules_attribute`, `raw-window-handle`, `zune-core`, `zune-jpeg`
- BSD-3-Clause (3): `alloc-no-stdlib`, `tiny-skia`, `tiny-skia-path`
- Unlicense OR MIT (3): `byteorder`, `byteorder-lite`, `memchr`
- Zlib (2): `foldhash`, `slotmap`
- MIT OR Zlib OR Apache-2.0 (2): `miniz_oxide`
- BSD-3-Clause OR Apache-2.0 (2): `moxcms`, `pxfm`
- 0BSD OR MIT OR Apache-2.0 (1): `adler2`
- BSD-2-Clause (1): `arrayref`
- CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception (1): `blake3`
- BSD-3-Clause OR MIT (1): `brotli-decompressor`
- Zlib OR MIT OR Apache-2.0 (1): `bytemuck`
- CC0-1.0 OR MIT-0 OR Apache-2.0 (1): `constant_time_eq`
- (MIT OR Apache-2.0) AND BSD-3-Clause (1): `encoding_rs`
- ISC (1): `libloading`
- MIT OR Apache-2.0 OR MPL-2.0 (1): `stylo_taffy`
- (MIT OR Apache-2.0) AND Unicode-3.0 (1): `unicode-ident`
- BSD-2-Clause OR MIT OR Apache-2.0 (1): `zerocopy`

## Motion registry (`mosio registry`, optional download)

The registry pack is downloaded by the user, never stored in Git; it is pinned in `toolchain.lock.json` and built by
`scripts/registry-pack.py`. It holds 1,041 HTML + GSAP scenes. Each item's catalogue entry and its file header carry its
upstream repository, path, commit, author and licence, and `NOTICES/` in the pack carries the full upstream licence
texts. The scenes are rewrites (HTML + GSAP) of components from the projects below; every one is permissively licensed,
and the licence and copyright notices are retained as the licences require. We thank the authors; contributions that
improve these items belong upstream as much as here.

| Upstream | Licence | Items |
|---|---|---|
| Remocn (https://github.com/Remocn/remocn) | MIT | 427 |
| pqoqubbw/icons (https://github.com/pqoqubbw/icons), icon paths from Lucide (https://lucide.dev, ISC) | MIT, ISC | 396 |
| HeyGen Hyperframes (https://github.com/heygen-com/hyperframes) | Apache-2.0 | 86 |
| Mosio (original) | MIT | 30 |
| lifeprompt-team/remotion-scenes | MIT | 23 |
| riaz37/remotion-ui | MIT | 15 |
| Magic UI (https://github.com/magicuidesign/magicui) | MIT | 14 |
| codse/animata | MIT | 13 |
| danielpetho/fancy | MIT | 13 |
| Kokonut UI, Eldora UI | MIT | 7 each |
| ibelick/motion-primitives | MIT | 6 |
| nolly-studio/cult-ui | MIT | 2 |
| lemomo-ai/lemo-opuscar, degueba/onda | MIT | 1 each |

Apache-2.0 items (including shader code derived from Paper Shaders, `@paper-design/shaders`) keep the Apache-2.0 notice
and a statement of changes in their header. The licence of each project is the one in its repository at the commit
named in the item's `source`; the full text of each is in the pack's `NOTICES/THIRD_PARTY.md`. Excluded from the pack:
imitations of real platforms' branding, items whose rights rest only on a site's blanket terms, and anything not
Apache-2.0, MIT, ISC, BSD or CC0.

### Bundled fonts

The pack bundles eleven font families, all under the SIL Open Font License 1.1, as woff2 files pinned
by hash (388 KB in all): Geist and Geist Mono (Copyright (c) 2023 Vercel, in collaboration with basement.studio; the
Google Fonts latin builds, licence text from the `geist` 1.5.1 package), Inter, Playfair Display, Space Grotesk, Caveat, JetBrains Mono and Manrope (`@fontsource-variable/*` 5.3.0), and
Poppins, Bebas Neue and Space Mono (`@fontsource/*` 5.3.0). Each family's licence text, with its copyright holders, is
in the pack's `NOTICES/OFL-<family>.txt`. A font is copied into a project only when an item uses it.

### GSAP plugins

Items that need a GSAP plugin (CustomEase, DrawSVG, MotionPath, Physics2D, MorphSVG) get the file from the pinned GSAP
3.15.1 tarball on npm, downloaded by `mosio registry fetch` under the GSAP Standard "no charge" licence, like the
optional GSAP library itself.

## Converted motion primitives

Mosio's motion primitives under `primitives/` include items converted from permissively licensed catalogues. Each converted primitive records its origin repository, path, licence and commit in the `source` block of its `primitive.json`. The sections below carry the licence text and notice of every source. Conversions change the source: markup, CSS and script are rewritten to the engine's primitive format.

### HyperFrames registry components

- Origin: https://github.com/heygen-com/hyperframes, `registry/components/<id>`
- Commits: `1071ff35a7ba803decfc1a6f8fcf810009e83018` (`registry/components`, `registry/blocks`) and `bd6cff8157a1a0ed5075527e673cc4f321fe9123` (`registry/blocks`, as carried in the catalogue's blocks library)
- Licence: Apache License 2.0
- Notice: Copyright 2026 HeyGen, Inc. The upstream repository ships no separate NOTICE file at this commit; the copyright
  line above is the one in its LICENSE.
- Changes: converted to the engine primitive format by `scripts/convert-catalogue.mjs`. No endorsement by the licensor is
  implied, and its names and marks are not used (Apache-2.0 section 6).
- Converted so far: the primitives whose `primitive.json` names this origin; the lists are in `scripts/catalogue/batch*-report.json`.

#### Licence text

                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      "License" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      "Licensor" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      "Legal Entity" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      "control" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      "You" (or "Your") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      "Source" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      "Object" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      "Work" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work
      (an example is provided in the Appendix below).

      "Derivative Works" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship. For the purposes
      of this License, Derivative Works shall not include works that remain
      separable from, or merely link (or bind by name) to the interfaces of,
      the Work and Derivative Works thereof.

      "Contribution" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to the Licensor for inclusion in the Work by the copyright owner
      or by an individual or Legal Entity authorized to submit on behalf of
      the copyright owner. For the purposes of this definition, "submitted"
      means any form of electronic, verbal, or written communication sent
      to the Licensor or its representatives, including but not limited to
      communication on electronic mailing lists, source code control systems,
      and issue tracking systems that are managed by, or on behalf of, the
      Licensor for the purpose of discussing and improving the Work, but
      excluding communication that is conspicuously marked or otherwise
      designated in writing by the copyright owner as "Not a Contribution."

      "Contributor" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by the Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      (except as stated in this section) patent license to make, have made,
      use, offer to sell, sell, import, and otherwise transfer the Work,
      where such license applies only to those patent claims licensable
      by such Contributor that are necessarily infringed by their
      Contribution(s) alone or by combination of their Contribution(s)
      with the Work to which such Contribution(s) was submitted. If You
      institute patent litigation against any entity (including a
      cross-claim or counterclaim in a lawsuit) alleging that the Work
      or a Contribution incorporated within the Work constitutes direct
      or contributory patent infringement, then any patent licenses
      granted to You under this License for that Work shall terminate
      as of the date such litigation is filed.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:

      (a) You must give any other recipients of the Work or
          Derivative Works a copy of this License; and

      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and

      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work,
          excluding those notices that do not pertain to any part of
          the Derivative Works; and

      (d) If the Work includes a "NOTICE" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file, excluding any notices that do not
          pertain to any part of the Derivative Works, in at least one
          of the following places: within a NOTICE text file distributed
          as part of the Derivative Works; within the Source form or
          documentation, if provided along with the Derivative Works; or,
          within a display generated by the Derivative Works, if and
          wherever such third-party notices normally appear. The contents
          of the NOTICE file are for informational purposes only and
          do not modify the License. You may add Your own attribution
          notices within Derivative Works that You distribute, alongside
          or as an addendum to the NOTICE text from the Work, provided
          that such additional attribution notices cannot be construed
          as modifying the License.

      You may add Your own copyright statement to Your modifications and
      may provide additional or different license terms and conditions
      for use, reproduction, or distribution of Your modifications, or
      for any such Derivative Works as a whole, provided Your use,
      reproduction, and distribution of the Work otherwise complies with
      the conditions stated in this License.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.
      Notwithstanding the above, nothing herein shall supersede or modify
      the terms of any separate license agreement you may have executed
      with Licensor regarding such Contributions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor,
      except as required for reasonable and customary use in describing the
      origin of the Work and reproducing the content of the NOTICE file.

   7. Disclaimer of Warranty. Unless required by applicable law or
      agreed to in writing, Licensor provides the Work (and each
      Contributor provides its Contributions) on an "AS IS" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
      implied, including, without limitation, any warranties or conditions
      of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
      PARTICULAR PURPOSE. You are solely responsible for determining the
      appropriateness of using or redistributing the Work and assume any
      risks associated with Your exercise of permissions under this License.

   8. Limitation of Liability. In no event and under no legal theory,
      whether in tort (including negligence), contract, or otherwise,
      unless required by applicable law (such as deliberate and grossly
      negligent acts) or agreed to in writing, shall any Contributor be
      liable to You for damages, including any direct, indirect, special,
      incidental, or consequential damages of any character arising as a
      result of this License or out of the use or inability to use the
      Work (including but not limited to damages for loss of goodwill,
      work stoppage, computer failure or malfunction, or any and all
      other commercial damages or losses), even if such Contributor
      has been advised of the possibility of such damages.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer,
      and charge a fee for, acceptance of support, warranty, indemnity,
      or other liability obligations and/or rights consistent with this
      License. However, in accepting such obligations, You may act only
      on Your own behalf and on Your sole responsibility, not on behalf
      of any other Contributor, and only if You agree to indemnify,
      defend, and hold each Contributor harmless for any liability
      incurred by, or claims asserted against, such Contributor by reason
      of your accepting any such warranty or additional liability.

   END OF TERMS AND CONDITIONS

   Copyright 2026 HeyGen, Inc.

   Licensed under the Apache License, Version 2.0 (the "License");
   you may not use this file except in compliance with the License.
   You may obtain a copy of the License at

       http://www.apache.org/licenses/LICENSE-2.0

   Unless required by applicable law or agreed to in writing, software
   distributed under the License is distributed on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
   See the License for the specific language governing permissions and
   limitations under the License.

### remocn

Most blocks are ports of components from remocn, https://github.com/Remocn/remocn, at commit
`126221ae00ba86eb40b65731b125ff398687d3b7`. Each ported file names its source file and carries this notice.
Changes by the catalogue maintainers: the React/Remotion code is rewritten as an HTML + GSAP Hyperframes sub-composition
(timings, easing and look kept), props become composition variables, and layouts fill their host frame.

```
MIT License

Copyright (c) 2026 Remocn

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Smaller MIT libraries

Text effects ported from these libraries carry the library's notice in their header and the tag `<library>-port` in `registry-item.json` (for example `fancy-port`). Changes by the catalogue maintainers: the React (Motion or Remotion) code is rewritten as an HTML + GSAP Hyperframes sub-composition, effects that waited for hover, scroll or view play as timed sequences, props become composition variables, and layouts fill their host frame.

#### fancy

https://github.com/danielpetho/fancy at `f9f62c61207b2dd3210476dd98af3c9a5be24094`, tag `fancy-port`.

```
MIT License

Copyright (c) 2024 Daniel Petho

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### Magic UI

https://github.com/magicuidesign/magicui at `166367b4e31a27f166fd6c2b71d7be290fe0c1bc`, tag `magicui-port`.

```
MIT License

Copyright (c) Magic UI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### motion-primitives

https://github.com/ibelick/motion-primitives at `120f64f6ca60348e251f929e9c81f11ccbe45eda`, tag `motion-primitives-port`.

```
MIT License

Copyright (c) 2024 ibelick

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
app/page.tsx
```

#### Eldora UI

https://github.com/karthikmudunuri/eldoraui at `6bb8fd211ecbdfa983f5780bead27d9f3890f20a`, tag `eldoraui-port`.

```
MIT License

Copyright (c) Mudunuri Bhaskara Karthikeya Varma

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### Cult UI

https://github.com/nolly-studio/cult-ui at `d71b1428b811c2779d46ea41b7ef8c9f9c9991c2`, tag `cult-ui-port`.

```
MIT License

Copyright (c) 2023 Jordan-Gilliam

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

#### RemotionUI

https://github.com/riaz37/remotion-ui at `0aecaca2b61a167992e1205d10e4da16d8a71331`, tag `remotion-ui-port`.

```
MIT License

Copyright (c) 2026 RemotionUI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### remotion-scenes

https://github.com/lifeprompt-team/remotion-scenes at `02c7a84241da7010b5f59c420b0110aafd1d6f0d`, tag `remotion-scenes-port`.

```
MIT License

Copyright (c) 2026 lifeprompt-team

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### Kokonut UI

https://github.com/kokonut-labs/kokonutui at `4d497b7b03f02ffd07225e638c0b9ace3f892dbb`, tag `kokonutui-port`.

```
MIT License

Copyright (c) 2025 kokonutUI

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### Onda

https://github.com/degueba/onda at `3c814051269597b31fee1603bef7ccfb93d091b6`, tag `onda-port`.

```
MIT License

Copyright (c) 2026 Rodrigo Botelho

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

#### animata

https://github.com/codse/animata at `25c27e5a874c60a56dcc1609df3b2c4f5f8456f8`, tag `animata-port`.

```
MIT License

Copyright (c) Animata

Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE
LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION
WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Sound effects (`mosio media sfx`)

The optional SFX pack is downloaded by the user, never stored in Git (`toolchain.lock.json`, `sfx`). It carries its own
`LICENSE`, `LICENSE-<pack>.txt`, `NOTICE` and `CREDITS.md`; they must stay with the files.

### earshot

earshot (https://github.com/Leonxlnx/earshot), MIT licence, Copyright (c) 2026 Leon Lin. The pack contains renders of its
sound recipes (commit 591fa3e), including the fitted sounds, which earshot measured from CC0 1.0 recordings on Freesound
(credited by recordist in the pack's `CREDITS.md`). The MIT licence text is in the pack as `LICENSE`.

### Kenney audio packs

Recordings from the audio packs of Kenney (https://kenney.nl): Impact Sounds, Interface Sounds, RPG Audio, Digital Audio
and others as listed in the pack's `NOTICE`. Licence: Creative Commons Zero (CC0 1.0). No attribution is required;
credit is given with thanks. Each pack's licence file is in the pack as `LICENSE-<pack>.txt`.
