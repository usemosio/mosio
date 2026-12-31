#!/bin/bash
# tests/card.sh <lib>
# What mnext finds out about a graphics card on Linux (src/gl/card.rs, src/gl/nvidia.rs), on a machine without one: a
# directory stands for the system (MNEXT_GL_ROOT) and has the device file of an NVIDIA card, and in place of the driver's
# library nothing, a file that is no library, one that crashes or hangs when it is loaded, and SwiftShader. In every case
# but the last a video has the frames of the processor. In the last SwiftShader counts as the card (`any-driver`), so that
# the way of the temporary ICD file is gone to its end: the render's processes have it, and it is gone afterwards, also
# after a render that was killed. Then several processes draw on it at once, also where it has room for two alone.
#   MNEXT=<mnext binary>  MNEXT_GL=<dir with ANGLE>  WORK=<directory for the videos>
# FFmpeg on PATH; node reads the reports; cc makes the two broken libraries (those cases are left out without it).
cd "$(dirname "$0")/.." || exit 1
LIB=$1
MNEXT=$(realpath "${MNEXT:-target/release/mnext}")
export MNEXT_GL=${MNEXT_GL:-$(dirname "$MNEXT")/gl}
WORK=$(realpath -m "${WORK:-tests/.work}/card")
rm -rf "$WORK"; mkdir -p "$WORK/tmp" "$WORK/page/scenes" "$WORK/plain/scenes"
unset MNEXT_GL_DEVICE MNEXT_GL_FOUND VK_ICD_FILENAMES VK_DRIVER_FILES
export TMPDIR=$WORK/tmp
failed=0
ok() { echo "ok      $1"; }
bad() { echo "FAILED  $1"; failed=1; }
is() { # <what it is> <JavaScript that is true of the last line of $WORK/out as r, its test of the card as p>
  if node -e 'const r = JSON.parse(require("fs").readFileSync(process.argv[1], "utf8").trim().split("\n").at(-1)), p = r.webgl_probe || r.probe || {}, s = (r.scene_stats || [])[0] || {}; process.exit(eval(process.argv[2]) ? 0 : 1)' "$WORK/out" "$2"
  then ok "$1"; else bad "$1"; tail -c 900 "$WORK/out"; tail -5 "$WORK/err"; fi
}
for p in page plain; do
  echo '{"mosio": 0, "name": "c", "width": 320, "height": 180, "fps": 30, "seed": 1, "scenes": [{"id": "s", "src": "scenes/s.html", "frames": 45}], "output": {"ref": {"codec": "h264", "crf": 0, "preset": "ultrafast"}}}' > "$WORK/$p/mosio.json"
  [ $p = page ] && draw='gl=gl||c.getContext("webgl2");gl.enable(gl.SCISSOR_TEST);for(let i=0;i<8;i++){gl.scissor(i*40,20*i*t,40,60);gl.clearColor(t/2,i/8,.6,1);gl.clear(gl.COLOR_BUFFER_BIT)}' || draw='c.style.opacity=t/2'
  cat > "$WORK/$p/scenes/s.html" <<H
<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;background:#101018}canvas{display:block}</style></head><body><canvas id="c" width="320" height="180"></canvas>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>const c=document.getElementById("c"),st={t:0},tl=gsap.timeline({paused:true});let gl;
function draw(t){$draw}
tl.to(st,{t:1.5,duration:1.5,ease:"none",onUpdate:()=>draw(st.t)});draw(0);window.__timelines={main:tl};if(window.__mosio)__mosio.timeline(tl);</script></body></html>
H
done
render() { "$MNEXT" project "$WORK/${1:-page}" --out "$WORK/o.mp4" --workers ${WORKERS:-1} --lib "$LIB" "${@:2}" > "$WORK/out" 2> "$WORK/err"; }
hash() { ffmpeg -v error -nostdin -i "$WORK/o.mp4" -f framemd5 - | grep -v '^#' | awk '{print $NF}' | md5sum; }
clean() { # <what it is>: no directory of an ICD file is left (the one who removes it may need a moment)
  for _ in $(seq 40); do [ -n "$(ls "$TMPDIR")" ] || { ok "$1: nothing is left in the temporary directory"; return; }; sleep 0.1; done
  bad "$1: left in the temporary directory: $(ls "$TMPDIR")"
}
root() { # <name>: a system with an NVIDIA card
  export MNEXT_GL_ROOT=$WORK/$1
  mkdir -p "$MNEXT_GL_ROOT/dev" "$MNEXT_GL_ROOT/usr/lib64-nvidia"
  : > "$MNEXT_GL_ROOT/dev/nvidiactl"
}
driver() { echo "$MNEXT_GL_ROOT/usr/lib64-nvidia/libEGL_nvidia.so.0"; }
# the same frames as on the processor, and `gl-info` says the same as the render
same() { # <what it is> <case> <text in the sentence>
  export CASE=$2 TEXT=$3
  render; is "$1: drawn on the processor, and why" "r.rendered && s.webgl == 'swiftshader' && p.card === false && p.case == process.env.CASE && p.what.includes(process.env.TEXT) && p.ms < 6500"
  [ "$(hash)" = "$cpu" ] && ok "$1: the frames of the processor" || bad "$1: not the frames of the processor"
  MNEXT_GL_INFO=1 "$MNEXT" gl-info > "$WORK/out" 2> "$WORK/err"
  is "$1: gl-info says it" "r.webgl == 'swiftshader' && r.renderer.includes('SwiftShader') && p.case == process.env.CASE && p.what.includes(process.env.TEXT)"
  grep -qF "$TEXT" "$WORK/err" && ok "$1: MNEXT_GL_INFO prints it" || bad "$1: MNEXT_GL_INFO does not print it"
  clean "$1"
}
sentence="NVIDIA card found, but no Vulkan driver file (ICD)"

root none; rm "$MNEXT_GL_ROOT/dev/nvidiactl"
render page --gl-device cpu; is "asked for the processor: no test" "r.rendered && r.webgl_probe === null && s.webgl == 'swiftshader'"
cpu=$(hash)
same "no card" no-device "no graphics card device"
root nothing
same "a card and no library" no-icd "$sentence; libEGL_nvidia.so.0 is not in"
root text; echo "no library" > "$(driver)"
same "a file that is no library" no-icd "$sentence; tried $(driver) through a temporary ICD file: it does not start"
if command -v cc > /dev/null; then
  root crash; echo '__attribute__((constructor)) static void f(void) { __builtin_trap(); }' | cc -shared -fPIC -x c - -o "$(driver)"
  same "a library that crashes" no-icd "through a temporary ICD file: the graphics driver failed the test (signal"
  root hang; printf '#include <unistd.h>\n__attribute__((constructor)) static void f(void) { sleep(8); }' | cc -shared -fPIC -x c - -o "$(driver)"
  same "a library that hangs" no-icd "through a temporary ICD file: the graphics driver did not draw within 5 s"
fi
root file; mkdir -p "$MNEXT_GL_ROOT/etc/vulkan/icd.d"; echo '{}' > "$MNEXT_GL_ROOT/etc/vulkan/icd.d/nvidia_icd.json"
same "an ICD file and no library" no-driver "NVIDIA card found, but its Vulkan driver ($MNEXT_GL_ROOT/etc/vulkan/icd.d/nvidia_icd.json) does not start"
# a machine that has the driver for computing alone (CUDA) can have the ICD file all the same
for name in libGLX_nvidia.so.0 /usr/lib/gone/libGLX_nvidia.so.0; do
  root compute; mkdir -p "$MNEXT_GL_ROOT/usr/share/vulkan/icd.d"
  echo '{"file_format_version": "1.0.1", "ICD": {"library_path": "'$name'", "api_version": "1.4.312"}}' > "$MNEXT_GL_ROOT/usr/share/vulkan/icd.d/nvidia_icd.json"
  same "an ICD file for $name, which is not there" no-library "NVIDIA card found, but its graphics driver ($name) is not installed here: this machine has only the compute part of the driver (CUDA), so WebGL is drawn on the processor"
done
# the driver without X beside it is used
cp "$MNEXT_GL/libvk_swiftshader.so" "$(driver)"; : > "$MNEXT_GL_ROOT/any-driver"
render; is "an ICD file for a library that is not there, and the driver without X" "r.rendered && s.webgl == 'gpu' && p.card === true"
root software; cp "$MNEXT_GL/libvk_swiftshader.so" "$(driver)"
same "a driver on the processor" no-icd "through a temporary ICD file: the Vulkan driver draws on the processor: ANGLE (Google, Vulkan"

root card; cp "$MNEXT_GL/libvk_swiftshader.so" "$(driver)"; : > "$MNEXT_GL_ROOT/any-driver"
VK_ICD_FILENAMES=$WORK/none.json render; is "a driver was named: no other is looked for" "r.rendered && p.case == 'no-driver' && p.what == 'the Vulkan driver that VK_ICD_FILENAMES names does not start'"
render page --gl-device cpu; is "asked for the processor with a card: no test" "r.rendered && r.webgl_probe === null && s.webgl == 'swiftshader'"
render plain; is "a page without WebGL: no test" "r.rendered && r.webgl_probe === null && s.webgl == 'none'"
clean "no test"
# FFmpeg gets the environment of the process that draws
cat > "$WORK/ffmpeg" <<'H'
#!/bin/bash
[ -z "$VK_ICD_FILENAMES" ] || { echo "$VK_ICD_FILENAMES"; stat -c %a "$(dirname "$VK_ICD_FILENAMES")"; echo "$LD_LIBRARY_PATH"; cat "$VK_ICD_FILENAMES"; echo; } > "$SEEN" 2>&1
exec ffmpeg "$@"
H
chmod +x "$WORK/ffmpeg"
export SEEN=$WORK/seen DRIVER; DRIVER=$(driver)
FFMPEG=$WORK/ffmpeg render; is "a driver without its ICD file is used" "r.rendered && s.webgl == 'gpu' && p.card === true && p.library == process.env.DRIVER && !('icd' in p)"
node -e 'const [file, mode, path, icd] = require("fs").readFileSync(process.env.SEEN, "utf8").split("\n"), i = JSON.parse(icd), dir = require("path").dirname(process.env.DRIVER);
  process.exit(file.startsWith(process.env.TMPDIR + "/mnext-icd-") && mode == "700" && path.split(":").includes(dir) && i.ICD.library_path == process.env.DRIVER ? 0 : 1)' && ok "the process that draws has the ICD file, in a directory of its own" || { bad "the process that draws has the ICD file"; cat "$SEEN"; }
clean "a render on the card"
"$MNEXT" gl-info > "$WORK/out" 2> "$WORK/err"; is "gl-info says what the card is" "r.webgl == 'gpu' && r.renderer == p.what && p.library == process.env.DRIVER"
clean "gl-info on the card"
# a page whose check takes longer than the test may (the library was once not tried then)
cp -r "$WORK/page" "$WORK/slow"; sed -i 's/draw(0);/draw(0);let x=0;for(let i=0;i<4e9;i++)x=(x*31+i)|0;/' "$WORK/slow/scenes/s.html"
render slow; is "a page with a slow check" "r.rendered && r.check_ms > 5000 && s.webgl == 'gpu' && p.library == process.env.DRIVER && p.ms < 5000"
clean "a page with a slow check"
# several processes on the card (MNEXT_GL_CARD_WORKERS=1): the frames of one, and `auto` has one without it. `page` draws over
# what it drew before, so where its pieces do not fit together it is done again in order; `clear` begins each frame anew
cp -r "$WORK/page" "$WORK/clear"; sed -i 's/gl.enable(gl.SCISSOR_TEST);/gl.disable(gl.SCISSOR_TEST);gl.clearColor(0,0,0,1);gl.clear(gl.COLOR_BUFFER_BIT);&/' "$WORK/clear/scenes/s.html"
export MNEXT_AUTO=always
for p in clear page; do
  render $p --output ref; one=$(hash)
  WORKERS="auto --max-workers 3" render $p --output ref; is "$p: auto keeps to one process on the card" "r.rendered && s.webgl == 'gpu' && !s.workers"
  for how in 3 "auto --max-workers 3"; do
    WORKERS=$how MNEXT_GL_CARD_WORKERS=1 render $p --output ref
    [ $p = clear ] && is "clear: 3 processes on the card (--workers $how)" "r.rendered && s.webgl == 'gpu' && s.workers == 3 && s.pieces >= 3 && !s.rendered_again"
    [ $p = page ] && is "page: drawn on the card (--workers $how)" "r.rendered && s.webgl == 'gpu'"
    [ "$(hash)" = "$one" ] && ok "$p: --workers $how: the frames of one process" || bad "$p: --workers $how: not the frames of one process"
  done
done
unset MNEXT_AUTO
clean "several processes on the card"
# a driver that has room for two processes at a time (the first and one worker): the video is never of both
if command -v cc > /dev/null; then
  root few; : > "$MNEXT_GL_ROOT/any-driver"; cp "$MNEXT_GL/libvk_swiftshader.so" "$MNEXT_GL_ROOT/real.so"
  cat > "$WORK/few.c" <<H
#define _GNU_SOURCE
#include <dlfcn.h>
#include <fcntl.h>
#include <sys/file.h>
static void *real;
__attribute__((constructor)) static void f(void) {
  const char *seats[] = {"$MNEXT_GL_ROOT/seat1", "$MNEXT_GL_ROOT/seat2"};
  for (int i = 0; i < 2 && !real; i++) { int fd = open(seats[i], O_CREAT | O_RDWR | O_CLOEXEC, 0600); if (!flock(fd, LOCK_EX | LOCK_NB)) real = dlopen("$MNEXT_GL_ROOT/real.so", RTLD_NOW | RTLD_LOCAL); }
}
int vk_icdNegotiateLoaderICDInterfaceVersion(unsigned *v) { int (*g)(unsigned *) = real ? dlsym(real, "vk_icdNegotiateLoaderICDInterfaceVersion") : 0; return g ? g(v) : -9; }
void *vk_icdGetInstanceProcAddr(void *i, const char *n) { void *(*g)(void *, const char *) = real ? dlsym(real, "vk_icdGetInstanceProcAddr") : 0; return g ? g(i, n) : 0; }
H
  cc -shared -fPIC "$WORK/few.c" -o "$(driver)" -ldl
  render clear --output ref --gl-device cpu; cpu=$(hash)
  export MNEXT_GL_CARD_WORKERS=1
  render clear --output ref; is "a card with room for two: one process" "r.rendered && s.webgl == 'gpu'"
  WORKERS=3 render clear --output ref; is "a card with room for two: three workers are done again on the processor" "r.rendered && s.webgl == 'swiftshader' && s.workers == 3"
  grep -q "did not finish on the graphics card" "$WORK/err" && ok "a card with room for two: it is said" || { bad "a card with room for two: it is not said"; tail -5 "$WORK/err"; }
  [ "$(hash)" = "$cpu" ] && ok "a card with room for two: the frames of the processor" || bad "a card with room for two: not the frames of the processor"
  unset MNEXT_GL_CARD_WORKERS
  clean "a card with room for two"
  root card; export DRIVER; DRIVER=$(driver)
fi
# killed in the middle: nothing of mnext's own can run
printf '#!/bin/bash\n[ -z "$VK_ICD_FILENAMES" ] || : > "$SEEN"\nsleep 30\n' > "$WORK/ffmpeg"
rm -f "$SEEN"
FFMPEG=$WORK/ffmpeg setsid "$MNEXT" project "$WORK/page" --out "$WORK/o.mp4" --workers 1 --lib "$LIB" > "$WORK/out" 2>&1 &
pid=$!
for _ in $(seq 100); do [ ! -f "$SEEN" ] || break; sleep 0.1; done
[ -f "$SEEN" ] && [ -n "$(ls "$TMPDIR")" ] && ok "the ICD file is there while the render runs" || bad "the ICD file is there while the render runs"
kill -9 -- "-$pid"; wait "$pid" 2> /dev/null
clean "a render that was killed"
exit $failed
