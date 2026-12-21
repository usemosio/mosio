#!/usr/bin/env bash
# Mosio side: fresh project per item, plain `registry add ID` (the item's own demo background and values), full render + lossless frames at the 5 marks.
# Usage: mosio-side.sh SAMPLE_DIR OUT_DIR   (run as the unprivileged user; MOSIO_HOME, PATH set by caller)
set -uo pipefail
S="$1"; O="$2"; mkdir -p "$O"
python3 -I - "$S/sample.json" > "$O/ids.txt" <<'PY'
import json,sys
print("\n".join(i["id"] for i in json.load(open(sys.argv[1]))["items"]))
PY
while read -r id; do
  P="$O/proj/$id"; L="$O/$id.log"
  read -r W H DU VARS MARKS < <(python3 -I - "$S/sample.json" "$id" <<'PY'
import json,sys
it=[i for i in json.load(open(sys.argv[1]))["items"] if i["id"]==sys.argv[2]][0]
fr=max(1,round(it["du"]*30)); marks=sorted({min(fr-1,round(x*fr)) for x in (.1,.3,.5,.7,.9)})
v=[]
for k,x in it["vars"].items():
    if isinstance(x,(str,int,float)) and not isinstance(x,bool): v.append(f"{k}={x}")
print(it["W"],it["H"],it["du"],"|".join(v).replace(" ","\\x20") or "-",",".join(map(str,marks)))
PY
)
  mosio init "$P" --width "$W" --height "$H" --seconds 1 > "$L" 2>&1
  ARGS=(); if [ "$VARS" != "-" ]; then IFS='|' read -ra VV <<< "$VARS"; for v in "${VV[@]}"; do ARGS+=(--var "$(printf '%b' "$v")"); done; fi
  s=$(date +%s.%N)
  mosio registry add "$id" --to "$P" > "$O/$id.add.json" 2>>"$L" || echo "ADD FAILED" >> "$L"
  python3 -I - "$P" <<'PY'
import json,os,sys
p=sys.argv[1]; m=json.load(open(p+"/mosio.json")); m["scenes"]=[s for s in m["scenes"] if s["id"]!="main"]
json.dump(m,open(p+"/mosio.json","w"),indent=2)
try: os.remove(p+"/scenes/main.html")
except OSError: pass
PY
  mosio check "$P" > "$O/$id.check.json" 2>>"$L"
  mosio frames "$P" --frames "$MARKS" --png-dir "$O/$id.png" -o "$O/$id.frames.json" >> "$L" 2>&1 || echo "FRAMES FAILED" >> "$L"
  mosio render "$P" -o "$O/$id.mp4" --no-cache >> "$L" 2>&1 || echo "RENDER FAILED" >> "$L"
  echo "$id add+render $(echo "$(date +%s.%N) - $s" | bc)s marks=$MARKS"
done < "$O/ids.txt"
