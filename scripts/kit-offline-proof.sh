#!/usr/bin/env bash
# Prove a Kit needs no account and no network: with an EMPTY HOME, no login and no MOSIO_API_KEY, make a Kit from a
# template, check it, list it, use it in a project, render that project with the network cut, stop using it, and see
# that the cloud sync commands refuse with E_KIT_LOGIN instead of calling out.
#
#   scripts/kit-offline-proof.sh <mosio binary or command> [work dir]
#
# Run it as an unprivileged user (scripts/npm-clean-install-proof.sh does). The toolchain installed by the first render
# (Chromium, FFmpeg) is found through MOSIO_HOME, so only the Kit library and the login store live in the empty HOME.
# The render runs inside `unshare -rn` (no network at all, loopback only) when the machine allows it; otherwise it runs
# normally and says so. Exit code: 0 when every check passed.
set -uo pipefail
read -r -a MOSIO <<<"${1:?usage: $0 <mosio binary or command> [work dir]}"
WORK="${2:-$(mktemp -d)}"; mkdir -p "$WORK"

# the toolchain keeps its place; everything else starts empty
TOOLS="${MOSIO_HOME:-${XDG_DATA_HOME:-${HOME:-}/.local/share}/mosio/home}"
export HOME="$WORK/home"; mkdir -p "$HOME"
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME MOSIO_API_KEY MOSIO_ISSUER MOSIO_KITS_DIR MOSIO_REMOTE_TOKEN
[ -d "$TOOLS" ] && export MOSIO_HOME="$TOOLS"
PROJ="$WORK/proj"; OUT="$WORK/kit-proof.mp4"; LOG="$WORK/log"; mkdir -p "$LOG"

FAIL=0
pass() { printf 'PASS  %s\n' "$1"; }
fail() { printf 'FAIL  %s\n' "$1"; FAIL=1; }
# expect <description> <command...>: the command must succeed
expect() { local d="$1"; shift; if "$@" >"$LOG/last.out" 2>"$LOG/last.err"; then pass "$d"; else fail "$d (exit $?)"; sed 's/^/      /' "$LOG/last.out" "$LOG/last.err" | head -20; fi; }
has() { grep -q -- "$2" "$1"; }
lacks() { ! grep -q -- "$2" "$1"; }

echo "HOME=$HOME (empty), MOSIO_HOME=${MOSIO_HOME:-unset}, MOSIO_API_KEY=${MOSIO_API_KEY:-unset}"

expect "kit init demo --template bold" "${MOSIO[@]}" kit init demo --template bold
KITMD="$HOME/.mosio/kits/demo/kit/kit.md"; export KITMD
expect "the Kit is in the library: $KITMD" test -s "$KITMD"
expect "kit check demo" "${MOSIO[@]}" kit check demo
expect "kit list shows demo" bash -c '"$@" | grep -q demo' _ "${MOSIO[@]}" kit list
expect "kit path demo prints the kit.md" bash -c '[ "$("$@")" = "$KITMD" ]' _ "${MOSIO[@]}" kit path demo

expect "mosio init (a project)" "${MOSIO[@]}" init "$PROJ"
expect "kit use demo (online is fine: Google Fonts need no account)" "${MOSIO[@]}" kit use demo -p "$PROJ"
expect "shared/base.css has the Kit theme block" has "$PROJ/shared/base.css" "mosio-kit:start"
expect "the lock names a local source" has "$PROJ/kit/kit.lock.json" '"source"'
expect "the lock has no cloud Kit id" lacks "$PROJ/kit/kit.lock.json" '"kit_id"'
expect "kit status: local, not linked to Mosio Cloud" bash -c '"$@" | grep -q "not linked to Mosio Cloud"' _ "${MOSIO[@]}" kit status -p "$PROJ"

# render with the network cut, when the machine lets an unprivileged user make a network namespace
CUT=()
IPBIN="$(command -v ip || ls /usr/sbin/ip /sbin/ip 2>/dev/null | head -1)"
if command -v unshare >/dev/null && unshare -rn true 2>/dev/null && [ -n "$IPBIN" ]; then
  export IPBIN
  CUT=(unshare -rn sh -c '"$IPBIN" link set lo up && exec "$@"' sh)
  echo "network cut: unshare -rn (loopback only)"
else
  echo "NOTE: no network namespace here (unshare -rn or ip missing or not allowed): the render below runs with the network, so the offline render is not proven on this machine"
fi
rm -f "$OUT"
expect "render the project with the Kit${CUT[*]:+ (network cut)}" "${CUT[@]}" "${MOSIO[@]}" render "$PROJ" -o "$OUT"
expect "the MP4 exists and is not empty" test -s "$OUT"

expect "kit use --none" "${MOSIO[@]}" kit use --none -p "$PROJ"
expect "the theme block is gone from shared/base.css" lacks "$PROJ/shared/base.css" "mosio-kit:start"
expect "kit/ is gone" test ! -e "$PROJ/kit"
expect "the Kit is still in the library" test -s "$KITMD"

# the sync commands need a login: they say so before any network call (run with the network cut when possible)
for c in "kit push --kit demo" "kit list --cloud" "kit log --kit brd_0123456789abcdef" "kit pull"; do
  read -r -a ARGS <<<"$c"
  "${CUT[@]}" "${MOSIO[@]}" "${ARGS[@]}" -p "$PROJ" >"$LOG/sync.out" 2>&1; rc=$?
  want=E_KIT_LOGIN; [ "$c" = "kit pull" ] && want=E_KIT_NONE_NAMED
  if [ "$rc" -ne 0 ] && has "$LOG/sync.out" "$want"; then pass "mosio $c fails with $want"; else fail "mosio $c: exit $rc, wanted $want"; head -10 "$LOG/sync.out" | sed 's/^/      /'; fi
done

[ "$FAIL" -eq 0 ] && echo "kit-offline-proof: all checks passed" || echo "kit-offline-proof: FAILED"
exit $FAIL
