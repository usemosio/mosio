#!/usr/bin/env bash
# Pinned Node.js for the media UI workspace (npm, Vite, Vitest, Playwright run only in a sandbox/container).
# Installs into $MOSIO_HOME/node (git-ignored). SHA-256 from https://nodejs.org/dist/v24.22.3/SHASUMS256.txt
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
VER=v24.22.3
SHA=4f2b175a6d53a5c617a80dba2676238a0688cef28c6da4eba35c7d844e66fcfb
DEST="$MOSIO_HOME/node/node-$VER-linux-x64"
if [ -x "$DEST/bin/node" ]; then echo "[node] $VER present"; exit 0; fi
mkdir -p "$MOSIO_HOME/downloads" "$MOSIO_HOME/node"
T="$MOSIO_HOME/downloads/node-$VER-linux-x64.tar.xz"
[ -f "$T" ] && [ "$(sha256sum "$T" | cut -d' ' -f1)" = "$SHA" ] || curl -fsSL --retry 3 -o "$T" "https://nodejs.org/dist/$VER/node-$VER-linux-x64.tar.xz"
[ "$(sha256sum "$T" | cut -d' ' -f1)" = "$SHA" ] || { echo "[node] SHA-256 mismatch" >&2; exit 1; }
tar -xJf "$T" -C "$MOSIO_HOME/node"
echo "[node] installed $DEST"
