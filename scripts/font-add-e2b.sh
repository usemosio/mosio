#!/usr/bin/env bash
# End to end for `mosio registry add @mosio/<font>`, for a disposable sandbox:
#   scripts/e2b.sh run --timeout 40m --pull out/font-add -- scripts/font-add-e2b.sh
# Builds a font registry from the real woff2 files of the pack (registry-font-items.py), adds Caveat to a fresh project,
# uses it in a scene, then `mosio check`, `mosio inspect` (E_FONT_FALLBACK must be absent) and `mosio stills`. A scene that
# asks for a family that was not added is the control: inspect must report E_FONT_FALLBACK for it.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
OUT="$REPO/out/font-add"; rm -rf "$OUT"; mkdir -p "$OUT"
cargo build --release --locked 2>&1 | tail -2
chmod -R o+rX "$REPO"
id mosio >/dev/null 2>&1 || useradd -m mosio
export MOSIO_HOME=/home/mosio/mosio-home; mkdir -p "$MOSIO_HOME"; chown mosio "$MOSIO_HOME"
for d in /opt/mosio/*; do [ -e "$MOSIO_HOME/$(basename $d)" ] || ln -s "$d" "$MOSIO_HOME/$(basename $d)"; done
W=/home/mosio/font-add; rm -rf "$W"; mkdir -p "$W"; chown mosio "$W"
u() { scripts/as-user.sh "$1"; }
FAIL=0; ok() { echo "PASS $1" | tee -a "$OUT/summary.txt"; }; bad() { echo "FAIL $1" | tee -a "$OUT/summary.txt"; FAIL=1; }
u "mosio registry fetch" > "$OUT/fetch.json" 2>&1 || { bad fetch; cat "$OUT/fetch.json"; exit 1; }
PACK=$(dirname "$(find "$MOSIO_HOME" -name catalogue.json | head -1)")
mkdir -p "$W/reg"; echo '{"name":"mosio","items":[]}' > "$W/reg/registry.json"
python3 scripts/registry-font-items.py --pack "$PACK" --registry "$W/reg" > "$OUT/items.log" 2>&1 || { bad items; exit 1; }
chown -R mosio "$W"
M="env MOSIO_REGISTRY_URL=file://$W/reg/ mosio"
u "$M init $W/p --width 1280 --height 720" > "$OUT/init.json" 2>&1 || bad init
u "$M registry add @mosio/font-caveat --to $W/p" > "$OUT/add.json" 2>&1 && ok add || bad add
cat > "$W/p/scenes/main.html" <<'HTML'
<!doctype html><html><head><meta charset="utf-8"><link rel="stylesheet" href="/shared/fonts.css">
<style>*{margin:0}html,body{width:1280px;height:720px;overflow:hidden;background:#fffbe8}
.t{position:absolute;left:80px;top:200px;font:700 140px "Caveat";color:#222}
.c{position:absolute;left:80px;top:460px;font:400 80px "Not A Real Family",sans-serif;color:#a00}</style></head>
<body><div class="t" data-mosio-id="main/title">Handwritten note</div>
<div class="c" data-mosio-id="main/control">Control text</div></body></html>
HTML
chown mosio "$W/p/scenes/main.html"
u "$M check $W/p" > "$OUT/check.json" 2>&1 && ok check || bad check
u "$M inspect $W/p --scene main" > "$OUT/inspect.json" 2>&1
python3 - "$OUT/inspect.json" > "$OUT/inspect-verdict.txt" <<'PY' && ok "font renders (no fallback for Caveat; control is flagged)" || bad "font verdict"
import json, re, sys
t = open(sys.argv[1]).read()
d = json.loads(t[t.index("{"):])
fb = [x for x in json.dumps(d).split("E_FONT_FALLBACK")[1:]]
hits = []
def walk(o):
    if isinstance(o, dict):
        if o.get("code") == "E_FONT_FALLBACK": hits.append(o)
        for v in o.values(): walk(v)
    elif isinstance(o, list):
        for v in o: walk(v)
walk(d)
print(json.dumps(hits, indent=1))
req = [h.get("detail", "") for h in hits]
assert any("Not A Real Family" in r for r in req), "the control must be flagged"
assert not any('"Caveat"' in r for r in req), "Caveat fell back"
PY
u "$M stills $W/p --at 0 --out $W/stills" > "$OUT/stills.json" 2>&1 && ok stills || bad stills
cp -r "$W/stills" "$OUT/" 2>/dev/null; cp "$W/p/shared/fonts.css" "$W/p/mosio.json" "$OUT/" 2>/dev/null
exit $FAIL
