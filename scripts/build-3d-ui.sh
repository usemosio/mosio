#!/usr/bin/env bash
# Build the 3D engineering playground + component showcase with REAL Mosio output (run as root in the sandbox):
#   1. data/: mosio inspect3d (t4-html), exact frames, caps, assets3d, Blender render snapshot + artifact progress
#   2. live/: the t4 scene + the pinned three files + mosio-three, for live (interactive) preview in a plain browser
#   3. npm install (pinned versions) + typecheck + vite build, then screenshots with chrome-headless-shell
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
APP="$REPO/apps/3d-playground"
OUT="${OUT:-/work/ui3d}"
EVID="${EVID:-/work/evidence3d}"
F="$REPO/fixtures/3d"
U() { "$REPO/scripts/as-user.sh" "$*"; }
rm -rf "$OUT"; mkdir -p "$OUT/data/frames" "$OUT/data/blender"; chmod -R 777 "$OUT"

FR="0,30,60,90,120,149"
U "mosio inspect3d $F/t4-html --frames $FR" > "$OUT/data/inspect3d.json"
U "mosio frames $F/t4-html --frames $FR --png-dir $OUT/data/frames" > /dev/null
[ -f "$EVID/caps.json" ] && cp "$EVID/caps.json" "$OUT/data/caps.json" || U "mosio caps" > "$OUT/data/caps.json"
U "mosio assets3d $F/t1-turntable" > "$OUT/data/assets3d.json"
U "mosio inspect3d $F/b1-blender --render eevee --frames 0,30,59" > "$OUT/data/render-snapshot.json" || true
python3 - "$F" "$OUT" <<'PY'
import json, os, shutil, subprocess, sys, datetime
F, OUT = sys.argv[1:3]
idx = {"scene": "t4-html/labels", "fps": 30, "frames": 150, "size": [1280, 720], "generated": datetime.date.today().isoformat(),
       "exactFrames": [], "blenderFrames": [], "live": "live/labels.html?fps=30&autoplay=0", "progress": []}
for f in sorted(os.listdir(os.path.join(OUT, "data/frames"))):
    idx["exactFrames"].append({"frame": int(f.split("-")[-1].split(".")[0]), "src": "data/frames/" + f})
base = os.path.join(F, "b1-blender/.mosio/renders")
for rid in ("eevee", "cycles", "reveal"):
    d = os.path.join(base, rid)
    if not os.path.isdir(d): continue
    for key in sorted(os.listdir(d)):
        m = os.path.join(d, key, "artifact.json")
        if not os.path.isfile(m): continue
        man = json.load(open(m))
        fr = man["output"]["files"] + man["extensions"]["mosio3d"]["frames_out_of_order"]
        recs = {}
        for line in open(os.path.join(d, key, "frames.jsonl")):
            r = json.loads(line); recs[r["index"]] = r.get("render_ms")
        cfg = man["producer"]["config"]
        idx["progress"].append({"id": rid, "engine": cfg["engine"], "quality": man["quality"], "total": man["frames"]["count"],
            "done": [x["index"] for x in fr], "reused": [], "frameMs": [recs[x["index"]] for x in fr if recs.get(x["index"])],
            "status": "complete" if man["status"]["state"] == "complete" else "rendering", "sandbox": cfg["sandbox"], "active": None})
        if rid == "eevee" and man["quality"] == "final":
            for x in fr[::6]:
                dst = "data/blender/%s-%06d.png" % (rid, x["index"])
                shutil.copy(os.path.join(d, key, x["path"]), os.path.join(OUT, dst))
                idx["blenderFrames"].append({"render": rid, "frame": x["index"], "src": dst})
json.dump(idx, open(os.path.join(OUT, "data/index.json"), "w"), indent=1)
print("index:", len(idx["exactFrames"]), "exact,", len(idx["blenderFrames"]), "blender,", len(idx["progress"]), "renders")
PY

# live preview bundle: same absolute paths as under Mosio's asset origin
L="$REPO/.mosio-home/lib/three@0.187.0"
mkdir -p "$OUT/live" "$OUT/assets/fonts" "$OUT/_lib/mosio-three@0.1.0" "$OUT/_lib/three@0.187.0/build"
cp "$F/t4-html/scenes/labels.html" "$OUT/live/labels.html"
cp "$F/t4-html/assets/speaker.glb" "$OUT/assets/"; cp "$F/t4-html/assets/fonts/"*.otf "$OUT/assets/fonts/"
cp "$REPO/crates/mosio/src/adapters/mosio-three.js" "$OUT/_lib/mosio-three@0.1.0/"
cp "$L/build/three.module.js" "$L/build/three.core.js" "$OUT/_lib/three@0.187.0/build/"
for f in loaders/GLTFLoader.js utils/BufferGeometryUtils.js libs/meshopt_decoder.module.js environments/RoomEnvironment.js; do
  mkdir -p "$OUT/_lib/three@0.187.0/examples/jsm/$(dirname $f)"; cp "$L/examples/jsm/$f" "$OUT/_lib/three@0.187.0/examples/jsm/$f"
done

# app build (Node from Debian; versions pinned in package.json)
# workspace install from the root lock
cd "$REPO"
npm ci --no-audit --no-fund --loglevel=error >/dev/null
npx tsc -p apps/3d-playground --noEmit && echo "[build-3d-ui] typecheck OK"
(cd "$APP" && npx vite build --outDir "$OUT/dist" --emptyOutDir >/dev/null) && echo "[build-3d-ui] vite build OK"
cp -r "$OUT/data" "$OUT/live" "$OUT/assets" "$OUT/_lib" "$OUT/dist/"
chmod -R a+rX "$OUT"

# screenshots (unprivileged, sandbox on)
CH=$(ls "$REPO"/.mosio-home/browsers/chrome-headless-shell-*/chrome-headless-shell-linux64/chrome-headless-shell | head -1)
( cd "$OUT/dist" && python3 -m http.server 8731 --bind 127.0.0.1 >/dev/null 2>&1 & echo $! > /tmp/ui3d-http.pid )
sleep 1
for page in index showcase; do
  h=1000; [ $page = showcase ] && h=3400
  runuser -u mosio -- "$CH" --headless --hide-scrollbars --window-size=1440,$h --virtual-time-budget=15000 --use-angle=swiftshader --enable-unsafe-swiftshader \
    --screenshot="$OUT/$page.png" "http://127.0.0.1:8731/$page.html" >/dev/null 2>&1 || true
done
kill "$(cat /tmp/ui3d-http.pid)" 2>/dev/null || true
ls -la "$OUT"/*.png
