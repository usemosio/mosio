#!/usr/bin/env bash
# Export acceptance. Run as root in the sandbox; rendering runs as the `mosio` user.
#   export-1 W3 export: exact frame count, monotonic PTS on the grid, A/V duration, explicit BT.709/tv tags
#   export-2 A/V sync fixture: offset between flash frames and beep onsets <= 1 frame
#   export-3 colour bars round-trip within 3/255 per channel with the declared tags
#   export-4 alpha survives in ProRes 4444 (corner transparent, half-transparent square)
#   export-5 renderer crash mid-segment: segment discarded and retried; output == clean render (raw hashes + PCM)
#   export-6 W3 on 4 vCPU / 8 GiB without OOM; concurrency decision, peak RSS and per-stage profile in the report
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-export; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W && for p in w3-promo w1-kinetic w7-avsync w7-colorbars w7-alpha; do cp -r $F/\$p $W/\$p; done"

# A1 + A6
u "cd $W && mosio render w3-promo --no-cache -o out/w3.mp4 > w3.json 2> w3.err"
u "cd $W && mosio oracle probe out/w3.mp4 --fps 30 --frames 1800 > w3.probe.json"
tags=$(u "ffprobe -v error -select_streams v:0 -show_entries stream=color_primaries,color_transfer,color_space,color_range -of csv=p=0 $W/out/w3.mp4")
if jq -e .ok "$W/w3.probe.json" >/dev/null && [ "$tags" = "tv,bt709,bt709,bt709" ]; then R[export-1]=PASS; else R[export-1]=FAIL; fi
echo "  W3: $(jq -c '{frames,max_pts_drift_frames,video_duration_s,audio_duration_s,problems}' $W/w3.probe.json) tags=$tags"
if jq -e '.ok and (.execution.concurrency.decision|length>0) and .profile.peak_rss_mb>0 and .profile.stages.captured_frames>0' "$W/w3.json" >/dev/null \
   && ! dmesg 2>/dev/null | grep -qi "killed process"; then R[export-6]=PASS; else R[export-6]=FAIL; fi
echo "  W3 profile: $(jq -c '{workers, decision:.execution.concurrency.decision, wall_s:(.profile.wall_ms/1000|floor), peak_rss_mb:(.profile.peak_rss_mb|floor), capture_s:(.profile.stages.capture_ms/1000|floor), seek_barrier_s:(.profile.stages.seek_barrier_ms/1000|floor), png_decode_s:(.profile.stages.decode_ms/1000|floor), encode_write_s:(.profile.encode_write_ms/1000|floor), concat_mux_ms:(.profile.concat_mux_ms|floor)}' $W/w3.json)"

# A2 A/V sync
u "cd $W && mosio render w7-avsync --no-cache -o out/avsync.mp4 > avsync.json && python3 -I $REPO/scripts/check-media.py avsync out/avsync.mp4 30 > avsync.check.json"
jq -e .ok "$W/avsync.check.json" >/dev/null && R[export-2]=PASS || R[export-2]=FAIL
echo "  avsync: $(cat $W/avsync.check.json 2>/dev/null | head -c 400)"

# A3 colour bars
u "cd $W && mosio render w7-colorbars --no-cache -o out/bars.mp4 > bars.json && python3 -I $REPO/scripts/check-media.py colorbars out/bars.mp4 w7-colorbars/expect.json > bars.check.json"
jq -e .ok "$W/bars.check.json" >/dev/null && R[export-3]=PASS || R[export-3]=FAIL
echo "  colorbars: $(cat $W/bars.check.json 2>/dev/null)"

# A4 alpha (default preset of w7-alpha = ProRes 4444)
u "cd $W && mosio render w7-alpha --no-cache -o out/alpha.mov > alpha.json && python3 -I $REPO/scripts/check-media.py alpha out/alpha.mov w7-alpha/expect.json > alpha.check.json"
jq -e .ok "$W/alpha.check.json" >/dev/null && R[export-4]=PASS || R[export-4]=FAIL
echo "  alpha: $(cat $W/alpha.check.json 2>/dev/null) $(jq -r .error $W/alpha.json 2>/dev/null | grep -v null | head -c 300)"

# A5 crash recovery: kill one renderer process while W1 renders; compare with a clean render. One worker: the kill comes
# after 2 s and needs a render that is still running then (parallel slices finish sooner; hardening-2 injects a crash
# into a parallel render)
u "cd $W && mosio render w1-kinetic --no-cache --workers 1 -o out/w1-clean.mp4 > w1-clean.json"
# wait on the render's PID (a `pgrep -f "mosio render"` loop matched its own shell and never ended)
u "cd $W && { mosio render w1-kinetic --no-cache --workers 1 -o out/w1-crash.mp4 > w1-crash.json 2>&1 & pid=\$!; sleep 2; pkill -KILL -u mosio -f -n -- '--type=renderer' && echo killed-one-renderer; wait \$pid; }"
u "cd $W && mosio oracle compare out/w1-clean.frames.json out/w1-crash.frames.json > w1-crash.cmp.json"
if jq -e .equal "$W/w1-crash.cmp.json" >/dev/null && jq -e '.ok and .profile.retries >= 1' "$W/w1-crash.json" >/dev/null; then R[export-5]=PASS; else R[export-5]=FAIL; fi
echo "  crash: render ok=$(jq -r .ok $W/w1-crash.json) retries=$(jq -r .profile.retries $W/w1-crash.json) cmp=$(jq -c '{equal,mismatched_frames}' $W/w1-crash.cmp.json) $(jq -r .error $W/w1-crash.json | grep -v null | head -c 300)"

for k in export-1 export-2 export-3 export-4 export-5 export-6; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg A1 "${R[export-1]}" --arg A2 "${R[export-2]}" --arg A3 "${R[export-3]}" --arg A4 "${R[export-4]}" --arg A5 "${R[export-5]}" --arg A6 "${R[export-6]}" > /tmp/acc-export.json
cp /tmp/acc-export.json $W/summary.json
! grep -q FAIL $W/summary.json
