#!/usr/bin/env bash
# Acceptance for `mosio media cutout`, run in a sandbox (scripts/e2b.sh run -- scripts/cutout-acceptance.sh).
#
# Installs the pinned ONNX Runtime and MODNet (verified by sha256), cuts four short clips, and checks:
#   * byte-identical alpha across two runs, and cache hit / miss behaviour
#   * `mosio media probe` reports alpha and colour tags (no W_COLOR_ASSUMED)
#   * a composite render (text behind the person) works with the cutout as a media track
#   * PNG sequence, --smooth, --skip-empty, --keep-all
#   * the error paths (offline/missing, wrong hash, wrong runtime, bad parameters, cancel, playlist input)
#   * with CUTOUT_STILL=1: the optional BiRefNet_lite download and an image cutout (needs about 7 GiB of RAM)
# Writes before/after videos and the result documents to $OUT (default /work/cutout/out).
#
# Source clips (all downloaded, sha256-checked, never committed):
#   Commons "Teadlane miiniväljal" interviews (CC0): Mari Moora, Andra Siibak, Kaupo Voormansik, 1920x1080 VP9
#   Commons "Science Speaks - Talking to Women in Science (Kendra, Industrial Hygienist)" (public domain, US government),
#   1920x1080 VP8: the hard clip, with burned-in text, plants and flags.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO"
M="$REPO/target/release/mosio"
LOCK="$REPO/toolchain.lock.json"
W="${W:-/work/cutout}"
OUT="${OUT:-$W/out}"
SECS="${SECS:-3}"
mkdir -p "$W/clips" "$OUT"
fails=0
check() { if "$@"; then echo "PASS: $DESC"; else echo "FAIL: $DESC"; fails=$((fails + 1)); fi; }
say() { printf '\n== %s\n' "$*"; }
js() { python3 -I -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
mosio() { "$M" --lock "$LOCK" "$@"; }

[ -x "$M" ] || cargo build --release --locked -p mosio

# ---------------------------------------------------------------- 1. errors before anything is installed
say "errors with an empty toolchain home"
export MOSIO_HOME_REAL="${MOSIO_HOME:-$REPO/.mosio-home}"
EMPTY="$W/empty-home"; rm -rf "$EMPTY"; mkdir -p "$EMPTY"
ffmpeg -v error -y -f lavfi -i testsrc2=s=320x240:d=1:r=25 -pix_fmt yuv420p "$W/tiny.mp4"
code_of() { python3 -I -c "import json,sys; print(json.loads(sys.stdin.read() or '{}').get('code',''))"; }
r=$(MOSIO_HOME="$EMPTY" MOSIO_OFFLINE=1 mosio media cutout "$W/tiny.mp4" -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="offline with no runtime is E_CUTOUT_RUNTIME ($r)"; check test "$r" = E_CUTOUT_RUNTIME
r=$(MOSIO_HOME="$EMPTY" mosio media cutout "$W/tiny.mp4" --model nonsense -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="unknown model is E_CUTOUT_PARAM ($r)"; check test "$r" = E_CUTOUT_PARAM
r=$(MOSIO_HOME="$EMPTY" mosio media cutout "$W/tiny.mp4" --clamp 200,10 -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="bad --clamp is E_CUTOUT_PARAM ($r)"; check test "$r" = E_CUTOUT_PARAM
r=$(MOSIO_HOME="$EMPTY" mosio media cutout "$W/tiny.mp4" --model subject -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="the stills-only model refuses video ($r)"; check test "$r" = E_CUTOUT_PARAM
MOSIO_HOME="$EMPTY" mosio doctor > "$OUT/doctor-empty.json" || true
DESC="doctor reports a missing cutout toolchain as info, not fail"
check python3 -I -c "
import json; d=json.load(open('$OUT/doctor-empty.json')); c={x['name']:x['status'] for x in d['checks']}
assert c['cutout.runtime_sha256']=='info' and c['cutout.model.modnet.sha256']=='info', c"

# ---------------------------------------------------------------- 2. fetch and verify
say "fetch (downloads, then sha256 verification)"
t=$(date +%s)
mosio media cutout --fetch | tee "$OUT/fetch.json" | js "d['fetched'], d['model']['id']"
echo "fetch seconds: $(( $(date +%s) - t ))"
mosio doctor > "$OUT/doctor.json" || true
DESC="doctor verifies the runtime and MODNet"
check python3 -I -c "
import json; d=json.load(open('$OUT/doctor.json')); c={x['name']:x['status'] for x in d['checks']}
assert c['cutout.runtime_sha256']=='ok' and c['cutout.model.modnet.sha256']=='ok' and c['cutout.encoder']=='ok', c"
HOME_DIR="${MOSIO_HOME:-$REPO/.mosio-home}"
du -sh "$HOME_DIR/cutout/runtime" "$HOME_DIR/cutout/models/modnet" | tee "$OUT/install-sizes.txt"

# ---------------------------------------------------------------- 3. clips
say "clips"
get() { [ -f "$W/clips/$1.webm" ] || curl -sSLf -A mosio-research/1.0 -o "$W/clips/$1.webm" "$2"; echo "$3  $W/clips/$1.webm" | sha256sum -c -; }
get mari "https://upload.wikimedia.org/wikipedia/commons/8/8b/Teadlane_miiniv%C3%A4ljal%2C_Mari_Moora.webm" 01cb203f4662104afe754017947e186d20d0017786c89cf3852fda5f6623dcea
get andra "https://upload.wikimedia.org/wikipedia/commons/d/dc/Teadlane_miiniv%C3%A4ljal%2C_Andra_Siibak.webm" 39f97fa2fd50b213adabb530930e231bbbf0a16d8b8a87e89bb2b1d8fbd7837a
get kaupo "https://upload.wikimedia.org/wikipedia/commons/8/86/Teadlane_miiniv%C3%A4ljal%2C_Kaupo_Voormansik.webm" 2038053df26fbefdde016bcde63ff1dece4b387f6ee21bbf1ddd84afebc70316
get kendra "https://upload.wikimedia.org/wikipedia/commons/e/ed/Science_Speaks_-_Talking_to_Women_in_Science_%28Kendra%2C_Industrial_Hygienist%29.webm" 626d0083972547cab3d9ba5ed71c12850a5c19b6696f7e2b47f7da1019126777
cut() { # name start
  ffmpeg -v error -y -ss "$2" -t "$SECS" -i "$W/clips/$1.webm" -an -c:v libx264 -crf 12 -preset veryfast -pix_fmt yuv420p -vf fps=30000/1001 "$W/$1.mp4"; }
cut mari 85; cut andra 90; cut kaupo 65; cut kendra 20

# ---------------------------------------------------------------- 4. cut out (four in parallel, one thread each)
say "cutout x4"
for c in mari andra kaupo kendra; do
  ( mosio media cutout "$W/$c.mp4" -o "$OUT/$c.webm" --no-cache --progress jsonl > "$OUT/$c.json" 2> "$OUT/$c.progress" ) &
done
wait
for c in mari andra kaupo kendra; do
  python3 -I -c "
import json; d=json.load(open('$OUT/$c.json')); print('$c', d['frames'], 'frames', d['timing'], 'bytes', d['bytes'], 'empty', len(d['empty_frames']), 'alpha', d['alpha_blake3'][:16])"
done
DESC="progress events were streamed (start, progress, done)"
check python3 -I -c "
import json; ev=[json.loads(l)['event'] for l in open('$OUT/mari.progress') if l.startswith('{')]; assert ev[0]=='start' and ev[-1]=='done' and 'progress' in ev, ev"

# ---------------------------------------------------------------- 5. determinism, cache, probe
say "determinism and cache (first 45 frames of the Mari clip)"
ffmpeg -v error -y -i "$W/mari.mp4" -frames:v 45 -c:v libx264 -crf 12 -pix_fmt yuv420p "$W/det.mp4"
mosio media cutout "$W/det.mp4" -o "$OUT/detA.webm" --no-cache > "$OUT/detA.json"
mosio media cutout "$W/det.mp4" -o "$OUT/detB.webm" --no-cache > "$OUT/detB.json"
a=$(js "d['alpha_blake3']" < "$OUT/detA.json"); b=$(js "d['alpha_blake3']" < "$OUT/detB.json")
DESC="two runs give byte-identical alpha ($a)"; check test "$a" = "$b"
DESC="two runs give an identical WebM"; check cmp -s "$OUT/detA.webm" "$OUT/detB.webm"
rm -rf "$HOME_DIR/cache/cutout"
mosio media cutout "$W/det.mp4" -o "$OUT/detC.webm" > "$OUT/detC.json"
mosio media cutout "$W/det.mp4" -o "$OUT/detD.webm" > "$OUT/detD.json"
DESC="first cached run is a miss, the second a hit with the same bytes"
check python3 -I -c "
import json; c=json.load(open('$OUT/detC.json')); d=json.load(open('$OUT/detD.json')); assert (c['cache'],d['cache'])==('miss','hit'), (c['cache'], d['cache']); assert c['alpha_blake3']==d['alpha_blake3']==('$a')"
DESC="the cached output equals the computed one"; check cmp -s "$OUT/detC.webm" "$OUT/detD.webm"
mosio media cutout "$W/det.mp4" -o "$OUT/detE.webm" --feather 3 > "$OUT/detE.json"
DESC="a changed parameter is a different cache key"
check python3 -I -c "
import json; c=json.load(open('$OUT/detC.json')); e=json.load(open('$OUT/detE.json')); assert e['cache']=='miss' and e['key']!=c['key']"
mosio media probe "$OUT/detA.webm" > "$OUT/probe.json"
DESC="probe reports alpha, VP9, bt709, and no W_COLOR_ASSUMED"
check python3 -I -c "
import json; d=json.load(open('$OUT/probe.json'))['media']; v=d['video']
assert v['alpha'] is True and v['decoder']=='libvpx-vp9', v
assert v['color']['matrix']=='bt709' and not v['color']['assumed'], v['color']
assert not any(w['code']=='W_COLOR_ASSUMED' for w in d['warnings']), d['warnings']
assert v['frames']==45 and (v['width'],v['height'])==(1920,1080)"

# ---------------------------------------------------------------- 6. options
say "options"
mosio media cutout "$W/det.mp4" -o "$OUT/smooth.webm" --no-cache --smooth 2 > "$OUT/smooth.json"
mosio media cutout "$W/det.mp4" -o "$OUT/smooth2.webm" --no-cache --smooth 2 > "$OUT/smooth2.json"
DESC="--smooth is a window per frame and stays deterministic"
check test "$(js "d['alpha_blake3']" < "$OUT/smooth.json")" = "$(js "d['alpha_blake3']" < "$OUT/smooth2.json")"
DESC="--smooth changes the matte"; check test "$(js "d['alpha_blake3']" < "$OUT/smooth.json")" != "$a"
mosio media cutout "$W/det.mp4" -o "$OUT/skip.webm" --no-cache --skip-empty 90 > "$OUT/skip.json"
DESC="--skip-empty reports the frames it made transparent"
check python3 -I -c "
import json; d=json.load(open('$OUT/skip.json')); assert len(d['skipped_frames'])==45 and any(w['code']=='W_CUTOUT_FRAME_SKIPPED' for w in d['warnings'])"
mosio media cutout "$W/det.mp4" -o "$OUT/keepall.webm" --no-cache --keep-all --no-decontaminate > "$OUT/keepall.json"
DESC="--keep-all / --no-decontaminate run"; check test "$(js "d['ok']" < "$OUT/keepall.json")" = True
mosio media cutout "$W/det.mp4" -o "$OUT/dropbox.webm" --no-cache --drop 0,0,50%,100% > "$OUT/dropbox.json"
DESC="--drop clears the box and changes the matte"
check test "$(js "d['alpha_blake3']" < "$OUT/dropbox.json")" != "$a"
r=$(mosio media cutout "$W/det.mp4" -o "$OUT/badbox.webm" --keep 5000,0,10,10 2>/dev/null | code_of || true)
DESC="a --keep box outside the frame is E_CUTOUT_PARAM ($r)"; check test "$r" = E_CUTOUT_PARAM
ffmpeg -v error -y -i "$W/det.mp4" -frames:v 4 -c:v libx264 -crf 12 -pix_fmt yuv420p "$W/four.mp4"
rm -rf "$OUT/png"; mosio media cutout "$W/four.mp4" --png -o "$OUT/png" > "$OUT/png.json"
DESC="--png writes numbered RGBA PNGs"
check python3 -I -c "
import os; f=sorted(os.listdir('$OUT/png')); assert f[:2]==['cutout.json','frame_000001.png'] and len([x for x in f if x.endswith('.png')])==4, f"
rm -rf "$OUT/pngdrop"; mosio media cutout "$W/four.mp4" --png --drop 0,0,50%,100% -o "$OUT/pngdrop" > /dev/null
DESC="--drop leaves the left half fully transparent in the PNG frames"
check bash -c "ffmpeg -v error -i '$OUT/pngdrop/frame_000001.png' -vf 'alphaextract,crop=iw/2:ih:0:0' -f rawvideo -pix_fmt gray - | python3 -I -c 'import sys; d=sys.stdin.buffer.read(); assert len(d)>0 and not any(d)'"
rm -rf "$OUT/pngkeep"; mosio media cutout "$W/four.mp4" --png --keep 0,0,50%,100% -o "$OUT/pngkeep" > /dev/null
DESC="--keep leaves the right half fully transparent in the PNG frames"
check bash -c "ffmpeg -v error -i '$OUT/pngkeep/frame_000001.png' -vf 'alphaextract,crop=iw/2:ih:iw/2:0' -f rawvideo -pix_fmt gray - | python3 -I -c 'import sys; d=sys.stdin.buffer.read(); assert len(d)>0 and not any(d)'"
DESC="a PNG output directory must be empty"
r=$(mosio media cutout "$W/four.mp4" --png -o "$OUT/png" 2>/dev/null | code_of || true); check test "$r" = E_CUTOUT_PARAM

# ---------------------------------------------------------------- 7. composite renders and before/after videos
say "composites"
mkproj() { # name
  p="$W/proj-$1"; rm -rf "$p"; mkdir -p "$p/assets/fonts" "$p/scenes"
  cp /usr/share/fonts/opentype/inter/Inter-Bold.otf "$p/assets/fonts/"
  cp "$OUT/$1.webm" "$p/assets/cutout.webm"
  ffmpeg -v error -y -f lavfi -i "gradients=s=1920x1080:d=3.2:r=30:c0=0x1d4ed8:c1=0xf97316:speed=0.03" -c:v libx264 -crf 18 -pix_fmt yuv420p "$p/assets/bg.mp4"
  cat > "$p/scenes/title.html" <<'H'
<!doctype html><html><head><meta charset="utf-8"><style>
@font-face { font-family: "Inter"; font-weight: 700; src: url("/assets/fonts/Inter-Bold.otf") format("opentype"); }
* { margin: 0; padding: 0; } html, body { width: 1920px; height: 1080px; overflow: hidden; background: transparent; }
#t { position: absolute; left: 0; width: 1920px; top: 150px; text-align: center; font: 700 520px/1 "Inter", sans-serif; color: #fff; letter-spacing: -0.04em; }
</style></head><body><div id="t" data-mosio-id="title/text">MOSIO</div></body></html>
H
  cat > "$p/mosio.json" <<'J'
{ "mosio": 0, "name": "cutout-composite", "description": "person cutout between a background and HTML text", "width": 1920, "height": 1080, "fps": 30, "seed": 1, "background": "#000000",
  "libraries": [], "assets": ["assets/bg.mp4", "assets/cutout.webm", "assets/fonts/Inter-Bold.otf"],
  "scenes": [ { "id": "title", "src": "scenes/title.html", "frames": 90 } ],
  "html_layer": { "z": -1 },
  "tracks": [
    { "id": "bg", "kind": "video", "z": -2, "clips": [ { "id": "bg", "src": "assets/bg.mp4", "start": 0, "frames": 90, "fit": "cover" } ] },
    { "id": "person", "kind": "video", "z": 0, "clips": [ { "id": "p", "src": "assets/cutout.webm", "start": 0, "frames": 90, "fit": "cover" } ] } ],
  "output": { "default": { "codec": "h264", "crf": 18, "preset": "medium", "pix_fmt": "yuv420p", "gop_frames": 60 } } }
J
  chmod -R a+rwX "$p"
}
RDIR="$W/renders"; rm -rf "$RDIR"; mkdir -p "$RDIR"; chmod a+rwx "$RDIR"
chmod a+rx "$W" "$OUT" "$OUT"/*.webm 2>/dev/null || true
for c in mari andra kaupo kendra; do
  mkproj $c
  scripts/as-user.sh "$M --lock $LOCK check $W/proj-$c" > "$OUT/$c.check.txt" 2>&1 || true
  scripts/as-user.sh "$M --lock $LOCK render $W/proj-$c -o $RDIR/$c-render.mp4 --no-canary" > "$OUT/$c.render.txt" 2>&1 || { tail -5 "$OUT/$c.render.txt"; true; }
  DESC="composite render of $c exists"; check test -s "$RDIR/$c-render.mp4"; cp "$RDIR/$c-render.mp4" "$OUT/$c-render.mp4" 2>/dev/null || true
  ffmpeg -v error -y -i "$W/$c.mp4" -i "$RDIR/$c-render.mp4" -filter_complex "[0:v]scale=960:540,setsar=1[a];[1:v]scale=960:540,setsar=1[b];[a][b]hstack" \
    -c:v libx264 -crf 22 -preset veryfast -pix_fmt yuv420p -an "$OUT/before_after_$c.mp4"
  ffmpeg -v error -y -i "$OUT/before_after_$c.mp4" -vf "select='eq(n,8)+eq(n,45)+eq(n,80)',tile=1x3" -frames:v 1 -q:v 3 "$OUT/sheet_$c.jpg" || true
done
ls -l "$OUT"/before_after_*.mp4

# ---------------------------------------------------------------- 8. error paths that need an installed toolchain
say "errors with an installed toolchain"
r=$(mosio media cutout "$W/nonexistent.mp4" -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="a missing input is a typed media error ($r)"; check test -n "$r"
printf '#EXTM3U\n#EXTINF:1,\n/etc/passwd\n' > "$W/evil.mp4"
r=$(mosio media cutout "$W/evil.mp4" -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="a playlist disguised as media is E_MEDIA_UNSUPPORTED ($r)"; check test "$r" = E_MEDIA_UNSUPPORTED
BAD="$W/bad-home"; rm -rf "$BAD"; mkdir -p "$BAD"; cp -r "$HOME_DIR/cutout" "$BAD/cutout"
printf 'x' >> "$BAD/cutout/models/modnet/modnet.onnx"
r=$(MOSIO_HOME="$BAD" MOSIO_OFFLINE=1 mosio media cutout "$W/tiny.mp4" -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="a model with the wrong hash is E_CUTOUT_MODEL_HASH ($r)"; check test "$r" = E_CUTOUT_MODEL_HASH
rm -f "$BAD/cutout/models/modnet/modnet.onnx"
r=$(MOSIO_HOME="$BAD" MOSIO_OFFLINE=1 mosio media cutout "$W/tiny.mp4" -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="a missing model offline is E_CUTOUT_MODEL_MISSING ($r)"; check test "$r" = E_CUTOUT_MODEL_MISSING
printf 'x' >> "$BAD/cutout/runtime/onnxruntime-1.32.0/libonnxruntime.so"
r=$(MOSIO_HOME="$BAD" MOSIO_OFFLINE=1 mosio media cutout "$W/tiny.mp4" -o "$W/x.webm" 2>/dev/null | code_of || true)
DESC="a runtime with the wrong hash is E_CUTOUT_RUNTIME ($r)"; check test "$r" = E_CUTOUT_RUNTIME
MOSIO_HOME="$BAD" mosio doctor > "$OUT/doctor-bad.json" || true
DESC="doctor fails a model/runtime whose hash is wrong"
check python3 -I -c "
import json; d=json.load(open('$OUT/doctor-bad.json')); c={x['name']:x['status'] for x in d['checks']}; assert c['cutout.runtime_sha256']=='fail' and d['ok'] is False, c"
r=$(MOSIO_HOME="$EMPTY" mosio media cutout --fetch --offline 2>/dev/null | code_of || true)
DESC="--fetch with --offline is E_CUTOUT_PARAM ($r)"; check test "$r" = E_CUTOUT_PARAM
DESC="a download that cannot connect is E_CUTOUT_OFFLINE"
r=$(HTTPS_PROXY=http://127.0.0.1:9 https_proxy=http://127.0.0.1:9 MOSIO_HOME="$EMPTY" mosio media cutout --fetch 2>/dev/null | code_of || true); check test "$r" = E_CUTOUT_OFFLINE
# cancel: SIGTERM mid-run, exit 130, no partial output
rm -f "$W/cancel.webm"; ls -a "$W" | grep -c 'cancel.webm' || true
"$M" --lock "$LOCK" media cutout "$W/kendra.mp4" -o "$W/cancel.webm" --no-cache > "$W/cancel.json" 2>/dev/null &
cpid=$!
sleep 8; kill -TERM "$cpid"; rc=0; wait "$cpid" || rc=$?; echo "$rc" > "$W/cancel.rc"
cp "$W/cancel.json" "$W/cancel.rc" "$OUT/" 2>/dev/null || true; ls -a "$W" | grep cancel || true; cat "$W/cancel.json" "$W/cancel.rc" 2>/dev/null || true
DESC="SIGTERM cancels with E_CANCELLED, exit 130 and no partial output"
check python3 -I -c "
import json,os; d=json.load(open('$W/cancel.json')); rc=int(open('$W/cancel.rc').read())
assert d['code']=='E_CANCELLED' and rc==130, (d, rc)
assert not [f for f in os.listdir('$W') if 'cancel.webm' in f], os.listdir('$W')"
DESC="no helper or encoder processes are left behind"; check test -z "$(pgrep -f '__infer' || true)"

# ---------------------------------------------------------------- 9. stills (optional, heavy)
if [ "${CUTOUT_STILL:-0}" = 1 ]; then
  say "BiRefNet_lite still"
  mosio media cutout --fetch --model subject | js "d['fetched']"
  ffmpeg -v error -y -i "$W/mari.mp4" -frames:v 1 "$W/still.png"
  /usr/bin/time -f "still wall_s=%e maxrss_kb=%M" "$M" --lock "$LOCK" media cutout "$W/still.png" --model subject -o "$OUT/still-subject.png" > "$OUT/still.json"
  python3 -I -c "import json; d=json.load(open('$OUT/still.json')); print(d['kind'], d['timing'], d['bytes'])"
  DESC="a subject cutout of an image is a PNG with alpha"; check test -s "$OUT/still-subject.png"
  DESC="the stills-only model refuses video on an installed toolchain"
  r=$(mosio media cutout "$W/tiny.mp4" --model subject -o "$W/x.webm" 2>/dev/null | code_of || true); check test "$r" = E_CUTOUT_PARAM
fi

say "result: $fails failure(s)"
exit $((fails > 0))
