#!/usr/bin/env bash
# Deterministic media fixture for Player tests. Requires the pinned FFmpeg (bootstrap.sh).
# barcode-30fps.mp4 (H.264 + AAC) and barcode-30fps.webm (VP9 + Opus; open-source Chromium builds such as
# Playwright's cannot decode H.264): 640x360, 30/1 fps, 300 frames, yuv420p, GOP 30.
#   rows 0-39: frame index N as 16 bits, LSB first, 40 px per bit (white = 1)
#   below: white flash on frames N % 30 == 0, dark grey otherwise
#   audio: 1 kHz beep for the first 100 ms of every second (aligned with the flashes)
set -euo pipefail
OUT="${1:-$(cd "$(dirname "$0")/.." && pwd)/apps/player-playground/public/media}"
mkdir -p "$OUT"
ffmpeg -hide_banner -loglevel error -y \
  -f lavfi -i "color=c=gray:s=640x360:r=30:d=10,format=yuv444p,geq=lum='if(lt(Y,40),255*mod(floor(N/pow(2,floor(X/40))),2),if(eq(mod(N,30),0),235,60))':cb=128:cr=128" \
  -f lavfi -i "aevalsrc='if(lt(mod(t,1),0.1),0.5*sin(2*PI*1000*t),0)':s=48000:d=10" \
  -map 0:v -map 1:a -c:v libx264 -preset medium -crf 12 -g 30 -keyint_min 30 -sc_threshold 0 -pix_fmt yuv420p \
  -c:a aac -b:a 128k -movflags +faststart -frames:v 300 "$OUT/barcode-30fps.mp4"
ffmpeg -hide_banner -loglevel error -y -i "$OUT/barcode-30fps.mp4" -map 0 -c:v libvpx-vp9 -crf 18 -b:v 0 -g 30 -row-mt 1 -deadline good -cpu-used 4 -pix_fmt yuv420p -c:a libopus -b:a 96k "$OUT/barcode-30fps.webm"
for f in "$OUT"/barcode-30fps.*; do ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=codec_name,nb_read_frames,r_frame_rate -of csv=p=0 "$f"; done
sha256sum "$OUT"/barcode-30fps.*
exit 0
ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames,r_frame_rate -of csv=p=0 "$OUT/barcode-30fps.mp4"
sha256sum "$OUT/barcode-30fps.mp4"
