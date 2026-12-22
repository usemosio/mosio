#!/usr/bin/env bash
# Render packaging/homebrew/mosio.rb.tmpl for one version from the release's SHA256SUMS and, with --push and a
# HOMEBREW_TAP_DEPLOY_KEY in the environment, commit it to usemosio/homebrew-tap as Formula/mosio.rb.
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
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
formula="$work/mosio.rb"
render > "$formula"
if grep -q '@[A-Z0-9_]*@' "$formula"; then echo "homebrew-formula: unreplaced placeholder in the formula" >&2; exit 1; fi
if [ -n "$OUTF" ]; then cp "$formula" "$OUTF"; else cat "$formula"; fi

if [ "$PUSH" != 1 ]; then exit 0; fi
case "$VERSION" in *-*) echo "homebrew-formula: $VERSION is a prerelease; not updating $TAP"; exit 0 ;; esac
if [ -z "${HOMEBREW_TAP_DEPLOY_KEY:-}" ]; then
  echo "::warning::HOMEBREW_TAP_DEPLOY_KEY is not set; the Homebrew tap was not updated"
  exit 0
fi

(umask 077; printf '%s\n' "$HOMEBREW_TAP_DEPLOY_KEY" > "$work/deploy-key")
unset HOMEBREW_TAP_DEPLOY_KEY
# GitHub's published Ed25519 host key.
printf '%s\n' 'github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl' > "$work/known-hosts"
GIT_SSH_COMMAND="ssh -i $(printf '%q' "$work/deploy-key") -o UserKnownHostsFile=$(printf '%q' "$work/known-hosts") -o StrictHostKeyChecking=yes -o IdentitiesOnly=yes -o BatchMode=yes"
export GIT_SSH_COMMAND

git clone --quiet --depth 1 "git@github.com:$TAP.git" "$work/tap"
cd "$work/tap"
mkdir -p Formula
cp "$formula" Formula/mosio.rb
git add Formula/mosio.rb
if [ -n "${HOMEBREW_TAP_TEST_BRANCH:-}" ]; then
  git -c user.name=bedulweb -c user.email=34524528+bedulweb@users.noreply.github.com \
    commit --quiet --allow-empty -m "Test Homebrew formula update for $VERSION"
  git push origin "HEAD:refs/heads/$HOMEBREW_TAP_TEST_BRANCH"
elif git diff --cached --quiet -- Formula/mosio.rb; then
  echo "homebrew-formula: $TAP already has mosio $VERSION"
else
  git -c user.name=bedulweb -c user.email=34524528+bedulweb@users.noreply.github.com \
    commit --quiet -m "mosio $VERSION"
  git push origin HEAD
fi
