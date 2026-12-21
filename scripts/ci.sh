#!/usr/bin/env bash
# Full build + test run with per-stage wall-clock, for a disposable sandbox. Run as root from the repo root.
#
#   scripts/ci.sh                 # bootstrap build test assets frames export
#   scripts/ci.sh all             # + toolchain project incremental inspect hardening
#   scripts/ci.sh build test ...  # chosen stages, in the given order
#
# Stages: bootstrap (scripts/bootstrap.sh, idempotent re-check of the pinned toolchain), camera (scripts/acceptance/camera.sh), camera-inspect (scripts/acceptance/camera-inspect.sh), build (cargo build --release
# --locked), test (cargo test --workspace --locked), assets (scripts/gen-assets.sh: fixture bytes vs fixtures/assets.lock),
# doctor (mosio doctor as the unprivileged user), and the acceptance suites under scripts/acceptance/.
# Every stage runs even if an earlier one failed. Evidence: out/ci/{stages.tsv,env.txt,<stage>.log,evidence/}.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
OUT="$REPO/out/ci"; rm -rf "$OUT"; mkdir -p "$OUT/evidence"

stages=("$@"); [ ${#stages[@]} -eq 0 ] && stages=(bootstrap build test assets doctor frames export)
[ "${stages[*]}" = all ] && stages=(bootstrap build lint test assets doctor toolchain fixtures frames camera camera-inspect stills export project incremental inspect hardening revisions revisions-git revisions-sync hub contracts notes review-sheet videos split segcache)

{
  # which commit this is: scripts/e2b.sh writes .mosio-provenance.json (commit, tree, archive sha256) next to the
  # uploaded `git archive HEAD`; older uploaders wrote .build-info
  if [ -f "$REPO/.mosio-provenance.json" ]; then
    echo "provenance: $(jq -c . "$REPO/.mosio-provenance.json" 2>/dev/null || cat "$REPO/.mosio-provenance.json")"
  else
    echo "build: $(cat "$REPO/.build-info" 2>/dev/null || echo 'unknown (no provenance uploaded)')"
  fi
  echo "date: $(date -u +%FT%TZ)"
  echo "kernel: $(uname -srm)"
  echo "nproc: $(nproc)"
  echo "cpu: $(grep -m1 'model name' /proc/cpuinfo | cut -d: -f2- | sed 's/^ *//')"
  echo "cpu_flags_sha256: $(grep -m1 '^flags' /proc/cpuinfo | sha256sum | cut -c1-16)"
  echo "avx512f: $(grep -qw avx512f /proc/cpuinfo && echo yes || echo no)"
  echo "mem: $(free -m | awk '/^Mem:/{print $2" MB total, "$7" MB available"}')"
  echo "disk: $(df -h "$REPO" | awk 'NR==2{print $2" total, "$4" free"}')"
  echo "rustc: $(rustc --version 2>&1)"
  echo "ffmpeg: $(ffmpeg -hide_banner -version 2>&1 | head -1)"
  echo "node: $(node --version 2>&1), npm $(npm --version 2>&1)"
  echo "userns: unprivileged_userns_clone=$(cat /proc/sys/kernel/unprivileged_userns_clone 2>/dev/null || echo n/a) max_user_namespaces=$(cat /proc/sys/user/max_user_namespaces 2>/dev/null)"
  [ -f /etc/mosio-ci/versions.txt ] && sed 's/^/template /' /etc/mosio-ci/versions.txt
} > "$OUT/env.txt"
cat "$OUT/env.txt"

cmd_for() {
  case "$1" in
    bootstrap) echo "scripts/bootstrap.sh" ;;
    build)     echo "cargo build --release --locked" ;;
    test)      echo "cargo test --workspace --locked" ;;
    assets)    echo "scripts/gen-assets.sh" ;;
    doctor)    echo "cargo build --release --locked -q && chmod -R o+rX '$REPO' && scripts/as-user.sh 'mosio doctor' | tee '$OUT/evidence/doctor.json'" ;;
    lint)      echo "cargo fmt --all --check && cargo clippy --workspace --all-targets --release --locked -- -D warnings && python3 scripts/check-error-codes.py" ;;
    bootstrap-regress) echo "scripts/acceptance/bootstrap.sh" ;;
    toolchain|fixtures|frames|stills|export|project|incremental|inspect|hardening|revisions|revisions-git|revisions-sync|hub|contracts|notes|review-sheet|videos|split|segcache|camera|camera-inspect) echo "scripts/acceptance/$1.sh" ;;
    *) return 1 ;;
  esac
}

printf 'stage\trc\tseconds\tstart_utc\tend_utc\n' > "$OUT/stages.tsv"
fails=0
for s in "${stages[@]}"; do
  c=$(cmd_for "$s") || { echo "unknown stage: $s" >&2; exit 2; }
  echo "##### $s: $c"
  t0=$(date +%s.%N); s0=$(date -u +%T)
  bash -c "$c" > "$OUT/$s.log" 2>&1; rc=$?
  t1=$(date +%s.%N)
  secs=$(awk -v a="$t0" -v b="$t1" 'BEGIN{printf "%.1f", b-a}')
  printf '%s\t%s\t%s\t%s\t%s\n' "$s" "$rc" "$secs" "$s0" "$(date -u +%T)" >> "$OUT/stages.tsv"
  grep -E '^(== |test result|    Finished|error)' "$OUT/$s.log" | tail -25
  echo "##### $s rc=$rc ${secs}s"
  [ "$rc" = 0 ] || fails=$((fails + 1))
done

# small, comparable evidence from the acceptance suites (JSON + logs; no media)
for d in /home/mosio/acc-* "$REPO"/out/acc-*; do
  [ -d "$d" ] || continue
  (cd "$(dirname "$d")" && find "$(basename "$d")" -type f \( -name '*.json' -o -name '*.log' -o -name '*.txt' \) -size -20M -print0 \
    | tar --null -cf - -T - ) | tar -xf - -C "$OUT/evidence"
done
echo "##### stages"; column -t -s $'\t' "$OUT/stages.tsv" 2>/dev/null || cat "$OUT/stages.tsv"
[ "$fails" = 0 ]
