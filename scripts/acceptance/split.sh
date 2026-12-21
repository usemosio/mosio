#!/usr/bin/env bash
# Split render acceptance. Run as root in the sandbox; rendering runs as the `mosio` user.
#   split-1 W3 (6 scenes, 5 transitions, two audio tracks): plan + parts + assemble decodes to the same frames and the
#           same audio as one `mosio render`, and the result passes the container probe
#   split-2 A/V sync (the fixture cut into two scenes at a flash boundary): the split render passes the flash/beep check
#   split-3 refusals: a part of another project state, a missing part, a part given twice, a bad --part index
#   split-4 a part that needs a neighbour's transition edge frames (halo) renders the same frames as the full run
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-split; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W && cp -r $F/w3-promo $W/w3-promo && cp -r $F/w7-avsync $W/avsync2"
# the A/V sync fixture as two scenes of 150 frames (the flash and the beep both repeat every 30 frames)
u "cd $W && python3 -I -c \"
import json
j = json.load(open('avsync2/mosio.json'))
j['scenes'] = [{'id': 'sync-a', 'src': 'scenes/sync.html', 'frames': 150}, {'id': 'sync-b', 'src': 'scenes/sync.html', 'frames': 150}]
json.dump(j, open('avsync2/mosio.json', 'w'))
\""

# split-1
u "cd $W && mosio render w3-promo --no-cache -o out/w3-one.mp4 > w3-one.json 2> w3-one.err"
u "cd $W && mosio render w3-promo --plan --parts 3 -o out/w3.plan.json > w3-plan.json 2> w3-plan.err"
n=$(jq '.parts|length' "$W/w3-plan.json")
for ((i = n - 1; i >= 0; i--)); do   # reverse order: parts do not depend on each other
  u "cd $W && mosio render w3-promo --part $i --plan out/w3.plan.json --no-cache -o out/w3-part$i.mp4 > w3-part$i.json 2> w3-part$i.err"
done
parts=$(for ((i = 0; i < n; i++)); do printf 'out/w3-part%s.mp4 ' "$i"; done)
u "cd $W && mosio render-assemble w3-promo --plan out/w3.plan.json -o out/w3-split.mp4 $parts > w3-asm.json 2> w3-asm.err"
u "cd $W && mosio oracle hash out/w3-one.mp4 -o w3-one.decoded.json > /dev/null && mosio oracle hash out/w3-split.mp4 -o w3-split.decoded.json > /dev/null && mosio oracle compare w3-one.decoded.json w3-split.decoded.json > w3.cmp.json; mosio oracle compare out/w3-one.frames.json out/w3-split.frames.json > w3.rawcmp.json"
u "cd $W && mosio oracle probe out/w3-split.mp4 --fps 30 --frames 1800 > w3-split.probe.json"
if [ "$n" = 3 ] && jq -e '.equal' "$W/w3.cmp.json" >/dev/null && jq -e '.equal' "$W/w3.rawcmp.json" >/dev/null \
   && jq -e '.ok and .problems==[]' "$W/w3-split.probe.json" >/dev/null && jq -e '.ok' "$W/w3-asm.json" >/dev/null; then R[split-1]=PASS; else R[split-1]=FAIL; fi
echo "  W3 split: parts=$n cmp=$(jq -c '{equal,mismatched_frames}' $W/w3.cmp.json) raw=$(jq -c '{equal}' $W/w3.rawcmp.json) probe=$(jq -c '{frames,max_pts_drift_frames,problems}' $W/w3-split.probe.json) cost=$(jq -c '.estimate.speedup' $W/w3-plan.json)"
echo "  plan: $(jq -c '[.parts[]|{i:.index,frames,units:(.units|length),halo}]' $W/w3-plan.json)"
echo "  one-process $(jq -r '.profile.wall_ms|floor' $W/w3-one.json) ms; parts $(for ((i = 0; i < n; i++)); do jq -r '.profile.wall_ms|floor' $W/w3-part$i.json; done | tr '\n' ' ') ms; assemble $(jq -r '.profile.wall_ms|floor' $W/w3-asm.json) ms"

# split-2
u "cd $W && mosio render avsync2 --no-cache -o out/av-one.mp4 > av-one.json 2> av-one.err"
u "cd $W && mosio render avsync2 --plan --parts 2 -o out/av.plan.json > av-plan.json 2> av-plan.err"
for i in 0 1; do u "cd $W && mosio render avsync2 --part $i --plan out/av.plan.json -o out/av-part$i.mp4 > av-part$i.json 2> av-part$i.err"; done
u "cd $W && mosio render-assemble avsync2 --plan out/av.plan.json -o out/av-split.mp4 out/av-part0.mp4 out/av-part1.mp4 > av-asm.json 2> av-asm.err"
u "cd $W && python3 -I $REPO/scripts/check-media.py avsync out/av-split.mp4 30 > av-split.check.json; mosio oracle hash out/av-one.mp4 -o av-one.decoded.json >/dev/null; mosio oracle hash out/av-split.mp4 -o av-split.decoded.json >/dev/null; mosio oracle compare av-one.decoded.json av-split.decoded.json > av.cmp.json"
if jq -e .ok "$W/av-split.check.json" >/dev/null && jq -e .equal "$W/av.cmp.json" >/dev/null; then R[split-2]=PASS; else R[split-2]=FAIL; fi
echo "  avsync split: $(head -c 300 $W/av-split.check.json) cmp=$(jq -c '{equal}' $W/av.cmp.json)"

# split-3 refusals
code() { jq -r '(.error // .code // "")' "$1" 2>/dev/null | cut -d: -f1; }
cp -r "$W/w3-promo" "$W/w3-edited"; chown -R mosio "$W/w3-edited" 2>/dev/null || true
u "cd $W && sed -i 's/\"frames\": 300/\"frames\": 301/' w3-edited/mosio.json"
u "cd $W && mosio render w3-edited --part 0 --plan out/w3.plan.json -o out/x.mp4 > bad-mismatch.json 2> bad-mismatch.err; echo \$? > bad-mismatch.rc"
u "cd $W && mosio render-assemble w3-promo --plan out/w3.plan.json -o out/x.mp4 out/w3-part0.mp4 out/w3-part1.mp4 > bad-missing.json 2> bad-missing.err"
u "cd $W && mosio render-assemble w3-promo --plan out/w3.plan.json -o out/x.mp4 out/w3-part0.mp4 out/w3-part0.mp4 out/w3-part1.mp4 out/w3-part2.mp4 > bad-dup.json 2> bad-dup.err"
u "cd $W && mosio render w3-promo --part 9 --plan out/w3.plan.json -o out/x.mp4 > bad-index.json 2> bad-index.err"
u "cd $W && mosio render w3-promo --part 0 -o out/x.mp4 > bad-noplan.json 2> bad-noplan.err"
ok=1
for pair in "bad-mismatch:E_SPLIT_MISMATCH" "bad-missing:E_SPLIT_PART" "bad-dup:E_SPLIT_PART" "bad-index:E_SPLIT_ARGS" "bad-noplan:E_SPLIT_ARGS"; do
  f=${pair%%:*}; want=${pair##*:}
  if ! grep -q "$want" "$W/$f.json" "$W/$f.err" 2>/dev/null; then ok=0; echo "  expected $want from $f: $(head -c 200 $W/$f.json) $(head -c 200 $W/$f.err)"; fi
done
[ "$ok" = 1 ] && R[split-3]=PASS || R[split-3]=FAIL
[ ! -e "$W/out/x.mp4" ] || R[split-3]=FAIL

# split-4: one part per unit, so every transition's neighbours are another part's: the halo path
u "cd $W && mosio render w3-promo --plan --max-frames 330 -o out/w3.fine.plan.json > w3-fine.json 2> w3-fine.err"
m=$(jq '.parts|length' "$W/w3-fine.json")
for ((i = 0; i < m; i++)); do u "cd $W && mosio render w3-promo --part $i --plan out/w3.fine.plan.json --no-cache -o out/f-part$i.mp4 > f-part$i.json 2> f-part$i.err"; done
fparts=$(for ((i = 0; i < m; i++)); do printf 'out/f-part%s.mp4 ' "$i"; done)
u "cd $W && mosio render-assemble w3-promo --plan out/w3.fine.plan.json -o out/w3-fine.mp4 $fparts > f-asm.json 2> f-asm.err; mosio oracle hash out/w3-fine.mp4 -o w3-fine.decoded.json >/dev/null; mosio oracle compare w3-one.decoded.json w3-fine.decoded.json > w3-fine.cmp.json"
if [ "$m" -ge 6 ] && jq -e '[.parts[].halo|length]|add > 0' "$W/w3-fine.json" >/dev/null && jq -e .equal "$W/w3-fine.cmp.json" >/dev/null; then R[split-4]=PASS; else R[split-4]=FAIL; fi
echo "  fine split: parts=$m halo=$(jq -c '[.parts[].halo]' $W/w3-fine.json) cmp=$(jq -c '{equal}' $W/w3-fine.cmp.json)"

for k in split-1 split-2 split-3 split-4; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg split1 "${R[split-1]}" --arg split2 "${R[split-2]}" --arg split3 "${R[split-3]}" --arg split4 "${R[split-4]}" > $W/summary.json
! grep -q FAIL $W/summary.json
