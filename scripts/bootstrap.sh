#!/usr/bin/env bash
# Install the pinned toolchain from toolchain.lock.json on Debian 13 (trixie), x86_64.
# Idempotent. Works in Daytona, in the Dockerfile, or on any trixie host (run as root or with sudo).
#
#   scripts/bootstrap.sh            # apt packages + browser + optional libs + rust toolchain
#   APT_ONLY=1 scripts/bootstrap.sh # only the apt packages (needs root or sudo); the rest then needs no privileges
#   SKIP_APT=1 scripts/bootstrap.sh # only browser + libs (host already has the packages)
#   STATIC_FALLBACK=1 scripts/bootstrap.sh  # non-Debian-13 host (e.g. Ubuntu 24.04): when the pinned apt versions are
#                                   # missing, install unversioned apt packages + the pinned static FFmpeg and Inter
#                                   # into $MOSIO_HOME (needs node); then export MOSIO_HOME
#   scripts/bootstrap.sh --cutout   # also the ONNX Runtime and the MODNet model for `mosio media cutout`
#                                   # (--cutout-objects adds BiRefNet_lite, 224 MB, for single images)
#
# Installs into $MOSIO_HOME (default: <repo>/.mosio-home, git-ignored):
#   $MOSIO_HOME/browsers/chrome-headless-shell-<ver>/...   (verified SHA-256, zip and binary)
#   $MOSIO_HOME/lib/gsap@<ver>/gsap.min.js                 (optional library, verified SHA-256)
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
LOCK="$REPO/toolchain.lock.json"
MOSIO_HOME="${MOSIO_HOME:-$REPO/.mosio-home}"
SUDO=""; [ "$(id -u)" -ne 0 ] && SUDO="sudo"

log() { printf '[bootstrap] %s\n' "$*" >&2; }
die() { printf '[bootstrap] ERROR: %s\n' "$*" >&2; exit 1; }

# ---------- apt packages (exact versions) ----------
if [ "${SKIP_APT:-0}" != "1" ]; then
  command -v jq >/dev/null 2>&1 || { $SUDO apt-get update -qq; $SUDO apt-get install -y -qq jq >/dev/null; }
  pkgs=()
  for section in ffmpeg fonts; do
    while IFS=$'\t' read -r name ver; do pkgs+=("$name=$ver"); done \
      < <(jq -r ".${section}.packages | to_entries[] | [.key, .value] | @tsv" "$LOCK")
  done
  # unversioned helpers (not part of any output; versions recorded by `mosio doctor`)
  pkgs+=(ca-certificates curl unzip fontconfig python3 build-essential pkg-config procps time)
  # Chromium runtime libraries, from the CfT deb.deps list
  pkgs+=(libnss3 libatk1.0-0t64 libatk-bridge2.0-0t64 libcups2t64 libdrm2 libxkbcommon0 libxcomposite1
         libxdamage1 libxfixes3 libxrandr2 libgbm1 libpango-1.0-0 libcairo2 libasound2t64 libxshmfence1 libdbus-1-3)
  log "apt: ${pkgs[*]}"
  $SUDO apt-get update -qq
  if ! $SUDO apt-get install -y -qq --no-install-recommends "${pkgs[@]}" >/dev/null; then
    # Not Debian 13 (Ubuntu, another release): the pinned Debian FFmpeg and Inter are not in this host's apt.
    # STATIC_FALLBACK=1 installs the unversioned packages from this host and the pinned static FFmpeg and Inter (the
    # npm install's toolchain, SHA-256 checked, accepted by `mosio doctor`) into $MOSIO_HOME instead.
    [ "${STATIC_FALLBACK:-0}" = "1" ] || die "pinned package versions unavailable. Point apt at $(jq -r .os.apt_snapshot_fallback "$LOCK") and retry, or rerun with STATIC_FALLBACK=1 to use the pinned static FFmpeg and Inter (renders are then not byte-comparable with a Debian 13 host)."
    unpinned=(); for p in "${pkgs[@]}"; do case "$p" in *=*) ;; *) unpinned+=("$p") ;; esac; done
    $SUDO apt-get install -y -qq --no-install-recommends "${unpinned[@]}" >/dev/null || die "apt-get install failed for: ${unpinned[*]}"
    STATIC_TOOLCHAIN=1
  fi
fi
if [ "${STATIC_TOOLCHAIN:-0}" = "1" ] || [ "${STATIC_FALLBACK:-0}" = "1" ] && [ "${APT_ONLY:-0}" != "1" ]; then
  # The static FFmpeg, Inter and Noto Color Emoji (toolchain.lock.json ffmpeg.static, fonts.download, fonts.emoji) are
  # fetched by the native `mosio setup`, which needs the built binary: scripts/install.sh runs it after the build when
  # this marker is there. Without install.sh, run `MOSIO_HOME=$MOSIO_HOME mosio setup --no-browser` after building.
  mkdir -p "$MOSIO_HOME" && : > "$MOSIO_HOME/.static-toolchain"
  log "static FFmpeg and fonts: fetched by \`mosio setup --no-browser\` after the build (scripts/install.sh does it)"
  log "set MOSIO_HOME=$MOSIO_HOME in your shell so mosio uses them (mosio reads ffmpeg/bin and fontconfig from \$MOSIO_HOME)"
fi
command -v jq >/dev/null 2>&1 || die "jq is required"
# APT_ONLY=1: system packages only (the root step of scripts/install.sh); the browser and Rust are installed afterwards as the user
[ "${APT_ONLY:-0}" != "1" ] || { log "done (apt only)"; exit 0; }

sha256_of() { sha256sum "$1" | cut -d' ' -f1; }

# ---------- chrome-headless-shell (unmodified Chrome for Testing) ----------
ver=$(jq -r .chrome_headless_shell.version "$LOCK")
url=$(jq -r .chrome_headless_shell.url "$LOCK")
zip_sha=$(jq -r .chrome_headless_shell.zip_sha256 "$LOCK")
bin_rel=$(jq -r .chrome_headless_shell.binary_relpath "$LOCK")
bin_sha=$(jq -r .chrome_headless_shell.binary_sha256 "$LOCK")
dest="$MOSIO_HOME/browsers/chrome-headless-shell-$ver"
if [ -x "$dest/$bin_rel" ] && [ "$(sha256_of "$dest/$bin_rel")" = "$bin_sha" ]; then
  log "chrome-headless-shell $ver already installed"
else
  mkdir -p "$MOSIO_HOME/downloads" "$dest"
  z="$MOSIO_HOME/downloads/chrome-headless-shell-$ver-linux64.zip"
  if ! { [ -f "$z" ] && [ "$(sha256_of "$z")" = "$zip_sha" ]; }; then
    # url first, then each lock mirror; the zip SHA-256 decides which source is accepted
    for u in "$url" $(jq -r '.chrome_headless_shell.mirrors[]?' "$LOCK"); do
      curl -fsSL --retry 3 -o "$z" "$u" 2>/dev/null && [ "$(sha256_of "$z")" = "$zip_sha" ] && break
      log "chrome-headless-shell: $u failed or did not match, trying the next source"
      rm -f "$z"
    done
  fi
  [ -f "$z" ] && [ "$(sha256_of "$z")" = "$zip_sha" ] || die "chrome-headless-shell zip: no source gave the pinned SHA-256"
  rm -rf "$dest" && mkdir -p "$dest" && unzip -q "$z" -d "$dest"
  [ "$(sha256_of "$dest/$bin_rel")" = "$bin_sha" ] || die "binary SHA-256 mismatch after unzip"
  log "chrome-headless-shell $ver installed at $dest"
fi

# ---------- AppArmor and user namespaces (Ubuntu 23.10+): the sandbox stays on, so say what it needs ----------
# Prints the profile and the sudo commands when the host restricts user namespaces and the browser cannot start its
# sandbox. Nothing is changed unless MOSIO_INSTALL_APPARMOR=yes. scripts/install.sh asks instead (and sets MOSIO_APPARMOR_SKIP).
if [ "${MOSIO_APPARMOR_SKIP:-0}" != "1" ] && [ -f "$REPO/scripts/lib/apparmor-userns.sh" ]; then
  # shellcheck source=lib/apparmor-userns.sh
  . "$REPO/scripts/lib/apparmor-userns.sh"
  if [ "${MOSIO_INSTALL_APPARMOR:-}" = "yes" ]; then aa_setup "$dest/$bin_rel" yes || true; else aa_setup "$dest/$bin_rel" no || true; fi
fi

# ---------- optional libraries (GSAP adapter) ----------
for libname in $(jq -r '.libraries | keys[]' "$LOCK"); do
  lver=$(jq -r ".libraries[\"$libname\"].version" "$LOCK")
  out="$MOSIO_HOME/lib/$libname@$lver"
  fname=$(jq -r ".libraries[\"$libname\"].file_at // empty" "$LOCK"); [ -n "$fname" ] || fname=$(basename "$(jq -r ".libraries[\"$libname\"].file_in_tarball" "$LOCK")")
  fsha=$(jq -r ".libraries[\"$libname\"].file_sha256" "$LOCK")
  if [ -f "$out/$fname" ] && [ "$(sha256_of "$out/$fname")" = "$fsha" ]; then log "$libname@$lver present"; continue; fi
  t="$MOSIO_HOME/downloads/$libname-$lver.tgz"
  # the downloads dir may not exist (created only on the browser path, and images delete it after install)
  mkdir -p "$MOSIO_HOME/downloads"
  curl -fsSL --retry 3 -o "$t" "$(jq -r ".libraries[\"$libname\"].tarball" "$LOCK")"
  [ "$(sha256_of "$t")" = "$(jq -r ".libraries[\"$libname\"].tarball_sha256" "$LOCK")" ] || die "$libname tarball SHA-256 mismatch"
  if [ "$(jq -r ".libraries[\"$libname\"].extract_dirs // empty" "$LOCK")" != "" ]; then
    # whole-tree library (e.g. three: build/ + examples/jsm/), layout kept below the package root
    mkdir -p "$out" && tar -xzf "$t" -C "$out" --strip-components=1 $(jq -r ".libraries[\"$libname\"].extract_dirs[]" "$LOCK")
  else
    mkdir -p "$out" && tar -xzf "$t" -C "$out" --strip-components=2 "$(jq -r ".libraries[\"$libname\"].file_in_tarball" "$LOCK")"
  fi
  [ "$(sha256_of "$out/$fname")" = "$fsha" ] || die "$libname file SHA-256 mismatch"
  log "$libname@$lver installed at $out"
done

# ---------- optional cutout toolchain (ONNX Runtime + models), verified by SHA-256 ----------
WITH_CUTOUT="${WITH_CUTOUT:-0}"; WITH_OBJECTS="${WITH_OBJECTS:-0}"
for arg in "$@"; do
  case "$arg" in --cutout) WITH_CUTOUT=1 ;; --cutout-objects) WITH_CUTOUT=1; WITH_OBJECTS=1 ;; esac
done
if [ "$WITH_CUTOUT" = "1" ] && jq -e .cutout "$LOCK" >/dev/null 2>&1; then
  rt_ver=$(jq -r .cutout.runtime.version "$LOCK"); rt_name=$(jq -r .cutout.runtime.name "$LOCK")
  rt_member=$(jq -r .cutout.runtime.member "$LOCK")
  rt_dir="$MOSIO_HOME/cutout/runtime/$rt_name-$rt_ver"; rt_file="$rt_dir/$(basename "$rt_member")"
  if [ -f "$rt_file" ] && [ "$(sha256_of "$rt_file")" = "$(jq -r .cutout.runtime.file_sha256 "$LOCK")" ]; then
    log "cutout runtime $rt_name@$rt_ver present"
  else
    mkdir -p "$rt_dir" "$MOSIO_HOME/downloads"
    a="$MOSIO_HOME/downloads/$rt_name-$rt_ver.nupkg"
    curl -fsSL --proto '=https' --retry 3 -o "$a" "$(jq -r .cutout.runtime.url "$LOCK")"
    [ "$(sha256_of "$a")" = "$(jq -r .cutout.runtime.archive_sha256 "$LOCK")" ] || die "$rt_name archive SHA-256 mismatch"
    unzip -p "$a" "$rt_member" > "$rt_dir/.download.so"
    [ "$(sha256_of "$rt_dir/.download.so")" = "$(jq -r .cutout.runtime.file_sha256 "$LOCK")" ] || { rm -f "$rt_dir/.download.so"; die "$rt_name library SHA-256 mismatch"; }
    mv "$rt_dir/.download.so" "$rt_file"; rm -f "$a"
    log "cutout runtime $rt_name@$rt_ver installed at $rt_dir"
  fi
  for id in $(jq -r '.cutout.models[] | select(.optional | not) | .id' "$LOCK") $( [ "$WITH_OBJECTS" = "1" ] && jq -r '.cutout.models[] | select(.optional) | .id' "$LOCK" ); do
    m_file=$(jq -r ".cutout.models[] | select(.id==\"$id\") | .file" "$LOCK"); m_sha=$(jq -r ".cutout.models[] | select(.id==\"$id\") | .sha256" "$LOCK")
    m_dir="$MOSIO_HOME/cutout/models/$id"
    if [ -f "$m_dir/$m_file" ] && [ "$(sha256_of "$m_dir/$m_file")" = "$m_sha" ]; then log "cutout model $id present"; continue; fi
    mkdir -p "$m_dir"
    curl -fsSL --proto '=https' --retry 3 -o "$m_dir/.download.onnx" "$(jq -r ".cutout.models[] | select(.id==\"$id\") | .url" "$LOCK")"
    [ "$(sha256_of "$m_dir/.download.onnx")" = "$m_sha" ] || { rm -f "$m_dir/.download.onnx"; die "cutout model $id SHA-256 mismatch"; }
    mv "$m_dir/.download.onnx" "$m_dir/$m_file"
    log "cutout model $id installed at $m_dir"
  done
fi

# ---------- Rust toolchain (rust-toolchain.toml pins the version) ----------
if [ "${SKIP_RUST:-0}" != "1" ]; then
  rver=$(jq -r .rust.toolchain "$LOCK")
  if ! command -v rustup >/dev/null 2>&1; then
    [ -f "${CARGO_HOME:-$HOME/.cargo}/env" ] && . "${CARGO_HOME:-$HOME/.cargo}/env"
  fi
  if ! command -v rustup >/dev/null 2>&1; then
    curl -fsSL --proto '=https' --tlsv1.2 https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain "$rver"
    . "${CARGO_HOME:-$HOME/.cargo}/env"
  fi
  rustup toolchain install "$rver" --profile minimal -c rustfmt -c clippy >/dev/null
  log "rust $(rustc +"$rver" --version)"
fi

log "done. MOSIO_HOME=$MOSIO_HOME"
