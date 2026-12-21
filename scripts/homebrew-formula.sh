#!/usr/bin/env bash
# Render packaging/homebrew/mosio.rb.tmpl for one version from the release's SHA256SUMS and, with --push and a
# HOMEBREW_TAP_TOKEN in the environment, commit it to usemosio/homebrew-tap as Formula/mosio.rb.
#
#   scripts/homebrew-formula.sh VERSION SHA256SUMS [--out FILE] [--push]
#
# Without --push (or without the token, or for a prerelease version, which must not replace the stable formula) nothing is
# pushed and the script still exits 0; --out writes the rendered formula (default: stdout).
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
VERSION=${1:?usage: homebrew-formula.sh VERSION SHA256SUMS [--out FILE] [--push]}
SUMS=${2:?usage: homebrew-formula.sh VERSION SHA256SUMS [--out FILE] [--push]}
shift 2
VERSION=${VERSION#v}
OUTF="" PUSH=0 TAP=${HOMEBREW_TAP_REPO:-usemosio/homebrew-tap}
while [ $# -gt 0 ]; do
  case $1 in
    --out) OUTF=${2:?--out needs a file}; shift ;;
    --push) PUSH=1 ;;
    *) echo "homebrew-formula: unknown option $1" >&2; exit 2 ;;
  esac
  shift
done

sum() { awk -v f="$1" '$2 == f || $2 == "*" f { print $1; exit }' "$SUMS"; }
A=$(sum mosio-darwin-arm64.tar.gz); X=$(sum mosio-darwin-x64.tar.gz); L=$(sum mosio-linux-x64.tar.gz)
for v in "$A" "$X" "$L"; do printf '%s' "$v" | grep -Eq '^[0-9a-f]{64}$' || { echo "homebrew-formula: $SUMS lacks a checksum for a macOS or Linux archive" >&2; exit 1; }; done

render() {
  sed -e "s/@VERSION@/$VERSION/g" -e "s/@SHA256_DARWIN_ARM64@/$A/" -e "s/@SHA256_DARWIN_X64@/$X/" -e "s/@SHA256_LINUX_X64@/$L/" "$HERE/../packaging/homebrew/mosio.rb.tmpl"
}
formula=$(mktemp)
render > "$formula"
if grep -q '@[A-Z0-9_]*@' "$formula"; then echo "homebrew-formula: unreplaced placeholder in the formula" >&2; exit 1; fi
if [ -n "$OUTF" ]; then cp "$formula" "$OUTF"; else cat "$formula"; fi

if [ "$PUSH" != 1 ]; then rm -f "$formula"; exit 0; fi
if [ -z "${HOMEBREW_TAP_TOKEN:-}" ]; then echo "homebrew-formula: HOMEBREW_TAP_TOKEN is not set; not updating $TAP" >&2; rm -f "$formula"; exit 0; fi
case "$VERSION" in *-*) echo "homebrew-formula: $VERSION is a prerelease; not updating $TAP" >&2; rm -f "$formula"; exit 0 ;; esac

echo "::add-mask::$HOMEBREW_TAP_TOKEN" 2>/dev/null || true
auth=$(printf 'x-access-token:%s' "$HOMEBREW_TAP_TOKEN" | base64 | tr -d '\n')
g() { git -c "http.https://github.com/.extraheader=AUTHORIZATION: basic $auth" -c user.name=mosio-release -c user.email=release@mosio.me "$@"; }
work=$(mktemp -d)
trap 'rm -rf "$work" "$formula"' EXIT
g clone --quiet --depth 1 "https://github.com/$TAP.git" "$work/tap"
mkdir -p "$work/tap/Formula"
cp "$formula" "$work/tap/Formula/mosio.rb"
cd "$work/tap"
if [ -z "$(git status --porcelain Formula/mosio.rb)" ]; then echo "homebrew-formula: $TAP already has mosio $VERSION"; exit 0; fi
git add Formula/mosio.rb
g commit --quiet -m "mosio $VERSION"
g push --quiet origin HEAD
echo "homebrew-formula: pushed mosio $VERSION to $TAP"
