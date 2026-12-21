#!/usr/bin/env bash
# Provision the `mosio-engine-ci` E2B template: Debian 13 + the pinned Mosio toolchain + Node/Playwright deps.
# Idempotent: safe to re-run in the template build, in a live sandbox, or on any Debian 13 (trixie) x86_64 host as root.
#
#   provision.sh <src>   # <src> holds toolchain.lock.json, rust-toolchain.toml and scripts/bootstrap.sh
#
# Layout it leaves behind:
#   /opt/mosio                 MOSIO_HOME (chrome-headless-shell, GSAP), world-readable
#   /usr/local/cargo, /usr/local/rustup   Rust toolchain from toolchain.lock.json (CARGO_HOME / RUSTUP_HOME)
#   /usr/local/bin/{node,npm,npx}         Node.js (pinned below) + npm
#   /etc/profile.d/mosio-ci.sh            environment for login shells
#   /etc/mosio-ci/versions.txt            what was installed
#   user `mosio`                          unprivileged user for Chromium's sandbox (scripts/as-user.sh)
#   bubblewrap                            for jailed runs (needs unprivileged user namespaces; see check.sh)
set -euo pipefail

SRC="${1:?usage: provision.sh <dir with toolchain.lock.json and scripts/bootstrap.sh>}"
NODE_VERSION=22.23.5
NODE_SHA256=cdeb8670a0c81f51b4dc4ac61919f9b1ad917b304bf8221eb939570663d240f8   # node-v22.23.5-linux-x64.tar.xz
NPM_VERSION=11.21.3
PLAYWRIGHT_VERSION=1.65.1   # only its `install-deps` list is used; browsers come with each package's own Playwright

[ "$(id -u)" -eq 0 ] || { echo "provision.sh must run as root" >&2; exit 1; }
log() { printf '[provision] %s\n' "$*" >&2; }

export DEBIAN_FRONTEND=noninteractive
export MOSIO_HOME=/opt/mosio CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup
export PATH="/usr/local/cargo/bin:/usr/local/bin:$PATH"

# ---------- base tools ----------
apt-get update -qq
apt-get install -y -qq --no-install-recommends \
  build-essential cmake clang libclang-dev pkg-config git git-lfs curl ca-certificates jq xz-utils unzip procps time sudo less bubblewrap >/dev/null
log "base packages installed"

# ---------- unprivileged user (Chromium keeps its sandbox on only when not root) ----------
id mosio >/dev/null 2>&1 || useradd -m -s /bin/bash mosio
log "user mosio: $(id mosio)"

# ---------- pinned toolchain: FFmpeg, fonts, Chromium libs, chrome-headless-shell, GSAP, Rust ----------
"$SRC/scripts/bootstrap.sh"
rver=$(jq -r .rust.toolchain "$SRC/toolchain.lock.json")
rustup default "$rver" >/dev/null
rm -rf "$MOSIO_HOME/downloads"
chmod -R a+rX "$MOSIO_HOME" "$CARGO_HOME" "$RUSTUP_HOME"

# ---------- Node.js + npm ----------
if [ "$(node --version 2>/dev/null)" != "v$NODE_VERSION" ]; then
  t="$(mktemp -d)"
  curl -fsSL --retry 3 -o "$t/node.tar.xz" "https://nodejs.org/dist/v$NODE_VERSION/node-v$NODE_VERSION-linux-x64.tar.xz"
  echo "$NODE_SHA256  $t/node.tar.xz" | sha256sum -c --quiet - || { echo "node tarball SHA-256 mismatch" >&2; exit 1; }
  tar -xJf "$t/node.tar.xz" -C /usr/local --strip-components=1 --exclude='*/CHANGELOG.md' --exclude='*/README.md' --exclude='*/LICENSE'
  rm -rf "$t"
fi
[ "$(npm --version)" = "$NPM_VERSION" ] || npm install -g --no-fund --no-audit "npm@$NPM_VERSION" >/dev/null
log "node $(node --version), npm $(npm --version)"

# ---------- Playwright system dependencies (Chromium) ----------
mark=/var/lib/mosio-ci/playwright-deps-$PLAYWRIGHT_VERSION
if [ ! -f "$mark" ]; then
  npx -y "playwright@$PLAYWRIGHT_VERSION" install-deps chromium
  mkdir -p "$(dirname "$mark")" && touch "$mark"
fi
log "playwright $PLAYWRIGHT_VERSION system deps (chromium) present"

# ---------- environment for login shells ----------
cat > /etc/profile.d/mosio-ci.sh <<'EOF'
export MOSIO_HOME=/opt/mosio CARGO_HOME=/usr/local/cargo RUSTUP_HOME=/usr/local/rustup
case ":$PATH:" in *:/usr/local/cargo/bin:*) ;; *) export PATH="/usr/local/cargo/bin:$PATH" ;; esac
EOF
chmod 644 /etc/profile.d/mosio-ci.sh

mkdir -p /etc/mosio-ci /work
{
  echo "os: $(. /etc/os-release && echo "$PRETTY_NAME") $(cat /etc/debian_version)"
  echo "rust: $(rustc --version)"
  echo "ffmpeg: $(ffmpeg -hide_banner -version | head -1)"
  echo "ffmpeg_buildconf_sha256: $(ffmpeg -hide_banner -buildconf | sha256sum | cut -d' ' -f1)"
  echo "chrome-headless-shell: $(jq -r .chrome_headless_shell.version "$SRC/toolchain.lock.json")"
  echo "node: $(node --version)"
  echo "npm: $(npm --version)"
  echo "playwright-deps: $PLAYWRIGHT_VERSION (chromium)"
  echo "bubblewrap: $(bwrap --version)"
} > /etc/mosio-ci/versions.txt
cat /etc/mosio-ci/versions.txt >&2

apt-get clean && rm -rf /var/lib/apt/lists/*
log "done"
