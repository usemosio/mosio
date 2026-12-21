#!/usr/bin/env bash
# Render the same projects on any platform and write the MP4s plus timings, for the cross-platform check
# (.depot/workflows/macos.yml): Linux renders the reference, macOS renders again and compares (SSIM).
#
#   scripts/platform-smoke.sh <mosio> <fonts-dir> <out-dir> [capture...]
#
# <fonts-dir> holds Inter-ExtraBold.otf and Inter-Medium.otf; both platforms use the same files, so a difference in
# the frames comes from the platform (rasteriser, encoder), not from the fonts. Projects: fixtures/w1-kinetic and the
# two speed projects tests/bench/p1 ("titles", 10 s) and tests/bench/p2 ("dense", 30 s), all 1080x1920 at 30 fps, and
# tests/platform/captions (SRT captions through libass with a declared font; no fc-scan or fontconfig needed).
# Each capture mode given (default: the screenshot path only; "master" adds `--quality master`, the default of `mosio render`)
# renders every project once, with --no-cache. Writes <out>/<project>-<capture>.mp4 and <out>/timings.tsv.
set -euo pipefail
MOSIO=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
FONTS=$(cd "$2" && pwd)
OUT=$3
shift 3
if [ $# -gt 0 ]; then CAPTURES=("$@"); else CAPTURES=(screenshot); fi
REPO=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
WORK=$(mktemp -d)
# Windows runners (Git Bash) have `python`, not `python3`
PY=$(command -v python3 || command -v python)
trap 'rm -rf "$WORK"' EXIT

printf 'project\tcapture\tframes\tseconds\n' > "$OUT/timings.tsv"
for proj in fixtures/w1-kinetic tests/bench/p1 tests/bench/p2 tests/platform/captions; do
  name=$(basename "$proj")
  case $proj in tests/bench/*) name=bench-$name ;; tests/platform/*) name=platform-$name ;; esac
  d="$WORK/$name"
  cp -R "$REPO/$proj" "$d"
  mkdir -p "$d/assets/fonts"
  cp "$FONTS/Inter-ExtraBold.otf" "$FONTS/Inter-Medium.otf" "$d/assets/fonts/"
  for cap in "${CAPTURES[@]}"; do
    # screenshot = png + x264 (lossless capture), master = JPEG q95 + x264 (the default quality of `mosio render`)
    args=(--capture png)
    if [ "$cap" = master ]; then args=(--quality master); fi
    out="$OUT/$name-$cap.mp4"
    t0=$("$PY" -c 'import time; print(time.time())')
    if ! "$MOSIO" render "$d" -o "$out" --no-cache ${args[@]+"${args[@]}"} > "$WORK/$name-$cap.json"; then
      echo "[smoke] $name/$cap failed:" >&2
      cat "$WORK/$name-$cap.json" >&2
      exit 1
    fi
    t1=$("$PY" -c 'import time; print(time.time())')
    frames=$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 "$out")
    secs=$("$PY" -c "print(f'{$t1 - $t0:.2f}')")
    printf '%s\t%s\t%s\t%s\n' "$name" "$cap" "$frames" "$secs" | tee -a "$OUT/timings.tsv"
  done
done

# One composited frame of the captions project through `mosio media frame` (the command that stopped on Windows with
# "spawning fc-scan: program not found"): the caption must be drawn in its band.
d="$WORK/platform-captions"
"$MOSIO" media frame "$d" --frame 20 -o "$OUT/platform-captions-f20.png" > "$WORK/frame.json" || { cat "$WORK/frame.json" >&2; exit 1; }
# the background is a dark gradient (luma under 110); white caption text in the band above the bottom margin is not
ymax=$(ffmpeg -hide_banner -nostdin -i "$OUT/platform-captions-f20.png" -vf "crop=1080:400:0:1300,format=yuv444p,signalstats,metadata=print:key=lavfi.signalstats.YMAX" -f null - 2>&1 | grep -o 'YMAX=[0-9]*' | tail -1 | cut -d= -f2)
if [ "${ymax:-0}" -lt 200 ]; then
  echo "[smoke] captions: media frame 20 has no caption in the caption band (max luma ${ymax:-none})" >&2
  exit 1
fi
echo "[smoke] captions: media frame 20 draws the caption"

# The render daemon (MOSIO_DAEMON=1, opt-in): two renders of bench-p1 through it must give the same bytes as the
# in-process render above. The first starts the daemon, the second reuses its warm browser; it quits after 20 s idle.
d="$WORK/bench-p1"
for i in 1 2; do
  MOSIO_DAEMON=1 MOSIO_DAEMON_IDLE_S=20 "$MOSIO" render "$d" -o "$OUT/daemon-$i.mp4" --no-cache --capture png > "$WORK/daemon-$i.json"
done
[ -f "$d/.mosio/daemon.json" ] || { echo "[smoke] daemon: no $d/.mosio/daemon.json, the renders did not go through a daemon" >&2; exit 1; }
for i in 1 2; do
  cmp -s "$OUT/daemon-$i.mp4" "$OUT/bench-p1-${CAPTURES[0]}.mp4" || { echo "[smoke] daemon: render $i differs from the in-process render" >&2; exit 1; }
done
echo "[smoke] daemon: 2 renders through the daemon, byte-identical to the in-process render"
