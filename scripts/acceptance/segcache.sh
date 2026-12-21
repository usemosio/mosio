#!/usr/bin/env bash
# Segment cache acceptance (docs/design/SEGMENT-CACHE.md). Run as root in the sandbox; rendering runs as the `mosio` user.
#   segcache-1 W3 split into a cold cache, assembled from the cache: the MP4 is byte-identical to one `mosio render`
#   segcache-2 one scene edited: the plan marks the untouched units cached, only the edited scene's run and its two
#              transitions are rendered, and the result is byte-identical to a fresh full render of the edited project
#   segcache-3 a fully warm plan has every part cached; a corrupt cached blob is refused (never served) and a part render repairs it
#   segcache-4 the Cloud Run entrypoint (directory backend): cold run, edit, warm run; the output is byte-identical to a full render
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-segcache; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W/out && cp -r $F/w3-promo $W/proj && cp -r $F/w3-promo $W/edit"
# the edit: one line of text in the third scene (features); its run and the two transitions that blend it change
u "cd $W && sed -i 's/Edit one word, re-render one scene/Edit one word, render one scene/' edit/scenes/03-features.html && ! cmp -s proj/scenes/03-features.html edit/scenes/03-features.html"
sha() { sha256sum "$1" | cut -d' ' -f1; }
# the frame manifests agree on everything but the path they name as their source
same_frames() { [ "$(jq -cS 'del(.source)' "$1")" = "$(jq -cS 'del(.source)' "$2")" ]; }

# the reference renders: no cache, one process
u "cd $W && mosio render proj --no-cache -o out/ref.mp4 > ref.json 2> ref.err"
u "cd $W && mosio render edit --no-cache -o out/ref-edit.mp4 > ref-edit.json 2> ref-edit.err"

# segcache-1: cold
u "cd $W && mosio render proj --plan --parts 3 --cache-dir cache -o out/cold.plan.json > cold-plan.json 2> cold-plan.err"
n=$(jq '.parts|length' "$W/cold-plan.json")
for ((i = 0; i < n; i++)); do
  u "cd $W && mosio render proj --part $i --plan out/cold.plan.json --cache-dir cache -o out/cold-part$i.mp4 > cold-part$i.json 2> cold-part$i.err"
done
# no part files: every segment is read from the cache
u "cd $W && mosio render-assemble proj --plan out/cold.plan.json --cache-dir cache -o out/cold.mp4 > cold-asm.json 2> cold-asm.err"
if [ "$n" = 3 ] && jq -e '.cache.units_cached==0 and .cache.parts_cached==0' "$W/cold-plan.json" >/dev/null \
   && jq -e '.ok and .parts_from_cache==3' "$W/cold-asm.json" >/dev/null \
   && [ "$(sha $W/out/cold.mp4)" = "$(sha $W/out/ref.mp4)" ] && same_frames "$W/out/cold.frames.json" "$W/out/ref.frames.json"; then
  R[segcache-1]=PASS; else R[segcache-1]=FAIL; fi
echo "  cold: parts=$n cache=$(jq -c .cache $W/cold-plan.json) from_cache=$(jq -c .parts_from_cache $W/cold-asm.json) sha(cache)=$(sha $W/out/cold.mp4 | cut -c1-16) sha(full)=$(sha $W/out/ref.mp4 | cut -c1-16)"
echo "  rendered per part: $(for ((i = 0; i < n; i++)); do jq -r '.segments_rendered' $W/cold-part$i.json; done | tr '\n' ' ')"

# segcache-2: edit, plan against the warm cache, render only what is not cached
u "cd $W && mosio render edit --plan --parts 3 --cache-dir cache -o out/warm.plan.json > warm-plan.json 2> warm-plan.err"
total=$(jq '.units|length' "$W/warm-plan.json")
miss=$(jq '[.units[]|select(.cached|not)]|length' "$W/warm-plan.json")
missing_ids=$(jq -r '[.units[]|select(.cached|not)|.id]|sort|join(" ")' "$W/warm-plan.json")
want_ids=$(printf '%s\n' body:features transition:product\>features transition:features\>demo | sort | tr '\n' ' ' | sed 's/ $//')
rendered=0; ran=""
for ((i = 0; i < n; i++)); do
  if jq -e ".parts[$i].cached" "$W/warm-plan.json" >/dev/null; then continue; fi
  u "cd $W && mosio render edit --part $i --plan out/warm.plan.json --cache-dir cache -o out/warm-part$i.mp4 > warm-part$i.json 2> warm-part$i.err"
  rendered=$((rendered + $(jq -r '.segments_rendered' "$W/warm-part$i.json"))); ran="$ran $i"
done
u "cd $W && mosio render-assemble edit --plan out/warm.plan.json --cache-dir cache -o out/warm.mp4 > warm-asm.json 2> warm-asm.err"
if [ "$total" = 11 ] && [ "$miss" = 3 ] && [ "$missing_ids" = "$want_ids" ] && [ "$rendered" = 3 ] \
   && jq -e '.ok and .parts_from_cache==3' "$W/warm-asm.json" >/dev/null \
   && [ "$(sha $W/out/warm.mp4)" = "$(sha $W/out/ref-edit.mp4)" ] && same_frames "$W/out/warm.frames.json" "$W/out/ref-edit.frames.json" \
   && [ "$(sha $W/out/warm.mp4)" != "$(sha $W/out/ref.mp4)" ]; then
  R[segcache-2]=PASS; else R[segcache-2]=FAIL; fi
echo "  edit: units=$total uncached=$miss ($missing_ids) parts rendered:$ran segments rendered=$rendered cache=$(jq -c .cache $W/warm-plan.json)"
echo "  edit: sha(cache)=$(sha $W/out/warm.mp4 | cut -c1-16) sha(full)=$(sha $W/out/ref-edit.mp4 | cut -c1-16)"

# segcache-3: everything warm; then damage one blob
u "cd $W && mosio render edit --plan --parts 3 --cache-dir cache -o out/hot.plan.json > hot-plan.json 2> hot-plan.err"
victim=$(jq -r '.units[0].key' "$W/hot-plan.json")
blob=$(jq -r .blob "$W/cache/ac/${victim:0:2}/$victim.json")
u "cd $W && chmod u+w cache/cas/${blob:0:2}/$blob && head -c 100 cache/cas/${blob:0:2}/$blob > cache/cas/trunc && mv cache/cas/trunc cache/cas/${blob:0:2}/$blob"
u "cd $W && mosio render edit --plan --parts 3 --cache-dir cache -o out/dmg.plan.json > dmg-plan.json 2> dmg-plan.err"
u "cd $W && mosio render-assemble edit --plan out/dmg.plan.json --cache-dir cache -o out/dmg.mp4 > dmg-asm.json 2> dmg-asm.err; echo \$? > dmg-asm.rc"
# the first part holds the damaged unit; rendering it again repairs the cache entry
u "cd $W && mosio render edit --part 0 --plan out/dmg.plan.json --cache-dir cache -o out/dmg-part0.mp4 > dmg-part0.json 2> dmg-part0.err"
u "cd $W && mosio render-assemble edit --plan out/dmg.plan.json --cache-dir cache -o out/fix.mp4 > fix-asm.json 2> fix-asm.err"
if jq -e '.cache.parts_cached==3 and .cache.units_cached==11' "$W/hot-plan.json" >/dev/null \
   && jq -e '.cache.parts_cached==2 and (.parts[0].cached|not)' "$W/dmg-plan.json" >/dev/null \
   && [ "$(cat $W/dmg-asm.rc)" != 0 ] && grep -q E_SPLIT_PART "$W/dmg-asm.json" "$W/dmg-asm.err" && [ ! -e "$W/out/dmg.mp4" ] \
   && jq -e '.segments_rendered>=1' "$W/dmg-part0.json" >/dev/null \
   && [ "$(sha $W/out/fix.mp4)" = "$(sha $W/out/ref-edit.mp4)" ]; then
  R[segcache-3]=PASS; else R[segcache-3]=FAIL; fi
echo "  warm plan: $(jq -c .cache $W/hot-plan.json); damaged blob: $(jq -c .cache $W/dmg-plan.json) assemble rc=$(cat $W/dmg-asm.rc)"

# segcache-4: the entrypoint (`mosio cloudrun`), directory backend
EP=cloudrun
ep() { # ep KIND PROJECT RUN OUT LOG [extra env]: stdout to $W/LOG.json, stderr to $W/LOG.err
  u "cd $W && env MOSIO_PROJECT_DIR=$W/$2 MOSIO_SPLIT_PREFIX=$W/ep-$3 MOSIO_CACHE_URL=$W/ep-cache MOSIO_WORK_DIR=$W/ep-work MOSIO_OUTPUT=$W/out/$4 MOSIO_PARTS=3 ${6:-} mosio $EP $1 > $W/$5.json 2> $W/$5.err"
}
epfail=0
ep plan proj r1 x ep-plan1 || epfail=1
for i in 0 1 2; do ep part proj r1 x "ep-part1-$i" "MOSIO_PART=$i" || epfail=1; done
ep assemble proj r1 ep1.mp4 ep-asm1 || epfail=1
ep plan edit r2 x ep-plan2 || epfail=1
for i in 0 1 2; do ep part edit r2 x "ep-part2-$i" "MOSIO_PART=$i" || epfail=1; done
ep assemble edit r2 ep2.mp4 ep-asm2 || epfail=1
stored=$(for i in 0 1 2; do jq -r '.segments_stored // 0' "$W/ep-part2-$i.json"; done | awk '{s+=$1} END{print s+0}')
if [ "$epfail" = 0 ] && [ "$(sha $W/out/ep1.mp4)" = "$(sha $W/out/ref.mp4)" ] && [ "$(sha $W/out/ep2.mp4)" = "$(sha $W/out/ref-edit.mp4)" ] \
   && [ "$stored" = 3 ] && jq -e '.parts_cached|length>=1' "$W/ep-plan2.json" >/dev/null; then
  R[segcache-4]=PASS; else R[segcache-4]=FAIL; fi
echo "  entrypoint: fail=$epfail stored(edit)=$stored skipped parts=$(jq -c .parts_cached $W/ep-plan2.json) sha=$(sha $W/out/ep2.mp4 | cut -c1-16)"

for k in segcache-1 segcache-2 segcache-3 segcache-4; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg s1 "${R[segcache-1]}" --arg s2 "${R[segcache-2]}" --arg s3 "${R[segcache-3]}" --arg s4 "${R[segcache-4]}" > $W/summary.json
! grep -q FAIL $W/summary.json
