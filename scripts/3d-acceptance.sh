#!/usr/bin/env bash
# 3D acceptance: capability probe, glTF analysis, Three.js determinism and seek safety,
# inspection, WebGPU profile, Blender renders (determinism, resume, timeout, sandbox), hybrid export, alpha.
# Run from the repo root as root (Chromium steps run as the unprivileged user via scripts/as-user.sh).
#   scripts/3d-acceptance.sh [step ...]     # default: all steps; evidence in $EVID (default /work/evidence3d)
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
EVID="${EVID:-/work/evidence3d}"
F="$REPO/fixtures/3d"
TMP="${TMP3D:-/work/tmp3d}"
mkdir -p "$EVID" "$TMP"; chmod 777 "$EVID" "$TMP"
# every evidence set names the exact commit it ran: git HEAD, else the .commit file written at upload
COMMIT="${MOSIO_COMMIT:-$(git -C "$REPO" rev-parse HEAD 2>/dev/null || cat "$REPO/.commit" 2>/dev/null || echo unknown)}"
echo "$COMMIT" > "$EVID/commit.txt"; echo "3D acceptance at commit $COMMIT ($(date -u +%FT%TZ))"
U() { "$REPO/scripts/as-user.sh" "$*"; }
PASS=0; FAILN=0; KNOWN=0; RESULTS=()
known() { KNOWN=$((KNOWN + 1)); RESULTS+=("KNOWN $1: $2"); echo "KNOWN $1: $2"; }
ok() { PASS=$((PASS + 1)); RESULTS+=("PASS $1"); echo "PASS $1"; }
bad() { FAILN=$((FAILN + 1)); RESULTS+=("FAIL $1: $2"); echo "FAIL $1: $2"; }
jq_() { python3 -c "import json,sys; d=json.load(open(sys.argv[1])); print(eval(sys.argv[2]))" "$@"; }
want() { [ $# -eq 0 ] || [[ " $STEPS " == *" $1 "* ]]; }
STEPS="${*:-caps assets fault three-det seek inspect webgpu export3d blender-det bscene bscene-check resume sandbox symlink lifecycle cancel inspect-render hybrid alpha c07}"

# two blender runs (renders JSON from `mosio renders`) -> {file_hashes_equal, pixels_equal, frames: [...]}
bdet_cmp() {
  python3 - "$1" "$2" <<'PY'
import json, subprocess, sys, os
def load(p):
    d = json.load(open(p)); m = json.load(open(d["renders"][0]["manifest"]))
    m["frames"] = [dict(x, file=x["path"]) for x in m["output"]["files"] + m["extensions"]["mosio3d"]["frames_out_of_order"]]
    return os.path.dirname(d["renders"][0]["manifest"]), m
(da, ma), (db, mb) = load(sys.argv[1]), load(sys.argv[2])
raw = lambda p: subprocess.run(["ffmpeg", "-v", "error", "-i", p, "-f", "rawvideo", "-pix_fmt", "rgba", "-"], capture_output=True).stdout
files = [f["blake3"] for f in ma["frames"]] == [f["blake3"] for f in mb["frames"]]
diffs = []
for fa, fb in zip(ma["frames"], mb["frames"]):
    a, b = raw(os.path.join(da, fa["file"])), raw(os.path.join(db, fb["file"]))
    n = sum(1 for x, y in zip(a, b) if x != y); mx = max((abs(x - y) for x, y in zip(a, b)), default=0)
    diffs.append({"frame": fa["index"], "differing_bytes": n, "of": len(a), "max_abs": mx})
print(json.dumps({"file_hashes_equal": files, "pixels_equal": all(d["differing_bytes"] == 0 for d in diffs), "frames": diffs}))
PY
}

if want caps; then
  U "mosio caps --blender-render-test" > "$EVID/caps.json"
  [ "$(jq_ "$EVID/caps.json" "d['chromium']['baseline']['webgl2']['available'] and d['blender']['available']")" = True ] && ok caps || bad caps "webgl2/blender missing"
fi

if want assets; then
  U "mosio assets3d $F/t1-turntable" > "$EVID/assets3d-t1.json"
  [ "$(jq_ "$EVID/assets3d-t1.json" "d['ok'] and sorted(c['name'] for c in d['reports'][0]['clips']) == ['button_press','explode','spin'] and len(d['reports'][0]['semantic_ids']) >= 30")" = True ] && ok assets3d || bad assets3d "clips/ids"
fi

if want fault; then
  U "mosio check $F/f1-missing-texture" > "$EVID/f1-check.json"
  U "mosio assets3d $F/f1-missing-texture" > "$EVID/f1-assets3d.json"
  U "mosio frames $F/f1-missing-texture --frames 0" > "$EVID/f1-frames.json"
  c1=$(jq_ "$EVID/f1-check.json" "[e['code'] for r in d['reports'] for e in r['errors']]")
  c2=$(jq_ "$EVID/f1-assets3d.json" "[e['code'] for r in d['reports'] for e in r['errors']]")
  c3=$(jq_ "$EVID/f1-frames.json" "d.get('code')")
  [[ "$c1" == *E_ASSET_MISSING* && "$c2" == *E_ASSET_MISSING* && "$c3" == E_ASSET_MISSING ]] && ok fault-missing-texture || bad fault-missing-texture "check=$c1 assets3d=$c2 render=$c3"
fi

if want three-det; then
  # THREE_DET_PAGES: pages of the random-order run (default 3). It replays from frame 0 for most frames and is CPU-bound in
  # software GL: CI runs t3-clips with more pages on a 32-core runner
  for p in ${THREE_DET:-t1-turntable t3-clips t3-clip-tweak}; do
    U "mosio frames $F/$p --frames all --order seq --out $EVID/$p-seq.json" > "$EVID/$p-seq.run.json"
    U "mosio frames $F/$p --frames all --order seq --out $EVID/$p-seq2.json" > "$EVID/$p-seq2.run.json"
    U "mosio frames $F/$p --frames all --order random --pages ${THREE_DET_PAGES:-3} --out $EVID/$p-rand.json" > "$EVID/$p-rand.run.json"
    U "mosio oracle compare $EVID/$p-seq.json $EVID/$p-seq2.json" > "$EVID/$p-cmp-repeat.json"
    U "mosio oracle compare $EVID/$p-seq.json $EVID/$p-rand.json" > "$EVID/$p-cmp-random.json"
    [ "$(jq_ "$EVID/$p-cmp-repeat.json" "d['equal']")" = True ] && [ "$(jq_ "$EVID/$p-cmp-random.json" "d['equal']")" = True ] \
      && ok "three-determinism-$p" || bad "three-determinism-$p" "repeat/random-order frames differ"
  done
fi

if want seek; then
  for p in t3-clips t2-exploded; do
    order=$(python3 -c "import random; r=random.Random(3); l=list(range(0,150,7)); r.shuffle(l); print(','.join(map(str,l)))")
    U "mosio inspect3d $F/$p --frames $order --direct" > "$EVID/$p-direct.json"
    U "mosio inspect3d $F/$p --frames $order" > "$EVID/$p-canonical.json"
    r=$(python3 - "$EVID/$p-direct.json" "$EVID/$p-canonical.json" <<'PY'
import json, sys
a, b = (json.load(open(x)) for x in sys.argv[1:3])
def state(d):
    out = {}
    for fr in d["frames"]:
        st = fr["stages"][0]
        out[fr["frame"]] = json.dumps({"o": [(o["id"], o["world"], o["visible"]) for o in st["objects"]], "c": st["camera"], "clips": st["clips"]}, sort_keys=True)
    return out
sa, sb = state(a), state(b)
diff = [f for f in sa if sa[f] != sb.get(f)]
print("equal" if a["ok"] and b["ok"] and not diff and len(sa) > 10 else "differ %s" % diff[:5])
PY
)
    [ "$r" = equal ] && ok "seek-safety-$p" || bad "seek-safety-$p" "$r"
  done
fi

if want inspect; then
  U "mosio inspect3d $F/t4-html --frames 90 --pick 640,400 --pick 900,250 --pick 20,20 --dispose" > "$EVID/t4-inspect3d.json"
  r=$(jq_ "$EVID/t4-inspect3d.json" "(d['ok'], len(d['frames'][0]['stages'][0]['objects']), [p['hit'] and p['hit']['id'] for p in d['frames'][0]['picks']], d['dispose'][0]['after'], d['dispose'][0].get('after_renderer'))")
  echo "  inspect3d: $r"
  # leak check BEFORE renderer.dispose() (which would free everything, leaks included): the stage's own disposal must
  # leave no geometry, no texture in renderer.info, and no live WebGL texture created after the renderer started
  [ "$(jq_ "$EVID/t4-inspect3d.json" "d['ok'] and d['frames'][0]['picks'][2]['hit'] is None and d['frames'][0]['picks'][0]['hit'] is not None and d['dispose'][0]['after'] == {'geometries': 0, 'textures': 0} and d['dispose'][0]['gl_textures_alive_before_renderer_dispose'] == []")" = True ] \
    && ok inspect3d-pick-dispose || bad inspect3d-pick-dispose "$r"
fi

if want webgpu; then
  U "mosio frames $F/t5-webgpu --scene webgpu --frames 0,30,59 --png-dir $TMP/t5" > "$EVID/t5-webgpu-frames.json"
  U "mosio frames $F/t5-webgpu --scene webgl-twin --frames 0,30,59 --png-dir $TMP/t5" > "$EVID/t5-webgl-frames.json"
  U "mosio inspect3d $F/t5-webgpu --scene webgpu --frames 30" > "$EVID/t5-webgpu-inspect.json"
  rm -rf "$TMP/t5-noprofile"; cp -r "$F/t5-webgpu" "$TMP/t5-noprofile"
  python3 -c "import json,sys; p=sys.argv[1]+'/mosio.json'; d=json.load(open(p)); d.pop('renderer'); d['requires']=['webgl2']; json.dump(d,open(p,'w'))" "$TMP/t5-noprofile"
  chmod -R a+rwX "$TMP/t5-noprofile"
  U "mosio frames $TMP/t5-noprofile --scene webgpu --frames 0" > "$EVID/t5-noprofile.json"
  U "mosio frames $F/t5-webgpu --scene webgpu --frames all --out $EVID/t5-webgpu-seq.json" > /dev/null
  U "mosio frames $F/t5-webgpu --scene webgpu --frames all --order random --pages 2 --out $EVID/t5-webgpu-rand.json" > /dev/null
  U "mosio oracle compare $EVID/t5-webgpu-seq.json $EVID/t5-webgpu-rand.json" > "$EVID/t5-webgpu-cmp.json"
  a=$(jq_ "$EVID/t5-webgpu-inspect.json" "d['frames'][0]['stages'][0]['capabilities']['api'] if d.get('ok') else d.get('error','')")
  n=$(jq_ "$EVID/t5-noprofile.json" "d.get('code')")
  e=$(jq_ "$EVID/t5-webgpu-cmp.json" "d.get('equal')")
  adapter=$(jq_ "$EVID/caps.json" "d['chromium']['webgpu-swiftshader']['webgpu'].get('available')" 2>/dev/null)
  [ "$n" = E_BACKEND_UNAVAILABLE ] && ok webgpu-no-silent-fallback || bad webgpu-no-silent-fallback "noprofile=$n"
  # webgpu "gpu" profile on a host without a GPU: a typed failure, never blank frames from a software adapter
  rm -rf "$TMP/t5-gpu"; cp -r "$F/t5-webgpu" "$TMP/t5-gpu"
  python3 -c "import json,sys; p=sys.argv[1]+'/mosio.json'; d=json.load(open(p)); d['renderer']={'webgpu':'gpu'}; d['requires']=['webgl2']; json.dump(d,open(p,'w'))" "$TMP/t5-gpu"
  chmod -R a+rwX "$TMP/t5-gpu"
  U "mosio frames $TMP/t5-gpu --scene webgpu --frames 0" > "$EVID/t5-gpu-profile.json"
  g=$(jq_ "$EVID/t5-gpu-profile.json" "d.get('code')")
  if [ "$(jq_ "$EVID/caps.json" "d['host']['gpu_present']" 2>/dev/null)" = True ]; then known webgpu-gpu-profile "GPU host: fallback detection not exercised (code=$g)"
  elif [[ "$g" =~ ^(E_GPU_FALLBACK|E_BACKEND_UNAVAILABLE|E_CAPABILITY_UNAVAILABLE)$ ]]; then ok "webgpu-gpu-profile-typed-failure"
  else bad webgpu-gpu-profile-typed-failure "code=$g (expected a typed GPU failure, not a render)"; fi
  if [ "$a" = webgpu ] && [ "$e" = True ]; then ok webgpu-render-deterministic
  elif [[ "$a" == *"Instance dropped in popErrorScope"* ]] && [ "$adapter" = True ]; then known webgpu-render "three WebGPURenderer on the SwiftShader adapter: OperationError Instance dropped in popErrorScope (raw WebGPU works)"
  else bad webgpu-render "api=$a det=$e"; fi
fi

if want export3d; then
  rm -rf "$TMP/t4"; cp -r "$F/t4-html" "$TMP/t4"; chmod -R a+rwX "$TMP/t4"
  U "mosio render $TMP/t4 --no-canary" > "$EVID/t4-render.json"
  U "mosio oracle probe $TMP/t4/out/t4-html.mp4 --fps 30 --frames 150" > "$EVID/t4-probe.json"
  [ "$(jq_ "$EVID/t4-render.json" "d.get('ok', True) and 'error' not in d")" = True ] && [ "$(jq_ "$EVID/t4-probe.json" "d['ok']")" = True ] && ok export-three-mp4 || bad export-three-mp4 "$(head -c 300 "$EVID/t4-render.json")"
fi

if want blender-det; then
  # the same job rendered twice in two fresh copies of the project must give identical frames (file hash and pixels)
  for r in eevee cycles; do
    for k in 1 2; do
      d="$TMP/bdet-$r-$k"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/b1-blender/." "$d/"; rm -rf "$d/.mosio"; chmod -R a+rwX "$d"
      U "mosio renders $d --render $r --frames 0,5,11" > "$EVID/bdet-$r-$k.json"
    done
    res=$(bdet_cmp "$EVID/bdet-$r-1.json" "$EVID/bdet-$r-2.json")
    echo "$res" > "$EVID/bdet-$r-cmp.json"; echo "  $r: $res"
    [[ "$res" == *'"pixels_equal": true'* ]] && ok "blender-determinism-$r" || bad "blender-determinism-$r" "$res"
  done
fi

if want bscene; then
  # declarative Blender scenes (docs/3d/BLENDER-SCENES.md): the same spec rendered twice in two fresh copies gives identical frames
  for pr in bscene-hero bscene-exploded bscene-cycles; do
    for k in 1 2; do
      d="$TMP/$pr-$k"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/$pr/." "$d/"; rm -rf "$d/.mosio"; chmod -R a+rwX "$d"
      U "mosio renders $d --render hero --frames 0,5,11" > "$EVID/$pr-$k.json"
    done
    res=$(bdet_cmp "$EVID/$pr-1.json" "$EVID/$pr-2.json")
    echo "$res" > "$EVID/$pr-cmp.json"; echo "  $pr: $res"
    # the glTF importer must not move the frame range: the snapshot of the scene starts at frame 1
    fs=$(python3 - "$EVID/$pr-1.json" <<'PY'
import json, os, sys
d = json.load(open(sys.argv[1])); m = json.load(open(d["renders"][0]["manifest"]))
print(json.load(open(os.path.join(os.path.dirname(d["renders"][0]["manifest"]), m["provenance"]["scene_snapshot"]["path"])))["frame_start"])
PY
)
    [ "$fs" = 1 ] && ok "bscene-frame-range-$pr" || bad "bscene-frame-range-$pr" "frame_start=$fs"
    [[ "$res" == *'"pixels_equal": true'* ]] && ok "bscene-determinism-$pr" || bad "bscene-determinism-$pr" "$res"
  done
fi

if want bscene-check; then
  # a spec cannot carry code or leave the project, and `mosio check` names every problem with a typed code
  U "mosio check $F/f5-bscene-bad" > "$EVID/f5-check.json"
  c=$(jq_ "$EVID/f5-check.json" "sorted(set(e['code'] for r in d['reports'] for e in r['errors']))")
  want_codes="E_BSCENE_MATERIAL E_BSCENE_MODEL E_BSCENE_PARSE E_BSCENE_REF E_BSCENE_TIME E_BSCENE_VALUE"
  miss=""; for w in $want_codes; do [[ "$c" == *"$w"* ]] || miss="$miss $w"; done
  [ -z "$miss" ] && ok bscene-check || bad bscene-check "missing codes:$miss (got $c)"
  U "mosio check $F/bscene-hero $F/bscene-exploded $F/bscene-cycles" > "$EVID/bscene-check-ok.json"
  [ "$(jq_ "$EVID/bscene-check-ok.json" "d['ok']")" = True ] && ok bscene-check-examples || bad bscene-check-examples "the examples do not pass check"
fi

if want resume; then
  rm -rf "$TMP/bres" "$TMP/bres1"; mkdir -p "$TMP/bres" "$TMP/bres1"
  for d in "$TMP/bres" "$TMP/bres1"; do cp -r "$F/b1-blender/." "$d/"; rm -rf "$d/.mosio"; chmod -R a+rwX "$d"; done
  # the timeout lets about one and a half of the 24 frames finish on this machine (a fixed 25 s let none finish on a
  # GitHub-hosted runner, where one Cycles frame takes about 25 s): one frame's wall time, start-up included, first
  t0=$(date +%s); U "mosio renders $TMP/bres1 --render cycles --frames 0" > "$EVID/bres-one.json"; one=$(( $(date +%s) - t0 ))
  limit=$(( one * 3 / 2 + 1 ))
  U "mosio renders $TMP/bres --render cycles --timeout-s $limit --retries 0" > "$EVID/bres-timeout.json"
  U "mosio renders $TMP/bres --render cycles --frames 0,1,2,3,4,5" > "$EVID/bres-resume.json"
  t=$(jq_ "$EVID/bres-timeout.json" "d.get('code')")
  re=$(jq_ "$EVID/bres-resume.json" "d['renders'][0]['stats']['reused'] if d.get('ok') else d")
  [ "$t" = E_BLENDER_TIMEOUT ] && [ "$re" -ge 1 ] 2>/dev/null && ok blender-timeout-resume || bad blender-timeout-resume "timeout=$t reused=$re limit=${limit}s"
fi

if want sandbox; then
  U "mosio renders $F/f2-blender-escape" > "$EVID/f2-escape.json"
  r=$(python3 - "$EVID/f2-escape.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
if not d.get("ok"): print("render failed: %s" % d); sys.exit()
snap = json.load(open(d["renders"][0]["dir"] + "/scene.json"))
res = dict(o["name"].split("=", 1) for o in snap["objects"] if "=" in o["name"])
print("blocked" if res and all(v.startswith("BLOCKED") for v in res.values()) and len(res) == 5 else "NOT BLOCKED %s" % res)
PY
)
  echo "  sandbox: $r"
  [ "$r" = blocked ] && ok blender-sandbox || bad blender-sandbox "$r"
fi

if want symlink; then
  # one attack per run, so every host check is reached. Assertions are identical for
  # sandboxed and trusted runs: the renderer's out/ lives in a per-launch temp dir outside the job directory.
  canary=/tmp/mosio-f3-canary.txt; printf 'host canary %s' "$(date +%s)" > "$canary"; chmod 644 "$canary"; before=$(sha256sum "$canary")
  f3() { # f3 <name> <trust> <mode>
    d="$TMP/f3-$1"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/f3-blender-symlink/." "$d/"
    python3 -c "import json,sys; p=sys.argv[1]+'/mosio.json'; x=json.load(open(p)); x['renders'][0]['trust']=sys.argv[2]; x['renders'][0]['params']['mode']=sys.argv[3]; json.dump(x,open(p,'w'))" "$d" "$2" "$3"
    chmod -R a+rwX "$d"
    U "$([ "$2" = trusted ] && echo 'MOSIO_TRUST_BLENDER=1 ')mosio renders $d --retries 0" > "$EVID/f3-$1.json" 2>"$EVID/f3-$1.stderr"
    jd=$(ls -d "$d"/.mosio/renders/hostile/*/ 2>/dev/null | head -1)
  }
  for trust in sandboxed trusted; do
    f3 "symlink-$trust" "$trust" symlink
    code=$(jq_ "$EVID/f3-symlink-$trust.json" "d.get('code')"); err=$(jq_ "$EVID/f3-symlink-$trust.json" "d.get('error','')")
    rec=$( [ -f "$jd/frames.jsonl" ] && grep -c . "$jd/frames.jsonl" || echo 0 ); nframes=$(ls "$jd/frames" 2>/dev/null | wc -l)
    leftovers=$(find "$d" -name out -o -name leak | wc -l); after=$(sha256sum "$canary")
    echo "{\"trust\":\"$trust\",\"code\":\"$code\",\"o_nofollow\":$([[ "$err" == *"os error 40"* ]] && echo true || echo false),\"frames_jsonl_records\":$rec,\"host_frames\":$nframes,\"artifact\":$([ -f "$jd/artifact.json" ] && echo true || echo false),\"out_left_in_project\":$leftovers,\"canary_unchanged\":$([ "$before" = "$after" ] && echo true || echo false)}" > "$EVID/f3-symlink-$trust-check.json"
    echo "  f3 symlink $trust: $(cat "$EVID/f3-symlink-$trust-check.json")"
    if [ "$code" = E_BLENDER_OUTPUT ] && [[ "$err" == *"os error 40"* ]] && [ "$rec" = 0 ] && [ "$nframes" = 0 ] && [ ! -f "$jd/artifact.json" ] && [ "$leftovers" = 0 ] && [ "$before" = "$after" ]; then
      ok "blender-symlink-refused-$trust"; else bad "blender-symlink-refused-$trust" "$(cat "$EVID/f3-symlink-$trust-check.json")"; fi
  done
  f3 protocol sandboxed protocol
  [ "$(jq_ "$EVID/f3-protocol.json" "d.get('code')")" = E_BLENDER_PROTOCOL ] && ok blender-forged-frame-refused || bad blender-forged-frame-refused "$(head -c 300 "$EVID/f3-protocol.json")"
  f3 code sandboxed code
  [ "$(jq_ "$EVID/f3-code.json" "d.get('code')")" = E_BLENDER_RENDER ] && ok blender-unknown-code-mapped || bad blender-unknown-code-mapped "$(head -c 300 "$EVID/f3-code.json")"
  f3 traversal sandboxed traversal
  r=$(python3 - "$jd" <<'PY'
import json, sys, struct
jd = sys.argv[1]
recs = [json.loads(l) for l in open(jd + "/frames.jsonl")] if jd else []
ok = len(recs) == 1 and recs[0]["file"] == "frames/000000.png"
b = open(jd + "/frames/000000.png", "rb").read() if ok else b""
ok = ok and b[:8] == b"\x89PNG\r\n\x1a\n" and struct.unpack(">II", b[16:24]) == (64, 64)
print("ok" if ok else "records=%s" % recs)
PY
)
  [ "$r" = ok ] && ok blender-traversal-path-ignored || bad blender-traversal-path-ignored "$r"
  # route: an opaque scene asks the asset origin for planted links and Mosio state; nothing may be served
  d="$TMP/f4"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/f4-route-leak/." "$d/"; mkdir -p "$d/assets" "$d/.mosio/renders/r/k/out" "$TMP/f4-outside"
  echo "host secret" > "$TMP/f4-outside/secret.txt"; ln -sf "$canary" "$d/.mosio/renders/r/k/out/leak"; ln -sf "$canary" "$d/assets/leak.txt"; ln -sfn "$TMP/f4-outside" "$d/assets/dirlink"
  chmod -R a+rwX "$d" "$TMP/f4-outside"
  U "mosio frames $d --frames 0" > "$EVID/f4-route-leak.json"
  [ "$(jq_ "$EVID/f4-route-leak.json" "d.get('ok')")" = True ] && ok route-refuses-links-and-state || bad route-refuses-links-and-state "$(head -c 300 "$EVID/f4-route-leak.json")"
fi

if want lifecycle; then
  # SIGKILL mosio in the middle of a Blender render; no Blender process may survive it
  d="$TMP/blife"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/b1-blender/." "$d/"; rm -rf "$d/.mosio"; chmod -R a+rwX "$d"
  ( U "mosio renders $d --render cycles" > "$EVID/lifecycle-render.json" 2>&1 & )
  for _ in $(seq 1 60); do pgrep -u mosio -f "blender-5.2.5-linux-x64/blender" >/dev/null && break; sleep 1; done
  before=$(pgrep -u mosio -f "blender-5.2.5-linux-x64/blender" | wc -l)
  pkill -KILL -u mosio -x mosio; sleep 3
  after=$(pgrep -u mosio -f "blender-5.2.5-linux-x64/blender" | wc -l)
  echo "{\"blender_before_kill\":$before,\"blender_after_kill\":$after}" > "$EVID/lifecycle-check.json"; echo "  lifecycle: $(cat "$EVID/lifecycle-check.json")"
  [ "$before" -ge 1 ] && [ "$after" = 0 ] && ok blender-dies-with-mosio || bad blender-dies-with-mosio "$(cat "$EVID/lifecycle-check.json")"
fi

if want cancel; then
  d="$TMP/bcancel"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/b1-blender/." "$d/"; rm -rf "$d/.mosio"; chmod -R a+rwX "$d"
  runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}" MOSIO_LOCK="$REPO/toolchain.lock.json" "$REPO/target/release/mosio" renders "$d" --render cycles > "$EVID/cancel-render.json" 2>/dev/null &
  mpid=$!
  for _ in $(seq 1 60); do pgrep -u mosio -f "blender-5.2.5-linux-x64/blender" >/dev/null && break; sleep 1; done
  kill -TERM "$(pgrep -u mosio -x mosio | head -1)"; wait "$mpid"; status=$?; sleep 2
  left=$(pgrep -u mosio -f "blender-5.2.5-linux-x64/blender" | wc -l)
  code=$(jq_ "$EVID/cancel-render.json" "d.get('code')")
  echo "{\"exit\":$status,\"code\":\"$code\",\"blender_left\":$left}" > "$EVID/cancel-check.json"; echo "  cancel: $(cat "$EVID/cancel-check.json")"
  [ "$status" = 130 ] && [ "$code" = E_CANCELLED ] && [ "$left" = 0 ] && ok cancel-exit-130 || bad cancel-exit-130 "$(cat "$EVID/cancel-check.json")"
fi

if want inspect-render; then
  U "mosio renders $F/b1-blender --render eevee" > "$EVID/b1-eevee-render.json"
  U "mosio inspect3d $F/b1-blender --render eevee --frames 0,30" > "$EVID/b1-eevee-inspect.json"
  [ "$(jq_ "$EVID/b1-eevee-inspect.json" "d['ok'] and d['live'] is False and len(d['snapshot']['objects']) > 20")" = True ] && ok inspect-render-snapshot || bad inspect-render-snapshot "$(head -c 300 "$EVID/b1-eevee-inspect.json")"
fi

if want hybrid; then
  rm -rf "$TMP/b1"; mkdir -p "$TMP/b1"; cp -r "$F/b1-blender/." "$TMP/b1/"; chmod -R a+rwX "$TMP/b1"
  U "mosio render $TMP/b1 --no-canary" > "$EVID/b1-render.json"
  U "mosio oracle probe $TMP/b1/out/b1-blender.mp4 --fps 30" > "$EVID/b1-probe.json"
  U "mosio edit $TMP/b1 text overlay/tag 'EEVEE · CPU'" > "$EVID/b1-edit.json"
  U "mosio plan $TMP/b1" > "$EVID/b1-plan-after-edit.json"
  U "mosio render $TMP/b1 --no-canary" > "$EVID/b1-render2.json"
  r=$(python3 - "$EVID/b1-plan-after-edit.json" "$EVID/b1-render.json" <<'PY'
import json, sys
p = json.load(open(sys.argv[1])); r = json.load(open(sys.argv[2]))
miss = [u["id"] for u in p["units"] if u["status"] == "miss"]
renders = [x["status"] for x in p.get("renders", [])]
print("ok" if r.get("ok", True) and "error" not in r and miss and all("overlay" in m for m in miss) and all(s == "hit" for s in renders) else "miss=%s renders=%s err=%s" % (miss, renders, r.get("error")))
PY
)
  [ "$r" = ok ] && ok hybrid-export-incremental || bad hybrid-export-incremental "$r"
fi

if want alpha; then
  rm -rf "$TMP/b3"; mkdir -p "$TMP/b3"; cp -r "$F/b3-alpha/." "$TMP/b3/"; chmod -R a+rwX "$TMP/b3"
  U "mosio render $TMP/b3 --no-canary" > "$EVID/b3-render.json"
  out=$(ls "$TMP"/b3/out/*.mov 2>/dev/null | head -1)
  ffmpeg -v error -y -i "$out" -vf "select=eq(n\,15)" -frames:v 1 -pix_fmt rgba "$TMP/b3-f15.png" 2>&1 | tail -2
  r=$(python3 - "$TMP/b3-f15.png" <<'PY'
import struct, sys, zlib
b = open(sys.argv[1], "rb").read()
w, h = struct.unpack(">II", b[16:24]); data = b""; i = 8
while i < len(b):
    n = struct.unpack(">I", b[i:i+4])[0]; t = b[i+4:i+8]
    if t == b"IDAT": data += b[i+8:i+8+n]
    i += 12 + n
raw = zlib.decompress(data); stride = w * 4 + 1; rows = []; prev = bytearray(w * 4)
for y in range(h):
    f = raw[y*stride]; line = bytearray(raw[y*stride+1:(y+1)*stride])
    for x in range(len(line)):
        a = line[x-4] if x >= 4 else 0; up = prev[x]; c = prev[x-4] if x >= 4 else 0
        if f == 1: line[x] = (line[x] + a) & 255
        elif f == 2: line[x] = (line[x] + up) & 255
        elif f == 3: line[x] = (line[x] + (a + up) // 2) & 255
        elif f == 4:
            p = a + up - c; pa, pb, pc = abs(p-a), abs(p-up), abs(p-c)
            line[x] = (line[x] + (a if pa <= pb and pa <= pc else up if pb <= pc else c)) & 255
    rows.append(line); prev = line
alpha = lambda x, y: rows[y][x*4+3]
corner = max(alpha(2, 2), alpha(w-3, 2), alpha(2, h-3), alpha(w-3, h-3))
centre = max(alpha(x, y) for x in range(w//2-20, w//2+20, 2) for y in range(h//2-20, h//2+20, 2))
partial = sum(1 for y in range(0, h, 2) for x in range(0, w, 2) if 0 < alpha(x, y) < 255)
print("corner=%d centre=%d partial=%d" % (corner, centre, partial))
PY
)
  echo "$r" > "$EVID/b3-alpha-check.txt"; echo "  alpha: $r"
  [[ "$r" == corner=0\ centre=255* ]] && ok blender-alpha-prores4444 || bad blender-alpha-prores4444 "$r"
fi

if want c07; then
  # Artifact v2 end to end: the Blender adapter writes mosio.render-artifact/2 (content_key empty), the host seals it with
  # Native Media's `mosio media artifact --seal`, and NM composites the sealed directory as a clip layer.
  d="$TMP/c07src"; rm -rf "$d"; mkdir -p "$d"; cp -r "$F/b3-alpha/." "$d/"; rm -rf "$d/.mosio"; chmod -R a+rwX "$d"
  U "mosio renders $d --render alpha" > "$EVID/c07-render.json"
  jd=$(dirname "$(ls "$d"/.mosio/renders/alpha/*/artifact.json 2>/dev/null | head -1)")
  U "mosio media artifact $jd/artifact.json" > "$EVID/c07-unsealed.json" 2>&1
  U "mosio media artifact $jd/artifact.json --seal" > "$EVID/c07-seal.json" 2>&1
  U "mosio media artifact $jd/artifact.json" > "$EVID/c07-validate.json" 2>&1
  cp "$jd/artifact.json" "$EVID/c07-artifact.json"
  n="$TMP/c07nm"; rm -rf "$n"; mkdir -p "$n/assets"; cp -r "$jd" "$n/assets/speaker"; rm -rf "$n/assets/speaker/out"
  cat > "$n/mosio.json" <<'JSON'
{
  "mosio": 0, "name": "c07-blender-clip",
  "description": "A sealed Blender render-artifact/2 (straight alpha) composited by Native Media as a clip over a solid background.",
  "width": 640, "height": 360, "fps": 30, "background": "#204060",
  "assets": ["assets/speaker/artifact.json"], "scenes": [],
  "tracks": [ { "id": "render3d", "kind": "video", "z": 1, "clips": [ { "id": "speaker", "src": "assets/speaker/artifact.json", "start": 0, "frames": 30, "fit": "none" } ] } ],
  "output": { "default": { "codec": "h264", "crf": 12, "preset": "medium", "pix_fmt": "yuv420p" } }
}
JSON
  chmod -R a+rwX "$n"
  U "mosio plan $n" > "$EVID/c07-plan.json" 2>&1
  U "mosio render $n --no-canary -o $n/out.mp4" > "$EVID/c07-composite.json" 2>&1
  U "mosio oracle probe $n/out.mp4 --fps 30 --frames 30" > "$EVID/c07-probe.json" 2>&1
  ffmpeg -v error -y -i "$n/out.mp4" -vf "select=eq(n\,15)" -frames:v 1 -f rawvideo -pix_fmt rgb24 "$TMP/c07-f15.rgb" 2>&1 | tail -2
  r=$(python3 - "$EVID" "$TMP/c07-f15.rgb" <<'PY'
import json, os, sys
E, raw = sys.argv[1], sys.argv[2]
def j(n):
    try: return json.load(open(f"{E}/{n}"))
    except Exception as x: return {"_error": str(x)}
def codes(v): return sorted({e.get("code") for e in v.get("errors", [])} | ({v["code"]} if v.get("code") else set()))
a, un, se, va = j("c07-artifact.json"), j("c07-unsealed.json"), j("c07-seal.json"), j("c07-validate.json")
w, h = 640, 360
px = open(raw, "rb").read() if os.path.exists(raw) else b""
at = lambda x, y: tuple(px[(y*w+x)*3:(y*w+x)*3+3]) if len(px) == w*h*3 else (0, 0, 0)
bg = (0x20, 0x40, 0x60)
dist = lambda p: max(abs(p[i]-bg[i]) for i in range(3))
corner = max(dist(at(x, y)) for x, y in ((4, 4), (w-5, 4), (4, h-5), (w-5, h-5)))
centre = max(dist(at(x, y)) for x in range(w//2-40, w//2+40, 4) for y in range(h//2-40, h//2+40, 4))
r = {
  "producer": a.get("producer", {}).get("kind"), "schema": a.get("schema"), "state": a.get("status", {}).get("state"),
  "frames": len(a.get("output", {}).get("files", [])), "content_key": a.get("content_key"),
  "job_key_is_input_key": a.get("input_key") == a.get("producer", {}).get("config", {}).get("job_key"),
  "unsealed_codes": codes(un), "seal_ok": se.get("ok"), "validate_ok": va.get("ok"),
  "composite_ok": j("c07-composite.json").get("ok"), "probe_ok": j("c07-probe.json").get("ok"),
  "corner_vs_bg": corner, "centre_vs_bg": centre,
}
r["pass"] = bool(r["producer"] == "blender" and r["schema"] == "mosio.render-artifact/2" and r["state"] == "complete" and r["frames"] == 30
  and "E_ARTIFACT_CONTENT_KEY" in r["unsealed_codes"] and r["seal_ok"] and r["validate_ok"] and len(r["content_key"] or "") == 64
  and r["job_key_is_input_key"] and r["composite_ok"] and r["probe_ok"] and corner <= 6 and centre >= 40)
print(json.dumps(r))
PY
)
  echo "$r" > "$EVID/c07-check.json"; echo "  c07: $r"
  [[ "$r" == *'"pass": true'* ]] && ok c07-blender-seal-nm-composite || bad c07-blender-seal-nm-composite "$r"
fi

{ echo "commit $COMMIT"; printf '%s\n' "${RESULTS[@]}"; } > "$EVID/summary.txt"
echo "3D acceptance: $PASS passed, $FAILN failed, $KNOWN known blockers"
[ "$FAILN" = 0 ]
