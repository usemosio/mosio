#!/usr/bin/env bash
# Showcase A "product launch", for a disposable sandbox. Run as root from the repo root:
#   scripts/showcase-launch.sh            # 16:9 check, inspect, preview, render, contact sheet; 9:16 check + inspect + preview
#   VERTICAL_RENDER=1 scripts/showcase-launch.sh   # also render the 9:16 variant
# Fonts are not stored in the repo: Inter is copied from the system into assets/fonts.
# Evidence: out/showcase-launch/ (check/inspect JSON, MP4, contact sheet, stills).
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
OUT="$REPO/out/showcase-launch"; rm -rf "$OUT"; mkdir -p "$OUT"
W=/home/mosio/showcase-launch
log() { echo "[launch] $*" | tee -a "$OUT/run.log"; }
[ -x target/release/mosio ] || cargo build --release --locked -q
id mosio >/dev/null 2>&1 || useradd -m mosio
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
rm -rf "$W"; install -d -o mosio "$W"
FONTS=/usr/share/fonts/opentype/inter

prep() { # name
  cp -r showcase/product-launch "$W/$1"; mkdir -p "$W/$1/assets/fonts"
  for f in Inter-Regular Inter-Bold Inter-ExtraBold; do cp "$FONTS/$f.otf" "$W/$1/assets/fonts/"; done
  chown -R mosio "$W/$1"
}
gate() { # name
  u "mosio check $W/$1" > "$OUT/$1.check.json" 2> "$OUT/$1.check.err"; log "$1 check: $(jq -c '{ok,errors,warnings}' "$OUT/$1.check.json" 2>/dev/null)"
  u "mosio inspect $W/$1 -o $W/$1-inspect" > "$OUT/$1.inspect.json" 2> "$OUT/$1.inspect.err"; log "$1 inspect: $(jq -c '{errors,warnings}' "$OUT/$1.inspect.json" 2>/dev/null)"
  cp -r "$W/$1-inspect" "$OUT/$1.inspect" 2>/dev/null
  u "mosio preview $W/$1 -o $W/$1-preview" > "$OUT/$1.preview.json" 2> "$OUT/$1.preview.err"
  cp "$W/$1-preview/contact-sheet.png" "$OUT/$1.preview-contact-sheet.png" 2>/dev/null
}

log "16:9"
prep h; gate h
u "mosio render $W/h --workers 4 -o $W/h.mp4" > "$OUT/h.render.json" 2> "$OUT/h.render.err" || log "render FAIL: $(tail -c 400 "$OUT/h.render.err")"
cp "$W/h.mp4" "$OUT/northwind-notes-launch.mp4" 2>/dev/null
ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=width,height,r_frame_rate,nb_read_frames,duration -of json "$W/h.mp4" > "$OUT/h.probe.json" 2>&1
log "probe: $(jq -c .streams[0] "$OUT/h.probe.json" 2>/dev/null)"
# scene starts (0 123 306 399 522 615), transition ends (+12), and a few mid beats
FR="0 60 123 135 200 235 265 300 306 318 360 399 411 500 522 534 580 615 627 700"
SEL=$(for n in $FR; do printf 'eq(n\\,%s)+' "$n"; done); SEL="${SEL%+}"
mkdir -p "$OUT/stills"
ffmpeg -v error -y -i "$W/h.mp4" -vf "select='$SEL',scale=640:-1,tile=4x5:padding=6:color=0x222222" -frames:v 1 "$OUT/contact-sheet.png"
ffmpeg -v error -y -i "$W/h.mp4" -vf "select='$SEL',scale=1280:-1" -vsync 0 "$OUT/stills/f%02d.png"

log "9:16"
prep v
sed -i 's/"width": 1920/"width": 1080/; s/"height": 1080/"height": 1920/' "$W/v/mosio.json"
gate v
if [ "${VERTICAL_RENDER:-0}" = 1 ]; then
  u "mosio render $W/v --workers 4 -o $W/v.mp4" > "$OUT/v.render.json" 2> "$OUT/v.render.err" || log "vertical render FAIL: $(tail -c 400 "$OUT/v.render.err")"
  cp "$W/v.mp4" "$OUT/northwind-notes-launch-9x16.mp4" 2>/dev/null
  ffmpeg -v error -y -i "$W/v.mp4" -vf "select='$SEL',scale=270:-1,tile=10x2:padding=4:color=0x222222" -frames:v 1 "$OUT/contact-sheet-9x16.png"
fi
log "done"
