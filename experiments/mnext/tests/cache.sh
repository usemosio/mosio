#!/bin/bash
# tests/cache.sh <lib>
# What `mosio render` takes from its cache is what mnext would draw. A project of three scenes with two transitions and
# sound is rendered again and again, and before each time one thing of it is changed: a page, a stylesheet, a font, an
# image, the length of a scene, the quality, the seed, the kind and the length of a transition, the sound, and the mnext
# program itself. Each time the video has to have the same frames and the same sound (framemd5) as one made with
# --no-cache, exactly the pieces the change concerns are made again, and the video is another one than before.
# Then: a scene mnext refuses is refused although the others are in the cache, and a project input is; --fresh makes all
# of it again and --cache-dir keeps it elsewhere; a draft is half the size and has pieces of its own; damaged files in the cache are noticed; what a killed render leaves is no
# piece of the next one; and a page drawn with WebGL comes from the cache as well (with MNEXT_GL or gl/ beside mnext).
#   MOSIO=<mosio binary>  MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>
# FFmpeg on PATH; node changes the project and reads the results. Linux (macOS does not start a program that was changed).
cd "$(dirname "$0")/.." || exit 1
ROOT=$(cd ../.. && pwd)
LIB=$1
MOSIO=${MOSIO:-$ROOT/target/release/mosio}
MNEXT=${MNEXT:-target/release/mnext}
# (a space and a quote in every path, on purpose)
WORK="${WORK:-tests/.work}/with the project's cache"
rm -rf "$WORK"; mkdir -p "$WORK/home" "$WORK/bin" "$WORK/p/scenes" "$WORK/p/assets"
WORK=$(cd "$WORK" && pwd) P=$WORK/p
cp -R "$LIB" "$WORK/home/lib"
# a copy, so that the program can be changed; its WebGL libraries stay where they are
cp "$MNEXT" "$WORK/bin/mnext"
export MNEXT_GL=${MNEXT_GL:-$(cd "$(dirname "$MNEXT")" && pwd)/gl}
export MOSIO_HOME=$WORK/home MOSIO_LOCK=$ROOT/toolchain.lock.json MOSIO_MNEXT=$WORK/bin/mnext
unset MOSIO_ENGINE MOSIO_QUALITY MOSIO_CAPTURE MOSIO_WORKERS FFMPEG FFPROBE
failed=0
fail() { echo "FAILED  $*"; [ -z "$GITHUB_ACTIONS" ] || echo "::error::$*"; failed=1; }

FONT=tests/blobs/d8e621fcec77289903888c502bc34716.otf OTHER=tests/blobs/0a1d7d91cf560b040f627c4d4d671645.ttf
cp "$FONT" "$P/assets/f.otf"
image() { ffmpeg -v error -nostdin -y -f lavfi -i "$1" -frames:v 1 "$P/assets/i.png"; }
sound() { ffmpeg -v error -nostdin -y -f lavfi -i "sine=frequency=$1:duration=3" -c:a pcm_s16le "$P/assets/m.wav"; }
image testsrc=size=160x120; sound 330
echo '.c{border-radius:12px;background:linear-gradient(160deg,#ff3d71,#7a1fa2)} h1{color:#fff}' > "$P/assets/look.css"
# the cards stand where Math.random puts them: the seed shows
page() { # <scene> <what it shows more>
  cat > "$P/scenes/$1.html" <<H
<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="/assets/look.css"><style>
@font-face{font-family:F;src:url("/assets/f.otf")} html,body{margin:0;width:640px;height:360px;overflow:hidden;background:#123;font-family:F}
.c{position:absolute;width:70px;height:50px} h1{position:absolute;left:30px;top:140px;font-size:54px}</style></head><body>$2<div id="root"></div><h1>Scene $1</h1>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const tl=gsap.timeline({paused:true});
for(let i=0;i<12;i++){const c=document.createElement("div");c.className="c";c.style.left=Math.random()*500+"px";c.style.top=Math.random()*280+"px";document.getElementById("root").appendChild(c);
tl.fromTo(c,{x:-30,rotation:-8},{x:40,rotation:8,duration:2,ease:"none"},0);}
window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
}
page a; page b '<img src="/assets/i.png" style="position:absolute;right:20px;top:20px">'
# scene c has neither the stylesheet nor the seed's cards, so some changes leave it alone
cat > "$P/scenes/c.html" <<'H'
<!doctype html><html><body style="margin:0;background:#0a5"><div id="r" style="position:absolute;left:100px;top:100px;width:200px;height:100px;background:#fd0"></div>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const tl=gsap.timeline({paused:true});tl.to("#r",{x:200,duration:2,ease:"none"},0);
window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
cat > "$P/mosio.json" <<'J'
{"mosio": 1, "name": "cache", "width": 640, "height": 360, "fps": 30, "seed": 7, "libraries": ["gsap@3.15.1"],
 "assets": ["assets/f.otf", "assets/i.png", "assets/look.css", "assets/m.wav"],
 "scenes": [{"id": "a", "src": "scenes/a.html", "frames": 50}, {"id": "b", "src": "scenes/b.html", "frames": 40}, {"id": "c", "src": "scenes/c.html", "frames": 40}],
 "transitions": [{"from": "a", "to": "b", "kind": "crossfade", "frames": 8}, {"from": "b", "to": "c", "kind": "push-left", "frames": 6}],
 "audio": [{"id": "m", "src": "assets/m.wav", "start_frame": 10, "gain_db": -3}],
 "output": {"default": {"codec": "h264", "crf": 23, "preset": "veryfast"}}}
J
# changes the manifest: `p` is the project
json() { node -e 'const fs=require("fs"),f=process.argv[1],p=JSON.parse(fs.readFileSync(f));eval(process.argv[2]);fs.writeFileSync(f,JSON.stringify(p,null,1))' "$P/mosio.json" "$1"; }

# (a fixed number of workers: how many pieces a scene is encoded in goes by it, and the frames of the video are compared after the encoder)
render() { # <name> [options]
  local out=$WORK/$1; shift
  rm -f "$out.mp4"
  "$MOSIO" render "$P" --engine mnext --workers 2 -o "$out.mp4" "$@" > "$out.json" 2> "$out.err" || { tail -3 "$out.err"; return 1; }
  if grep -q W_CACHE_STORE "$out.err"; then cat "$out.err"; return 1; fi
  ffmpeg -v error -nostdin -i "$out.mp4" -f framemd5 - > "$out.md5"
}
# what was made, of the result: "a a>b", "all" or "nothing", and the sound
made() { node -e 'const r=JSON.parse(require("fs").readFileSync(process.argv[1]));
  const m=r.segments.filter(s=>s.status==="miss").map(s=>s.id.replace(/^\w+:/,""));if(r.execution.stats.audio_ms)m.push("sound");
  console.log(m.length===r.segments.length+1?"all":m.join(" ")||"nothing")' "$WORK/$1.json"; }
check() { # <what changed> <what has to be made again>
  local got
  cp "$WORK/cached.md5" "$WORK/before.md5" 2>/dev/null
  if ! render cached || ! render clean --no-cache; then fail "$1: not rendered"; return; fi
  got=$(made cached)
  if ! cmp -s "$WORK/cached.md5" "$WORK/clean.md5"; then fail "$1: not what --no-cache gives"; diff "$WORK/cached.md5" "$WORK/clean.md5" | head -4
  elif [ "$got" != "$2" ]; then fail "$1: made again: $got, not $2"
  elif [ "$2" != nothing ] && [ "${3:-}" != same ] && cmp -s "$WORK/cached.md5" "$WORK/before.md5"; then fail "$1: the video is the same as before"
  else echo "ok      $1: made again: $got"; fi
}

check "the first render" all
check "nothing" nothing
sed -i.bak 's/Scene b/Scene B!/' "$P/scenes/b.html"; rm -f "$P/scenes/"*.bak
check "a page" "a>b b b>c"
echo '.c{border-radius:0;background:#0af} h1{color:#ff0}' > "$P/assets/look.css"
check "a stylesheet" "a a>b b b>c"
# (mnext loads the fonts of the project for every scene, as the keys say)
cp "$OTHER" "$P/assets/f.otf"
check "a font" "a a>b b b>c c"
image color=c=red:size=160x120
check "an image" "a>b b b>c"
json 'p.scenes[2].frames = 45'
check "the length of a scene" "b>c c sound"
json 'p.output.default.crf = 30'
check "the quality" "a a>b b b>c c"
json 'p.seed = 8'
check "the seed" "a a>b b b>c c"
json 'p.transitions[0].kind = "wipe-left"'
check "the kind of a transition" "a>b"
json 'p.transitions[1].frames = 9'
# (a transition is made again with any scene it is between: scene b keeps other frames for the next one now)
check "the length of a transition" "a>b b b>c c sound"
sound 550
check "the sound" sound
json 'p.audio[0].gain_db = -9; p.audio[0].start_frame = 30'
check "where the sound begins" sound
echo "another build" >> "$WORK/bin/mnext"
check "the mnext program" all same
json 'p.scenes.reverse(); p.transitions = []'
check "the order, and no transitions" all
json 'p.audio = []'
check "no sound" nothing same
json 'p.scenes = [p.scenes[1]]'
check "one scene" nothing
json 'p.audio = [{"id": "m", "src": "assets/m.wav"}]'
check "one scene with sound" sound
json 'p.audio = []; p.scenes = ["a", "b", "c"].map(id => ({id, src: `scenes/${id}.html`, frames: 40})); p.transitions = [{from: "a", to: "b", kind: "crossfade", frames: 8}, {from: "b", to: "c", kind: "push-left", frames: 6}]'
render cached || fail "the project as it was is not rendered"

refused() { # <what> <in the message>
  local kept
  kept=$(find "$P/.mosio/cache/ac" -type f | wc -l)
  for cache in "" --no-cache; do
    # (nothing, or one word)
    if "$MOSIO" render "$P" --engine mnext --workers 2 -o "$WORK/refused.mp4" $cache > "$WORK/refused.err" 2>&1; then fail "$1 was rendered ${cache:-with the cache}"
    elif ! grep -q "E_ENGINE_REFUSED.*$2" "$WORK/refused.err"; then fail "$1: another message"; cat "$WORK/refused.err"
    else echo "ok      $1 is refused ${cache:-with the cache}"; fi
  done
  [ "$(find "$P/.mosio/cache/ac" -type f | wc -l)" = "$kept" ] || fail "$1: something of it was kept"
  [ ! -e "$WORK/refused.mp4" ] || fail "$1: a video was written"
}
cp "$P/scenes/b.html" "$WORK/b.html"
sed 's#<h1>#<iframe src="https://example.com/"></iframe><h1>#' "$WORK/b.html" > "$P/scenes/b.html"
refused "a scene mnext does not draw" "scene b"
cp "$WORK/b.html" "$P/scenes/b.html"
cp "$P/mosio.json" "$WORK/mosio.json"
json 'p.params = {schema: {title: {type: "string", default: "x"}}}'
refused "a project input" params
json 'p.params.schema.title.default = "y"'
refused "another value of it" params
cp "$WORK/mosio.json" "$P/mosio.json"
check "back to what was there" nothing same

# the options that say how the cache is used
same() { cmp -s "$WORK/$1.md5" "$WORK/clean.md5" || fail "$2: another video"; [ "$(made "$1")" = "$3" ] || fail "$2: made again: $(made "$1"), not $3"; echo "ok      $2"; }
every="a a>b b b>c c"
render fresh --fresh && same fresh "--fresh makes everything again" "$every"
render elsewhere --cache-dir "$WORK/shared" && same elsewhere "--cache-dir is another cache" "$every"
render elsewhere --cache-dir "$WORK/shared" && same elsewhere "--cache-dir keeps the pieces" nothing
# a draft: half the size, by mnext, with pieces of its own beside those of the whole size
draft() { # <what> <what has to be made again>
  render draft --draft && render draft-clean --draft --no-cache || { fail "draft, $1: not rendered"; return; }
  cmp -s "$WORK/draft.md5" "$WORK/draft-clean.md5" || fail "draft, $1: not what --no-cache gives"
  [ "$(made draft)" = "$2" ] || { fail "draft, $1: made again: $(made draft), not $2"; return; }
  echo "ok      draft, $1: made again: $2"
}
draft "the first one" "$every"
is=$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=width,height,nb_read_frames -of csv=p=0 "$WORK/draft.mp4")
[ "$is" = 320,180,106 ] && echo "ok      a draft is half the size and has every frame: $is" || fail "a draft of 640x360 and 106 frames: $is"
draft nothing nothing
render cached && same cached "the pieces of the whole size are still there" nothing
cp "$P/scenes/b.html" "$WORK/b.html"
sed "s:</h1>: again</h1>:" "$WORK/b.html" > "$P/scenes/b.html"
draft "a page" "a>b b b>c"
cp "$WORK/b.html" "$P/scenes/b.html"
draft "the page as it was" nothing
# (the frames it blends come from the cache, at the size of the draft)
json 'p.transitions[0].kind = "push-left"'
draft "the kind of a transition" "a>b"
json 'p.height = 362'
if "$MOSIO" render "$P" --engine mnext --draft -o "$WORK/refused.mp4" > "$WORK/refused.err" 2>&1 || ! grep -q "E_ENGINE_REFUSED.*scale 0.5 of 640x362" "$WORK/refused.err"; then fail "a draft of 320x181"; cat "$WORK/refused.err"
else echo "ok      a draft of 320x181 is refused"; fi
cp "$WORK/mosio.json" "$P/mosio.json"
# files of the cache that were cut short or written over
find "$P/.mosio/cache/cas" -type f -size +3k | while IFS= read -r f; do head -c 2000 "$f" > "$WORK/cut"; cat "$WORK/cut" > "$f"; done
render damaged && same damaged "damaged pieces are made again" "$every"
find "$P/.mosio/cache/ac" -type f | while IFS= read -r f; do echo '{"schema": ' > "$f"; done
render damaged && same damaged "damaged entries are made again" "$every"

# a render killed while it draws, and while it stores (the first entry is there): the next one finds whole pieces or none
for after in 0.5 1 entry; do
  rm -rf "$P/.mosio/cache/ac"
  "$MOSIO" render "$P" --engine mnext --workers 2 -o "$WORK/killed.mp4" > /dev/null 2>&1 &
  top=$!
  if [ $after = entry ]; then
    until [ -n "$(find "$P/.mosio/cache/ac" -type f 2> /dev/null)" ] || ! kill -0 $top 2> /dev/null; do sleep 0.01; done
  else sleep $after; fi
  kill -KILL $top 2> /dev/null; wait $top 2> /dev/null
  render after && { cmp -s "$WORK/after.md5" "$WORK/clean.md5" || fail "after a render killed at $after: another video"; echo "ok      after a render killed at $after: made again: $(made after)"; }
done

# WebGL: one scene with a canvas drawn with it
if ls "$MNEXT_GL"/*GLESv2* > /dev/null 2>&1; then
  page a '<canvas id="g" width="300" height="200" style="position:absolute;left:150px;top:60px"></canvas><script>addEventListener("load",()=>{const gl=document.getElementById("g").getContext("webgl2");gl.clearColor(1,.5,0,1);gl.clear(gl.COLOR_BUFFER_BIT);});</script>'
  check "a canvas with WebGL" "a a>b"
  check "nothing, with WebGL" nothing
  for r in cached clean; do node -e 'const r=JSON.parse(require("fs").readFileSync(process.argv[1])).execution.renderer;console.log(r.webgl, r.webgl_renderer)' "$WORK/$r.json"; done | sort -u > "$WORK/gl.txt"
  if [ "$(wc -l < "$WORK/gl.txt")" -eq 1 ] && ! grep -q '^none' "$WORK/gl.txt"; then echo "ok      what drew it is in the result: $(cat "$WORK/gl.txt")"; else fail "what drew the WebGL: $(cat "$WORK/gl.txt")"; fi
else
  echo "skipped WebGL: no libraries in $MNEXT_GL"
fi
ls -A "$WORK" | grep '^\.tmp-mosio' && fail "a render left its folder"
exit $failed
