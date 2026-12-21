#!/usr/bin/env bash
# Motion-primitive acceptance, for a disposable sandbox (scripts/e2b.sh run … -- scripts/prims-e2b.sh [--update-goldens]). Run as root from the repo root.
#   1. node --check on every primitive script, node --test tests/primitives (manifests, drift, timing maths)
#   2. role-based default ease is OPT-IN: with `__mosio.roleEase = true` a scene with no eases renders like the role eases written out;
#      without the flag it renders like GSAP's default; and an existing GSAP fixture (w1-kinetic) renders frame-identical to
#      the baseline recorded on origin/main (tests/primitives/baseline). --make-baseline records that file (run it on a checkout of the old runtime)
#   3. golden frames: 3 stills per primitive from the 640x360 gallery project, compared with primitives/<id>/golden
#      (--update-goldens writes them instead; evidence/goldens is then pulled back and committed)
#   4. the example project: check, inspect (no errors), preview, render, frame count
# Evidence: out/prims/ (summary.tsv, per-step JSON and logs, frames, MP4, contact sheet). Exit status 1 if any step failed.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
UPDATE=0; MAKE_BASELINE=0
[ "${1:-}" = "--update-goldens" ] && UPDATE=1
[ "${1:-}" = "--make-baseline" ] && MAKE_BASELINE=1
OUT="$REPO/out/prims"; rm -rf "$OUT"; mkdir -p "$OUT"
W=/home/mosio/prims-work
FAIL=0
log() { echo "[prims] $*" | tee -a "$OUT/run.log"; }
row() { printf '%s\t%s\n' "$1" "$2" >> "$OUT/summary.tsv"; [ "$2" = PASS ] || FAIL=1; }
{ [ -f .mosio-provenance.json ] && echo "provenance: $(cat .mosio-provenance.json)"; date -u +%FT%TZ; echo "node $(node --version)"; nproc; } > "$OUT/env.txt" 2>&1

log "node checks"
bad=0; for f in primitives/shared/*.js primitives/*/*.js scripts/prim.mjs scripts/prim-golden.mjs; do node --check "$f" >> "$OUT/node-check.log" 2>&1 || bad=1; done
row node-check "$([ $bad = 0 ] && echo PASS || echo FAIL)"
node --test tests/primitives/primitives.test.mjs > "$OUT/node-test.log" 2>&1; rc=$?
tail -14 "$OUT/node-test.log" | tee -a "$OUT/run.log"
row node-test "$([ $rc = 0 ] && echo PASS || echo FAIL)"
node scripts/prim.mjs validate --no-golden > "$OUT/validate.json" 2>&1; row validate "$([ $? = 0 ] && echo PASS || echo FAIL)"

log "build"
cargo build --release --locked 2>&1 | tail -2 | tee -a "$OUT/run.log"
chmod -R o+rX "$REPO"
id mosio >/dev/null 2>&1 || useradd -m mosio
u() { scripts/as-user.sh "$1"; }
rm -rf "$W"; install -d -o mosio "$W"; chmod o+rwx "$W"

log "role-based default ease (opt-in) and the no-flag guarantee"
cp -r tests/primitives/ease-probe "$W/ease-probe"; chown -R mosio "$W/ease-probe"
for s in implicit explicit linear off legacy; do
  u "mosio frames $W/ease-probe --scene $s --frames 0..59 --out $W/ease-$s.json" > "$OUT/ease-$s.run.json" 2> "$OUT/ease-$s.err"
  cp "$W/ease-$s.json" "$OUT/ease-$s.json" 2>/dev/null
done
fr() { jq -c .frames "$OUT/ease-$1.json" 2>/dev/null; }
[ -s "$OUT/ease-implicit.json" ] && [ "$(fr implicit)" = "$(fr explicit)" ] && row ease-optin-equals-role-ease PASS || row ease-optin-equals-role-ease FAIL
[ -s "$OUT/ease-linear.json" ] && [ "$(fr implicit)" != "$(fr linear)" ] && row ease-optin-differs-from-linear PASS || row ease-optin-differs-from-linear FAIL
[ -s "$OUT/ease-off.json" ] && [ "$(fr off)" = "$(fr legacy)" ] && row ease-off-equals-gsap-default PASS || row ease-off-equals-gsap-default FAIL
[ -s "$OUT/ease-off.json" ] && [ "$(fr off)" != "$(fr implicit)" ] && row ease-flag-changes-output PASS || row ease-flag-changes-output FAIL
# an existing GSAP fixture, no flag: frames are byte-identical to the baseline recorded on origin/main (eca2042)
mkdir -p "$W/w1" && cp -r fixtures/w1-kinetic/. "$W/w1/" && mkdir -p "$W/w1/assets/fonts" && cp /usr/share/fonts/opentype/inter/Inter-ExtraBold.otf "$W/w1/assets/fonts/" && chown -R mosio "$W/w1"
BFR="0,15,30,45,60,75,90,105,120,135,150,165,180,195,210,225,240,255,270,285,299"
u "mosio frames $W/w1 --scene main --frames $BFR --out $W/w1-frames.json" > "$OUT/w1.run.json" 2> "$OUT/w1.err"
cp "$W/w1-frames.json" "$OUT/w1-frames.json" 2>/dev/null
if [ "$MAKE_BASELINE" = 1 ]; then
  jq -c '{source: "tests/primitives/ease-probe#off", note: "frame hashes of a scene whose tweens rely on GSAP default ease, rendered by the runtime of origin/main eca2042", frames: .frames}' "$OUT/ease-off.json" > "$OUT/ease-off.baseline.json"
  jq -c --arg l "$BFR" '{source: "fixtures/w1-kinetic#main", note: "frame hashes (raw RGBA, blake3) rendered by the runtime of origin/main eca2042", frame_list: $l, frames: .frames}' "$OUT/w1-frames.json" > "$OUT/w1-kinetic.baseline.json"
else
  [ "$(fr off)" = "$(jq -c .frames tests/primitives/baseline/ease-off.json)" ] && row no-flag-default-ease-scene-identical-to-origin-main PASS || row no-flag-default-ease-scene-identical-to-origin-main FAIL
  [ "$(jq -c .frames "$OUT/w1-frames.json" 2>/dev/null)" = "$(jq -c .frames tests/primitives/baseline/w1-kinetic.json)" ] && row no-flag-w1-kinetic-identical-to-origin-main PASS || row no-flag-w1-kinetic-identical-to-origin-main FAIL
fi

log "gallery + golden frames"
node scripts/prim.mjs gallery "$W/gallery" > "$OUT/gallery.json" 2> "$OUT/gallery.err" || { cat "$OUT/gallery.err"; FAIL=1; }
chown -R mosio "$W/gallery"
u "mosio check $W/gallery" > "$OUT/gallery.check.json" 2> "$OUT/gallery.check.err"
jq -e '.ok == true and .errors == 0' "$OUT/gallery.check.json" > /dev/null 2>&1 && row gallery-check PASS || row gallery-check FAIL
u "mosio inspect $W/gallery -o $W/gallery-inspect" > "$OUT/gallery.inspect.json" 2> "$OUT/gallery.inspect.err"
[ "$(jq '.errors // 0' "$OUT/gallery.inspect.json" 2>/dev/null || echo 1)" = 0 ] && row gallery-inspect-no-errors PASS || row gallery-inspect-no-errors FAIL
# cursor-click: whenever the ripple is visible in an inspect still, its centre lies inside the button's rect
jq -e '[.stills[] | select(.scene == "cursor-click") | (.boxes | map(select(.id == "cursor-click/button"))[0].rect) as $b | (.boxes | map(select(.id == "cursor-click/ripple"))[0]) as $r | select($r.visible) | {in: (($r.rect.x + $r.rect.width / 2) >= $b.x and ($r.rect.x + $r.rect.width / 2) <= $b.x + $b.width and ($r.rect.y + $r.rect.height / 2) >= $b.y and ($r.rect.y + $r.rect.height / 2) <= $b.y + $b.height)}] | length >= 1 and all(.[]; .in)' "$OUT/gallery.inspect.json" > /dev/null 2>&1 && row cursor-click-ripple-inside-button PASS || row cursor-click-ripple-inside-button FAIL
# one rendered-frame check per targeting/data primitive, on the inspect stills (beats 13, 45 and 80 of the 90-frame gallery scenes)
# B(scene, frame) = the boxes of that still as {id: box}; R(a) = a box's rect
pcheck() { jq -e --arg s "$1" --argjson f "$2" "([.stills[] | select(.scene == \$s and .frame == \$f)][0].boxes | map({key: .id, value: .}) | from_entries) as \$b | $3" "$OUT/gallery.inspect.json" > /dev/null 2>&1 && row "$4" PASS || row "$4" FAIL; }
# arrow-draw: the arrowhead is drawn and its centre lies within 1 body size (20 px) of the target's box
pcheck arrow-draw 45 '$b["arrow-draw/layer/head"] as $h | $b["arrow-draw/target"].rect as $t | ($h.rect.x + $h.rect.width / 2) as $x | ($h.rect.y + $h.rect.height / 2) as $y | $h.visible and $x >= $t.x - 20 and $x <= $t.x + $t.width + 20 and $y >= $t.y - 20 and $y <= $t.y + $t.height + 20' arrow-draw-head-at-target
# arrow-draw: the label sits over a content layer with a background; inspect must not see it as covered
jq -e '[.findings[] | select(.scene == "arrow-draw")] | length == 0' "$OUT/gallery.inspect.json" > /dev/null 2>&1 && row arrow-draw-label-over-layer-not-covered PASS || row arrow-draw-label-over-layer-not-covered FAIL
# focus-box: in every still where the box shows, it contains the target (which moves up 12 px after frame 42)
jq -e '[.stills[] | select(.scene == "focus-box") | (.boxes | map({key: .id, value: .}) | from_entries) as $b | select($b["focus-box/box"].visible) | $b["focus-box/box"].rect as $o | $b["focus-box/b"].rect as $t | ($o.x <= $t.x + 1 and $o.y <= $t.y + 1 and $o.x + $o.width >= $t.x + $t.width - 1 and $o.y + $o.height >= $t.y + $t.height - 1)] | length >= 2 and all(.[]; .)' "$OUT/gallery.inspect.json" > /dev/null 2>&1 && row focus-box-contains-moving-target PASS || row focus-box-contains-moving-target FAIL
# zoom-to: while held, the target fills 0.6 of the frame (larger share, +-0.02) and is centred (+-3 px) on the 640x360 frame
pcheck zoom-to 45 '$b["zoom-to/target"].rect as $t | ([($t.width / 640), ($t.height / 360)] | max) as $share | ($share - 0.6 | fabs) <= 0.02 and (($t.x + $t.width / 2 - 320) | fabs) <= 3 and (($t.y + $t.height / 2 - 180) | fabs) <= 3' zoom-to-fills-share-centred
# line-draw: the dot sits on the last point (right end of the chart, top of the range) and the end label is shown above it
pcheck line-draw 80 '$b["line-draw/chart"].rect as $c | $b["line-draw/dot"] as $d | $b["line-draw/label"] as $l | ($d.rect.x + $d.rect.width / 2) as $x | ($d.rect.y + $d.rect.height / 2) as $y | $d.visible and $l.visible and (($c.x + $c.width - 6 - $x) | fabs) <= 2 and (($c.y + 6 - $y) | fabs) <= 2 and ($l.rect.y + $l.rect.height) <= $y' line-draw-dot-on-last-point
# ring-progress: the count has landed on the written value (inspect boxes carry no text; stills do) and the ring shows
u "mosio stills $W/gallery --scene ring-progress --at 80 -o $W/ring-stills" > "$OUT/ring.stills.json" 2> "$OUT/ring.stills.err"
jq -e '.stills[0].boxes | map({key: .id, value: .}) | from_entries | .["ring-progress/value"].text == "72" and .["ring-progress/ring/ring"].visible' "$OUT/ring.stills.json" > /dev/null 2>&1 && row ring-progress-lands-on-value PASS || row ring-progress-lands-on-value FAIL
# device-frame: the device sits inside the safe area (36 px margin at 640x360) and the screen inside the device
pcheck device-frame 45 '$b["device-frame/device"].rect as $d | $b["device-frame/screen"].rect as $s | $d.x >= 35.5 and $d.y >= 35.5 and $d.x + $d.width <= 604.5 and $d.y + $d.height <= 324.5 and $s.x >= $d.x and $s.y >= $d.y and $s.x + $s.width <= $d.x + $d.width and $s.y + $s.height <= $d.y + $d.height' device-frame-inside-safe-area
mkdir -p "$W/golden-out"; chown mosio "$W/golden-out"
if [ $UPDATE = 1 ]; then
  u "cd $REPO && node scripts/prim-golden.mjs --gallery $W/gallery --out $W/golden-out --update ${PRIMS_ONLY:+--only $PRIMS_ONLY}" > "$OUT/golden.json" 2> "$OUT/golden.err"; rc=$?
  for d in "$W"/golden-out/goldens/*/; do id=$(basename "$d"); mkdir -p "primitives/$id/golden"; cp "$d"*.png "primitives/$id/golden/"; done
else
  u "cd $REPO && node scripts/prim-golden.mjs --gallery $W/gallery --out $W/golden-out" > "$OUT/golden.json" 2> "$OUT/golden.err"; rc=$?
fi
cp -r "$W/golden-out" "$OUT/golden-out" 2>/dev/null
row golden-frames "$([ $rc = 0 ] && echo PASS || echo FAIL)"; cat "$OUT/golden.json" | tee -a "$OUT/run.log"

log "example project"
cp -r primitives/example "$W/example"
node --input-type=module -e "import {copyFonts} from '$REPO/scripts/prim.mjs'; copyFonts('$W/example')" 2>> "$OUT/example.err"
chown -R mosio "$W/example"
u "mosio check $W/example" > "$OUT/example.check.json" 2> "$OUT/example.check.err"
jq -e '.ok == true and .errors == 0' "$OUT/example.check.json" > /dev/null 2>&1 && row example-check PASS || row example-check FAIL
u "mosio inspect $W/example -o $W/example-inspect" > "$OUT/example.inspect.json" 2> "$OUT/example.inspect.err"
n_err=$(jq '.errors // 0' "$OUT/example.inspect.json" 2>/dev/null || echo "?")
[ "$n_err" = 0 ] && row example-inspect-no-errors PASS || row example-inspect-no-errors "FAIL($n_err)"
u "mosio preview $W/example -o $W/example-preview" > "$OUT/example.preview.json" 2> "$OUT/example.preview.err"; row example-preview "$([ $? = 0 ] && echo PASS || echo FAIL)"
u "mosio render $W/example -o $W/example.mp4" > "$OUT/example.render.json" 2> "$OUT/example.render.err"; row example-render "$([ $? = 0 ] && echo PASS || echo FAIL)"
if [ -s "$W/example.mp4" ]; then
  got=$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 "$W/example.mp4")
  [ "$got" = 828 ] && row "example-mp4-frames($got)" PASS || row "example-mp4-frames(got $got want 828)" FAIL
  cp "$W/example.mp4" "$OUT/example.mp4"
fi
cp "$W/example-preview/contact-sheet.png" "$OUT/example.contact-sheet.png" 2>/dev/null
cp -r "$W/example-inspect" "$OUT/example.inspect" 2>/dev/null
log "summary"; tee -a "$OUT/run.log" < "$OUT/summary.tsv"
[ $FAIL = 0 ] && log "ALL PASS" || log "FAILURES"
exit $FAIL
