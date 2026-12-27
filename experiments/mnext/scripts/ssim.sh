#!/usr/bin/env bash
# ssim.sh <scene.html> <reference.mp4> [mnext args]: render the scene and compare each frame with a Chromium render of it
# (a lossless `mosio render` of the same scene). Prints the mean and the worst frame.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd); scene=$1 ref=$2; shift 2
mkdir -p "$here/out"; name=$(basename "$scene" .html)
n=$(ffprobe -v error -count_packets -select_streams v -show_entries stream=nb_read_packets -of csv=p=0 "$ref")
"$here/target/release/mnext" "$scene" --project "$MNEXT_PROJECT" --lib "$MNEXT_LIB" --font "$MNEXT_PROJECT/assets/fonts/Inter-Bold.otf" --frames "$n" --out "$here/out/$name.mp4" --crf 1 "$@"
ffmpeg -v error -i "$here/out/$name.mp4" -i "$ref" -lavfi "ssim=stats_file=$here/out/$name.ssim" -f null -
awk '{split($5,a,":"); v=a[2]; s+=v; if(min==""||v<min){min=v;f=NR}} END{printf "ssim vs chrome: mean %.4f worst %.4f (frame %d) of %d\n", s/NR, min, f, NR}' "$here/out/$name.ssim"
