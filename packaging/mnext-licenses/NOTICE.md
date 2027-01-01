# mnext: third-party notices

These files travel with the `mnext` program in the Linux x64, macOS and Windows x64 packages of Mosio.

| File | Contents |
|---|---|
| `RUST-CRATES.txt` | the Rust crates linked into `mnext`, with their licence and notice files |
| `RUST-CRATES-MACOS-WINDOWS.txt` | the crates that only the macOS and Windows programs have on top |
| `NATIVE.txt` | V8, Skia and the libraries inside them, ICU, and the glibc-derived code (LGPL) |
| `STANDARD-LICENSES.txt` | the Apache License 2.0 and the Mozilla Public License 2.0 |
| `HYPHENATION.txt` | the hyphenation dictionaries compiled into `mnext` |
| `../gl/LICENSE.*` | the libraries in `bin/gl`: ANGLE and SwiftShader, and the LLVM inside it, on Linux; ANGLE, and the zlib, Abseil, libc++ and libc++abi inside it, on macOS and Windows |

The sections for `mnext` in `THIRD_PARTY_NOTICES.md`, at the root of this package, say how each component is used.

`bin/gl/libvulkan.so.1` (Linux) is the Khronos Vulkan-Loader as built with ANGLE, under the Apache License 2.0
(`STANDARD-LICENSES.txt`).

This software is based in part on the work of the Independent JPEG Group.

## Source code under the Mozilla Public License 2.0

The following parts of `mnext` are covered by the MPL 2.0, and their source code is available free of charge:

- `app_units`, `cssparser`, `dtoa-short`, `selectors`, `stylo`, `stylo_atoms`, `stylo_dom`, `stylo_static_prefs`,
  `stylo_traits`, `to_shmem` and `uluru`, at the versions listed in `RUST-CRATES.txt`: each is published on
  https://crates.io, at `https://static.crates.io/crates/<name>/<name>-<version>.crate`.
- The default style sheet and the list bullet font in the `blitz-dom` crate (`assets/default.css`,
  `assets/moz-bullet-font.otf`), in the same place.

`stylo` and `blitz-dom`'s `default.css` are modified. The modifications are the files
`experiments/mnext/engine-fixes/stylo.patch` and `experiments/mnext/engine-fixes/blitz-dom.patch` of
https://github.com/usemosio/mosio, at the tag of this release (`v` followed by the package version);
`experiments/mnext/scripts/vendor.sh` there fetches the crates and applies them. The modified files stay under the MPL 2.0.

## Code under the GNU Lesser General Public License

`mnext` contains V8, and V8 contains sine and cosine routines taken from the GNU C Library
(`v8/third_party/glibc`: `s_sin.c`, `branred.c`, `sincostab.c` and their headers). Copyright (C) 2001-2022 Free Software
Foundation, Inc. They are covered by the GNU Lesser General Public License, version 2.1 or later, whose text is in
`NATIVE.txt`, and are statically linked into `mnext`. You may modify them and use `mnext` with your modified version,
and you may reverse engineer `mnext` to debug such modifications.

The source needed to rebuild `mnext` with a modified version:

- `mnext` itself: `experiments/mnext` of https://github.com/usemosio/mosio, at the tag of this release;
- V8 with the files above: the `v8` crate, version 0.106.0
  (https://static.crates.io/crates/v8/v8-0.106.0.crate), which is also the tag `v0.106.0` of
  https://github.com/denoland/rusty_v8.

Run `experiments/mnext/scripts/vendor.sh`, point the `v8` dependency at your modified copy of the crate
(a `[patch.crates-io]` entry in `experiments/mnext/Cargo.toml`), and build in `experiments/mnext` with
`V8_FROM_SOURCE=1 cargo build --release`. The crate's `README.md` describes what a build of V8 from source needs.

## System libraries

On Linux `mnext` also uses the system's FreeType, Fontconfig, libstdc++, libgcc and C library, on macOS its frameworks and
C++ library, on Windows its own libraries. They are loaded from the machine it runs on and are not part of this package.

The Windows package has the Visual C++ runtime beside `mnext.exe`: `msvcp140.dll`, `vcruntime140.dll` and
`vcruntime140_1.dll`, Copyright Microsoft Corporation, unmodified. They are Distributable Code under the Microsoft Software
License Terms for Visual Studio (https://visualstudio.microsoft.com/license-terms/).
