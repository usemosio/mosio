#!/usr/bin/env bash
# Acceptance for `mosio media sfx` against the real pack, run in a sandbox (scripts/e2b.sh run -- scripts/sfx-acceptance.sh).
#
# Downloads the pinned pack (sha256-verified), lists it, adds sounds to a short project and renders it with Chromium
# absent from the picture path (a background colour only): the render must carry the sounds as an audio stream.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO"
M="$REPO/target/release/mosio"
LOCK="$REPO/toolchain.lock.json"
W="${W:-/work/sfx}"
OUT="${OUT:-$W/out}"
REAL_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
rm -rf "$W/home" "$W/proj"; mkdir -p "$OUT" "$W/proj" "$W/home"
# a fresh home for the sfx pack (it must start empty), sharing the installed browsers
for d in "$REAL_HOME"/*; do [ "$(basename "$d")" = sfx ] || ln -s "$d" "$W/home/"; done
export MOSIO_HOME="$W/home"
fails=0
check() { if "$@"; then echo "PASS: $DESC"; else echo "FAIL: $DESC"; fails=$((fails + 1)); fi; }
mosio() { "$M" --lock "$LOCK" "$@"; }
js() { python3 -I -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
[ -x "$M" ] || cargo build --release --locked -p mosio

mosio media sfx list --json > "$OUT/list-before.json"
DESC="list works before fetch (embedded catalogue)"; check python3 -I -c "
import json; d=json.load(open('$OUT/list-before.json')); assert d['installed'] is False and d['count']>=80"
mosio media sfx fetch > "$OUT/fetch.json"
DESC="fetch installs and verifies the real pack"; check python3 -I -c "
import json; d=json.load(open('$OUT/fetch.json')); assert d['fetched'] and d['files']>=150, d"
mosio media sfx fetch | js "'second fetch downloaded:', d['fetched']"
mosio doctor > "$OUT/doctor.json" || true
DESC="doctor verifies the pack"; check python3 -I -c "
import json; d=json.load(open('$OUT/doctor.json')); c={x['name']:x['status'] for x in d['checks']}; assert c['sfx.pack_sha256']=='ok', c"
du -sh "$MOSIO_HOME/sfx"/*

mosio init "$W/proj" >/dev/null
python3 -I - "$W/proj" <<'PY'
import json,sys
p=sys.argv[1]+"/mosio.json"; d=json.load(open(p))
d.update(scenes=[],width=320,height=180,fps=30,background="#102030",tracks=[{"id":"fx","kind":"audio","clips":[]}])
json.dump(d,open(p,"w"))
PY
mosio media sfx add click-soft --to "$W/proj" > "$OUT/add1.json"
mosio media sfx add door-close --take 2 --to "$W/proj" > "$OUT/add2.json"
mosio media sfx add whoosh-big-gust --to "$W/proj" > "$OUT/add3.json"
python3 -I - "$W/proj" "$OUT" <<'PY'
import json,sys
p,o=sys.argv[1],sys.argv[2]
d=json.load(open(p+"/mosio.json")); clips=[]; t=0
for i in (1,2,3):
    a=json.load(open(f"{o}/add{i}.json")); clips.append({"id":f"s{i}","src":a["asset"],"start":t,"frames":a["clip"]["frames"]}); t+=30
    d["assets"]=sorted(set(d.get("assets",[]))|{a["asset"]})
d["tracks"][0]["clips"]=clips; d["scenes"]=[]
json.dump(d,open(p+"/mosio.json","w"))
PY
for f in "$W"/proj/assets/media/*.flac; do mosio media probe "$f" | js "d['media']['kind'], d['media']['audio']['sample_rate']"; done
mosio render "$W/proj" -o "$OUT/sfx-short.mp4" > "$OUT/render.json"
mosio media probe "$OUT/sfx-short.mp4" > "$OUT/render-probe.json"
DESC="the render has video and an audio stream"; check python3 -I -c "
import json; m=json.load(open('$OUT/render-probe.json'))['media']; assert m['video'] and m['audio'], m"
mosio media mix "$W/proj" -o "$OUT/mix.wav" | js "d['mix']"
echo "failures: $fails"; exit $((fails > 0))
