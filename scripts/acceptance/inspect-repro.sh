#!/usr/bin/env bash
# Repeat `mosio inspect fixtures/inspect-defects` to catch intermittent findings (CI flake hunting), as root.
#   scripts/acceptance/inspect-repro.sh [runs] [parallel]
# Runs `parallel` inspections at once under extra CPU load, `runs` rounds. Every finding on a known-clean "/ok" id, and
# every console error with its scene, is collected in out/inspect-repro/summary.json.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
RUNS=${1:-12}; PAR=${2:-3}
OUT="$REPO/out/inspect-repro"; rm -rf "$OUT"; mkdir -p "$OUT"; chmod 777 "$OUT"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
cargo build --release --locked -q 2>&1 | tail -1
scripts/gen-assets.sh 2>&1 | tail -1   # fixture fonts and images (CI runs it before the acceptance stages)
chmod -R o+rX "$REPO"
id mosio >/dev/null 2>&1 || useradd -m mosio
# forced probe: the entropy scene's random box pinned onto its clean line (does an overlap produce a clean-line finding?)
F="$OUT/forced"; cp -r fixtures/inspect-defects "$F"
sed -i -E 's/d\.style\.left = [^;]+;/d.style.left = "120px";/; s/d\.style\.top = [^;]+;/d.style.top = "30px";/' "$F/scenes/10-entropy.html"
chmod -R a+rwX "$F"
scripts/as-user.sh "mosio inspect $F --scene entropy --timeout-ms 5000 -o /tmp/ir-forced > $OUT/forced.json 2>/dev/null"
# background CPU load (half the cores) to widen load races, like a busy CI runner
for _ in $(seq $(( $(nproc) / 2 ))); do (while :; do :; done) & done
LOAD=$(jobs -p)
for r in $(seq "$RUNS"); do
  for k in $(seq "$PAR"); do
    scripts/as-user.sh "mosio inspect $REPO/fixtures/inspect-defects --timeout-ms 5000 -o /tmp/ir-$r-$k > $OUT/r$r-$k.json 2>/dev/null" &
  done
  wait $(jobs -p | grep -v -x -F "$LOAD")
done
kill $LOAD 2>/dev/null
python3 - "$OUT" <<'PY' | tee "$OUT/summary.json"
import glob, json, sys
o = sys.argv[1]; runs = 0; clean = []; console = {}; missed_console = 0; errs = []
for f in sorted(glob.glob(f"{o}/r[0-9]*.json")):
    try: d = json.load(open(f))
    except Exception as e: errs.append(f"{f}: {e}"); continue
    runs += 1
    fs = d.get("findings", [])
    clean += [{"run": f.split("/")[-1], **{k: x.get(k) for k in ("code", "scene", "id", "frame", "detail")}} for x in fs if str(x.get("id") or "").endswith("/ok")]
    cs = [x for x in fs if x.get("code") == "W_CONSOLE_ERROR"]
    if not any(x.get("scene") == "console" for x in cs): missed_console += 1
    for x in cs: console.setdefault(f'{x.get("scene")}: {str(x.get("detail"))[:160]}', 0); console[f'{x.get("scene")}: {str(x.get("detail"))[:160]}'] += 1
try: forced = [{k: x.get(k) for k in ("code", "scene", "id")} for x in json.load(open(f"{o}/forced.json")).get("findings", []) if x.get("scene") == "entropy"]
except Exception as e: forced = str(e)
print(json.dumps({"forced_overlap_findings": forced, "runs": runs, "clean_line_findings": clean, "console_errors_by_scene": console, "runs_missing_the_console_scene_error": missed_console, "unreadable": errs}, indent=1))
PY
