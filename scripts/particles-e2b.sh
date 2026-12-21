#!/usr/bin/env bash
# Particle primitives in a disposable sandbox (scripts/e2b.sh run … -- scripts/particles-e2b.sh). Run as root from the repo root.
#   1. frame determinism of the 6 particle presets (640x360, 120 frames each): the same frames rendered twice, in seeded random
#      order on one page (so the page seeks backward and forward), in random order over 3 independent pages, and an explicit
#      backward/forward list, all give identical raw-RGBA hashes, and the frames really differ over time. The engine replays a page
#      for an out-of-order frame, so this proves the render, not that the particles keep no state: step 1b does
#   1b. in-page probe (tests/primitives/particles-probe.html): every preset draws the same times forwards, backwards and shuffled
#      on one page, with no replay, and the pixel hashes must agree
#   2. performance budget: 2000 particles per effect (the preset's cap if lower) at 1920x1080, 120 frames; the seek stage (the draw) and the whole frame
#      (draw + capture + hash) per frame must stay under SEEK_BUDGET_MS / FRAME_BUDGET_MS (a 1-particle scene is the baseline)
#   3. `mosio check`: the gallery has no W_PARTICLES_BUDGET; a scene whose effects add up to more than 2000 particles has one
#   4. a 1280x720 demo of all six effects: check, render, frame count (the MP4 is the example)
# Evidence: out/particles/ (summary.tsv, per-step JSON and logs, perf.tsv, demo MP4). Exit status 1 if any step failed.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
SEEK_BUDGET_MS="${SEEK_BUDGET_MS:-80}"; FRAME_BUDGET_MS="${FRAME_BUDGET_MS:-200}"
PARTS="confetti-burst confetti-rain sparks snow dust-drift smoke-puff"
OUT="$REPO/out/particles"; rm -rf "$OUT"; mkdir -p "$OUT"
W=/home/mosio/particles-work
FAIL=0
log() { echo "[particles] $*" | tee -a "$OUT/run.log"; }
row() { printf '%s\t%s\n' "$1" "$2" >> "$OUT/summary.tsv"; [ "$2" = PASS ] || FAIL=1; }
{ [ -f .mosio-provenance.json ] && echo "provenance: $(cat .mosio-provenance.json)"; date -u +%FT%TZ; echo "node $(node --version)"; nproc; } > "$OUT/env.txt" 2>&1

log "build"
cargo build --release --locked 2>&1 | tail -2 | tee -a "$OUT/run.log"
chmod -R o+rX "$REPO"
id mosio >/dev/null 2>&1 || useradd -m mosio
u() { scripts/as-user.sh "$1"; }
rm -rf "$W"; install -d -o mosio "$W"; chmod o+rwx "$W"

log "determinism"
node scripts/prim.mjs gallery "$W/gallery" --only "${PARTS// /,}" > "$OUT/gallery.json" 2> "$OUT/gallery.err" || { cat "$OUT/gallery.err"; FAIL=1; }
chown -R mosio "$W/gallery"
u "mosio check $W/gallery" > "$OUT/gallery.check.json" 2> "$OUT/gallery.check.err"
jq -e '.ok == true and .errors == 0' "$OUT/gallery.check.json" > /dev/null 2>&1 && row gallery-check PASS || row gallery-check FAIL
grep -q W_PARTICLES_BUDGET "$OUT/gallery.check.json" "$OUT/gallery.check.err" 2>/dev/null && row gallery-no-budget-warning FAIL || row gallery-no-budget-warning PASS
fr() { jq -c .frames "$1" 2>/dev/null; }
LIST="119,0,60,59,61,30,90,10,10,119"; IDX="[0,10,30,59,60,61,90,119]"
for id in $PARTS; do
  d="$W/$id"; mkdir -p "$d"; chown mosio "$d"
  u "mosio frames $W/gallery --scene $id --order seq --pages 1 -o $d/a.json" > "$OUT/$id.a.run.json" 2> "$OUT/$id.a.err"
  u "mosio frames $W/gallery --scene $id --order seq --pages 1 -o $d/b.json" > "$OUT/$id.b.run.json" 2> "$OUT/$id.b.err"
  u "mosio frames $W/gallery --scene $id --order random --pages 1 -o $d/c.json" > "$OUT/$id.c.run.json" 2> "$OUT/$id.c.err"
  u "mosio frames $W/gallery --scene $id --order random --pages 3 -o $d/d.json" > "$OUT/$id.d.run.json" 2> "$OUT/$id.d.err"
  u "mosio frames $W/gallery --scene $id --frames $LIST --order seq --pages 1 -o $d/e.json" > "$OUT/$id.e.run.json" 2> "$OUT/$id.e.err"
  cp "$d"/*.json "$OUT/" 2>/dev/null; for x in a b c d e; do mv "$OUT/$x.json" "$OUT/$id.$x.json" 2>/dev/null; done
  A=$(fr "$OUT/$id.a.json")
  [ -n "$A" ] && [ "$A" != null ] && [ "$A" = "$(fr "$OUT/$id.b.json")" ] && row "$id-render-twice-identical" PASS || row "$id-render-twice-identical" FAIL
  [ -n "$A" ] && [ "$A" = "$(fr "$OUT/$id.c.json")" ] && row "$id-shuffled-one-page-identical" PASS || row "$id-shuffled-one-page-identical" FAIL
  [ -n "$A" ] && [ "$A" = "$(fr "$OUT/$id.d.json")" ] && row "$id-shuffled-three-pages-identical" PASS || row "$id-shuffled-three-pages-identical" FAIL
  [ -n "$A" ] && [ "$(jq -c "[.frames[$(echo "$IDX" | tr -d '[]')]]" "$OUT/$id.a.json")" = "$(fr "$OUT/$id.e.json")" ] && row "$id-seek-backward-forward-identical" PASS || row "$id-seek-backward-forward-identical" FAIL
  n=$(jq '.frames | unique | length' "$OUT/$id.a.json" 2>/dev/null || echo 0)
  [ "${n:-0}" -ge 40 ] && row "$id-frames-differ-over-time($n distinct of 120)" PASS || row "$id-frames-differ-over-time($n)" FAIL
done

log "in-page seek probe (no replay)"
cp -r "$W/gallery" "$W/probe"; cp tests/primitives/particles-probe.html "$W/probe/scenes/probe.html"
jq '.scenes += [{"id":"probe","src":"scenes/probe.html","frames":10}]' "$W/probe/mosio.json" > "$W/probe/mosio.tmp" && mv "$W/probe/mosio.tmp" "$W/probe/mosio.json"
chown -R mosio "$W/probe"
u "mosio frames $W/probe --scene probe --frames 0,5,9 -o $W/probe.json" > "$OUT/probe.run.json" 2> "$OUT/probe.err"
jq -e '.ok == true' "$OUT/probe.run.json" > /dev/null 2>&1 && row in-page-seek-probe-forward-backward-shuffled PASS || { row in-page-seek-probe-forward-backward-shuffled FAIL; head -c 600 "$OUT/probe.err" "$OUT/probe.run.json"; }

log "performance (2000 particles per effect at 1920x1080)"
for c in 1 2000; do
  node scripts/prim.mjs particles-perf "$W/perf$c" --count "$c" > "$OUT/perf$c.gen.json" 2>> "$OUT/perf.err" || FAIL=1
  chown -R mosio "$W/perf$c"
done
printf 'scene\tparticles\tframes\twall_ms_per_frame\tseek_ms_per_frame\tcapture_ms_per_frame\n' > "$OUT/perf.tsv"
for c in 1 2000; do
  for id in $PARTS; do
    u "mosio frames $W/perf$c --scene $id --frames 0..120 -o $W/perf-$id-$c.json" > "$OUT/perf.$id.$c.json" 2> "$OUT/perf.$id.$c.err"
    jq -r --arg id "$id" --arg c "$c" '[$id, $c, .frames, (.wall_ms/.frames|.*10|round/10), (.stages.seek_barrier_ms/.frames|.*10|round/10), (.stages.capture_ms/.frames|.*10|round/10)] | @tsv' "$OUT/perf.$id.$c.json" >> "$OUT/perf.tsv" 2>/dev/null
    if [ "$c" = 2000 ]; then
      seek=$(jq -r '.stages.seek_barrier_ms/.frames' "$OUT/perf.$id.$c.json" 2>/dev/null); wall=$(jq -r '.wall_ms/.frames' "$OUT/perf.$id.$c.json" 2>/dev/null)
      awk -v s="${seek:-1e9}" -v w="${wall:-1e9}" -v sb="$SEEK_BUDGET_MS" -v wb="$FRAME_BUDGET_MS" 'BEGIN{exit !(s<=sb && w<=wb)}' && row "$id-2000-under-budget(seek ${seek:0:5} ms <= $SEEK_BUDGET_MS, frame ${wall:0:6} ms <= $FRAME_BUDGET_MS)" PASS || row "$id-2000-under-budget(seek ${seek:0:5} ms, frame ${wall:0:6} ms)" FAIL
    fi
  done
done
cat "$OUT/perf.tsv" | tee -a "$OUT/run.log"

log "check warns above the budget"
cp -r "$W/gallery" "$W/over"
sed 's#__mosio.timeline(tl);#MosioPrims.confettiRain(tl, "[data-mosio-id=\\"snow/fx\\"]", { count: 600 });\n    __mosio.timeline(tl);#; s#count: 320#count: 1500#' primitives/snow/scene.html > "$W/over/scenes/over.html"
jq '.scenes += [{"id":"over","src":"scenes/over.html","frames":60}]' "$W/over/mosio.json" > "$W/over/mosio.tmp" && mv "$W/over/mosio.tmp" "$W/over/mosio.json"
chown -R mosio "$W/over"
u "mosio check $W/over" > "$OUT/over.check.json" 2> "$OUT/over.check.err"
grep -q W_PARTICLES_BUDGET "$OUT/over.check.json" "$OUT/over.check.err" && row check-warns-above-budget PASS || row check-warns-above-budget FAIL
grep -o "W_PARTICLES_BUDGET[^\"]\{0,40\}" "$OUT/over.check.json" | head -1 | tee -a "$OUT/run.log"
jq -e '.ok == true' "$OUT/over.check.json" > /dev/null 2>&1 && row warning-does-not-fail-check PASS || row warning-does-not-fail-check FAIL

log "demo project (1280x720, six effects)"
node scripts/prim.mjs gallery "$W/demo" --size 1280x720 --only "confetti-burst,sparks,snow,dust-drift,smoke-puff,confetti-rain" --name particles-demo > "$OUT/demo.gen.json" 2> "$OUT/demo.gen.err"
chown -R mosio "$W/demo"
u "mosio check $W/demo" > "$OUT/demo.check.json" 2> "$OUT/demo.check.err"
jq -e '.ok == true and .errors == 0' "$OUT/demo.check.json" > /dev/null 2>&1 && row demo-check PASS || row demo-check FAIL
u "mosio render $W/demo -o $W/particles-demo.mp4" > "$OUT/demo.render.json" 2> "$OUT/demo.render.err"; row demo-render "$([ $? = 0 ] && echo PASS || echo FAIL)"
if [ -s "$W/particles-demo.mp4" ]; then
  got=$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 "$W/particles-demo.mp4")
  [ "$got" = 720 ] && row "demo-mp4-frames($got)" PASS || row "demo-mp4-frames(got $got want 720)" FAIL
  cp "$W/particles-demo.mp4" "$OUT/particles-demo.mp4"
fi
log "summary"; tee -a "$OUT/run.log" < "$OUT/summary.tsv"
[ $FAIL = 0 ] && log "ALL PASS" || log "FAILURES"
exit $FAIL
