#!/bin/bash
# tests/stopped.sh <lib>
# A render that is stopped leaves nothing behind. Long renders (workers that are copies of one process, without and with
# WebGL, workers that open a page with WebGL themselves, `--workers auto`, and a project of two scenes) are stopped while
# every worker draws:
# by Ctrl-C (SIGINT to the process group), by SIGINT, SIGTERM, SIGHUP and SIGKILL to the mnext that was started alone,
# and by SIGKILL to a scene's process and to one worker. Each time all processes of the render have to end soon, FFmpeg's
# too, the exit code says how it ended, no file is left, and the video an earlier render put at --out is still there.
# On Linux and macOS (there a page with WebGL is drawn by one process unless told otherwise, so `auto` has the page without;
# Windows: a step of .github/workflows/mnext-ports.yml).
#   MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>  STOPS="<some of the stops>"
# FFmpeg on PATH. A process is found by the output's path in its arguments: other renders on the machine are left alone.
cd "$(dirname "$0")/.." || exit 1
LIB=$1
MNEXT=${MNEXT:-target/release/mnext}
# (a space in every path, on purpose)
WORK="${WORK:-tests/.work}/stopped renders"
rm -rf "$WORK"; mkdir -p "$WORK/out"
WORK=$(cd "$WORK" && pwd)
failed=0
fail() { echo "FAILED  $*"; [ -z "$GITHUB_ACTIONS" ] || echo "::error::$*"; failed=1; }
# a process group for each render, as a terminal gives one, and SIGINT is not ignored in it
set -m

# forty moving cards, many more frames than are drawn before the stop
page() { # <name> <scenes> <transitions> <HTML> <script>
  mkdir -p "$WORK/$1/scenes"
  echo '{"mosio": 0, "name": "'"$1"'", "width": 1280, "height": 720, "fps": 30, "seed": 1, "scenes": ['"$2"'], "transitions": ['"$3"']}' > "$WORK/$1/mosio.json"
  cat > "$WORK/$1/scenes/s.html" <<H
<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;width:1280px;height:720px;overflow:hidden;background:#123}
.c{position:absolute;width:140px;height:110px;border-radius:26px;background:linear-gradient(160deg,#ff3d71,#7a1fa2);box-shadow:0 20px 40px rgba(0,0,0,.45)}</style></head><body><div id="root"></div>$4
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const tl=gsap.timeline({paused:true});
for(let i=0;i<40;i++){const c=document.createElement("div");c.className="c";c.style.left=20+i%8*156+"px";c.style.top=30+Math.floor(i/8)*138+"px";document.getElementById("root").appendChild(c);
tl.fromTo(c,{x:-60,y:-20,rotation:-8},{x:60,y:20,rotation:8,duration:1.5+i%5*.3,repeat:2000,yoyo:true,ease:"sine.inOut"},0);}
$5
window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
}
long='"src": "scenes/s.html", "frames": 30000'
page cards '{"id": "s", '"$long"'}'
canvas='<canvas id="g" width="640" height="360" style="position:absolute;left:300px;top:200px"></canvas>'
draws='const gl=document.getElementById("g").getContext("webgl2"),st={t:0},draw=()=>{gl.clearColor(st.t%1,0.2,0.6,1);gl.clear(gl.COLOR_BUFFER_BIT);};tl.to(st,{t:1000,duration:1000,ease:"none",onUpdate:draw},0);draw();'
page webgl '{"id": "s", '"$long"'}' '' "$canvas" "$draws"
page scenes '{"id": "a", '"$long"'}, {"id": "b", "src": "scenes/s.html", "frames": 60}' '{"from": "a", "to": "b", "kind": "crossfade", "frames": 10}' "$canvas" "$draws"

# every process of the render at $OUT: its number, its parent's, and its arguments
export OUT
all() { ps -axww -o pid= -o ppid= -o args= | awk 'index($0, ENVIRON["OUT"] "/") && !/awk/'; }
mnexts() { all | grep '/scenes/s\.html'; }
encoders() { all | grep -v '/scenes/s\.html' | grep -c 'libx264'; }
# waits until a command is true, up to so many seconds
until_true() { # <seconds> <command...>
  local end=$((SECONDS + $1)); shift
  until "$@"; do [ $SECONDS -lt $end ] || return 1; sleep 0.1; done
}
# On Linux the workers of a page with WebGL are copies too where the driver leaves the process with one thread; with
# threads of its own (MNEXT_GL_THREADS) each opens the page itself. And where they are copies the second scene's process,
# which checked its page, waits for its turn.
copies=
[ "$(uname)" != Linux ] || ! "$MNEXT" gl-info 2> /dev/null | grep -q '"threads":1[,}]' || copies=1
drawing() { [ "$(mnexts | wc -l)" -eq "$processes" ] && [ "$(encoders)" -ge "$count" ]; }
none() { [ -z "$(all)" ]; }
clean() { [ "$(ls -A "$OUT")" = o.mp4 ] && [ "$(cat "$OUT/o.mp4")" = earlier ]; }

stop() { # <page> <workers> <how>
  local name="$1, $2 workers, $3" top scene worker code want asked=$2 count=3 processes=4 began page=$1
  OUT=$WORK/out/$1-$2-$3
  mkdir -p "$OUT"; echo earlier > "$OUT/o.mp4"
  if [ "$1" = webgl-opened ]; then page=webgl; export MNEXT_GL_THREADS=2; fi
  # (where the others open the page themselves the scene's process draws too, with two of them)
  if [ "$2" = auto ]; then asked="auto --max-workers 3"; [ "$1$copies" = webgl1 ] || processes=3; export MNEXT_AUTO=always; fi
  [ "$1" != scenes ] || processes=$((processes + ${copies:-0}))
  # (two words for auto)
  "$MNEXT" project "$WORK/$page" --out "$OUT/o.mp4" --workers $asked --lib "$LIB" > "$OUT.txt" 2> "$OUT.err" &
  top=$!
  unset MNEXT_AUTO MNEXT_GL_THREADS
  if ! until_true 120 drawing; then
    fail "$name: the render did not start"; all; tail -5 "$OUT.err"
  else
    # (the one that has workers)
    scene=$(mnexts | awk -v p=$top '{par[$1] = $2} END {for (x in par) if (par[x] in par && par[par[x]] == p) {print par[x]; exit}}')
    worker=$(mnexts | awk -v p="$scene" '$2 == p {print $1; exit}')
    case $3 in
      ctrl-c) want=130; kill -INT -- -$top ;;
      INT) want=130; kill -INT $top ;;
      TERM) want=143; kill -TERM $top ;;
      HUP) want=129; kill -HUP $top ;;
      KILL) want=137; kill -KILL $top ;;
      scene) want=3; kill -KILL "$scene" ;;
      worker) want=3; kill -KILL "$worker" ;;
    esac
    began=$SECONDS
    if ! until_true 20 none; then fail "$name: processes are left"; all | cut -c1-200
    elif ! until_true 5 clean; then fail "$name: files are left"; ls -lA "$OUT"
    else
      wait $top; code=$?
      if [ $code = $want ]; then echo "ok      $name: nothing left after $((SECONDS - began)) s"; else fail "$name: exit code $code, not $want"; tail -5 "$OUT.err"; fi
    fi
  fi
  # what is left of this render, by its numbers
  for p in $(all | awk '{print $1}'); do kill -KILL "$p"; done
  wait $top
  rm -rf "$OUT"
}
# the page of which `auto` starts others that open it themselves
[ "$(uname)" = Darwin ] && shared=cards || shared=webgl
for how in ${STOPS:-ctrl-c INT TERM HUP KILL scene worker}; do
  stop cards 3 $how
  stop webgl 3 $how
  [ -z "$copies" ] || stop webgl-opened 3 $how
  stop $shared auto $how
  [ -z "$copies" ] || stop webgl-opened auto $how
  stop scenes 3 $how
done 2> "$WORK/jobs.txt"

# a render that is let go on to its end leaves the video alone, with `mnext project` and with one page
sed 's/30000/60/' "$WORK/webgl/mosio.json" > "$WORK/m.json" && mv "$WORK/m.json" "$WORK/webgl/mosio.json"
whole() { # <what it is> <arguments>
  OUT=$WORK/out/whole; mkdir -p "$OUT"
  local what=$1; shift
  if ! "$MNEXT" "$@" --out "$OUT/o.mp4" --workers 3 --lib "$LIB" > "$OUT.txt" 2> "$OUT.err"; then fail "$what was not rendered"; tail -5 "$OUT.err"
  elif [ -n "$(all)" ] || [ "$(ls -A "$OUT")" != o.mp4 ]; then fail "$what left something"; all; ls -lA "$OUT"
  else echo "ok      $what: the video alone"; fi
  rm -rf "$OUT"
}
whole "a whole project" project "$WORK/webgl"
whole "one page" "$WORK/webgl/scenes/s.html" --project "$WORK/webgl" --size 1280x720 --frames 60
exit $failed
