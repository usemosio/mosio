#!/usr/bin/env bash
# Output-contract acceptance for SDK consumers. Run as root in the sandbox.
#   contracts-1: `render --progress jsonl` streams valid JSON lines: revision first (before plan), progress
#               monotonic and reaching frames_to_render, segment start/done pairs, finalize stages, `done` last
#   contracts-2: a cancelled render ends its progress stream with `cancelled` (code E_CANCELLED)
#   contracts-3: preview boxes carry rect as {x, y, width, height} with real geometry
#   contracts-4: text and style values starting with "-" are accepted (and `--`)
#   contracts-5: rollback leaves an acyclic parent graph in the log and records event/head_before
#   contracts-6: an output preset with scale 2 renders and encodes at 2x the project size
#   contracts-7 the stream ends with `failed` when the render fails before rendering (stale --base-rev)
#   contracts-8 a closed stderr never breaks a render with --progress (no E_PANIC)
#   contracts-9 a crash retry keeps progress monotonic and <= frames_to_render, and announces the retry
#   contracts-10 changing `extensions` keeps every cache key and the frames; an unknown top-level field is reported
#               (W_UNKNOWN_FIELD), and an unchanged tree never reports W_TREE_CHANGED_DURING_RENDER
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-contracts; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W && cp -r $F/w1-kinetic $W/w1 && cp -r $F/w3-promo $W/w3"

# C1
u "cd $W && mosio render w1 --progress jsonl -o out/w1.mp4 > c1.json 2> c1.jsonl"
python3 - "$W/c1.jsonl" > $W/c1.check.json <<'PY'
import json, sys
ev = [json.loads(l) for l in open(sys.argv[1]) if l.strip().startswith("{")]
kinds = [e["event"] for e in ev]
prog = [e["frames_done"] for e in ev if e["event"] == "progress"]
plan = next((e for e in ev if e["event"] == "plan"), {})
starts = {e["segment"] for e in ev if e["event"] == "segment" and e["state"] == "start"}
dones = {e["segment"] for e in ev if e["event"] == "segment" and e["state"] == "done"}
ok = (kinds[:2] == ["revision", "plan"] and ev[0].get("revision") and kinds[-1] == "done"
      and prog == sorted(prog) and prog and prog[-1] == plan.get("frames_to_render") and starts == dones and starts
      and [e["stage"] for e in ev if e["event"] == "finalize"] == ["audio", "mux", "publish"]
      and all("t_ms" in e for e in ev) and [e["t_ms"] for e in ev] == sorted(e["t_ms"] for e in ev))
print(json.dumps({"ok": bool(ok), "events": len(ev), "kinds": sorted(set(kinds)), "first": kinds[:2], "last": kinds[-1],
                  "progress_events": len(prog), "frames_to_render": plan.get("frames_to_render")}))
PY
jq -e .ok $W/c1.check.json >/dev/null && jq -e .ok $W/c1.json >/dev/null && R[contracts-1]=PASS || R[contracts-1]=FAIL
echo "  C1: $(cat $W/c1.check.json)"

# C2
u "cd $W && MOSIO_FAULT=cancel@frame:60 mosio render w1 --no-cache --progress jsonl -o out/w1c.mp4 > c2.json 2> c2.jsonl"
last=$(grep '^{' $W/c2.jsonl | tail -1)
echo "$last" | jq -e '.event == "cancelled" and .code == "E_CANCELLED"' >/dev/null && R[contracts-2]=PASS || R[contracts-2]=FAIL
echo "  C2: last event $last"

# C3
u "cd $W && mosio preview w3 --scene hook --frames 120 -o pv > c3.json"
jq -e '[.stills[0].boxes[] | .rect | (.x|type) == "number" and (.width|type) == "number" and (.height|type) == "number"] | all' $W/c3.json >/dev/null \
  && jq -e '.stills[0].boxes[] | select(.id == "hook/title") | .rect.width > 0 and .rect.height > 0' $W/c3.json >/dev/null \
  && R[contracts-3]=PASS || R[contracts-3]=FAIL
echo "  C3: hook/title $(jq -c '.stills[0].boxes[] | select(.id == "hook/title")' $W/c3.json)"

# C4
u "cd $W && mosio edit w3 text hook/title '-20% today' > c4a.json 2>&1; mosio edit w3 style hook/title top -10px > c4b.json 2>&1;
   mosio edit w3 text hook/kicker -- '--literal' > c4c.json 2>&1"
if jq -s -e 'all(.[]; .ok == true)' $W/c4a.json $W/c4b.json $W/c4c.json >/dev/null && grep -q -- '-20% today' $W/w3/scenes/01-hook.html \
   && grep -q -- 'top: -10px' $W/w3/scenes/01-hook.html && grep -q -- '>--literal<' $W/w3/scenes/01-hook.html; then R[contracts-4]=PASS; else R[contracts-4]=FAIL; fi
echo "  C4: text=$(jq -r .ok $W/c4a.json) style=$(jq -r .ok $W/c4b.json) dashdash=$(jq -r .ok $W/c4c.json)"

# C5
u "cd $W && mosio commit w3 -m a > c5a.json && mosio edit w3 text hook/title B > /dev/null && mosio commit w3 -m b > /dev/null && mosio rollback w3 \$(jq -r .revision c5a.json) > /dev/null && mosio log w3 > c5.json"
python3 - "$W/c5.json" > $W/c5.check.json <<'PY'
import json, sys
log = json.load(open(sys.argv[1]))["revisions"]
parent = {e["id"]: e.get("parent") for e in log}
acyclic = True
for s in parent:
    seen, c = set(), s
    while c:
        if c in seen: acyclic = False; break
        seen.add(c); c = parent.get(c)
last = log[-1]
print(json.dumps({"ok": acyclic and last.get("event") == "rollback" and bool(last.get("head_before")), "acyclic": acyclic, "last": last}))
PY
jq -e .ok $W/c5.check.json >/dev/null && R[contracts-5]=PASS || R[contracts-5]=FAIL
echo "  C5: $(jq -c '{acyclic, event: .last.event, head_before: .last.head_before}' $W/c5.check.json)"

# C7: early failure ends the stream
u "cd $W && mosio render w1 --base-rev 0000000000000000 --progress jsonl -o out/c7.mp4 > c7.json 2> c7.jsonl"
last=$(grep '^{' $W/c7.jsonl | tail -1)
echo "$last" | jq -e '.event == "failed" and .code == "E_REVISION_CONFLICT"' >/dev/null && R[contracts-7]=PASS || R[contracts-7]=FAIL
echo "  C7: last event $last"

# C8: closed stderr
u "cd $W && mosio render w1 --no-cache --progress jsonl -o out/c8.mp4 > c8.json 2>&-"
jq -e .ok $W/c8.json >/dev/null && R[contracts-8]=PASS || R[contracts-8]=FAIL
echo "  C8: render with stderr closed -> $(jq -c '{ok,code}' $W/c8.json)"

# C9: crash retry
u "cd $W && MOSIO_FAULT=crash@frame:40 mosio render w1 --no-cache --progress jsonl -o out/c9.mp4 > c9.json 2> c9.jsonl"
python3 - "$W/c9.jsonl" > $W/c9.check.json <<'PY'
import json, sys
ev = [json.loads(l) for l in open(sys.argv[1]) if l.strip().startswith("{")]
prog = [e["frames_done"] for e in ev if e["event"] == "progress"]
total = next((e["frames_to_render"] for e in ev if e["event"] == "plan"), None)
retry = any(e["event"] == "segment" and e.get("state") == "retry" for e in ev)
ok = bool(prog) and prog == sorted(prog) and max(prog) <= total and prog[-1] == total and retry and ev[-1]["event"] == "done"
print(json.dumps({"ok": ok, "progress": len(prog), "max": max(prog or [0]), "frames_to_render": total, "retry_event": retry, "last": ev[-1]["event"] if ev else None}))
PY
jq -e .ok $W/c9.check.json >/dev/null && R[contracts-9]=PASS || R[contracts-9]=FAIL
echo "  C9: $(cat $W/c9.check.json)"

# C6: preset scale
u "rm -rf $W/bars && cp -r $F/w7-colorbars $W/bars && python3 -c \"
import json; p='$W/bars/mosio.json'; m=json.load(open(p)); o=dict(m.get('output',{}).get('default',{})); o['scale']=2
m.setdefault('output',{})['x2']=o; json.dump(m,open(p,'w'),indent=2)\""
u "cd $W && mosio render bars --no-cache --preset x2 -o out/bars-x2.mp4 > c6.json 2>&1"
dims=$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0 $W/out/bars-x2.mp4 2>/dev/null)
want="$(( $(jq .width $F/w7-colorbars/mosio.json) * 2 )),$(( $(jq .height $F/w7-colorbars/mosio.json) * 2 ))"
jq -e .ok $W/c6.json >/dev/null && [ "$dims" = "$want" ] && R[contracts-6]=PASS || R[contracts-6]=FAIL
echo "  C6: preset scale 2 -> $dims (want $want) $(jq -c '{ok,code}' $W/c6.json)"

# C10: extensions never change keys or output; an unknown top-level field is reported, not silent
u "rm -rf $W/ext && cp -r $F/w7-colorbars $W/ext && cd $W && mosio migrate ext > /dev/null && mosio render ext -o out/ext-a.mp4 > c10a.json 2>&1"
u "cd $W && python3 -c \"
import json; p='ext/mosio.json'; m=json.load(open(p)); m['extensions']={'studio.layout': {'zoom': 1.5, 'panels': ['timeline']}}
json.dump(m, open(p, 'w'), indent=2)\" && mosio render ext -o out/ext-b.mp4 > c10b.json 2>&1 && mosio oracle compare out/ext-a.frames.json out/ext-b.frames.json > c10.cmp.json"
u "cd $W && python3 -c \"
import json; p='ext/mosio.json'; m=json.load(open(p)); m['future_grade']={'look': 'warm'}
json.dump(m, open(p, 'w'), indent=2)\" && mosio render ext -o out/ext-c.mp4 > c10c.json 2>&1"
keys_a=$(jq -c '[.segments[].key]' $W/c10a.json); keys_b=$(jq -c '[.segments[].key]' $W/c10b.json)
if jq -e '.ok' $W/c10a.json >/dev/null && [ "$keys_a" = "$keys_b" ] && [ "$(jq -r .segments_rendered $W/c10b.json)" = 0 ] && jq -e .equal $W/c10.cmp.json >/dev/null \
   && jq -e '[.warnings[]?.code] | index("W_UNKNOWN_FIELD") != null' $W/c10c.json >/dev/null && ! jq -e '[.warnings[]?.code] | index("W_TREE_CHANGED_DURING_RENDER")' $W/c10b.json >/dev/null; then R[contracts-10]=PASS; else R[contracts-10]=FAIL; fi
echo "  C10: keys equal=$([ "$keys_a" = "$keys_b" ] && echo yes || echo NO) rendered_after_extension=$(jq -r .segments_rendered $W/c10b.json) frames_equal=$(jq -r .equal $W/c10.cmp.json) unknown_field_warned=$(jq -c '[.warnings[]?.code]' $W/c10c.json)"

for k in contracts-1 contracts-2 contracts-3 contracts-4 contracts-5 contracts-6 contracts-7 contracts-8 contracts-9 contracts-10; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg C1 "${R[contracts-1]}" --arg C2 "${R[contracts-2]}" --arg C3 "${R[contracts-3]}" \
  --arg C4 "${R[contracts-4]}" --arg C5 "${R[contracts-5]}" --arg C6 "${R[contracts-6]}" --arg C7 "${R[contracts-7]}" --arg C8 "${R[contracts-8]}" \
  --arg C9 "${R[contracts-9]}" --arg C10 "${R[contracts-10]}" > /tmp/acc-contracts.json
cp /tmp/acc-contracts.json $W/summary.json
! grep -q FAIL $W/summary.json
