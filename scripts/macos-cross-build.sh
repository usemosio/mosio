#!/usr/bin/env bash
# Build the macOS release binaries (mosio with transcribe, mosio-agent) on Linux, for one Mac target, and ad-hoc sign them.
#
#   scripts/macos-cross-build.sh aarch64-apple-darwin|x86_64-apple-darwin
#
# Output: target/<target>/release/{mosio,mosio-agent}, the same place `cargo build --target <target>` puts them on a Mac,
# so packaging/npm/build.mjs --bin-dir target/<target>/release packs them unchanged.
#
# Needs: zig and cargo-zigbuild (zig is the C/C++ compiler and the Mach-O linker), rcodesign (the ad-hoc signature that
# Apple silicon requires before it runs a binary), cmake, python3, and libclang for whisper-rs-sys' bindgen
# (LIBCLANG_PATH, as on Linux). No macOS SDK: the three frameworks the binaries link (CoreFoundation and Security for the
# system's certificate store, Accelerate for whisper.cpp) are link-only stubs written by
# packaging/macos-cross/gen-frameworks.py, and whisper.cpp's Accelerate calls are declared by
# packaging/macos-cross/include/Accelerate/Accelerate.h. At run time the Mac's own frameworks answer.
set -euo pipefail

target=${1:?usage: $0 aarch64-apple-darwin|x86_64-apple-darwin}
# zig signs an arm64 binary ad hoc at link time, so it has a code signature load command for rcodesign to rewrite; an
# x86_64 one has none, and needs header room for rcodesign to add it
case $target in
  aarch64-apple-darwin) minos=11.0 pad="" ;;
  x86_64-apple-darwin) minos=10.12 pad=" -C link-arg=-Wl,-headerpad_max_install_names" ;;
  *) echo "macos-cross-build: unknown target $target" >&2; exit 2 ;;
esac
root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
for t in zig cargo-zigbuild rcodesign cmake python3; do
  command -v "$t" >/dev/null || { echo "macos-cross-build: $t is not on PATH" >&2; exit 1; }
done

stub=$root/target/macos-cross
python3 packaging/macos-cross/gen-frameworks.py "$stub/frameworks"
inc=$root/packaging/macos-cross/include
t_=${target//-/_}
T_=$(printf '%s' "$t_" | tr '[:lower:]' '[:upper:]')

# the deployment target the Mac-built binaries record (rustc's defaults): zig would otherwise pick its own
export MACOSX_DEPLOYMENT_TARGET=$minos
# C and C++ compiled for the Mac (cc and cmake crates) find the Accelerate declarations; cmake (whisper.cpp, which
# whisper-rs-sys hands every CMAKE_* and GGML_* variable of the environment) finds the Accelerate stub, so ggml builds its
# Accelerate code paths and BLAS backend exactly as on a Mac
# -U...: the classic cblas_sgemm, which every macOS has, not the 13.3-only entry point (.cargo/config.toml says why; these
# variables replace the ones set there)
nolapack="-UACCELERATE_NEW_LAPACK -UACCELERATE_LAPACK_ILP64"
export "CFLAGS_$t_=-I$inc $nolapack" "CXXFLAGS_$t_=-I$inc $nolapack"
export CMAKE_FRAMEWORK_PATH=$stub/frameworks
# the final link finds the stubs for `-framework CoreFoundation|Security|Accelerate`
export "CARGO_TARGET_${T_}_RUSTFLAGS=-C link-arg=-F$stub/frameworks$pad"

cargo zigbuild --release --locked -p mosio --features mosio/transcribe -p mosio-agent --target "$target"

# a binary that imports a symbol newer than the macOS it claims to support does not start there
if grep -qa 'NEWLAPACK' "target/$target/release/mosio"; then
  echo "macos-cross-build: mosio imports cblas_sgemm\$NEWLAPACK (macOS 13.3+ only)" >&2; exit 1
fi

for b in mosio mosio-agent; do
  f=target/$target/release/$b
  # an ad-hoc signature (no certificate), as the Mac linker gives every arm64 binary; the identifier is the file name
  rcodesign sign --binary-identifier "$b" "$f" 2>/dev/null
  python3 -I packaging/macos-cross/verify-adhoc.py "$f"
done
