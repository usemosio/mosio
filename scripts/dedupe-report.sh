#!/usr/bin/env bash
# Dedupe ratios of the chunked blob store for the edits users make, on material you give it (or, with no argument,
# public-domain NASA footage fetched from the NASA image library, which is U.S. government work).
#   scripts/dedupe-report.sh [VIDEO.mp4] [OUT.jsonl]       run in the sandbox: needs ffmpeg, python3, curl, jq and cargo
# Cases (each a pair of trees stored one after the other): trim-copy (ffmpeg -c copy of a window), remux (mp4 -> mov
# -c copy), reencode (x264 crf 23 of the same footage), png-swap (a project with a clip and 20 stills, one still replaced),
# glb-edit (a glTF binary with one material colour changed).
# Note: the ratios are from public footage; re-measure on real phone recordings before docs/adr is amended.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
W="${DEDUPE_WORK:-/tmp/mosio-dedupe}"; SRC="${1:-}"; OUT="${2:-$W/report.jsonl}"
rm -rf "$W/cases"; mkdir -p "$W/cases"/{trim-copy,remux,reencode,png-swap,glb-edit}/{a,b} "$W/dl"
if [ -z "$SRC" ]; then
  SRC="$W/dl/source.mp4"
  if [ ! -s "$SRC" ]; then
    enc() { sed 's/ /%20/g; s/^http:/https:/'; }
    url=$(set +o pipefail; curl -fsS 'https://images-api.nasa.gov/search?q=earth%20from%20space&media_type=video' | jq -r '.collection.items[0:12][].href' | enc | while read -r h; do
      curl -fsSg "$h" | jq -r '.[]' | grep -E '~large\.mp4$' | enc | head -1; done | head -1)
    echo "source: $url" >&2; curl -fsSLg "$url" -o "$SRC"
  fi
fi
ffprobe -v error -show_entries format=duration,size,bit_rate -of default=nw=1 "$SRC" >&2
DUR=$(ffprobe -v error -show_entries format=duration -of csv=p=0 "$SRC" | cut -d. -f1)
C="$W/cases"; FF="ffmpeg -hide_banner -loglevel error -nostdin -y"
cp "$SRC" "$C/trim-copy/a/clip.mp4"; $FF -ss 2 -t $((DUR - 5)) -i "$SRC" -c copy "$C/trim-copy/b/clip.mp4"
cp "$SRC" "$C/remux/a/clip.mp4";     $FF -i "$SRC" -c copy "$C/remux/b/clip.mov"
cp "$SRC" "$C/reencode/a/clip.mp4";  $FF -i "$SRC" -c:v libx264 -crf 23 -preset medium -c:a aac "$C/reencode/b/clip.mp4"
cp "$SRC" "$C/png-swap/a/clip.mp4";  cp "$SRC" "$C/png-swap/b/clip.mp4"
for i in $(seq 1 20); do $FF -ss $((i % (DUR - 1))) -i "$SRC" -frames:v 1 "$C/png-swap/a/still$(printf %02d $i).png"; done
cp "$C"/png-swap/a/still*.png "$C/png-swap/b/"; $FF -ss $((DUR / 2)) -i "$SRC" -frames:v 1 -vf negate "$C/png-swap/b/still07.png"
cmp -s "$C/png-swap/a/still07.png" "$C/png-swap/b/still07.png" && { echo "png swap produced an identical file" >&2; exit 1; }
G="$W/dl/model.glb"
[ -s "$G" ] || curl -fsSL https://github.com/KhronosGroup/glTF-Sample-Assets/raw/main/Models/BoomBox/glTF-Binary/BoomBox.glb -o "$G"
cp "$G" "$C/glb-edit/a/model.glb"
python3 -I - "$G" "$C/glb-edit/b/model.glb" <<'PY'
import json, struct, sys
d = open(sys.argv[1], 'rb').read()
jl, _ = struct.unpack_from('<II', d, 12); j = json.loads(d[20:20 + jl]); rest = d[20 + jl:]
j['materials'][0]['name'] = 'edited material with a longer name than before'
j['materials'][0].setdefault('pbrMetallicRoughness', {})['baseColorFactor'] = [1, 0.2, 0.2, 1]
b = json.dumps(j, separators=(',', ':')).encode(); b += b' ' * (-len(b) % 4)
body = struct.pack('<II', len(b), 0x4E4F534A) + b + rest
open(sys.argv[2], 'wb').write(b'glTF' + struct.pack('<II', 2, 12 + len(body)) + body)
PY
ls -l "$C"/*/a "$C"/*/b | sed 's/^/  /' >&2
MOSIO_DEDUPE_DIR="$C" MOSIO_DEDUPE_OUT="$OUT" cargo test -p mosio --release dedupe_report -- --ignored --nocapture 2>&1 | grep -E '^\{|test result' >&2
echo "report: $OUT" >&2; cat "$OUT"
