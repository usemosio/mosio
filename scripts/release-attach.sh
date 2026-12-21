#!/usr/bin/env bash
# Put the platform archives + SHA256SUMS of one version on its GitHub release (what install.sh, install.ps1 and the Homebrew
# formula download). Used by npm-package.yml after a real publish, and by hand to fill in releases that have no assets.
#
#   scripts/release-attach.sh VERSION [--dry-run] [--repo OWNER/REPO] [--from-dir DIR] [--refresh-notes] [--target SHA] [--keep DIR]
#
# Default source: the version's four @usemosio/cli-<platform> tarballs from the public npm registry (no token), checked against
# the registry's integrity hash. --from-dir DIR uses usemosio-cli-<platform>-<version>.tgz files from DIR instead (the workflow's staging
# tarballs), still checked against the registry once npm has that version. --dry-run builds everything and prints the asset names and checksums, then stops before any GitHub call.
# Uploading needs `gh` logged in with write access to the repo; the release is created (notes from CHANGELOG.md) when missing.
# A version with a `-` is a prerelease; a stable one also becomes the repo's "latest" release.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
REPO=usemosio/mosio
DRY=0 DIR="" REFRESH=0 TARGET="" KEEP=""
VERSION=""
while [ $# -gt 0 ]; do
  case $1 in
    --dry-run) DRY=1 ;;
    --repo) REPO=${2:?--repo needs OWNER/REPO}; shift ;;
    --from-dir) DIR=${2:?--from-dir needs a directory}; shift ;;
    --refresh-notes) REFRESH=1 ;;
    --target) TARGET=${2:?--target needs a commit}; shift ;;
    --keep) KEEP=${2:?--keep needs a directory}; shift ;;
    -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
    -*) echo "release-attach: unknown option $1" >&2; exit 2 ;;
    *) [ -z "$VERSION" ] || { echo "release-attach: one VERSION only" >&2; exit 2; }; VERSION=${1#v} ;;
  esac
  shift
done
[ -n "$VERSION" ] || { echo "usage: $0 VERSION [--dry-run] [--repo OWNER/REPO] [--from-dir DIR] [--refresh-notes] [--target SHA] [--keep DIR]" >&2; exit 2; }
printf '%s' "$VERSION" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$' || { echo "release-attach: bad version $VERSION" >&2; exit 2; }
TAG=v$VERSION

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$WORK/tgz" "$WORK/out"

command -v jq >/dev/null || { echo "release-attach: jq is needed" >&2; exit 1; }
sri() { echo "sha512-$(openssl dgst -sha512 -binary "$1" | base64 -w0 2>/dev/null || openssl dgst -sha512 -binary "$1" | base64 | tr -d '\n')"; }
for p in linux-x64 darwin-arm64 darwin-x64 win32-x64; do
  f=$WORK/tgz/usemosio-cli-$p-$VERSION.tgz
  meta=$(curl -fsS "https://registry.npmjs.org/@usemosio%2fcli-$p/$VERSION" 2>/dev/null) || meta=""
  want=$(printf '%s' "$meta" | jq -r '.dist.integrity // empty' 2>/dev/null || true)
  if [ -n "$DIR" ]; then
    cp "$DIR/usemosio-cli-$p-$VERSION.tgz" "$f" 2>/dev/null || { echo "release-attach: no usemosio-cli-$p-$VERSION.tgz in $DIR" >&2; exit 1; }
    # a version npm already has must ship the same bytes on GitHub (a rerun with a rebuilt tarball must not slip through);
    # before a maintainer approves the npm publish the registry has no such version yet, and the staging tarball stands alone
    [ -n "$meta" ] || { echo "npm: @usemosio/cli-$p@$VERSION not public yet, using the staging tarball"; continue; }
  else
    [ -n "$meta" ] || { echo "release-attach: @usemosio/cli-$p@$VERSION is not on the npm registry" >&2; exit 1; }
    echo "npm: @usemosio/cli-$p@$VERSION"
    curl -fsS "$(printf '%s' "$meta" | jq -r '.dist.tarball')" -o "$f"
  fi
  case "$want" in
    sha512-*) got=$(sri "$f"); [ "$got" = "$want" ] || { echo "release-attach: integrity mismatch for $p ($got vs npm $want)" >&2; exit 1; } ;;
    *) echo "release-attach: the registry gave no sha512 integrity for $p" >&2; exit 1 ;;
  esac
done

"$HERE/release-assets.sh" "$WORK/tgz" "$WORK/out"
if [ -n "$KEEP" ]; then mkdir -p "$KEEP" && cp "$WORK"/out/* "$KEEP"/ && echo "kept in $KEEP"; fi

if [ "$DRY" = 1 ]; then
  echo
  echo "dry run: would upload the files above to $REPO release $TAG (--clobber) and stop here"
  exit 0
fi

"$HERE/release-notes.sh" "$VERSION" > "$WORK/notes.md"
pre=--prerelease; latest=""
case "$VERSION" in *-*) ;; *) pre=--prerelease=false; latest=--latest ;; esac
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  if [ "$REFRESH" = 1 ]; then gh release edit "$TAG" --repo "$REPO" --notes-file "$WORK/notes.md" "$pre" $latest; fi
else
  # shellcheck disable=SC2086
  gh release create "$TAG" --repo "$REPO" --title "$TAG" --notes-file "$WORK/notes.md" "$pre" $latest ${TARGET:+--target "$TARGET"}
fi
gh release upload "$TAG" "$WORK"/out/mosio-*.tar.gz "$WORK"/out/mosio-*.zip "$WORK/out/SHA256SUMS" --clobber --repo "$REPO"
echo "attached to https://github.com/$REPO/releases/tag/$TAG"
