#!/usr/bin/env bash
# 3D benchmarks: Three.js cold start / first frame / throughput / seek latency / memory / 4K, WebGL vs WebGPU
# (time + PSNR), EEVEE vs Cycles, proxy vs final, Cycles thread scaling, GLB proxy vs EEVEE (PSNR).
# Run as root from the repo root on an otherwise idle machine; output: $EVID/bench-*.json and $EVID/bench-summary.json
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
EVID="${EVID:-/work/evidence3d}"; TMP="${TMP3D:-/work/tmp3d}"; F="$REPO/fixtures/3d"
mkdir -p "$EVID" "$TMP"; chmod 777 "$EVID" "$TMP"
U() { "$REPO/scripts/as-user.sh" "$*"; }
PARTS="${PARTS:-three webgpu blender}"   # split across sandboxes when one run would exceed the sandbox lifetime
part() { [[ " $PARTS " == *" $1 "* ]]; }
cp_proj() { rm -rf "$TMP/$2"; mkdir -p "$TMP/$2"; cp -r "$1/." "$TMP/$2/"; rm -rf "$TMP/$2/.mosio" "$TMP/$2/out"; chmod -R a+rwX "$TMP/$2"; }

if part three; then
# --- Three.js: cold start, first frame, sequential throughput (t1, 1280x720, shadows, 120 frames)
for run in 1 2 3; do U "mosio frames $F/t1-turntable --frames 0" > "$EVID/bench-t1-first-$run.json"; done
U "mosio frames $F/t1-turntable --frames all" > "$EVID/bench-t1-seq.json"
U "mosio frames $F/t1-turntable --frames all --order random --pages 1" > "$EVID/bench-t1-random1.json"
# live-mode (direct) seek latency: 40 random frames, no replay
order=$(python3 -c "import random; r=random.Random(9); l=list(range(120)); r.shuffle(l); print(','.join(map(str,l[:40])))")
U "mosio inspect3d $F/t3-clips --frames $order --direct" > "$EVID/bench-t3-direct.json"
# full export (peak RSS of the whole process tree)
cp_proj "$F/t1-turntable" t1b; U "mosio render $TMP/t1b --no-canary" > "$EVID/bench-t1-render.json"
# 4K: same scene, 30 frames, output preset scale 3 (3840x2160)
cp_proj "$F/t1-turntable" t1k
python3 - "$TMP/t1k/mosio.json" <<'PY'
import json, sys
p = sys.argv[1]; d = json.load(open(p)); d["scenes"][0]["frames"] = 30
d["output"]["uhd"] = {"codec": "h264", "crf": 18, "preset": "medium", "pix_fmt": "yuv420p", "gop_frames": 60, "scale": 3}
json.dump(d, open(p, "w"))
PY
chmod -R a+rwX "$TMP/t1k"
U "mosio render $TMP/t1k --no-canary --preset uhd" > "$EVID/bench-t1-4k.json"

fi
if part webgpu; then
# --- WebGL vs WebGPU (same browser flags, same scene)
for s in webgpu webgl-twin; do U "mosio frames $F/t5-webgpu --scene $s --frames all --png-dir $TMP/t5cmp" > "$EVID/bench-t5-$s.json"; done
python3 - "$TMP/t5cmp" > "$EVID/bench-t5-psnr.json" <<'PY'
import json, math, os, subprocess, sys
d = sys.argv[1]; out = []
for f in (0, 15, 30, 45, 59):
    a, b = os.path.join(d, "webgpu-%05d.png" % f), os.path.join(d, "webgl-twin-%05d.png" % f)
    r = subprocess.run(["ffmpeg", "-v", "error", "-i", a, "-i", b, "-lavfi", "psnr", "-f", "null", "-"], capture_output=True, text=True)
    line = [l for l in r.stderr.splitlines() if "PSNR" in l]
    out.append({"frame": f, "psnr": line[-1].split("average:")[1].split()[0] if line else r.stderr[-200:]})
print(json.dumps(out))
PY

fi
if part blender; then
# --- Blender: EEVEE vs Cycles, proxy vs final, thread scaling (from fresh copies; 3 frames each)
cp_proj "$F/b1-blender" bb
for spec in "eevee final" "eevee proxy" "cycles final" "cycles proxy"; do
  set -- $spec
  U "mosio renders $TMP/bb --render $1 --quality $2 --frames 0,12,23" > "$EVID/bench-blender-$1-$2.json"
done
cp_proj "$F/b1-blender" bb2
U "mosio renders $TMP/bb2 --render cycles --frames 0,12 --threads 2" > "$EVID/bench-blender-cycles-2threads.json"

# --- GLB proxy (exported by the EEVEE final render of b1) vs EEVEE frame 0: visual difference, documented
python3 - "$TMP/bb/.mosio/renders/eevee" > "$EVID/bench-glb-proxy.json" <<'PY'
import glob, json, os, sys
m = [p for p in glob.glob(sys.argv[1] + "/*/artifact.json") if json.load(open(p))["quality"] == "final"]
if not m: print(json.dumps({"error": "no final eevee artifact"})); sys.exit()
d = os.path.dirname(m[0]); man = json.load(open(m[0]))
gp = (man["provenance"].get("glb_proxy") or {}).get("path")
print(json.dumps({"artifact": d, "glb_proxy": gp, "glb_bytes": os.path.getsize(os.path.join(d, "proxy.glb")) if gp else None}))
PY

fi
python3 - "$EVID" > "$EVID/bench-summary.json" <<'PY'
import json, statistics as st, sys, os
E = sys.argv[1]
def L(n):
    p = os.path.join(E, n)
    return json.load(open(p)) if os.path.exists(p) else None
s = {"commit": open(os.path.join(E, "commit.txt")).read().strip() if os.path.exists(os.path.join(E, "commit.txt")) else None}
def sec(name, fn):
    try:
        v = fn()
        if v is not None: s[name] = v
    except Exception as e:  # a part that did not run or failed is reported, never invented
        s[name] = "unavailable: %s" % e
def first():
    xs = [L("bench-t1-first-%d.json" % i) for i in (1, 2, 3)]
    if not any(xs): return None
    return {"wall_ms": [round(x["wall_ms"]) for x in xs], "page_load_ms": [round(x["stages"]["page_load_ms"]) for x in xs]}
sec("three_cold_first_frame", first)
def seq():
    x = L("bench-t1-seq.json")
    return x and {"wall_ms": round(x["wall_ms"]), "ms_per_frame": round((x["wall_ms"] - x["stages"]["page_load_ms"]) / 120, 1)}
sec("three_seq_120f", seq)
sec("three_random_order_1page", lambda: (lambda x: x and {"wall_ms": round(x["wall_ms"]), "replayed_frames": x["stages"]["replayed_frames"]})(L("bench-t1-random1.json")))
def direct():
    x = L("bench-t3-direct.json")
    if not x: return None
    dr = [f["render_ms"] for f in x["frames"]]; q = st.quantiles(dr, n=20)
    return {"p50": round(st.median(dr), 1), "p95": round(q[18], 1), "n": len(dr)}
sec("live_direct_seek_ms", direct)
for name, f in (("three_export_720p", "bench-t1-render.json"), ("three_export_4k_30f", "bench-t1-4k.json")):
    sec(name, lambda f=f: (lambda x: x and ({"wall_ms": round(x["profile"]["wall_ms"]), "peak_rss_mb": round(x["profile"]["peak_rss_mb"])} if x.get("ok") else x.get("error")))(L(f)))
for b in ("webgpu", "webgl-twin"):
    sec("t5_" + b, lambda b=b: (lambda x: x and ({"wall_ms": round(x["wall_ms"]), "ms_per_frame": round((x["wall_ms"] - x["stages"]["page_load_ms"]) / 60, 1)} if x.get("ok") else x.get("error")))(L("bench-t5-%s.json" % b)))
sec("t5_psnr_webgpu_vs_webgl", lambda: L("bench-t5-psnr.json"))
for n in ("eevee-final", "eevee-proxy", "cycles-final", "cycles-proxy", "cycles-2threads"):
    def bl(n=n):
        x = L("bench-blender-%s.json" % n)
        if not x: return None
        if not x.get("ok"): return x.get("error")
        r = x["renders"][0]["stats"]
        return {"load_ms": r["load_ms"], "frame_ms": [round(v) for v in r["frame_ms"]], "wall_ms": round(r["wall_ms"]), "peak_rss_mb": round(r["peak_rss_mb"])}
    sec("blender_" + n, bl)
sec("glb_proxy", lambda: L("bench-glb-proxy.json"))
print(json.dumps(s, indent=1))
PY
cat "$EVID/bench-summary.json"
