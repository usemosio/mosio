#!/usr/bin/env bash
# Repack the npm platform tarballs of one version into the GitHub release assets install.sh / install.ps1 / Homebrew read:
#   mosio-linux-x64.tar.gz  mosio-darwin-arm64.tar.gz  mosio-darwin-x64.tar.gz  mosio-win32-x64.zip  SHA256SUMS
# Each archive is the platform package without npm's `package/` prefix and package.json: bin/ (mosio, mosio-agent), the lock,
# the kit and the built Studio, i.e. the layout `mosio` finds its lock and kit in (docs/design/NPM-DISTRIBUTION.md).
#
#   scripts/release-assets.sh TARBALL_DIR OUT_DIR
#
# TARBALL_DIR holds usemosio-cli-<platform>-<version>.tgz for the four platforms (one version). Prints the asset list.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 TARBALL_DIR OUT_DIR" >&2; exit 2; }
SRC=$1
OUT=$2
PLATFORMS="linux-x64 darwin-arm64 darwin-x64 win32-x64"

mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
rm -f "$OUT"/mosio-*.tar.gz "$OUT"/mosio-*.zip "$OUT/SHA256SUMS"

# GNU tar gives byte-reproducible archives; elsewhere (macOS bsdtar) fall back to a portable invocation
GTAR=""
if command -v gtar >/dev/null 2>&1; then GTAR=gtar
elif tar --version 2>/dev/null | grep -q GNU; then GTAR=tar
fi
if command -v sha256sum >/dev/null 2>&1; then SHA="sha256sum"; else SHA="shasum -a 256"; fi

for p in $PLATFORMS; do
  set -- "$SRC"/usemosio-cli-"$p"-[0-9]*.tgz
  [ $# -eq 1 ] && [ -f "$1" ] || { echo "release-assets: expected exactly one usemosio-cli-$p-<version>.tgz in $SRC" >&2; exit 1; }
  tgz=$1
  d=$WORK/$p
  mkdir -p "$d"
  tar -xzf "$tgz" -C "$d" --strip-components=1
  rm -f "$d/package.json"
  [ -f "$d/bin/mosio" ] || [ -f "$d/bin/mosio.exe" ] || { echo "release-assets: $tgz has no bin/mosio" >&2; exit 1; }
  [ -f "$d/toolchain.lock.json" ] || { echo "release-assets: $tgz has no toolchain.lock.json" >&2; exit 1; }
  case "$p" in
    win32-*)
      (cd "$d" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | zip -X -q "$OUT/mosio-$p.zip" -@)
      ;;
    *)
      chmod 755 "$d"/bin/*   # npm pack may not keep the executable bit
      if [ -n "$GTAR" ]; then
        "$GTAR" --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$d" -cf - . | gzip -9n > "$OUT/mosio-$p.tar.gz"
      else
        # bsdtar (macOS) has no --sort/--mtime: feed it a sorted file list so the member order is still stable
        (cd "$d" && find . -mindepth 1 | LC_ALL=C sort | tar --no-recursion --uid 0 --gid 0 --numeric-owner -cf - -T -) | gzip -9n > "$OUT/mosio-$p.tar.gz"
      fi
      ;;
  esac
done

(cd "$OUT" && for f in mosio-linux-x64.tar.gz mosio-darwin-arm64.tar.gz mosio-darwin-x64.tar.gz mosio-win32-x64.zip; do $SHA "$f"; done > SHA256SUMS)
(cd "$OUT" && ls -l mosio-*.tar.gz mosio-*.zip SHA256SUMS && echo && cat SHA256SUMS)
