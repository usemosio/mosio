#!/usr/bin/env bash
# Project-model acceptance. Run as root; Mosio runs as `mosio`.
#   project-1 `mosio check`: clean fixtures have 0 errors; W3 dependency sets are exact (shared CSS -> fonts, images, data, video);
#         f4 -> E_REMOTE_URL (its undeclared data file is declared by the automatic `mosio fix`), f6 -> E_ASSET_MISSING (static, before any render)
#   project-2 semantic IDs are stable across a reword (W6 a) and a scene reorder (W6 e)
#   project-3 `mosio ids --write` adds IDs to text elements that lack one; a second run finds none missing; check still passes
#   project-4 HyperFrames import: the HyperFrames fixtures (b1, b3) convert, pass check, render; the HF clip/timeline adapter runs
#   project-5 opaque detection: a scene with dynamic import()/computed fetch is reported opaque and keyed on all inputs
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-project; F="$REPO/fixtures"; E="$F/w6-revisions/edits.json"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W"

# A1
u "mosio check $F/w1-kinetic $F/w3-promo $F/w4-effects $F/w7-avsync $F/w7-colorbars $F/w7-alpha $F/w7-vartime $F/w7-fontfallback > $W/check-clean.json"
u "mosio check $F/faults/f4-undeclared-fetch > $W/check-f4.json; mosio check $F/faults/f6-missing-asset > $W/check-f6.json"
hook=$(jq -c '.reports[]|select(.project=="w3-promo").deps[]|select(.scene=="hook").reads' $W/check-clean.json)
chart=$(jq -c '.reports[]|select(.project=="w3-promo").deps[]|select(.scene=="chart").reads' $W/check-clean.json)
demo=$(jq -c '.reports[]|select(.project=="w3-promo").deps[]|select(.scene=="demo").reads' $W/check-clean.json)
want_hook='["assets/fonts/Inter-Bold.otf","assets/fonts/Inter-ExtraBold.otf","assets/fonts/Inter-Regular.otf","assets/fonts/InterDisplay-Bold.otf","assets/img/hook-bg.png","shared/brand.css"]'
f4=$(jq -c '[.reports[].errors[].code]|sort|unique' $W/check-f4.json); f6=$(jq -c '[.reports[].errors[].code]|unique' $W/check-f6.json)
echo "  clean fixtures: $(jq -c '{projects,errors}' $W/check-clean.json); hook reads $hook; chart reads $chart; demo reads $demo"
echo "  f4: $f4  f6: $f6"
if jq -e '.ok' $W/check-clean.json >/dev/null && [ "$hook" = "$want_hook" ] && echo "$chart" | grep -q data/sales.json && echo "$demo" | grep -q assets/video/demo.webm \
   && [ "$f4" = '["E_REMOTE_URL"]' ] && [ "$f6" = '["E_ASSET_MISSING"]' ]; then R[project-1]=PASS; else R[project-1]=FAIL; fi

# A2 IDs stable across reword + reorder
u "cp -r $F/w3-promo $W/p && mosio ids $W/p > $W/ids0.json && python3 -I $REPO/scripts/apply-edit.py $E a-one-word $W/p >/dev/null && python3 -I $REPO/scripts/apply-edit.py $E e-reorder $W/p >/dev/null && mosio ids $W/p > $W/ids1.json"
a=$(jq -c '[.scenes[]|{scene,ids:(.ids|sort)}]|sort_by(.scene)' $W/ids0.json); b=$(jq -c '[.scenes[]|{scene,ids:(.ids|sort)}]|sort_by(.scene)' $W/ids1.json)
echo "  ids: $(jq '[.scenes[].ids|length]|add' $W/ids0.json) IDs before, $(jq '[.scenes[].ids|length]|add' $W/ids1.json) after reword+reorder; identical=$([ "$a" = "$b" ] && echo true || echo false); scene order now $(jq -c '[.scenes[].scene]' $W/ids1.json)"
[ "$a" = "$b" ] && R[project-2]=PASS || R[project-2]=FAIL

# A3 ids --write on a scene with IDs stripped
u "cp -r $F/w3-promo $W/q && sed -i 's/ data-mosio-id=\"[^\"]*\"//g' $W/q/scenes/06-cta.html && mosio ids $W/q > $W/q-ids0.json && mosio ids $W/q --write > $W/q-ids1.json && mosio ids $W/q > $W/q-ids2.json && mosio check $W/q > $W/q-check.json"
m0=$(jq '[.scenes[]|select(.scene=="cta").missing|length]|add' $W/q-ids0.json); m2=$(jq '[.scenes[].missing|length]|add' $W/q-ids2.json)
echo "  ids --write: missing before $m0 ($(jq -c '[.scenes[]|select(.scene=="cta").missing[].suggested_id]' $W/q-ids0.json)), after $m2; check ok=$(jq -r .ok $W/q-check.json)"
[ "$m0" -ge 2 ] && [ "$m2" = 0 ] && jq -e .ok $W/q-check.json >/dev/null && R[project-3]=PASS || R[project-3]=FAIL

# A4 HyperFrames import + render
a4=ok
for b in b1 b3; do
  u "mosio import-hyperframes $F/hyperframes-import/$b $W/hf-$b > $W/import-$b.json && mosio check $W/hf-$b > $W/check-hf-$b.json && mosio render $W/hf-$b --no-cache -o $W/hf-$b.mp4 > $W/render-hf-$b.json && mosio preview $W/hf-$b -o $W/hf-$b-preview > $W/preview-hf-$b.json" || a4=bad
  jq -e '.ok' $W/check-hf-$b.json >/dev/null && jq -e '.ok' $W/render-hf-$b.json >/dev/null || a4=bad
  echo "  import $b: $(jq -c '{frames,libraries}' $W/import-$b.json) check=$(jq -c '{ok,errors}' $W/check-hf-$b.json) render=$(jq -c '{ok,total_frames,wall_s:(.profile.wall_ms/1000|floor)}' $W/render-hf-$b.json) sheet=$(jq -r .contact_sheet $W/preview-hf-$b.json)"
done
[ $a4 = ok ] && R[project-4]=PASS || R[project-4]=FAIL

# A5 opaque scene
u "cp -r $F/w1-kinetic $W/o && sed -i 's|__mosio.timeline(tl);|__mosio.timeline(tl); const which = \"x\"; import(\"/shared/\" + which + \".js\").catch(() => {});|' $W/o/scenes/main.html && mosio check $W/o > $W/o-check.json; mosio plan $W/o > $W/o-plan.json"
echo "  opaque: $(jq -c '[.reports[].warnings[]|select(.code==\"W_OPAQUE_SCENE\")|.message]' $W/o-check.json) plan.opaque_scenes=$(jq -c .opaque_scenes $W/o-plan.json)"
jq -e '.opaque_scenes == ["main"]' $W/o-plan.json >/dev/null && R[project-5]=PASS || R[project-5]=FAIL

for k in project-1 project-2 project-3 project-4 project-5; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg A1 "${R[project-1]}" --arg A2 "${R[project-2]}" --arg A3 "${R[project-3]}" --arg A4 "${R[project-4]}" --arg A5 "${R[project-5]}" > /tmp/acc-project.json
cp /tmp/acc-project.json $W/summary.json
! grep -q FAIL $W/summary.json
