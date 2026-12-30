#!/usr/bin/env bash
# Fetches the eight engine crates mnext patches into vendor/ and applies engine-fixes.patch. Run once before `cargo build`.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf vendor && mkdir vendor
for c in blitz-dom:0.3.0-beta.8 blitz-paint:0.3.0-beta.8 stylo_taffy:0.3.0-beta.8 taffy:0.17.0 stylo:0.26.0 anyrender_skia:0.14.0 anyrender_svg:0.17.0 parley:0.14.0; do
  name=${c%%:*} ver=${c#*:}
  curl -fsSL "https://static.crates.io/crates/$name/$name-$ver.crate" | tar xz -C vendor
  mv "vendor/$name-$ver" "vendor/$name"
  rm -f "vendor/$name/Cargo.lock"
done
patch -p1 -s -d . < <(sed -E 's#^(---|\+\+\+) [ab]/#\1 x/#' engine-fixes.patch)
# files that are not text and so cannot be in the patch: hyphenation dictionaries
mkdir -p vendor/parley/src/layout && cp -r engine-data/hyb vendor/parley/src/layout/hyb
echo "vendor/ ready"
