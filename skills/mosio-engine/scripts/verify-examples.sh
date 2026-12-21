#!/usr/bin/env bash
# Check, preview, inspect and render the three example projects on a copy, and run the two helper scripts.
# Run it as an unprivileged user with `mosio` and `ffprobe` on PATH (in a sandbox:
#   scripts/as-user.sh "$PWD/skills/mosio-engine/scripts/verify-examples.sh").
# Output goes to $OUT (default ~/skill-verify). Exit status is non-zero if any check or render fails.
set -uo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$HERE/../../.." && pwd)"
OUT="${OUT:-$HOME/skill-verify}"
FD="${FONT_DIR:-/usr/share/fonts/opentype/inter}"
rm -rf "$OUT"; mkdir -p "$OUT"
bad=0
declare -A FONTS=(
  [title-sequence]="$FD/Inter-Light.otf $FD/Inter-Regular.otf $FD/InterDisplay-ExtraBold.otf"
  [kinetic-quote]="$FD/Inter-Regular.otf $FD/InterDisplay-ExtraBold.otf"
  [product-ad]="$FD/Inter-Regular.otf $FD/Inter-Bold.otf $FD/Inter-ExtraBold.otf"
)
declare -A SIZE=([title-sequence]=1920x1080 [kinetic-quote]=1080x1920 [product-ad]=1920x1080)
declare -A MARGIN=([title-sequence]=96 [kinetic-quote]=60 [product-ad]=96)
for ex in title-sequence product-ad kinetic-quote; do
  P="$OUT/$ex"; cp -r "$HERE/../examples/$ex" "$P"
  # shellcheck disable=SC2086
  "$HERE/fonts.sh" "$P" ${FONTS[$ex]} > "$OUT/$ex.fonts.txt"
  mosio check "$P" > "$OUT/$ex.check.json"; rc=$?; echo "$ex check rc=$rc"; [ $rc -eq 0 ] || bad=1
  mosio preview "$P" --frames 0,12,30,45,60,80 -o "$OUT/$ex.preview" > "$OUT/$ex.preview.json" || bad=1
  node "$HERE/boxes.mjs" "$OUT/$ex.preview.json" --size "${SIZE[$ex]}" --margin "${MARGIN[$ex]}" > "$OUT/$ex.boxes.json"
  mosio inspect "$P" -o "$OUT/$ex.inspect" > "$OUT/$ex.inspect.json"; echo "$ex inspect rc=$?"
  mosio render "$P" -o "$OUT/$ex.mp4" > "$OUT/$ex.render.json"; rc=$?; echo "$ex render rc=$rc"; [ $rc -eq 0 ] || bad=1
  ffprobe -v error -show_entries stream=codec_name,width,height,r_frame_rate,nb_frames -show_entries format=duration -of default=nw=1 "$OUT/$ex.mp4" > "$OUT/$ex.ffprobe.txt" 2>&1
  for s in $(grep -o '"id": *"[a-z0-9-]*", *"src"' "$P/mosio.json" | sed 's/.*: *"\([a-z0-9-]*\)".*/\1/'); do
    mosio frames "$P" --scene "$s" --frames all -o "$OUT/$ex.$s.hashes.json" > /dev/null && node "$HERE/spans.mjs" "$OUT/$ex.$s.hashes.json" > "$OUT/$ex.$s.spans.json"
  done
done
if [ -f "$REPO/scripts/prim.mjs" ]; then
  ids="$(head -1 "$HERE/../examples/product-ad/shared/mosio-prims.js" | sed "s/.*bundle: //; s/ *\*\/ *$//; s/, */,/g")"
  node "$REPO/scripts/prim.mjs" bundle "$ids" --out "$OUT/bundle.js" >/dev/null && cmp -s "$OUT/bundle.js" "$HERE/../examples/product-ad/shared/mosio-prims.js" && echo "primitives bundle in product-ad is current" || { echo "primitives bundle in product-ad is STALE"; bad=1; }
fi
echo "done, bad=$bad, output in $OUT"
exit $bad
