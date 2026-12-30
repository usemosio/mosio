#!/bin/bash
# tests/workers.sh <lib> [<project>...]
# The same frames whatever the number of workers: pages of this suite, and the projects named after the library
# directory, are rendered with 1, 3 and 4 workers, without loss, and the frames of each video are compared by their
# hashes. Then a longer page is timed with 1 and 3 workers, at the quality videos are made with. A crash, another
# frame, another number of workers than asked for or a file left behind fails the run.
#   MNEXT=<mnext binary>  WORK=<directory for the videos>
# FFmpeg on PATH; node reads the reports.
cd "$(dirname "$0")/.." || exit 1
LIB=$1; shift
MNEXT=${MNEXT:-target/release/mnext}
# (a space in every path, on purpose)
WORK="${WORK:-tests/.work}/with workers"
rm -rf "$WORK"; mkdir -p "$WORK/pages"
failed=0
say() { echo "$*"; [ -z "$GITHUB_STEP_SUMMARY" ] || echo "$*" >> "$GITHUB_STEP_SUMMARY"; }
fail() { say "FAILED: $*"; [ -z "$GITHUB_ACTIONS" ] || echo "::error::$*"; failed=1; }

# a case of tests/cases as a project with its files
project() { # <case> <name>
  cp -r "tests/cases/$1" "$WORK/pages/$2"
  [ ! -f "$WORK/pages/$2/assets.tsv" ] || while IFS=$'\t' read -r path blob; do
    mkdir -p "$(dirname "$WORK/pages/$2/$path")"; cp "tests/blobs/$blob" "$WORK/pages/$2/$path"
  done < "$WORK/pages/$2/assets.tsv"
}
# a page of scenes/ as a project of 1280x720 (its font is the suite's Inter-Bold)
page() { # <name> <frames>
  local dir=$WORK/pages/$1
  mkdir -p "$dir/scenes" "$dir/assets/fonts"
  cp "scenes/$1.html" "$dir/scenes/s.html"
  cp tests/blobs/d8e621fcec77289903888c502bc34716.otf "$dir/assets/fonts/Inter-Bold.otf"
  cat > "$dir/mosio.json" <<J
{"mosio": 0, "name": "$1", "width": 1280, "height": 720, "fps": 30, "seed": 1, "assets": ["assets/fonts/Inter-Bold.otf"],
 "scenes": [{"id": "s", "src": "scenes/s.html", "frames": $2}],
 "output": {"ref": {"codec": "h264", "crf": 0, "preset": "ultrafast"}, "default": {"codec": "h264", "crf": 18, "preset": "faster"}}}
J
}
# of mnext's report: the time, the workers, and how they shared the video
REPORT='
  const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").pop()), s = r.scene_stats;
  const all = f => s.map(f).join("+"), n = s.map(x => x.workers || 1);
  const again = s.some(x => x.rendered_again) ? ", rendered again without jumps" : "";
  console.log(Math.round(r.total_ms), Math.max(...n), "workers " + n.join("+") + ", pieces " + all(x => x.pieces || 0) +
    ", drawn " + all(x => (x.workers_drawn || [x.drawn]).join("/")) + again + ", webgl " + s[0].webgl +
    ["preroll", "script", "resolve", "paint", "encode"].map(k => ", " + k + " " + Math.round(s.reduce((t, x) => t + (x[k + "_ms"] || 0), 0))).join(""));
'
# renders into $WORK/out/<name>/o.mp4; sets `ms` and `how` from the report
render() { # <project> <name> <workers> <output>
  local out=$WORK/out/$2 left
  rm -rf "$out"; mkdir -p "$out"
  "$MNEXT" project "$1" --out "$out/o.mp4" --output "$4" --workers "$3" --lib "$LIB" > "$WORK/$2.txt" 2> "$WORK/$2.err"
  local code=$?
  if [ $code != 0 ]; then fail "$2: mnext stopped with $code"; tail -30 "$WORK/$2.err"; tail -c 2000 "$WORK/$2.txt"; return 1; fi
  left=$(ls -A "$out" | grep -vx o.mp4)
  [ -z "$left" ] || fail "$2 left files behind: $left"
  read -r ms got how < <(node -e "$REPORT" "$WORK/$2.txt" | tr -d '\r')
  # (a project gives a short scene with long transitions fewer, here three)
  [ "$got" = "$3" ] || [ "$got" = 3 -a "$1" = "$WORK/pages/four-scenes" ] || fail "$2 was drawn by $got workers, not $3"
}
hashes() { ffmpeg -v error -nostdin -i "$WORK/out/$1/o.mp4" -f framemd5 - | tr -d '\r' | grep -v '^#' | awk '{print $NF}' > "$WORK/$1.md5"; }
same() { # <project> <name>
  local base=$2-1 n other
  render "$1" "$base" 1 ref || return
  hashes "$base"
  [ -s "$WORK/$base.md5" ] || { fail "$2: no frames"; return; }
  say "- $2: $(wc -l < "$WORK/$base.md5" | tr -d ' ') frames; 1 worker $ms ms ($how)"
  for n in 3 4; do
    render "$1" "$2-$n" $n ref || continue
    hashes "$2-$n"
    if cmp -s "$WORK/$base.md5" "$WORK/$2-$n.md5"; then say "  - $n workers: identical, $ms ms ($how)"; continue; fi
    other=$(paste "$WORK/$base.md5" "$WORK/$2-$n.md5" | awk '$1 != $2 {n++; if (n <= 12) l = l " " NR - 1} END {print n " frames, the first:" l}')
    fail "$2: $n workers and 1 differ in $other ($how)"
    ffmpeg -v error -nostdin -i "$WORK/out/$2-$n/o.mp4" -i "$WORK/out/$base/o.mp4" -lavfi "psnr=stats_file=-" -f null - | tr -d '\r' | awk '!/psnr_avg:inf/' | head -12
    # is it the workers, or is the page never the same twice?
    render "$1" "$2-1b" 1 ref && hashes "$2-1b" && { cmp -s "$WORK/$base.md5" "$WORK/$2-1b.md5" && say "  - 1 worker again: identical" || say "  - 1 worker again: differs too"; }
  done
}

project w_anim/s01_timeline timeline
project w_anim/s07_csskf css-animations
project w_five/us_static still-images
project w_canvas/s03_waves canvas
project w_xform/projtrans four-scenes
page still 300
page long 300
for name in timeline css-animations still-images canvas four-scenes still long; do
  if [ $name = still-images ]; then
    # ten frames are fewer than this check wants for four workers
    sed 's/"frames": 10/"frames": 40/' "$WORK/pages/$name/mosio.json" > "$WORK/m.json" && cp "$WORK/m.json" "$WORK/pages/$name/mosio.json"
  fi
  same "$WORK/pages/$name" $name
done
for dir in "$@"; do same "$dir" "webgl-$(basename "$dir")"; done

# for the time, pages of which every frame is drawn: the canvas page made four times as long, and forty cards that
# move over a gradient for 30 s
cp -r "$WORK/pages/canvas" "$WORK/pages/canvas-long"
sed 's/"frames": 90/"frames": 360/' "$WORK/pages/canvas/mosio.json" > "$WORK/pages/canvas-long/mosio.json"
sed 's/D=3;/D=12;/' "$WORK/pages/canvas/scenes/s.html" > "$WORK/pages/canvas-long/scenes/s.html"
page still 900
mv "$WORK/pages/still" "$WORK/pages/cards"
sed 's/1280/1920/; s/720/1080/' "$WORK/pages/cards/mosio.json" > "$WORK/m.json" && cp "$WORK/m.json" "$WORK/pages/cards/mosio.json"
cat > "$WORK/pages/cards/scenes/s.html" <<'H'
<!doctype html><html><head><meta charset="utf-8"><style>@font-face{font-family:"Inter";font-weight:700;src:url("/assets/fonts/Inter-Bold.otf") format("opentype")}*{margin:0;box-sizing:border-box}html,body{width:1920px;height:1080px;overflow:hidden}
#root{position:relative;width:1920px;height:1080px;overflow:hidden;font:700 34px Inter,sans-serif;color:#fff;background:linear-gradient(135deg,#0d1028,#2a1040 55%,#103a4a)}
.c{position:absolute;width:210px;height:170px;padding:24px;border-radius:26px;background:linear-gradient(160deg,#ff3d71,#7a1fa2);box-shadow:0 20px 40px rgba(0,0,0,.45)}</style></head><body><div id="root"></div>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const root=document.getElementById("root"),tl=gsap.timeline({paused:true});
for(let i=0;i<40;i++){const c=document.createElement("div");c.className="c";c.textContent="Card "+(i+1);c.style.left=20+i%8*236+"px";c.style.top=30+Math.floor(i/8)*208+"px";root.appendChild(c);
tl.fromTo(c,{x:-60,y:-20,rotation:-8},{x:60,y:20,rotation:8,duration:1.5+i%5*.3,repeat:19,yoyo:true,ease:"sine.inOut"},0);}
window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
for name in cards canvas-long; do
  for n in 1 3 4 1 3; do
    render "$WORK/pages/$name" "time-$name-$n" $n default && say "- time, $name: $n worker(s) $ms ms ($how)"
  done
done
exit $failed
