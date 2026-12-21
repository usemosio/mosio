#!/usr/bin/env bash
# Copy font files into a project and print what each one is called inside.
#   $SK/scripts/fonts.sh PROJECT [FILE...]
# Without FILE it copies Inter Regular, Bold and ExtraBold from $FONT_DIR (default: the pinned toolchain's
# /usr/share/fonts/opentype/inter). The family name in your @font-face must equal the name printed in column 1.
set -euo pipefail
proj="${1:?usage: fonts.sh PROJECT [FILE...]}"; shift || true
dir="${FONT_DIR:-/usr/share/fonts/opentype/inter}"
files=("$@")
[ ${#files[@]} -gt 0 ] || files=("$dir/Inter-Regular.otf" "$dir/Inter-Bold.otf" "$dir/Inter-ExtraBold.otf")
mkdir -p "$proj/assets/fonts"
for f in "${files[@]}"; do
  [ -f "$f" ] || { echo "missing font file: $f" >&2; exit 2; }
  cp "$f" "$proj/assets/fonts/"
  b="$(basename "$f")"
  if command -v fc-scan >/dev/null 2>&1; then
    fc-scan --format "family=%{family[0]} | style=%{style[0]} | weight=%{weight} | file=assets/fonts/$b\n" "$f"
  else
    echo "file=assets/fonts/$b (fc-scan not found: read the family name from the font's metadata)"
  fi
done
echo "Now declare each file in mosio.json \"assets\" and in an @font-face whose family is the name above."
