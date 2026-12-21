#!/usr/bin/env bash
# Add a stratified random sample of registry items to fresh projects and run check, inspect and a render on each.
#   scripts/registry-measure.sh [N=40] [SEED=1]      (build mosio first; runs where the toolchain is installed)
# Writes $OUT/registry-measure.json (default out/registry-measure): per item the stage that failed and why.
# Category-balanced: items are drawn round-robin across categories, random within one, so icons do not dominate.
set -uo pipefail
N="${1:-40}"; SEED="${2:-1}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${OUT:-$REPO/out/registry-measure}"; W="$OUT/work"; rm -rf "$OUT"; mkdir -p "$W"
M="${MOSIO:-$REPO/target/release/mosio}"
"$M" registry fetch > "$OUT/fetch.json" || { cat "$OUT/fetch.json"; exit 1; }
HOME_DIR="${MOSIO_HOME:-$REPO/.mosio-home}"
CAT=$(ls -d "$HOME_DIR"/registry/*/catalogue.json | head -1)
python3 - "$CAT" "$N" "$SEED" > "$OUT/sample.txt" <<'PY'
import json, random, sys, collections
cat = json.load(open(sys.argv[1])); n = int(sys.argv[2]); rnd = random.Random(int(sys.argv[3]))
by = collections.defaultdict(list)
for i in cat["items"]: by[i["category"]].append(i["id"])
for v in by.values(): rnd.shuffle(v)
cats = sorted(by); rnd.shuffle(cats); out = []
while len(out) < n and any(by.values()):
    for c in cats:
        if by[c] and len(out) < n: out.append(by[c].pop())
print("\n".join(out))
PY
echo "[]" > "$OUT/rows.json"
while read -r id; do
  P="$W/$id"; log="$OUT/$id.log"; stage=init
  row() { python3 - "$OUT/rows.json" "$id" "$1" "$2" "$3" <<'PY'
import json, sys
f, id, ok, stage, detail = sys.argv[1:6]
rows = json.load(open(f)); rows.append({"id": id, "ok": ok == "1", "stage": stage, "detail": detail[:600]}); json.dump(rows, open(f, "w"))
PY
  }
  "$M" init "$P" --width 1080 --height 1920 --seconds 1 > "$log" 2>&1 || { row 0 init "$(tail -c 300 "$log")"; continue; }
  stage=add
  "$M" registry add "$id" --to "$P" >> "$log" 2>&1 || { row 0 add "$(tail -c 400 "$log" | tr '\n' ' ')"; continue; }
  # leave only the item: drop the starter scene
  python3 - "$P" <<'PY'
import json, os, sys
p = sys.argv[1]; m = json.load(open(p + "/mosio.json")); m["scenes"] = [s for s in m["scenes"] if s["id"] != "main"]
json.dump(m, open(p + "/mosio.json", "w"), indent=2); os.remove(p + "/scenes/main.html")
PY
  stage=check
  "$M" check "$P" > "$OUT/$id.check.json" 2>&1 || { row 0 check "$(python3 - "$OUT/$id.check.json" <<'PY'
import json, sys
try:
    d = json.load(open(sys.argv[1])); print(json.dumps([i.get("code") + ": " + i.get("message", "")[:120] for i in d.get("errors", d.get("issues", []))][:4]))
except Exception as e: print(open(sys.argv[1]).read()[-300:])
PY
)"; continue; }
  stage=inspect
  "$M" inspect "$P" --no-crops > "$OUT/$id.inspect.json" 2>> "$log"; irc=$?
  codes=$(python3 - "$OUT/$id.inspect.json" <<'PY'
import json, sys
try:
    d = json.load(open(sys.argv[1])); f = d.get("findings", [])
    print(json.dumps(sorted({x.get("code") for x in f if x.get("severity", "error") == "error" or str(x.get("code", "")).startswith("E_")})))
except Exception as e: print('["unparsed"]')
PY
)
  if [ "$irc" != 0 ] || [ "$codes" != "[]" ]; then row 0 inspect "rc=$irc $codes"; continue; fi
  stage=render
  "$M" render "$P" -o "$OUT/$id.mp4" --no-cache >> "$log" 2>&1 || { row 0 render "$(tail -c 400 "$log" | tr '\n' ' ')"; continue; }
  row 1 ok ""
done < "$OUT/sample.txt"
python3 - "$OUT/rows.json" "$OUT/registry-measure.json" <<'PY'
import json, sys, collections
rows = json.load(open(sys.argv[1])); ok = sum(r["ok"] for r in rows)
by = collections.Counter((r["stage"], r["detail"][:90]) for r in rows if not r["ok"])
res = {"sampled": len(rows), "ok": ok, "rate": round(ok / max(1, len(rows)), 3), "failures": [{"stage": s, "detail": d, "n": n} for (s, d), n in by.most_common()], "rows": rows}
json.dump(res, open(sys.argv[2], "w"), indent=1); print(json.dumps({k: res[k] for k in ("sampled", "ok", "rate", "failures")}, indent=1))
PY
