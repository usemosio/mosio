#!/bin/bash
# tests/refused.sh <lib>
# A project that uses something mnext does not draw the way Chromium does is refused, soon and completely: with a
# feature that is there from the start, one that comes late and stays, one in the last of six scenes, and one that is
# there for a moment between the frames that the check before a render looks at. Without and with WebGL, with one and
# three workers, with `auto`, and with workers that open a page with WebGL themselves. Each time mnext has to end with 3
# and say what it is, in the same words whoever met it, leave no process and no file, and leave the video that was at
# --out. What the check finds has to be said in about the time `mnext project --check` takes. What it cannot find ends
# the render where it is met (Linux), long before the video is whole.
#   MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>
#   OLD=<another mnext> (OLD_GL=<its ANGLE>): refuses the same projects in turns with this one, which may not take longer,
#   by the medians of ROUNDS (3) and a tenth for the machine; the words have to be the same.
# FFmpeg and node on PATH.
cd "$(dirname "$0")/.." || exit 1
[ "$(uname)" != Linux ] || export MNEXT_GL_DEVICE=${MNEXT_GL_DEVICE:-cpu}
LIB=$1
MNEXT=${MNEXT:-target/release/mnext}
WORK="${WORK:-tests/.work}/refused renders"
rm -rf "$WORK"; mkdir -p "$WORK/out"
WORK=$(cd "$WORK" && pwd)
export OUT=$WORK/out
failed=0
fail() { echo "FAILED  $*"; [ -z "$GITHUB_ACTIONS" ] || echo "::error::$*"; failed=1; }

# forty moving cards, and with WebGL a canvas; `corner-shape` on one of them from second $5 to second $6
page() { # <project> <scene> <frames> <webgl or plain> <from> <to>
  mkdir -p "$WORK/$1/scenes"
  cat > "$WORK/$1/scenes/$2.html" <<H
<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;width:1280px;height:720px;overflow:hidden;background:#123}
.c{position:absolute;width:140px;height:110px;border-radius:26px;background:linear-gradient(160deg,#ff3d71,#7a1fa2);box-shadow:0 20px 40px rgba(0,0,0,.45)}.c.odd{corner-shape:bevel}</style></head><body><div id="root"></div><canvas id="g" width="640" height="360" style="position:absolute;left:300px;top:200px"></canvas>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const tl=gsap.timeline({paused:true});
for(let i=0;i<40;i++){const c=document.createElement("div");c.className="c";c.style.left=20+i%8*156+"px";c.style.top=30+Math.floor(i/8)*138+"px";document.getElementById("root").appendChild(c);
tl.fromTo(c,{x:-60,y:-20,rotation:-8},{x:60,y:20,rotation:8,duration:1.5+i%5*.3,repeat:2000,yoyo:true,ease:"sine.inOut"},0);}
const gl="$4"==="webgl"?document.getElementById("g").getContext("webgl2"):null,first=document.querySelector(".c"),st={t:0};
const draw=()=>{const t=st.t;if(gl){gl.clearColor(t%1,0.2,0.6,1);gl.clear(gl.COLOR_BUFFER_BIT);}first.className=t>=$5&&t<$6?"c odd":"c";};
tl.to(st,{t:1000,duration:1000,ease:"none",onUpdate:draw},0);draw();
window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
}
project() { # <project> <the scenes of its mosio.json>
  echo '{"mosio": 0, "name": "'"$1"'", "width": 1280, "height": 720, "fps": 30, "seed": 1, "scenes": ['"$2"']}' > "$WORK/$1/mosio.json"
}
for kind in plain webgl; do
  # the check looks at every 375th frame, that is every 12.5 s, and at the last one
  for when in "start 0 999" "late 90 999" "moment 15 15.3"; do
    read -r name from to <<< "$when"
    page $kind-$name s 3000 $kind $from $to
    project $kind-$name '{"id": "s", "src": "scenes/s.html", "frames": 3000}'
  done
  all=
  for i in 1 2 3 4 5; do page $kind-last s$i 300 $kind 999 999; all="$all{\"id\": \"s$i\", \"src\": \"scenes/s$i.html\", \"frames\": 300}, "; done
  page $kind-last s6 300 $kind 0 999
  project $kind-last "$all"'{"id": "s6", "src": "scenes/s6.html", "frames": 300}'
done

left() { ps -axww -o pid= -o args= | awk 'index($0, ENVIRON["OUT"] "/") && !/awk/'; }
# refuses a project; sets `ms` and `said`
refuse() { # <mnext> <project> <workers>
  rm -rf "$OUT"; mkdir -p "$OUT"; echo earlier > "$OUT/o.mp4"
  local asked=$3 t code
  [ "$3" != auto ] || asked="auto --max-workers 3"
  [ "$3" != opened ] || { asked=3; export MNEXT_GL_THREADS=2; }
  t=$(date +%s%N)
  # (two words for auto)
  "$1" project "$WORK/$2" --out "$OUT/o.mp4" --workers $asked --lib "$LIB" > "$WORK/said" 2> "$WORK/err"
  code=$?
  ms=$((($(date +%s%N) - t) / 1000000))
  unset MNEXT_GL_THREADS
  said=$(node -e 'const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").pop()); console.log(r.rendered, JSON.stringify(r.unsupported))' "$WORK/said")
  [ $code = 3 ] || { fail "$2, $3 workers: exit code $code, not 3"; tail -5 "$WORK/err"; }
  [ "$1" = "$MNEXT" ] || return
  [ -z "$(left)" ] || { fail "$2, $3 workers: processes are left"; left | cut -c1-200; }
  [ "$(ls -A "$OUT")" = o.mp4 ] && [ "$(cat "$OUT/o.mp4")" = earlier ] || { fail "$2, $3 workers: files are left, or not the video that was there"; ls -lA "$OUT"; }
}
median() { printf '%s\n' "$@" | sort -n | sed -n "$((($# + 1) / 2))p"; }
for kind in plain webgl; do for name in start late last moment; do
  p=$kind-$name scene=s checks=()
  [ $name != last ] || scene=s6
  for n in 1 2 3; do t=$(date +%s%N); "$MNEXT" project "$WORK/$p" --check --lib "$LIB" > "$WORK/check" 2>&1; checks+=($((($(date +%s%N) - t) / 1000000))); done
  check=$(median "${checks[@]}")
  for n in 1 3 auto $([ $kind = plain ] || echo opened); do
    times=() olds=()
    for round in $(seq "${ROUNDS:-3}"); do
      if [ -n "$OLD" ]; then
        MNEXT_GL=${OLD_GL:-$MNEXT_GL} refuse "$OLD" $p $n
        olds+=("$ms") was=$said
      fi
      refuse "$MNEXT" $p $n
      times+=("$ms")
      [[ $said == 'false ["scene '$scene': css: corner-shape on '*'"]' ]] || { fail "$p, $n workers: said $said"; tail -5 "$WORK/err"; }
      [ -z "$OLD" ] || [ "$said" = "$was" ] || fail "$p, $n workers: says $said, and $OLD $was"
    done
    ms=$(median "${times[@]}") against=
    if [ $name != moment ] && [ "$ms" -gt $((check * 3 / 2 + 1000)) ]; then fail "$p, $n workers: refused after $ms ms, a check alone takes $check ms"; fi
    if [ -n "$OLD" ]; then
      old=$(median "${olds[@]}") against=", the other mnext $old ms (${olds[*]})"
      [ "$ms" -le $((old * 11 / 10 + 50)) ] || fail "$p, $n workers: refused after $ms ms, the other mnext after $old ms"
    fi
    echo "        $p, $n workers: refused after $ms ms (${times[*]}), the check alone $check ms$against"
  done
done; done
# the moment is met in the sixth part of the video: to draw all of it takes longer
if [ "$(uname)" = Linux ]; then
  page whole s 3000 plain 999 999
  project whole '{"id": "s", "src": "scenes/s.html", "frames": 3000}'
  t=$(date +%s%N)
  "$MNEXT" project "$WORK/whole" --out "$OUT/whole.mp4" --workers 1 --lib "$LIB" > "$WORK/said" 2>&1 || fail "the page without the feature is not rendered"
  whole=$((($(date +%s%N) - t) / 1000000))
  refuse "$MNEXT" plain-moment 1
  [ $((ms * 2)) -lt $whole ] && echo "ok      a render that meets it ends there: $ms ms, all of it $whole ms" || fail "a render that meets it goes on: $ms ms, all of it $whole ms"
fi
[ $failed = 0 ] && echo "ok      refused in time, in the same words, with nothing left"
exit $failed
