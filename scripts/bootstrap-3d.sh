#!/usr/bin/env bash
# Optional 3D toolchain: headless GL/Vulkan userspace (Mesa llvmpipe/lavapipe), Xvfb,
# bubblewrap for restricted Blender runs, and the pinned Blender tarball from toolchain.lock.json.
# Idempotent; run after scripts/bootstrap.sh (root or sudo). Installs Blender into $MOSIO_HOME/blender/.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
LOCK="$REPO/toolchain.lock.json"
MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
SUDO=""; [ "$(id -u)" -ne 0 ] && SUDO="sudo"
log() { printf '[bootstrap-3d] %s\n' "$*" >&2; }
die() { printf '[bootstrap-3d] ERROR: %s\n' "$*" >&2; exit 1; }
sha256_of() { sha256sum "$1" | cut -d' ' -f1; }

if [ "${SKIP_APT:-0}" != "1" ]; then
  mapfile -t pkgs < <(jq -r '.blender.headless_packages[]' "$LOCK")
  pkgs+=(xz-utils mesa-utils vulkan-tools)
  log "apt: ${pkgs[*]}"
  $SUDO apt-get update -qq
  $SUDO apt-get install -y -qq --no-install-recommends "${pkgs[@]}" >/dev/null
fi

ver=$(jq -r .blender.version "$LOCK")
url=$(jq -r .blender.url "$LOCK")
sha=$(jq -r .blender.tarball_sha256 "$LOCK")
rel=$(jq -r .blender.binary_relpath "$LOCK")
dest="$MOSIO_HOME/blender"
if [ -x "$dest/$rel" ] && [ -f "$dest/.verified-$ver" ]; then
  log "blender $ver already installed"
else
  mkdir -p "$MOSIO_HOME/downloads" "$dest"
  t="$MOSIO_HOME/downloads/$(basename "$url")"
  [ -f "$t" ] && [ "$(sha256_of "$t")" = "$sha" ] || curl -fsSL --retry 3 -o "$t" "$url"
  [ "$(sha256_of "$t")" = "$sha" ] || die "blender tarball SHA-256 mismatch for $url"
  tar -xJf "$t" -C "$dest"
  [ -x "$dest/$rel" ] || die "blender binary missing at $dest/$rel"
  touch "$dest/.verified-$ver"
  log "blender $ver installed at $dest/$rel"
fi
chmod -R o+rX "$MOSIO_HOME" 2>/dev/null || true
log "done"
