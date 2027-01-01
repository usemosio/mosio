#!/bin/bash
# tests/stopped.sh <lib>
# A render that is stopped leaves nothing behind. Four long renders (workers that are copies of one process, workers that
# open a page with WebGL themselves, `--workers auto`, and a project of two scenes) are stopped while every worker draws:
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
page webgl '{"id": "s", '"$long"'}' '' '<canvas id="g" width="640" height="360" style="position:absolute;left:300px;top:200px"></canvas>' \
  'const gl=document.getElementById("g").getContext("webgl2"),st={t:0},draw=()=>{gl.clearColor(st.t%1,0.2,0.6,1);gl.clear(gl.COLOR_BUFFER_BIT);};tl.to(st,{t:1000,duration:1000,ease:"none",onUpdate:draw},0);draw();'
# every frame draws into a framebuffer of its own, and nearly all of its time goes there: one worker draws and the others wait
page passes '{"id": "s", '"$long"'}' '' '<canvas id="g" width="640" height="360" style="position:absolute;left:300px;top:200px"></canvas>' \
  'const gl=document.getElementById("g").getContext("webgl2"),st={t:0},sh=(k,s)=>{const o=gl.createShader(k);gl.shaderSource(o,"#version 300 es\nprecision highp float;"+s);gl.compileShader(o);return o;},p=gl.createProgram();
gl.attachShader(p,sh(gl.VERTEX_SHADER,"void main(){gl_Position=vec4(gl_VertexID==1?3.:-1.,gl_VertexID==2?3.:-1.,0,1);}"));gl.attachShader(p,sh(gl.FRAGMENT_SHADER,"uniform float t;out vec4 o;void main(){float n=t;for(int i=0;i<400;i++)n=sin(n+gl_FragCoord.x);o=vec4(n,t,.5,1);}"));gl.linkProgram(p);gl.useProgram(p);
const u=gl.getUniformLocation(p,"t"),x=gl.createTexture(),b=gl.createFramebuffer(),px=new Uint8Array(4);gl.bindTexture(gl.TEXTURE_2D,x);gl.texImage2D(gl.TEXTURE_2D,0,gl.RGBA,1024,1024,0,gl.RGBA,gl.UNSIGNED_BYTE,null);
gl.bindFramebuffer(gl.FRAMEBUFFER,b);gl.framebufferTexture2D(gl.FRAMEBUFFER,gl.COLOR_ATTACHMENT0,gl.TEXTURE_2D,x,0);
const draw=()=>{gl.bindFramebuffer(gl.FRAMEBUFFER,b);gl.viewport(0,0,1024,1024);gl.uniform1f(u,st.t%1);gl.drawArrays(gl.TRIANGLES,0,3);gl.readPixels(0,0,1,1,gl.RGBA,gl.UNSIGNED_BYTE,px);gl.bindFramebuffer(gl.FRAMEBUFFER,null);gl.clearColor(px[0]/255,st.t%1,0.6,1);gl.clear(gl.COLOR_BUFFER_BIT);};tl.to(st,{t:1000,duration:1000,ease:"none",onUpdate:draw},0);draw();'
page scenes '{"id": "a", '"$long"'}, {"id": "b", "src": "scenes/s.html", "frames": 60}' '{"from": "a", "to": "b", "kind": "crossfade", "frames": 10}'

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
drawing() { [ "$(mnexts | wc -l)" -eq "$processes" ] && [ "$(encoders)" -ge "$count" ]; }
none() { [ -z "$(all)" ]; }
clean() { [ "$(ls -A "$OUT")" = o.mp4 ] && [ "$(cat "$OUT/o.mp4")" = earlier ]; }

stop() { # <page> <workers> <how>
  local name="$1, $2 workers, $3" top scene worker code want asked=$2 count=3 processes=4 began
  OUT=$WORK/out/$1-$2-$3
  mkdir -p "$OUT"; echo earlier > "$OUT/o.mp4"
  # (the scene's process draws too, with two others: with auto, and on a page with WebGL)
  [ "$1" != webgl ] || processes=3
  [ "$1" != passes ] || processes=3 count=1
  if [ "$2" = auto ]; then asked="auto --max-workers 3" processes=3; export MNEXT_AUTO=always; fi
  # (two words for auto)
  "$MNEXT" project "$WORK/$1" --out "$OUT/o.mp4" --workers $asked --lib "$LIB" > "$OUT.txt" 2> "$OUT.err" &
  top=$!
  unset MNEXT_AUTO
  if ! until_true 120 drawing; then
    fail "$name: the render did not start"; all; tail -5 "$OUT.err"
  else
    scene=$(mnexts | awk -v p=$top '$2 == p {print $1}')
    worker=$(mnexts | awk -v p="$scene" '$2 == p {print $1; exit}')
    case $3 in
      ctrl-c) want=130; kill -INT -- -$top ;;
      INT) want=130; kill -INT $top ;;
      TERM) want=143; kill -TERM $top ;;
      HUP) want=129; kill -HUP $top ;;
      KILL) want=137; kill -KILL $top ;;
      scene) want=3; kill -KILL "$scene" ;;
      worker) want=3; kill -KILL "$worker" ;;
      drawer) want=3; kill -KILL "$(all | grep -v '/scenes/s\.html' | awk '/libx264/ {print $2; exit}')" ;;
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
  stop $shared auto $how
  stop scenes 3 $how
  # (and the one that draws, while the others wait)
  [ $how != worker ] || stop passes 3 drawer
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
