#!/usr/bin/env bash
# Self-check of a sandbox built from the mosio-engine-ci template. Run as root; prints one line per check and a JSON
# summary, exits non-zero if any check fails. Nothing is skipped silently: a failing check prints its exact error.
#
#   scripts/e2b/template/check.sh [outdir]     # default out/ci/template-check
set -uo pipefail
. /etc/profile.d/mosio-ci.sh
OUT="${1:-out/ci/template-check}"; mkdir -p "$OUT"; chmod 777 "$OUT"
LOCK=/work/mosio/toolchain.lock.json; [ -f "$LOCK" ] || LOCK="$(cd "$(dirname "$0")/../../.." && pwd)/toolchain.lock.json"
CHROME="$MOSIO_HOME/browsers/chrome-headless-shell-$(jq -r .chrome_headless_shell.version "$LOCK")/$(jq -r .chrome_headless_shell.binary_relpath "$LOCK")"
declare -A R; fails=0
check() { # name, command (run with bash -c); records PASS/FAIL and the output
  local name=$1; shift
  if out=$(bash -c "$1" 2>&1); then R[$name]=PASS; else R[$name]=FAIL; fails=$((fails + 1)); fi
  printf '%s\n' "$out" > "$OUT/$name.log"
  printf '== %-22s %s  %s\n' "$name" "${R[$name]}" "$(printf '%s' "$out" | tr '\n' ' ' | cut -c1-220)"
}
as_mosio() { printf 'runuser -u mosio -- env HOME=/home/mosio bash -c %q' "$1"; }
# --ro-bind / / must come BEFORE --dev/--proc: bwrap applies mounts in order, and a later root bind hides the fresh
# /dev and /proc (Chromium then fails with "Failed to open /dev/null" / "No usable sandbox")
JAIL='bwrap --unshare-all --share-net --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp'
JAIL_AS_SPECIFIED='bwrap --unshare-all --share-net --dev /dev --proc /proc --ro-bind / / true'
JAIL_HARDENED='bwrap --unshare-all --unshare-user --disable-userns --cap-drop ALL --share-net --ro-bind / / --dev /dev --proc /proc --tmpfs /tmp'
URL='data:text/html,<title>jail-ok</title><p>ok</p>'

check versions        'cat /etc/mosio-ci/versions.txt'
check node-npm        'node --version | grep -q "^v22\." && [ "$(npm --version | cut -d. -f1)" -ge 11 ] && echo "node $(node --version) npm $(npm --version)"'
check rust            "rustc --version | grep -q \"$(jq -r .rust.toolchain "$LOCK")\" && rustc --version && cargo --version"
check ffmpeg-pinned   "[ \"\$(ffmpeg -hide_banner -buildconf | sha256sum | cut -d' ' -f1)\" = \"$(jq -r .ffmpeg.buildconf_sha256 "$LOCK")\" ] && ffmpeg -hide_banner -version | head -1"
check chrome-pinned   "[ \"\$(sha256sum '$CHROME' | cut -d' ' -f1)\" = \"$(jq -r .chrome_headless_shell.binary_sha256 "$LOCK")\" ] && '$CHROME' --version"
check user-mosio      'id mosio'
check userns          'echo "max_user_namespaces=$(cat /proc/sys/user/max_user_namespaces) kernel=$(uname -r)"; '"$(as_mosio 'unshare --user --map-root-user id -u')"
check bwrap-root      "$JAIL_AS_SPECIFIED && $JAIL true && echo ok"
check bwrap-mosio     "$(as_mosio "$JAIL_AS_SPECIFIED && $JAIL true && echo ok")"
# Chromium keeps its own sandbox on (no --no-sandbox): it needs a nested user namespace inside the jail
check chrome-mosio    "$(as_mosio "'$CHROME' --headless --disable-gpu --dump-dom '$URL' 2>&1 | tail -5 | grep jail-ok && echo 'renders with sandbox on'")"
check chrome-jail-mosio "$(as_mosio "HOME=/tmp $JAIL '$CHROME' --headless --disable-gpu --dump-dom '$URL' 2>&1 | tail -5 | grep jail-ok && echo 'renders in bwrap with sandbox on'")"
# with --disable-userns Chromium cannot nest its own sandbox: the jail is the sandbox, so it runs with --no-sandbox
check chrome-jail-hardened "$(as_mosio "HOME=/tmp $JAIL_HARDENED '$CHROME' --headless --disable-gpu --no-sandbox --dump-dom '$URL' 2>&1 | tail -5 | grep jail-ok && echo 'renders in hardened bwrap (--disable-userns, --no-sandbox)'")"
check chrome-jail-root  "HOME=/tmp $JAIL '$CHROME' --headless --disable-gpu --no-sandbox --dump-dom '$URL' 2>&1 | tail -5 | grep jail-ok && echo 'renders in bwrap as root (--no-sandbox: Chromium refuses its sandbox as root)'"
check playwright-deps "ls /var/lib/mosio-ci/playwright-deps-* && ldd '$CHROME' | grep -c 'not found' | grep -qx 0 && echo 'no missing libs for chrome-headless-shell'"

jq -n --argjson r "$(for k in "${!R[@]}"; do printf '{"%s":"%s"}\n' "$k" "${R[$k]}"; done | jq -s add)" '$r' > "$OUT/summary.json"
cat "$OUT/summary.json"
[ "$fails" = 0 ]
