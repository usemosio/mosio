#!/usr/bin/env bash
# Tests for scripts/lib/apparmor-userns.sh with a fake sysctl, a fake browser and a fake apparmor_parser.
# Needs no AppArmor, no root and no network; run: scripts/test-apparmor-userns.sh
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
fails=0
ok() { printf 'ok   %s\n' "$1"; }
bad() { printf 'FAIL %s\n' "$1"; fails=$((fails + 1)); }
check() { local name="$1"; shift; if "$@"; then ok "$name"; else bad "$name"; fi; }

mkdir -p "$T/bin" "$T/root"
# fake browser: fails with the sandbox message until the fake apparmor_parser has "loaded" a profile
cat > "$T/chrome" <<CH
#!/bin/sh
if [ -e "$T/loaded" ]; then echo '<html><body><p id="ok">sandbox-probe-ok</p></body></html>'; else echo 'FATAL:zygote_host_impl_linux.cc(132)] No usable sandbox! If you are running on Ubuntu 23.10+' >&2; exit 1; fi
CH
chmod +x "$T/chrome"
cat > "$T/bin/apparmor_parser" <<AP
#!/bin/sh
echo "\$@" >> "$T/parser.log"; touch "$T/loaded"
AP
chmod +x "$T/bin/apparmor_parser"
export PATH="$T/bin:$PATH"

export MOSIO_AA_SYSCTL="$T/sysctl" MOSIO_AA_FILE="$T/mosio-chrome" MOSIO_AA_ROOT_DIR="$T/root"
# shellcheck source=lib/apparmor-userns.sh
. "$here/scripts/lib/apparmor-userns.sh"
reset() { rm -f "$T/loaded" "$T/parser.log" "$MOSIO_AA_FILE"; rm -rf "$T/root/.dockerenv"; echo 1 > "$T/sysctl"; }
run() { aa_setup "$T/chrome" "$1" 2>&1; }

export MOSIO_SANDBOX=1   # the sandbox is wanted in all tests below except the "off by default" one
reset; echo 0 > "$T/sysctl"
out="$(run yes)"
check "sysctl 0: silent, nothing written" test -z "$out" -a ! -e "$MOSIO_AA_FILE"

reset
out="$(run no)"
check "mode no: prints the profile with the real path" grep -q "profile mosio-chrome $T/chrome flags=(unconfined)" <<<"$out"
check "mode no: prints the sudo commands" grep -q "sudo apparmor_parser -r $MOSIO_AA_FILE" <<<"$out"
check "mode no: writes nothing" test ! -e "$MOSIO_AA_FILE" -a ! -e "$T/parser.log"

reset
out="$(run yes)"
check "mode yes: profile written and loaded" test -f "$MOSIO_AA_FILE" -a -s "$T/parser.log"
check "mode yes: first line is the marker" test "$(head -n1 "$MOSIO_AA_FILE")" = "$AA_MARKER"
check "mode yes: reports success" grep -q "now launches" <<<"$out"
sum1="$(sha256sum "$MOSIO_AA_FILE")"
out="$(run yes)"
check "second run is a no-op (browser already launches)" grep -q "nothing to do" <<<"$out"
rm -f "$T/loaded"
out="$(run yes)"
check "profile on disk but not loaded: reloaded, file unchanged" test "$sum1" = "$(sha256sum "$MOSIO_AA_FILE")"
check "  and says it is already up to date" grep -q "already up to date" <<<"$out"

reset; printf 'profile mine /usr/bin/x { }\n' > "$MOSIO_AA_FILE"
out="$(run yes)"
check "foreign file with that name is left alone" test "$(cat "$MOSIO_AA_FILE")" = 'profile mine /usr/bin/x { }'
check "  and says so" grep -q "not written by mosio" <<<"$out"

reset; { echo "$AA_MARKER"; echo "profile mosio-chrome /old/chrome flags=(unconfined) { userns, }"; } > "$MOSIO_AA_FILE"
run yes >/dev/null
check "our own file for an older path is replaced" grep -q "$T/chrome" "$MOSIO_AA_FILE"

reset; touch "$T/root/.dockerenv"
out="$(run yes)"
check "container: never installs, even with yes" test ! -e "$MOSIO_AA_FILE" -a ! -e "$T/parser.log"
check "container: explains the host-side fix" grep -q "security-opt apparmor=mosio-container" <<<"$out"

reset
out="$(run ask </dev/null)"
check "ask without a way to confirm: writes nothing" test ! -e "$MOSIO_AA_FILE"
check "  and prints the commands" grep -q "not installed" <<<"$out"

reset
out="$(MOSIO_INSTALL_APPARMOR=no aa_setup "$T/chrome" 2>&1)"
check "MOSIO_INSTALL_APPARMOR=no is honoured" grep -q "skipped" <<<"$out"

reset
out="$(unset MOSIO_SANDBOX MOSIO_INSTALL_APPARMOR; aa_setup "$T/chrome" ask 2>&1)"
check "sandbox off by default: one line, nothing written" test "$(wc -l <<<"$out")" -eq 1 -a ! -e "$MOSIO_AA_FILE" -a ! -e "$T/parser.log"
check "  and it says the sandbox is off by default" grep -q "off by default" <<<"$out"
out="$(unset MOSIO_SANDBOX; MOSIO_INSTALL_APPARMOR=yes aa_setup "$T/chrome" 2>&1)"
check "explicit --apparmor yes installs without MOSIO_SANDBOX" test -e "$MOSIO_AA_FILE"

check "shell and Rust use the same marker line" grep -qF "$AA_MARKER" "$here/crates/mosio/src/userns.rs"

[ "$fails" -eq 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
