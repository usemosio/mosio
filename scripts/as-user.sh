#!/usr/bin/env bash
# Run a command as the unprivileged `mosio` user (Chromium keeps its sandbox on only when not root).
# Copies fixtures into a writable work dir once. Usage: scripts/as-user.sh '<command>' (cwd = repo)
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
if [ "$(id -u)" -ne 0 ]; then exec bash -c "cd '$REPO' && $1"; fi
id mosio >/dev/null 2>&1 || useradd -m mosio
chmod o+rx "$REPO" "$(dirname "$REPO")" 2>/dev/null || true
exec runuser -u mosio -- env HOME=/home/mosio MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}" MOSIO_LOCK="$REPO/toolchain.lock.json" MOSIO_QUALITY="${MOSIO_QUALITY:-}" \
  PATH="$REPO/target/release:/usr/local/bin:/usr/bin:/bin" bash -c "cd /home/mosio && $1"
