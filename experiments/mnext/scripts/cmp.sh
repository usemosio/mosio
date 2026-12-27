#!/usr/bin/env bash
# cmp.sh <scene.html> <js>: the same expression in mnext and in Chromium, to find where a layout differs.
# MNEXT_PROJECT: a directory with assets/fonts/Inter-Bold.otf; MNEXT_LIB: Mosio's library directory (holds gsap@.../).
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
echo "mnext : $("$here/target/release/mnext" "$1" --project "$MNEXT_PROJECT" --lib "$MNEXT_LIB" --font "$MNEXT_PROJECT/assets/fonts/Inter-Bold.otf" --eval "$2")"
echo "chrome: $(node "$here/scripts/chrome-eval.mjs" "$MNEXT_PROJECT" "$1" "$MNEXT_LIB" "$2" | tail -1)"
