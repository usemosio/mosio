#!/usr/bin/env bash
# Gates 1-4 for the 3D branch at WORKSPACE scope, logged per commit: build --locked, clippy --workspace
# --all-targets -D warnings, fmt --all --check, cargo test --workspace.
#   MOSIO_COMMIT=$(git rev-parse HEAD) scripts/3d-gates.sh      # in a sandbox copy without .git, pass the commit
# Logs: $EVID/gates-{build,clippy,fmt,test}.log + gates-summary.txt, each starting with the commit id.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
EVID="${EVID:-/work/evidence3d}"; mkdir -p "$EVID"
COMMIT="${MOSIO_COMMIT:-$(git -C "$REPO" rev-parse HEAD 2>/dev/null || echo unknown)}"
cd "$REPO"
fail=0; summary=()
gate() { # gate <name> <cmd...>
  local name=$1; shift
  { echo "commit $COMMIT"; echo "\$ $*"; date -u +%FT%TZ; } > "$EVID/gates-$name.log"
  if "$@" >> "$EVID/gates-$name.log" 2>&1; then summary+=("PASS $name"); else summary+=("FAIL $name"); fail=1; fi
}
# workspace scope (landing gate): every crate, not only crates/mosio
gate build cargo build --release --locked --workspace
gate clippy cargo clippy --release --workspace --all-targets --locked -- -D warnings
gate fmt cargo fmt --all --check
gate test cargo test --release --locked --workspace
{ echo "commit $COMMIT"; printf '%s\n' "${summary[@]}"; } | tee "$EVID/gates-summary.txt"
exit $fail
