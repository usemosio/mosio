#!/usr/bin/env bash
# 3D kit acceptance, for a disposable sandbox with the blender/GL template:
#   scripts/e2b.sh run -- scripts/kit3d-e2b.sh [--update-goldens]     (KIT_GOLDEN_ONLY=1 stops after the golden step)
#   1. node checks and node --test tests/kit3d (ease maths, manifests, camera/exploded/float maths on the pinned three.js)
#   2. the example project at 640x360: check, golden frames vs primitives/3d/<id>/golden (--update-goldens writes them)
#   3. determinism: every frame twice in order and once in random order over 3 pages, identical hashes (oracle compare)
#   4. the example project at 1280x720: check, inspect (no errors), render to MP4, frame count
# Evidence: out/kit3d/ (summary.tsv, JSON, frames, MP4s, stills). Exit 1 if a step failed. Run as root from the repo root.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export MOSIO_HOME="${MOSIO_HOME:-/opt/mosio}"
UPDATE=0; [ "${1:-}" = "--update-goldens" ] && UPDATE=1
OUT="$REPO/out/kit3d"; rm -rf "$OUT"; mkdir -p "$OUT"
W=/home/mosio/kit3d-work; FAIL=0
log() { echo "[kit3d] $*" | tee -a "$OUT/run.log"; }
row() { printf '%s\t%s\n' "$1" "$2" >> "$OUT/summary.tsv"; [ "$2" = PASS ] || FAIL=1; }
{ [ -f .mosio-provenance.json ] && echo "provenance: $(cat .mosio-provenance.json)"; date -u +%FT%TZ; echo "node $(node --version)"; nproc; } > "$OUT/env.txt" 2>&1
THREE_JS="$(ls -d "$MOSIO_HOME"/lib/three@0.187.0/build/three.module.js 2>/dev/null | head -1)"; [ -n "$THREE_JS" ] && export KIT_THREE="$THREE_JS"
log "node checks (KIT_THREE=${KIT_THREE:-unset})"
bad=0; for f in primitives/3d/shared/*.js scripts/kit3d.mjs; do node --check "$f" >> "$OUT/node-check.log" 2>&1 || bad=1; done
row node-check "$([ $bad = 0 ] && echo PASS || echo FAIL)"
node --test tests/kit3d/kit3d.test.mjs > "$OUT/node-test.log" 2>&1; rc=$?; tail -14 "$OUT/node-test.log" | tee -a "$OUT/run.log"
row node-test "$([ $rc = 0 ] && echo PASS || echo FAIL)"
grep -E "^# (skipped|fail)" "$OUT/node-test.log" | tee -a "$OUT/run.log"
node scripts/kit3d.mjs validate --no-golden > "$OUT/validate.json" 2>&1; row validate "$([ $? = 0 ] && echo PASS || echo FAIL)"

log "build"
cargo build --release --locked 2>&1 | tail -2 | tee -a "$OUT/run.log"
chmod -R o+rX "$REPO"; id mosio >/dev/null 2>&1 || useradd -m mosio
u() { scripts/as-user.sh "$1"; }
rm -rf "$W"; install -d -o mosio "$W"; chmod o+rwx "$W"

log "640x360 project: check + golden frames"
node scripts/kit3d.mjs project "$W/small" --size 640x360 > "$OUT/small.project.json"; chown -R mosio "$W/small"
u "mosio check $W/small" > "$OUT/small.check.json" 2> "$OUT/small.check.err"
jq -e '.ok == true and .errors == 0' "$OUT/small.check.json" > /dev/null 2>&1 && row small-check PASS || row small-check FAIL
mkdir -p "$W/golden-out"; chown mosio "$W/golden-out"
if [ $UPDATE = 1 ]; then
  u "cd $REPO && node scripts/kit3d.mjs golden --project $W/small --out $W/golden-out --update" > "$OUT/golden.json" 2> "$OUT/golden.err"; rc=$?
  for d in "$W"/golden-out/goldens/*/; do id=$(basename "$d"); mkdir -p "primitives/3d/$id/golden"; cp "$d"*.png "primitives/3d/$id/golden/"; done
else
  u "cd $REPO && node scripts/kit3d.mjs golden --project $W/small --out $W/golden-out" > "$OUT/golden.json" 2> "$OUT/golden.err"; rc=$?
fi
cp -r "$W/golden-out" "$OUT/golden-out" 2>/dev/null
row golden-frames "$([ $rc = 0 ] && echo PASS || echo FAIL)"; tee -a "$OUT/run.log" < "$OUT/golden.json"

if [ -n "${KIT_GOLDEN_ONLY:-}" ]; then log "summary"; tee -a "$OUT/run.log" < "$OUT/summary.tsv"; exit $FAIL; fi

log "determinism: repeat + random order, per example"
for id in $(node scripts/kit3d.mjs list | awk '{print $1}'); do
  n=$(jq -r --arg i "$id" '.scenes[] | select(.id==$i) | .frames' "$W/small/mosio.json")
  u "mosio frames $W/small --scene $id --frames all --order seq --out $W/$id-seq.json" > "$OUT/$id.seq.run.json" 2> "$OUT/$id.seq.err"
  u "mosio frames $W/small --scene $id --frames all --order seq --out $W/$id-seq2.json" > /dev/null 2>&1
  u "mosio frames $W/small --scene $id --frames all --order random --pages 3 --out $W/$id-rand.json" > "$OUT/$id.rand.run.json" 2> "$OUT/$id.rand.err"
  u "mosio oracle compare $W/$id-seq.json $W/$id-seq2.json" > "$OUT/$id.cmp-repeat.json" 2>&1
  u "mosio oracle compare $W/$id-seq.json $W/$id-rand.json" > "$OUT/$id.cmp-random.json" 2>&1
  cnt=$(jq '.frames | length' "$W/$id-seq.json" 2>/dev/null || echo 0)
  [ "$(jq -r .equal "$OUT/$id.cmp-repeat.json" 2>/dev/null)" = true ] && [ "$(jq -r .equal "$OUT/$id.cmp-random.json" 2>/dev/null)" = true ] && [ "$cnt" = "$n" ] \
    && row "determinism-$id($cnt frames)" PASS || row "determinism-$id" FAIL
  cp "$W/$id-seq.json" "$OUT/$id.hashes.json" 2>/dev/null
done

log "1280x720 project: check, inspect, render"
node scripts/kit3d.mjs project "$W/hd" --size 1280x720 > "$OUT/hd.project.json"; chown -R mosio "$W/hd"
u "mosio check $W/hd" > "$OUT/hd.check.json" 2> "$OUT/hd.check.err"
jq -e '.ok == true and .errors == 0' "$OUT/hd.check.json" > /dev/null 2>&1 && row hd-check PASS || row hd-check FAIL
u "mosio inspect $W/hd -o $W/hd-inspect" > "$OUT/hd.inspect.json" 2> "$OUT/hd.inspect.err"
n_err=$(jq '.errors // 0' "$OUT/hd.inspect.json" 2>/dev/null || echo "?"); [ "$n_err" = 0 ] && row hd-inspect-no-errors PASS || row hd-inspect-no-errors "FAIL($n_err)"
cp -r "$W/hd-inspect" "$OUT/hd.inspect" 2>/dev/null
for id in $(node scripts/kit3d.mjs list | awk '{print $1}'); do
  mkdir -p "$W/one-$id"; node scripts/kit3d.mjs project "$W/one-$id" --size 1280x720 --only "$id" > /dev/null; chown -R mosio "$W/one-$id"
  u "mosio render $W/one-$id -o $W/$id.mp4" > "$OUT/$id.render.json" 2> "$OUT/$id.render.err"; rc=$?
  want=$(jq -r --arg i "$id" '.scenes[] | select(.id==$i) | .frames' "$W/hd/mosio.json")
  got=$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 "$W/$id.mp4" 2>/dev/null || echo 0)
  [ $rc = 0 ] && [ "$got" = "$want" ] && row "render-$id($got frames)" PASS || row "render-$id(got $got want $want)" FAIL
  cp "$W/$id.mp4" "$OUT/$id.mp4" 2>/dev/null
  u "mosio frames $W/one-$id --scene $id --frames 0,$((want/3)),$((want*2/3)),$((want-1)) --png-dir $W/still-$id" > /dev/null 2>&1; mkdir -p "$OUT/stills"; cp "$W"/still-$id/*.png "$OUT/stills/" 2>/dev/null
done
log "summary"; tee -a "$OUT/run.log" < "$OUT/summary.tsv"
[ $FAIL = 0 ] && log "ALL PASS" || log "FAILURES"
exit $FAIL
