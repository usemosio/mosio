#!/usr/bin/env bash
# Gather native-media evidence (small JSON/logs/stills, never videos) into out/native-media/evidence/.
# Run in the sandbox after nm-acceptance.sh, the Playwright suite and nm-bench.sh; then `scripts/sandbox.sh pull`.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
E=out/native-media/evidence; rm -rf "$E"; mkdir -p "$E"/{acceptance,bench,browser,stills}
cp out/nm-acc/*.json out/nm-acc/*.log "$E/acceptance/" 2>/dev/null || true
rm -f "$E"/acceptance/*.frames.json   # per-frame hash manifests are large; the comparisons are kept
cp out/nm-bench/*.json out/nm-bench/*.time out/nm-bench/*.txt out/nm-bench/run.log "$E/bench/" 2>/dev/null || true
rm -f "$E"/bench/*.frames.json
cp out/media-browser/*.png out/media-browser/results.json out/media-browser/run.log "$E/browser/" 2>/dev/null || true
# stills of the E2E demo (exact frames, select by index) and a contact sheet
for f in 40 130 200 300 360 470 560 640; do
  ffmpeg -v error -y -i out/nm-acc/demo-e4-opacity.mp4 -vf "select=eq(n\,$f),scale=-2:640" -frames:v 1 "$E/stills/demo-final-$f.jpg"
done
ffmpeg -v error -y -i out/nm-acc/demo-e4-opacity.mp4 -vf "select=not(mod(n\,60)),scale=-2:384,tile=11x1" -frames:v 1 "$E/stills/demo-final-contact.jpg"
cp out/nm-acc/filmstrip-phone.jpg "$E/stills/" 2>/dev/null || true
ffprobe -v error -show_entries format=duration,size:stream=codec_name,width,height,nb_frames,r_frame_rate,sample_rate,channels -of json out/nm-acc/demo-e4-opacity.mp4 > "$E/demo-final.ffprobe.json"
du -sh "$E"
