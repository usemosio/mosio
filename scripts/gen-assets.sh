#!/usr/bin/env bash
# Generate every binary fixture asset deterministically with the pinned FFmpeg, then verify
# the SHA-256 of each file against fixtures/assets.lock (written with --update-lock).
# Generated files are git-ignored; only the lock is committed.
#
#   scripts/gen-assets.sh                # generate + verify (fails on any mismatch)
#   scripts/gen-assets.sh --update-lock  # generate + rewrite the lock (only after a reviewed toolchain change)
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
FX="$REPO/fixtures"
LOCK="$FX/assets.lock"
FONT_DIR="${FONT_DIR:-/usr/share/fonts/opentype/inter}"
POOL="$(mktemp -d)"; trap 'rm -rf "$POOL"' EXIT

# Bit-exact, single-threaded, no metadata: same FFmpeg build => same bytes (docs/REPRODUCIBILITY.md).
# `-threads` is positional in FFmpeg: before `-i` it sets *decoder/filter* threads, after it *encoder* threads.
# Both are pinned to 1; encoder thread count otherwise follows the host CPU count and changes x264 output.
FF=(ffmpeg -hide_banner -loglevel error -nostdin -y -threads 1 -filter_threads 1)
BX=(-threads 1 -fflags +bitexact -flags:v +bitexact -flags:a +bitexact -map_metadata -1)

# The bytes are only defined for the pinned FFmpeg build: refuse to write a lock with another one.
want_bc="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["ffmpeg"]["buildconf_sha256"])' "$REPO/toolchain.lock.json")"
have_bc="$(ffmpeg -hide_banner -buildconf | sha256sum | cut -d' ' -f1)"
if [ "$want_bc" != "$have_bc" ]; then
  echo "[gen-assets] FFmpeg build differs from toolchain.lock.json (buildconf $have_bc != $want_bc):" >&2
  echo "[gen-assets] encoded fixtures (video) will not match the lock; source images/audio may still match" >&2
  [ "${1:-}" = "--update-lock" ] && { echo "[gen-assets] refusing --update-lock with an unpinned FFmpeg" >&2; exit 1; }
fi

img() { # name w h geq-expressions
  "${FF[@]}" -f lavfi -i "nullsrc=s=$2x$3,format=rgb24,geq=r='$4':g='$5':b='$6'" -frames:v 1 "${BX[@]}" -pix_fmt rgb24 "$POOL/$1"
}
gen_pool() {
  img hook-bg.png      1920 1080 '30+40*sin(X/90)+20*cos(Y/70)' '40+30*sin((X+Y)/120)' '90+60*sin(Y/110)'
  img product-1.png    1200 900  '200-100*hypot(X-600,Y-450)/750' '120+80*sin(X/45)' '60+50*cos(Y/35)'
  img product-2.png    1200 900  '60+50*cos(X/35)' '200-100*hypot(X-600,Y-450)/750' '120+80*sin(Y/45)'
  img product-2-alt.png 1200 900 '230-120*hypot(X-600,Y-450)/750' '40+30*cos(X/25)' '200-60*sin(Y/55)'
  img product-3.png    1200 900  '120+80*sin(Y/45)' '60+50*cos(X/35)' '200-100*hypot(X-600,Y-450)/750'
  img feature-1.png    1520 860  '20+20*sin(X/12)*sin(Y/12)' '120+90*sin(X/200)' '160+60*cos(Y/150)'
  img feature-2.png    1520 860  '160+60*cos(X/150)' '40+30*sin(X/12)*cos(Y/12)' '120+90*sin(Y/200)'
  img cta-bg.png       1920 1080 '245-80*Y/1080' '158-60*Y/1080' '11+40*X/1920'
  # logo: RGBA ring with transparent outside
  "${FF[@]}" -f lavfi -i "nullsrc=s=512x512,format=rgba,geq=r='245':g='158':b='11':a='if(between(hypot(X-256,Y-256),150,230),255,if(lt(hypot(X-256,Y-256),110),255,0))'" \
    -frames:v 1 "${BX[@]}" -pix_fmt rgba "$POOL/logo.png"
  # broken image: first 2000 bytes of a valid PNG
  head -c 2000 "$POOL/product-1.png" > "$POOL/broken.png"
  # 1080p source clip, 8 s (>= scene length 315 frames / 30 fps = 10.5 s is not needed: clip holds its last frame)
  "${FF[@]}" -f lavfi -i "testsrc2=s=1920x1080:r=30:d=11" -c:v libvpx-vp9 -b:v 0 -crf 34 -deadline good -cpu-used 4 -row-mt 0 -g 30 \
    -pix_fmt yuv420p "${BX[@]}" "$POOL/demo.webm"
  # same clip as H.264, only to probe whether the pinned browser decodes H.264 (codec status is an open item)
  "${FF[@]}" -f lavfi -i "testsrc2=s=1920x1080:r=30:d=3" -c:v libx264 -preset veryfast -crf 23 -g 30 -pix_fmt yuv420p \
    "${BX[@]}" "$POOL/demo-h264.mp4"
  # audio (48 kHz s16le)
  "${FF[@]}" -f lavfi -i "aevalsrc='0.15*sin(2*PI*220*t)*(0.6+0.4*sin(2*PI*0.5*t))+0.1*sin(2*PI*329.63*t)|0.15*sin(2*PI*277.18*t)*(0.6+0.4*cos(2*PI*0.5*t))+0.1*sin(2*PI*440*t)':s=48000:d=60" \
    -c:a pcm_s16le "${BX[@]}" "$POOL/music.wav"
  "${FF[@]}" -f lavfi -i "aevalsrc='if(lt(mod(t,10),3.5)*gt(mod(t,10),0.8),0.3*sin(2*PI*(180+40*sin(2*PI*3*t))*t)*(0.5+0.5*sin(2*PI*5*t)),0)':s=48000:d=60:c=mono" \
    -c:a pcm_s16le "${BX[@]}" "$POOL/vo.wav"
  "${FF[@]}" -f lavfi -i "aevalsrc='if(lt(mod(t,1),1/30),0.5*sin(2*PI*1000*t),0)':s=48000:d=10:c=stereo" \
    -c:a pcm_s16le "${BX[@]}" "$POOL/beep-1hz.wav"
  for f in Inter-Regular Inter-Bold Inter-ExtraBold InterDisplay-Bold; do cp "$FONT_DIR/$f.otf" "$POOL/$f.otf"; done
}

# project-relative destination <- pool file
place() { local proj="$1"; shift; for pair in "$@"; do local dst="${pair%%=*}" src="${pair#*=}";
  mkdir -p "$FX/$proj/$(dirname "$dst")"; cp "$POOL/$src" "$FX/$proj/$dst"; done; }

gen_pool
place w1-kinetic assets/fonts/Inter-ExtraBold.otf=Inter-ExtraBold.otf
place w3-promo \
  assets/fonts/Inter-Regular.otf=Inter-Regular.otf assets/fonts/Inter-Bold.otf=Inter-Bold.otf \
  assets/fonts/Inter-ExtraBold.otf=Inter-ExtraBold.otf assets/fonts/InterDisplay-Bold.otf=InterDisplay-Bold.otf \
  assets/img/hook-bg.png=hook-bg.png assets/img/product-1.png=product-1.png assets/img/product-2.png=product-2.png \
  assets/img/product-2-alt.png=product-2-alt.png assets/img/product-3.png=product-3.png \
  assets/img/feature-1.png=feature-1.png assets/img/feature-2.png=feature-2.png assets/img/logo.png=logo.png \
  assets/img/cta-bg.png=cta-bg.png assets/video/demo.webm=demo.webm assets/video/demo-h264.mp4=demo-h264.mp4 \
  assets/audio/music.wav=music.wav assets/audio/vo.wav=vo.wav
place w4-effects assets/fonts/Inter-Bold.otf=Inter-Bold.otf assets/img/product-1.png=product-1.png
place w7-avsync assets/audio/beep-1hz.wav=beep-1hz.wav
place w7-fontfallback assets/fonts/Inter-Bold.otf=Inter-Bold.otf
place faults/f1-slow-font assets/fonts/Inter-Bold.otf=Inter-Bold.otf
place faults/f3-broken-image assets/img/broken.png=broken.png
place inspect-defects assets/fonts/Inter-Bold.otf=Inter-Bold.otf assets/img/broken.png=broken.png

cd "$FX"
current="$(find . -path '*/assets/*' -not -path './nm-*' -type f | LC_ALL=C sort | xargs sha256sum)"
if [ "${1:-}" = "--update-lock" ]; then
  { echo "# SHA-256 of generated fixture assets. Generator: scripts/gen-assets.sh, toolchain: toolchain.lock.json"; echo "$current"; } > "$LOCK"
  echo "[gen-assets] lock written: $(echo "$current" | wc -l) files"
elif [ -f "$LOCK" ]; then
  if diff <(grep -v '^#' "$LOCK") <(echo "$current") >/dev/null; then
    echo "[gen-assets] OK: $(echo "$current" | wc -l) files match fixtures/assets.lock"
  else
    echo "[gen-assets] MISMATCH vs fixtures/assets.lock:" >&2; diff <(grep -v '^#' "$LOCK") <(echo "$current") >&2 || true; exit 1
  fi
else
  echo "[gen-assets] no lock yet; run with --update-lock" >&2; exit 1
fi
