#!/bin/sh
# Install the native `mosio` (no Node needed): download the platform archive from GitHub Releases, check its SHA-256 against
# the release's SHA256SUMS, unpack it, put `mosio` on PATH and run `mosio setup` (Chromium, FFmpeg, fonts, scene libraries).
# The archive is the same content as the @usemosio/cli-<platform> npm package: bin/mosio, bin/mosio-agent, the toolchain lock, the
# kit (skills, primitives) and the built Studio. mosio finds them next to its executable, so they stay together.
#   curl -fsSL https://mosio.me/install | sh
# (mosio.me/install and /install.sh serve this file from the main branch of usemosio/mosio, as plain text)
# MOSIO_VERSION=v0.1.0   a release tag (default: the version npm calls latest, else the latest GitHub release)
# MOSIO_INSTALL_DIR=...  where the commands are linked (default: ~/.local/bin)
# MOSIO_KIT_DIR=...      where the archive is unpacked (default: ~/.local/share/mosio/kit)
# MOSIO_SKIP_SETUP=1     only install, skip `mosio setup`
# MOSIO_REQUIRE_SIGNATURE=1  stop unless the release's signature is checked (needs gh or cosign; see below)
#
# Signature: a release made by the release workflow carries mosio.sigstore.json, a keyless Sigstore build-provenance
# attestation of its archives, signed by usemosio/mosio's own workflow. When `gh` (signed in) or `cosign` is installed the
# archive is checked against it and a mismatch stops the install; without either, only the SHA-256 is checked and a
# note says so. Nothing to set up either way.
set -eu

REPO=usemosio/mosio
DIR=${MOSIO_INSTALL_DIR:-$HOME/.local/bin}
KIT=${MOSIO_KIT_DIR:-$HOME/.local/share/mosio/kit}
# absolute, so the command links point at the kit whatever the working directory
case $DIR in /*) ;; *) DIR=$(pwd)/$DIR ;; esac
case $KIT in /*) ;; *) KIT=$(pwd)/$KIT ;; esac

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) PLATFORM=linux-x64 ;;
  Darwin-arm64) PLATFORM=darwin-arm64 ;;
  Darwin-x86_64) PLATFORM=darwin-x64 ;;
  *) echo "mosio: $(uname -s) $(uname -m) is not supported (Linux x86-64, macOS; Windows: install.ps1)" >&2; exit 1 ;;
esac
ASSET=mosio-$PLATFORM.tar.gz

VERSION=${MOSIO_VERSION:-}
FROM_NPM=""
if [ -z "$VERSION" ]; then
  # the version npm calls latest (GitHub's "latest release" ignores prereleases); when that release has no assets here,
  # the download below falls back to GitHub's latest release
  VERSION=$(curl -fsSL https://registry.npmjs.org/@usemosio%2fcli/latest 2>/dev/null | grep -o '"version":"[^"]*"' | head -n 1 | cut -d '"' -f 4 || true)
  [ -z "$VERSION" ] || FROM_NPM=1
fi
if [ -n "$VERSION" ]; then
  case "$VERSION" in v*) ;; *) VERSION=v$VERSION ;; esac
  BASE=https://github.com/$REPO/releases/download/$VERSION
else
  BASE=https://github.com/$REPO/releases/latest/download
fi

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

echo "mosio: downloading $ASSET${VERSION:+ ($VERSION)}"
if ! curl -fsSL "$BASE/$ASSET" -o "$TMP/$ASSET"; then
  [ -n "$FROM_NPM" ] || { echo "mosio: could not download $BASE/$ASSET (does that release have assets? try: npm i -g @usemosio/cli)" >&2; exit 1; }
  echo "mosio: $VERSION has no $ASSET here; using the latest GitHub release"
  VERSION=""; BASE=https://github.com/$REPO/releases/latest/download
  curl -fsSL "$BASE/$ASSET" -o "$TMP/$ASSET" || { echo "mosio: could not download $BASE/$ASSET (try: npm i -g @usemosio/cli)" >&2; exit 1; }
fi
curl -fsSL "$BASE/SHA256SUMS" -o "$TMP/SHA256SUMS" || { echo "mosio: could not download $BASE/SHA256SUMS" >&2; exit 1; }

WANT=$(awk -v f="$ASSET" '$2 == f || $2 == "*" f { print $1; exit }' "$TMP/SHA256SUMS")
[ -n "$WANT" ] || { echo "mosio: $ASSET is not listed in SHA256SUMS" >&2; exit 1; }
if command -v sha256sum >/dev/null 2>&1; then GOT=$(sha256sum "$TMP/$ASSET" | awk '{print $1}'); else GOT=$(shasum -a 256 "$TMP/$ASSET" | awk '{print $1}'); fi
if [ "$GOT" != "$WANT" ]; then
  echo "mosio: SHA-256 mismatch for $ASSET: got $GOT, SHA256SUMS says $WANT" >&2
  exit 1
fi

# The checksum comes from the same release as the archive, so it only proves the download is whole. The attestation proves
# the archive was built by this repository's release workflow.
WORKFLOW=$REPO/.github/workflows/npm-package.yml
SIGNED=""
if curl -fsSL "$BASE/mosio.sigstore.json" -o "$TMP/mosio.sigstore.json" 2>/dev/null; then
  if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    gh attestation verify "$TMP/$ASSET" --repo "$REPO" --signer-workflow "$WORKFLOW" --bundle "$TMP/mosio.sigstore.json" >/dev/null 2>&1 \
      || { echo "mosio: $ASSET does not match the release's signature (gh attestation verify failed); not installing" >&2; exit 1; }
    SIGNED=gh
  elif command -v cosign >/dev/null 2>&1; then
    cosign verify-blob-attestation --bundle "$TMP/mosio.sigstore.json" --type slsaprovenance1 \
      --certificate-oidc-issuer https://token.actions.githubusercontent.com \
      --certificate-identity-regexp "^https://github\.com/$REPO/\.github/workflows/npm-package\.yml@refs/(heads/main|tags/v.*)\$" \
      "$TMP/$ASSET" >/dev/null 2>&1 \
      || { echo "mosio: $ASSET does not match the release's signature (cosign verify-blob-attestation failed); not installing" >&2; exit 1; }
    SIGNED=cosign
  fi
fi
if [ -n "$SIGNED" ]; then
  echo "mosio: signature checked ($SIGNED): built by $WORKFLOW"
elif [ "${MOSIO_REQUIRE_SIGNATURE:-}" = 1 ]; then
  echo "mosio: MOSIO_REQUIRE_SIGNATURE=1 but the signature could not be checked (the release has no mosio.sigstore.json, or neither gh nor cosign is installed)" >&2
  exit 1
else
  echo "mosio: SHA-256 checked (install gh or cosign to also check the release signature)"
fi

# unpack next to the final place, then swap, so a failed download or unpack never leaves a half-installed kit
mkdir -p "$(dirname "$KIT")" "$DIR"
STAGE=$(mktemp -d "$KIT.new.XXXXXX")
trap 'rm -rf "$TMP" "$STAGE"' EXIT INT TERM
tar -xzf "$TMP/$ASSET" -C "$STAGE"
[ -x "$STAGE/bin/mosio" ] || { echo "mosio: $ASSET has no bin/mosio" >&2; exit 1; }
rm -rf "$KIT.old"
[ ! -e "$KIT" ] || mv "$KIT" "$KIT.old"
mv "$STAGE" "$KIT"
rm -rf "$KIT.old"

for b in mosio mosio-agent; do
  [ -x "$KIT/bin/$b" ] || continue
  ln -sf "$KIT/bin/$b" "$DIR/$b"
done
echo "mosio: installed $DIR/mosio -> $KIT/bin/mosio"

case ":$PATH:" in
  *":$DIR:"*) ;;
  *) echo "mosio: add $DIR to your PATH, e.g.  echo 'export PATH=\"$DIR:\$PATH\"' >> ~/.profile" >&2 ;;
esac

if [ "${MOSIO_SKIP_SETUP:-}" != 1 ]; then
  "$DIR/mosio" setup
fi
