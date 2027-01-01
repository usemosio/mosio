#!/bin/bash
# tests/gl.sh <lib>
# What mnext says of the graphics it draws WebGL with. The report of a render names it (`webgl`, `webgl_renderer`)
# whatever the number of workers, also when the page asks for WebGL after its first frame, and leaves the name out for
# a page without WebGL. `mnext gl-info` says the same without a page, in one line, and ends with 0 also where there is
# nothing to draw with. A graphics card that is not there (`--gl-adapter`, `MNEXT_GL_ADAPTER`) ends a render before it
# draws, and so does any on a system where none can be chosen. On Windows each card of the machine is drawn on.
#   MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>
# FFmpeg on PATH; node reads the reports.
cd "$(dirname "$0")/.." || exit 1
LIB=$1
MNEXT=${MNEXT:-target/release/mnext}
WORK="${WORK:-tests/.work}/gl"
rm -rf "$WORK"; mkdir -p "$WORK"
failed=0
is() { # <what it is> <JavaScript that is true of the last line of $WORK/out, as r>
  if node -e 'const l = require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n"), r = JSON.parse(l.at(-1)), s = (r.scene_stats || [])[0] || {}; process.exit(eval(process.argv[2]) ? 0 : 1)' "$WORK/out" "$2"
  then echo "ok      $1"; else echo "FAILED  $1"; tail -c 600 "$WORK/out"; tail -5 "$WORK/err"; failed=1; fi
}
page() { # <name> <JavaScript that draws at the time t, with the canvas c>
  mkdir -p "$WORK/$1/scenes"
  echo '{"mosio": 0, "name": "'"$1"'", "width": 320, "height": 180, "fps": 30, "seed": 1, "scenes": [{"id": "s", "src": "scenes/s.html", "frames": 60}]}' > "$WORK/$1/mosio.json"
  cat > "$WORK/$1/scenes/s.html" <<H
<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;background:#101018}canvas{display:block}</style></head><body><canvas id="c" width="320" height="180"></canvas>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const c=document.getElementById("c"),st={t:0},tl=gsap.timeline({paused:true});let gl;
function draw(t){$2}
tl.to(st,{t:2,duration:2,ease:"none",onUpdate:()=>draw(st.t)});draw(0);window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
}
clear='gl=gl||c.getContext("webgl2");gl.clearColor(t/2,0.2,0.6,1);gl.clear(gl.COLOR_BUFFER_BIT);'
page webgl "$clear"
page late "if(t<0.5)return;$clear"
page none 'c.style.opacity=t/2;'
render() { # <page> <workers>
  "$MNEXT" project "$WORK/$1" --out "$WORK/o.mp4" --workers "$2" --lib "$LIB" > "$WORK/out" 2> "$WORK/err"
}
for n in 1 3; do
  render webgl $n; is "$n worker(s): the report names what drew" "r.rendered && (s.workers || 1) == $n && s.webgl != 'none' && s.webgl_renderer.startsWith('ANGLE (')"
  render late $n; is "$n worker(s): also for WebGL that comes later" "r.rendered && (s.workers || 1) == $n && s.webgl != 'none' && s.webgl_renderer.startsWith('ANGLE (')"
  render none $n; is "$n worker(s): no name without WebGL" "r.rendered && s.webgl == 'none' && !('webgl_renderer' in s)"
done
MNEXT_GL_INFO=1 render webgl 1; grep -q "^gl renderer: ANGLE (" "$WORK/err" && echo "ok      MNEXT_GL_INFO prints it" || { echo "FAILED  MNEXT_GL_INFO prints it"; failed=1; }
said=$(node -p 'JSON.parse(require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").at(-1)).scene_stats[0].webgl_renderer' "$WORK/out")
info() { "$MNEXT" gl-info "$@" > "$WORK/out" 2> "$WORK/err" || { echo "FAILED  gl-info $* ended with $?"; failed=1; }; }
export said
info; is "gl-info says what a render says" "l.length == 1 && r.webgl != 'none' && r.renderer == process.env.said && Array.isArray(r.adapters)"
# The Linux driver (gl-driver/) leaves the process with one thread, which is what fork() needs; where one process draws the
# video it has more. Not on a graphics card, whose driver has its own.
if [ "$(uname)" = Linux ] && grep -q '"webgl":"swiftshader"' "$WORK/out"; then
  is "one thread after WebGL has started" "r.threads == 1"
  render webgl 3; is "3 workers: one thread each, by the report" "r.rendered && s.threads == 1"
  render webgl 1; is "1 worker: threads that draw" "r.rendered && s.threads > 1"
  render none 3; is "3 workers without WebGL are copies of one process" "r.rendered && s.threads == 1 && s.own_page_per_worker == false"
fi
info --gl "$WORK/no such folder"; is "gl-info without ANGLE says why" "l.length == 1 && r.webgl == 'none' && r.error.length > 0 && Object.keys(r).length == 2"

info --gl-adapter "no such card"; is "gl-info for a card that is not there says why" "r.webgl == 'none' && r.error.includes('--gl-adapter')"
wrong() { # <what it is> <environment or nothing> [option]
  rm -f "$WORK/o.mp4"
  env ${2:+"$2"} "$MNEXT" project "$WORK/webgl" --out "$WORK/o.mp4" --lib "$LIB" "${@:3}" > "$WORK/out" 2> "$WORK/err"
  local code=$?
  is "$1 (exit code $code)" "$code == 2 && !r.rendered && r.unsupported[0].includes('--gl-adapter') && !require('fs').existsSync('$WORK/o.mp4')"
  grep -q "^mnext: --gl-adapter" "$WORK/err" || { echo "FAILED  $1: not said on stderr"; failed=1; }
}
wrong "--gl-adapter with a card that is not there" "" --gl-adapter "no such card"
wrong "MNEXT_GL_ADAPTER with a card that is not there" "MNEXT_GL_ADAPTER=no such card"
wrong "--gl-adapter without a name" "" --gl-adapter
MNEXT_GL_ADAPTER= render webgl 1; is "an empty MNEXT_GL_ADAPTER asks for nothing" "r.rendered"
if [ "$OS" = Windows_NT ]; then
  "$MNEXT" gl-info | node -e 'for (const a of JSON.parse(require("fs").readFileSync(0, "utf8")).adapters) console.log(a.name)' > "$WORK/cards"
  [ -s "$WORK/cards" ] || { echo "FAILED  Windows lists no card"; failed=1; }
  while IFS= read -r card; do
    export card=${card%$'\r'}
    info --gl-adapter "$card"; is "gl-info on $card" "r.webgl != 'none' && r.adapters.find(a => a.chosen).name == process.env.card && r.renderer.includes(process.env.card)"
    "$MNEXT" project "$WORK/webgl" --out "$WORK/o.mp4" --workers 3 --lib "$LIB" --gl-adapter "$card" > "$WORK/out" 2> "$WORK/err" < /dev/null
    is "3 workers on $card" "r.rendered && s.webgl_renderer.includes(process.env.card)"
  done < "$WORK/cards"
fi
exit $failed
