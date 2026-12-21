#!/usr/bin/env bash
# Inspection acceptance. Run as root; Mosio runs as `mosio`.
#   inspect-1 seeded defects: >= 9 of 10 known defects detected with the right code (and ID where given)
#   inspect-2 0 false reports on the 10 known-clean lines of that fixture
#   inspect-3 inspection of the W3 promo and W1: no error-level findings on intentionally clean content (false-positive rate)
#   inspect-4 preview: stills at the beats + contact sheet + per-ID boxes for every scene
#   inspect-5 actionable findings: every geometry/readability finding has scene file:line, a numeric fix and a crop PNG
#   inspect-6 stills --at: anchored contact sheet (scene.start, scene.end, a time)
#   inspect-7 motion (--motion, opt-in): pop and jump flagged, the smooth mover is not, a long scene is capped and noticed
#   inspect-8 craft: blank first frame, short text hold, dead span and silent film flagged; the clean controls are not
#   inspect-9 text outside its card: a 3-line title hanging out of a glass card is E_TEXT_OUTSIDE_CARD; a fitting title and a clipping card are not
#   inspect-10 marks outside their card: a barcode running past its label is W_MARK_OUTSIDE_CARD; a barcode that fits, a clipping label and full-bleed layers are not
#   inspect-11 motion physics: fast unblurred move, text moving while read, measured text overshoot, mixed directions and
#              a pointer miss flagged; the clean control scene is not
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-inspect; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W"
u "mosio inspect $F/inspect-defects --timeout-ms 5000 -o $W/defects > $W/defects.json"
hits=0
while read -r e; do
  sc=$(echo "$e" | jq -r .scene); code=$(echo "$e" | jq -r .code); id=$(echo "$e" | jq -r '.id // empty')
  if jq -e --arg s "$sc" --arg c "$code" --arg i "$id" '[.findings[]|select(.scene==$s and .code==$c and ($i=="" or .id==$i))]|length>0' $W/defects.json >/dev/null; then
    hits=$((hits+1)); echo "  detected: $sc $code $id"
  else echo "  MISSED:   $sc $code $id (got: $(jq -c --arg s "$sc" '[.findings[]|select(.scene==$s)|.code]' $W/defects.json))"; fi
done < <(jq -c '.expect_findings[]' $F/inspect-defects/expect.json)
fp=$(jq '[.findings[]|select((.id//"")|endswith("/ok"))]|length' $W/defects.json)
echo "  seeded defects detected: $hits/10; findings on clean lines: $fp; total findings $(jq '.findings|length' $W/defects.json)"
# name every false report so an intermittent one is diagnosable from the CI log
[ "$fp" = 0 ] || jq -c '.findings[]|select((.id//"")|endswith("/ok"))|{code,scene,id,frame,detail}' $W/defects.json | sed 's/^/  CLEAN-LINE FINDING: /'
[ $hits -ge 9 ] && R[inspect-1]=PASS || R[inspect-1]=FAIL
[ "$fp" = 0 ] && R[inspect-2]=PASS || R[inspect-2]=FAIL
u "mosio inspect $F/w3-promo -o $W/w3 > $W/w3.json; mosio inspect $F/w1-kinetic -o $W/w1 > $W/w1.json"
echo "  W3 inspect: errors=$(jq .errors $W/w3.json) warnings=$(jq .warnings $W/w3.json) $(jq -c '[.findings[]|{code,scene,id,detail:(.detail|tostring|.[0:90])}]' $W/w3.json | head -c 1500)"
echo "  W1 inspect: errors=$(jq .errors $W/w1.json) warnings=$(jq .warnings $W/w1.json) $(jq -c '[.findings[]|{code,id,detail:(.detail|tostring|.[0:90])}]' $W/w1.json | head -c 600)"
[ "$(jq .errors $W/w3.json)" = 0 ] && [ "$(jq .errors $W/w1.json)" = 0 ] && R[inspect-3]=PASS || R[inspect-3]=FAIL
u "mosio preview $F/w3-promo -o $W/preview > $W/preview.json"
n=$(jq '.stills|length' $W/preview.json); boxes=$(jq '[.stills[].boxes|length]|add' $W/preview.json)
echo "  preview: $n stills, $boxes boxes, sheet $(jq -r .contact_sheet $W/preview.json)"
[ "$n" -ge 18 ] && [ "$boxes" -gt 0 ] && u "test -s $W/preview/contact-sheet.png" && R[inspect-4]=PASS || R[inspect-4]=FAIL

# inspect-5: actionable fields on the seeded defects
geo='[.findings[]|select(.code=="E_TEXT_OVERFLOW" or .code=="E_TEXT_CLIPPED" or .code=="E_OFF_CANVAS" or .code=="E_COVERED_TEXT" or .code=="W_LOW_CONTRAST")]'
na=$(jq "$geo|length" $W/defects.json)
ok_at=$(jq "[$geo[]|select((.at|type)==\"string\" and (.src.line>0))]|length" $W/defects.json)
ok_fix=$(jq "[$geo[]|select((.fix_options|type)==\"array\" and (.fix_options|length)>0 and (.fix|test(\"[0-9]\")))]|length" $W/defects.json)
ok_crop=$(jq -r "$geo[]|.crop_image // empty" $W/defects.json | while read -r c; do u "test -s $c" && echo 1; done | wc -l)
echo "  actionable: $na geometry findings, with file:line $ok_at, numeric fix $ok_fix, crop $ok_crop; $(jq -c "$geo[0]|{code,id,at,fix}" $W/defects.json)"
[ "$na" -ge 5 ] && [ "$ok_at" = "$na" ] && [ "$ok_fix" = "$na" ] && [ "$ok_crop" = "$na" ] && R[inspect-5]=PASS || R[inspect-5]=FAIL
# inspect-6: anchored stills
u "mosio stills $F/w3-promo --at scene.start,scene.end,transition.end,1s -o $W/stills > $W/stills.json"
ns=$(jq '.stills|length' $W/stills.json); anch=$(jq '[.stills[]|select(.anchors)]|length' $W/stills.json)
echo "  stills --at: $ns stills ($anch anchored), unresolved $(jq -c .unresolved $W/stills.json), sheet $(jq -r .contact_sheet $W/stills.json)"
[ "$ns" -ge 4 ] && [ "$anch" = "$ns" ] && u "test -s $W/stills/contact-sheet.png" && R[inspect-6]=PASS || R[inspect-6]=FAIL
# inspect-7: motion checks
t0=$(date +%s); u "mosio inspect $F/inspect-motion --motion -o $W/motion > $W/motion.json"; mt=$(( $(date +%s) - t0 ))
pop=$(jq '[.findings[]|select(.code=="W_ONE_FRAME_POP" and .id=="motion/pop" and .frame==15)]|length' $W/motion.json)
jmp=$(jq '[.findings[]|select(.code=="W_POSITION_JUMP" and .id=="motion/jump" and .frame==30)]|length' $W/motion.json)
smooth=$(jq '[.findings[]|select((.code=="W_ONE_FRAME_POP" or .code=="W_POSITION_JUMP") and .id=="motion/smooth")]|length' $W/motion.json)
echo "  motion: pop $pop, jump $jmp, false reports on the smooth mover $smooth; $(jq -c '[.findings[]|select(.code|startswith("W_"))|{code,id,frame}]' $W/motion.json)"
capped=$(jq '[.findings[]|select(.code=="I_MOTION_CAPPED" and .scene=="long" and .frames_probed==900)]|length' $W/motion.json)
echo "  motion cap: long scene capped notice $capped, inspect wall ${mt}s (budget 150 s for the pass)"
# opt-in: without --motion there is no motion finding at all
u "mosio inspect $F/inspect-motion --scene motion --no-crops -o $W/nomotion > $W/nomotion.json"
off=$(jq '[.findings[]|select(.code=="W_ONE_FRAME_POP" or .code=="W_POSITION_JUMP")]|length' $W/nomotion.json)
[ "$pop" = 1 ] && [ "$jmp" = 1 ] && [ "$smooth" = 0 ] && [ "$capped" = 1 ] && [ "$off" = 0 ] && [ "$mt" -lt 200 ] && R[inspect-7]=PASS || R[inspect-7]=FAIL
# inspect-8: craft checks (expected and clean findings listed in the fixture's expect.json)
u "mosio inspect $F/inspect-craft --motion --no-crops -o $W/craft > $W/craft.json"
chit=0; cn=0
while read -r e; do
  cn=$((cn+1))
  if jq -e --argjson e "$e" '[.findings[]|select(.code==$e.code and ($e.scene==null or .scene==$e.scene) and ($e.id==null or .id==$e.id))]|length>0' $W/craft.json >/dev/null; then
    chit=$((chit+1)); echo "  detected: $e"
  else echo "  MISSED:   $e"; fi
done < <(jq -c '.expect_findings[]' $F/inspect-craft/expect.json)
cfp=$(jq --slurpfile x $F/inspect-craft/expect.json '[.findings[] as $f|$x[0].expect_clean[]|select($f.code==.code and (.scene==null or $f.scene==.scene) and (.id==null or $f.id==.id))]|length' $W/craft.json)
echo "  craft: $chit/$cn detected, $cfp on clean controls; $(jq -c '[.findings[]|select(.code|test("TEXT_HOLD|DEAD_SPAN|BLANK_FIRST|NO_AUDIO"))|{code,scene,id,frame,fix:(.fix|.[0:90])}]' $W/craft.json)"
[ "$chit" = "$cn" ] && [ "$cfp" = 0 ] && R[inspect-8]=PASS || R[inspect-8]=FAIL
# inspect-9: text hanging out of a card that does not clip (a clipping card is the E_TEXT_CLIPPED check's job)
u "mosio inspect $F/inspect-card --no-crops -o $W/card > $W/card.json"
chang=$(jq '[.findings[]|select(.code=="E_TEXT_OUTSIDE_CARD" and .scene=="hangs" and .id=="hangs/title" and .card=="hangs/card" and .overflow_px>2 and (.fix|test("[0-9]")) and (.frame!=null))]|length' $W/card.json)
cfalse=$(jq '[.findings[]|select(.code=="E_TEXT_OUTSIDE_CARD" and (.scene=="fits" or .scene=="clips"))]|length' $W/card.json)
cclip=$(jq '[.findings[]|select(.code=="E_TEXT_CLIPPED" and .scene=="clips")]|length' $W/card.json)
echo "  card: hanging title $chang, false reports (fits, clips) $cfalse, clipped card reported as clipped $cclip; $(jq -c '[.findings[]|{code,scene,id,detail}]' $W/card.json | head -c 700)"
[ "$chang" = 1 ] && [ "$cfalse" = 0 ] && [ "$cclip" -ge 1 ] && R[inspect-9]=PASS || R[inspect-9]=FAIL
# inspect-10: a row of bars (not text) running past the label that holds it; overflow:hidden labels, inside marks and full-bleed layers stay quiet
u "mosio inspect $F/inspect-mark-card --no-crops -o $W/mark > $W/mark.json"
mhit=$(jq '[.findings[]|select(.code=="W_MARK_OUTSIDE_CARD" and .scene=="overrun" and .id=="overrun/barcode" and .card=="overrun/label" and .overflow_px>2 and (.fix|test("[0-9]")) and (.frame!=null))]|length' $W/mark.json)
mfalse=$(jq '[.findings[]|select(.code=="W_MARK_OUTSIDE_CARD" and .scene!="overrun" and .scene!="anon")]|length' $W/mark.json)
manon=$(jq '[.findings[]|select(.code=="W_MARK_OUTSIDE_CARD" and .scene=="anon" and .card=="anon/label" and .id=="anon/label")]|length' $W/mark.json)
mtext=$(jq '[.findings[]|select(.code=="E_TEXT_OUTSIDE_CARD")]|length' $W/mark.json)
echo "  mark: barcode overrun $mhit, barcode without an ID of its own $manon, false reports (inside, clips, fullbleed) $mfalse, text-card reports $mtext; $(jq -c '[.findings[]|{code,scene,id,detail}]' $W/mark.json | head -c 700)"
[ "$mhit" = 1 ] && [ "$manon" = 1 ] && [ "$mfalse" = 0 ] && [ "$mtext" = 0 ] && R[inspect-10]=PASS || R[inspect-10]=FAIL
# inspect-11: motion-physics checks (expected and clean findings listed in the fixture's expect.json; `source` when given)
u "mosio inspect $F/inspect-physics --motion --no-crops -o $W/physics > $W/physics.json"
m='.code==$e.code and ($e.scene==null or .scene==$e.scene) and ($e.id==null or .id==$e.id) and ($e.source==null or .source==$e.source)'
phit=0; pn=0
while read -r e; do
  pn=$((pn+1))
  if jq -e --argjson e "$e" "[.findings[]|select($m)]|length>0" $W/physics.json >/dev/null; then
    phit=$((phit+1)); echo "  detected: $e"
  else echo "  MISSED:   $e"; fi
done < <(jq -c '.expect_findings[]' $F/inspect-physics/expect.json)
pfp=0
while read -r e; do
  c=$(jq --argjson e "$e" "[.findings[]|select($m)]|length" $W/physics.json); pfp=$((pfp+c))
  [ "$c" = 0 ] || echo "  CLEAN-CONTROL FINDING: $e"
done < <(jq -c '.expect_clean[]' $F/inspect-physics/expect.json)
echo "  physics: $phit/$pn detected, $pfp on clean controls; $(jq -c '[.findings[]|select(.code|test("FAST_UNBLURRED|MOVES_WHILE_READ|OVERSHOOT_TEXT|MIXED_DIRECTIONS|POINTER_MISS"))|{code,scene,id,frame,detail:(.detail|.[0:120])}]' $W/physics.json)"
[ "$phit" = "$pn" ] && [ "$pfp" = 0 ] && R[inspect-11]=PASS || R[inspect-11]=FAIL
for k in inspect-1 inspect-2 inspect-3 inspect-4 inspect-5 inspect-6 inspect-7 inspect-8 inspect-9 inspect-10 inspect-11; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg A1 "${R[inspect-1]}" --arg A2 "${R[inspect-2]}" --arg A3 "${R[inspect-3]}" --arg A4 "${R[inspect-4]}" --arg A5 "${R[inspect-5]}" --arg A6 "${R[inspect-6]}" --arg A7 "${R[inspect-7]}" --arg A8 "${R[inspect-8]}" --arg A9 "${R[inspect-9]}" --arg A10 "${R[inspect-10]}" --arg A11 "${R[inspect-11]}" > /tmp/acc-inspect.json
cp /tmp/acc-inspect.json $W/summary.json
! grep -q FAIL $W/summary.json
