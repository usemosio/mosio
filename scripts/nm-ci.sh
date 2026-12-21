#!/usr/bin/env bash
# Native media gates for a disposable sandbox (E2B template mosio-engine-ci). Run as root from the repo root.
#
#   scripts/nm-ci.sh acc                 # NM acceptance (NM_ONLY="NM-A3 …" selects criteria, see nm-acceptance.sh)
#   scripts/nm-ci.sh ts                  # gate 4: npm ci, tsc, vitest, app builds, media Playwright suite
#   scripts/nm-ci.sh edit-timing         # media edit wall time on a project with a multi-GB tracked file
#   scripts/nm-ci.sh fixtures acc ts     # stages run in order; every stage runs even if an earlier one failed
#
# Stages: fixtures (gen-assets + gen-media-fixtures, both verified against their locks), acc, ts, edit-timing, fontiso, golden.
# Evidence: out/nm-ci/{stages.tsv,env.txt,<stage>.log,…}; nm-acceptance's own evidence stays in out/nm-acc/.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
OUT="$REPO/out/nm-ci"; mkdir -p "$OUT"
{
  echo "date: $(date -u +%FT%TZ)"; echo "commit: $(cat COMMIT 2>/dev/null || git rev-parse --short HEAD 2>/dev/null)"
  echo "provider: ${NM_CI_PROVIDER:-unknown}"; echo "nproc: $(nproc)"
  echo "cpu: $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ *//')"
  echo "mem: $(free -m | awk '/^Mem:/{print $2" MB"}')"; echo "ffmpeg: $(ffmpeg -hide_banner -version 2>&1 | head -1)"
  echo "node: $(node --version 2>&1)"; echo "NM_ONLY: ${NM_ONLY:-all}"
} > "$OUT/env.txt"
cat "$OUT/env.txt"
cargo build --release --locked -q 2>&1 | tail -3
chrome() { find "$MOSIO_HOME/browsers" -name chrome-headless-shell -type f -perm -u+x 2>/dev/null | head -1; }

# NM fixture tools not in the mosio-engine-ci template: espeak-ng (voiceover fixture only, never at runtime), pinned to
# the version the media lock was made with (docs/media/LICENSING.md).
ESPEAK_VER=1.52.0+dfsg-5
stage_deps() {
  if [ "$(dpkg-query -W -f='${Version}' espeak-ng 2>/dev/null)" != "$ESPEAK_VER" ]; then
    apt-get update -qq && apt-cache policy espeak-ng && apt-get install -y -qq --no-install-recommends "espeak-ng=$ESPEAK_VER" || return 1
  fi
  espeak-ng --version && command -v fc-scan
}

stage_fixtures() {
  stage_deps && scripts/gen-assets.sh && scripts/gen-media-fixtures.sh
}

# Rewrite fixtures/media/assets.lock (only for a reviewed generator change), then regenerate and verify against it.
stage_lock() {
  stage_deps && scripts/gen-media-fixtures.sh --update-lock && scripts/gen-media-fixtures.sh && cp fixtures/media/assets.lock "$OUT/media-assets.lock"
}

stage_acc() {
  scripts/nm-acceptance.sh; local rc=$?
  cp -r out/nm-acc "$OUT/nm-acc"; return $rc
}

stage_ts() {
  local rc=0 PW=/tmp/nm-pw CH; CH=$(chrome)
  npm ci --no-audit --no-fund || rc=1
  npx tsc -p tsconfig.json --noEmit || rc=1
  rm -rf $PW && mkdir -p $PW && cp -r fixtures/nm-hybrid-demo $PW/demo && cp -r fixtures/nm-hybrid-demo $PW/cancel && cp -r fixtures/nm-footage $PW/footage
  mkdir -p out/media-browser; chown -R mosio $PW out/media-browser "$REPO"
  # the whole workspace suite, as the unprivileged user (the SDK's real-CLI tests refuse root: Chromium keeps its sandbox)
  scripts/as-user.sh "cd $REPO && export PATH=$(dirname "$(command -v node)"):\$PATH MOSIO_BIN=$REPO/target/release/mosio && npx vitest run" || rc=1
  return $rc
}

# The fast compositor is bit-identical to the original kernel on every NM fixture: render each one with
# MOSIO_COMPOSITE=reference and with the default, no cache, and compare the raw-RGBA frame hashes (oracle).
# NM_GOLDEN="fixture ..." limits the fixtures (CI runs the hybrid demo and the footage/overlay ones).
stage_golden() {
  local M="$REPO/target/release/mosio" ok=true p
  for p in ${NM_GOLDEN:-nm-footage nm-overlay nm-mixed nm-external nm-audio nm-speed nm-hybrid-demo}; do
    rm -rf /tmp/g-$p && cp -r fixtures/$p /tmp/g-$p && rm -rf /tmp/g-$p/.mosio && chown -R mosio /tmp/g-$p
    scripts/as-user.sh "MOSIO_COMPOSITE=reference $M render /tmp/g-$p --no-cache -o /tmp/g-$p/ref.mp4" > "$OUT/golden-$p-ref.json" || ok=false
    scripts/as-user.sh "$M render /tmp/g-$p --no-cache -o /tmp/g-$p/fast.mp4" > "$OUT/golden-$p-fast.json" || ok=false
    scripts/as-user.sh "$M oracle compare /tmp/g-$p/ref.frames.json /tmp/g-$p/fast.frames.json" > "$OUT/golden-$p-cmp.json"
    python3 - "$OUT" "$p" <<'PY' || ok=false
import json, sys
o, p = sys.argv[1:]
c = json.load(open(f"{o}/golden-{p}-cmp.json")); r = json.load(open(f"{o}/golden-{p}-ref.json")); f = json.load(open(f"{o}/golden-{p}-fast.json"))
cr, cf = r.get("profile", {}).get("composite_ms"), f.get("profile", {}).get("composite_ms")
print(f"{p}: equal={c.get('equal')} composite_ms ref={cr and round(cr)} fast={cf and round(cf)} occluded={f.get('profile', {}).get('layers_occluded')}")
sys.exit(0 if c.get("equal") is True else 1)
PY
  done
  $ok
}

# Caption pixels do not depend on the host's fonts. Render caption frames, install more system
# fonts (with families close to the declared one), render again: the frames must be bit-identical.
stage_fontiso() {
  local P=/tmp/nm-fontiso M="$REPO/target/release/mosio" a b ok=true
  rm -rf $P && cp -r fixtures/nm-hybrid-demo $P && rm -rf $P/.mosio && chown -R mosio $P
  for f in 30 300 600; do scripts/as-user.sh "$M media frame $P --frame $f -o $P/a-$f.png" > /dev/null || ok=false; done
  apt-get install -y -qq --no-install-recommends fonts-dejavu fonts-noto-core fonts-liberation2 > /dev/null 2>&1 || apt-get update -qq && apt-get install -y -qq --no-install-recommends fonts-dejavu fonts-noto-core fonts-liberation2 > /dev/null 2>&1
  fc-cache -f > /dev/null 2>&1
  for f in 30 300 600; do
    scripts/as-user.sh "$M media frame $P --frame $f -o $P/b-$f.png" > /dev/null || ok=false
    a=$(sha256sum < $P/a-$f.png); b=$(sha256sum < $P/b-$f.png); echo "frame $f: ${a:0:16} ${b:0:16}"
    [ "$a" = "$b" ] || ok=false
  done
  echo "{\"fonts_installed\": $(fc-list | wc -l), \"identical\": $ok}" | tee "$OUT/fontiso.json"
  $ok
}

# Target: a media edit in < 200 ms. The working-tree token hashes every tracked byte, so the cost
# grows with the project's media; this measures it with one large tracked file (no stat cache yet: Core step-3).
stage_edit_timing() {
  local P=/work/nm-edit-timing GB="${NM_EDIT_GB:-3}" M="$REPO/target/release/mosio"
  rm -rf $P && cp -r fixtures/nm-footage $P && rm -rf $P/.mosio
  local free_gb; free_gb=$(df -BG --output=avail /work | tail -1 | tr -dc 0-9); df -h /work
  [ "$free_gb" -gt $((GB + 1)) ] || { echo "{\"ok\": false, \"error\": \"need $((GB + 1)) GiB free in /work, have $free_gb\"}" > "$OUT/edit-timing.json"; return 1; }
  head -c $((GB << 30)) /dev/urandom > $P/assets/big.bin
  sync; echo 3 > /proc/sys/vm/drop_caches 2>/dev/null || true
  python3 - "$M" "$P" "$GB" > "$OUT/edit-timing.json" <<'PY'
import json, subprocess, sys, time, statistics
m, p, gb = sys.argv[1], sys.argv[2], int(sys.argv[3])
def run(*a):
    t = time.monotonic(); r = subprocess.run([m, "media", "edit", p, *a], capture_output=True, text=True); ms = (time.monotonic() - t) * 1000
    try: return ms, json.loads(r.stdout)
    except ValueError: return ms, {"ok": False, "raw": r.stdout[-300:], "stderr": r.stderr[-300:]}
res = {"tracked_bytes_gib": gb, "runs": {}}
ms, first = run("transform", "a1", "--x", "1"); res["cold_cache_edit_ms"] = round(ms); tree = first.get("tree")
if not first.get("ok") or not tree:
    print(json.dumps({"ok": False, "error": "first edit failed", "result": first}, indent=1)); sys.exit(1)
for label, base in [("no_base", False), ("base_tree", True)]:
    xs = []
    for i in range(5):
        a = (["--base-tree", tree] if base else []) + ["transform", "a1", "--x", str(2 + i)]
        ms, r = run(*a); xs.append(round(ms)); tree = r.get("tree", tree)
        if not r.get("ok"): res.setdefault("errors", []).append(r)
    res["runs"][label] = {"ms": xs, "median_ms": statistics.median(xs)}
# the precondition alone (lock + token, then a conflict before any load or write)
xs = []
for _ in range(5):
    ms, r = run("--base-tree", "0000000000000000", "transform", "a1", "--x", "9"); xs.append(round(ms))
res["runs"]["token_check_only"] = {"ms": xs, "median_ms": statistics.median(xs), "code": r.get("code")}
res["target_ms"] = 200
res["meets_target"] = res["runs"]["base_tree"]["median_ms"] < 200
res["note"] = "no stat cache: tree token hashes every tracked byte; Core step-3 adds .mosio/index.json"
print(json.dumps(res, indent=1))
PY
  cat "$OUT/edit-timing.json"; rm -f $P/assets/big.bin
}

stages=("$@"); [ ${#stages[@]} -eq 0 ] && stages=(fixtures acc)
printf 'stage\trc\tseconds\n' > "$OUT/stages.tsv"
for s in "${stages[@]}"; do
  echo "##### $s"; t0=$(date +%s)
  "stage_${s//-/_}" > "$OUT/$s.log" 2>&1; rc=$?
  printf '%s\t%s\t%s\n' "$s" "$rc" "$(( $(date +%s) - t0 ))" >> "$OUT/stages.tsv"
  grep -E '\[nm\] NM-A|criteria pass|Tests |passed|failed|error TS|median_ms|OK:|MISMATCH' "$OUT/$s.log" | tail -30
done
cat "$OUT/stages.tsv"
