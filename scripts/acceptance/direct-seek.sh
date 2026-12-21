#!/usr/bin/env bash
# frames-5: single frames seek straight to the frame (report 2026-12-04 #5).
#   fixtures/direct-seek: `pure` (no seek field) with --direct, `meta` ("seek": "direct"): frames asked out of order
#   replay no frame and hash identical to the same frames of a sequential run; `clock` ("seek": "direct" but rAF after
#   load) falls back to replay and still matches. `stills` reports "seek": "direct". Without direct seek, a replay that
#   takes long prints a progress line on stderr. fixtures/direct-seek-media: `media frame --frame 290` with a direct
#   scene renders one scene frame (not cached, "exact": false) and matches the composite after a full scene run.
# Run as root in the sandbox (rendering happens as the `mosio` user); standalone or from frames.sh.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
OUT=/home/mosio/acc-direct-seek; F="$REPO/fixtures"
[ -x target/release/mosio ] || cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
scripts/as-user.sh "rm -rf $OUT && mkdir -p $OUT && cp -R $F/direct-seek-media $OUT/media"
fails=0
run() { scripts/as-user.sh "$1"; }
bad() { fails=$((fails+1)); echo "  FAIL: $*"; }
P=$F/direct-seek
for sc in pure meta clock; do
  run "mosio frames $P --scene $sc --order seq --pages 1 -o $OUT/$sc.seq.json > $OUT/$sc.seq.log 2>&1" || bad "$sc seq: $(tail -c 300 $OUT/$sc.seq.log)"
done
sub=250,40,299,7
for sc in pure meta clock; do
  flag=""; [ $sc = pure ] && flag="--direct"
  n=$(jq -r '.frames|length' $OUT/$sc.seq.json); last=$((n-1)); s=$sub; [ $sc = clock ] && s=50,10,$last
  run "mosio frames $P --scene $sc --frames $s --order seq --pages 1 $flag -o $OUT/$sc.d.json > $OUT/$sc.d.log 2> $OUT/$sc.d.err" || { bad "$sc direct: $(tail -c 300 $OUT/$sc.d.log)"; continue; }
  # manifests list frames by number: compare against the same frames of the sequential run
  want=$(jq -c --argjson idx "[$(echo $s | tr , '\n' | sort -n | paste -sd,)]" '[.frames[$idx[]]]' $OUT/$sc.seq.json)
  got=$(jq -c '.frames' $OUT/$sc.d.json)
  seek=$(jq -r .seek $OUT/$sc.d.log); rep=$(jq -r .stages.replayed_frames $OUT/$sc.d.log)
  if [ $sc = clock ]; then
    [ "$seek" = replay ] && [ "$rep" -gt 0 ] && grep -q "cannot seek directly" $OUT/$sc.d.err && [ "$want" = "$got" ] \
      && echo "  clock: stateful scene fell back to replay ($rep frames replayed), frames match" || bad "clock seek=$seek replayed=$rep match=$([ "$want" = "$got" ] && echo y || echo n) $(head -c 300 $OUT/$sc.d.err)"
  else
    [ "$seek" = direct ] && [ "$rep" = 0 ] && [ "$want" = "$got" ] \
      && echo "  $sc: frames [$s] seeked directly (0 replayed), identical to the sequential run" || bad "$sc seek=$seek replayed=$rep match=$([ "$want" = "$got" ] && echo y || echo n)"
  fi
done
# the replayed path of the same out-of-order request replays (the default for a scene without a seek field)
run "mosio frames $P --scene pure --frames 299,7 --order seq --pages 1 -o $OUT/pure.r.json > $OUT/pure.r.log 2>&1"
[ "$(jq -r .seek $OUT/pure.r.log)" = replay ] && [ "$(jq -r .stages.replayed_frames $OUT/pure.r.log)" -ge 299 ] \
  && echo "  pure without --direct: replays ($(jq -r .stages.replayed_frames $OUT/pure.r.log) frames)" || bad "pure replay: $(head -c 300 $OUT/pure.r.log)"
# a replay that takes seconds says what it is doing on stderr, and how to skip it
run "mosio frames $P --scene slow --frames 190 --order seq --pages 1 -o $OUT/slow.json > $OUT/slow.log 2> $OUT/slow.err" || bad "slow: $(tail -c 300 $OUT/slow.log)"
if grep -q "scene 'slow' frame 190: replaying frame" $OUT/slow.err && grep -q -- "--direct" $OUT/slow.err; then
  echo "  slow replay: $(grep -c replaying $OUT/slow.err) progress lines on stderr in $(jq -r '.wall_ms/1000|floor' $OUT/slow.log) s"
else bad "slow replay printed no progress ($(jq -r '.wall_ms/1000|floor' $OUT/slow.log 2>/dev/null) s): $(head -c 300 $OUT/slow.err)"; fi
run "mosio stills $P --scene meta --at 290 -o $OUT/stills > $OUT/stills.json 2>&1" || bad "stills: $(tail -c 300 $OUT/stills.json)"
[ "$(jq -r '.stills[0].seek' $OUT/stills.json)" = direct ] && echo "  stills: meta frame 290 seeked directly" || bad "stills seek=$(jq -r '.stills[0].seek' $OUT/stills.json)"
run "mosio stills $P --scene pure --at 290 --direct -o $OUT/stills2 > $OUT/stills2.json 2>&1"
[ "$(jq -r '.stills[0].seek' $OUT/stills2.json)" = direct ] && echo "  stills --direct: pure frame 290 seeked directly" || bad "stills --direct seek=$(jq -r '.stills[0].seek' $OUT/stills2.json)"
# media frame: a 16x16 PNG clip over the scene (fixture assets are generated, never committed)
run "mkdir -p $OUT/media/assets && python3 -I -c '
import zlib, struct, sys
c = lambda t, d: struct.pack(\">I\", len(d)) + t + d + struct.pack(\">I\", zlib.crc32(t + d) & 0xffffffff)
raw = b\"\".join(b\"\\x00\" + bytes([230, 60, 60, 255]) * 16 for _ in range(16))
open(sys.argv[1], \"wb\").write(b\"\\x89PNG\\r\\n\\x1a\\n\" + c(b\"IHDR\", struct.pack(\">IIBBBBB\", 16, 16, 8, 6, 0, 0, 0)) + c(b\"IDAT\", zlib.compress(raw)) + c(b\"IEND\", b\"\"))
' $OUT/media/assets/dot.png"
run "mosio media frame $OUT/media --frame 290 -o $OUT/m-direct.png > $OUT/m-direct.json 2>&1" || bad "media frame direct: $(tail -c 300 $OUT/m-direct.json)"
if [ "$(jq -r '.scene_frames_seeked[0]' $OUT/m-direct.json)" = pure ] && [ "$(jq -r .exact $OUT/m-direct.json)" = false ]; then
  echo "  media frame: scene 'pure' frame seeked directly ($(jq -r '.ms|floor' $OUT/m-direct.json) ms)"
else bad "media frame direct: $(head -c 400 $OUT/m-direct.json)"; fi
# the same composite after the scene's full run (seek field removed): pixels agree
run "jq 'del(.scenes[0].seek)' $OUT/media/mosio.json > $OUT/media/m.json && mv $OUT/media/m.json $OUT/media/mosio.json"
run "mosio media frame $OUT/media --frame 290 -o $OUT/m-run.png > $OUT/m-run.json 2> $OUT/m-run.err" || bad "media frame run: $(tail -c 300 $OUT/m-run.json)"
[ "$(jq -r '.scene_runs_rendered[0]' $OUT/m-run.json)" = pure ] && [ "$(jq -r .rgba_blake3 $OUT/m-run.json)" = "$(jq -r .rgba_blake3 $OUT/m-direct.json)" ] \
  && grep -q "no cached run" $OUT/m-run.err && echo "  media frame: full scene run gives the same pixels, and says so on stderr" || bad "media frame run: $(head -c 300 $OUT/m-run.json) $(head -c 200 $OUT/m-run.err)"
[ $fails = 0 ]
