#!/usr/bin/env bash
# Bootstrap regression: a MOSIO_HOME that has the browser but neither the optional library nor a
# downloads/ directory (what the CI images leave behind) must fetch the library instead of failing with curl (23).
#   bootstrap-1 library re-fetch with no downloads/ dir succeeds and verifies its SHA-256
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
SRC="${MOSIO_HOME:-$REPO/.mosio-home}"
M="$(mktemp -d)"; trap 'rm -rf "$M"' EXIT
cp -r "$SRC/browsers" "$M/" 2>/dev/null
rm -rf "$M/downloads" "$M/lib"
SKIP_APT=1 SKIP_RUST=1 MOSIO_HOME="$M" scripts/bootstrap.sh > /tmp/acc-bootstrap.log 2>&1; rc=$?
lib=$(find "$M/lib" -type f 2>/dev/null | wc -l)
echo "  bootstrap rc=$rc, library files installed: $lib; $(grep -c 'curl: (23)' /tmp/acc-bootstrap.log) curl (23) errors"
[ "$rc" = 0 ] && [ "$lib" -ge 1 ] && { echo "== bootstrap-1 PASS"; exit 0; } || { tail -5 /tmp/acc-bootstrap.log; echo "== bootstrap-1 FAIL"; exit 1; }
