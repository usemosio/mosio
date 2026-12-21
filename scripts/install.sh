#!/usr/bin/env bash
# Install Mosio and wire it into your agent CLIs (Claude Code, Codex, Cursor) over MCP.
#
#   From a checkout:   scripts/install.sh [options]
#   Piped (no checkout yet; the repository to clone is named by you, there is no default):
#       curl -fsSL <url-of-this-script> | MOSIO_REPO=<git-url> bash -s -- [options]
#       (read the script first: curl -fsSL <url> -o install.sh && less install.sh && bash install.sh)
#
# Nothing runs until the whole file has arrived (everything is inside main(), called on the last line), and nothing
# privileged runs before you confirm (--yes skips the question). It asks on /dev/tty, so it works when piped.
#
# What it does, in order (each step is skipped when already done, so it is safe to run again):
#   1. installs the pinned toolchain with scripts/bootstrap.sh (apt packages, Chromium, Rust; needs root or sudo)
#   2. builds `mosio` and `mosio-agent` (cargo build --release --locked), or unpacks a prebuilt archive
#   3. builds the Studio (npm ci && npm run build:studio; the pinned Node from scripts/bootstrap-node.sh when no
#      Node 22.12+ is on PATH), so `mosio studio DIR` works; skipped with --no-studio or for a --download archive
#      (the Chromium sandbox is off by default. With MOSIO_SANDBOX=1 or --apparmor yes|ask, on Ubuntu 23.10+ and other
#      hosts where AppArmor restricts unprivileged user namespaces, it also offers an AppArmor profile for the pinned
#      Chromium so the sandbox can start; it asks before using sudo; see --apparmor)
#   4. links both into ~/.local/bin
#   5. runs `mosio mcp install --client all --dry-run`, shows what it would change, asks, then applies it
#
# Options:
#   --yes                 do not ask before changing agent configs
#   --client C            claude | codex | cursor | antigravity | all   (default all: the clients found on this machine)
#   --scope S             user | project                  (default user; project writes into the current directory)
#   --prefix DIR          where a piped install keeps the clone and build (default ~/.local/share/mosio)
#   --skip-toolchain      do not run bootstrap.sh (toolchain already installed)
#   --apparmor yes|no|ask install the AppArmor profile that lets Chromium's sandbox start where the kernel restricts
#                         user namespaces. Only runs when the sandbox is wanted (MOSIO_SANDBOX=1 or this flag with yes|ask);
#                         otherwise skipped with one line. Also MOSIO_INSTALL_APPARMOR. no: print the commands instead
#   --no-mcp              install and build only; do not touch agent configs
#   --no-recipes          deprecated, does nothing (recipes are part of the mosio-engine skill)
#   --no-studio           do not build the Studio (mosio studio then reports E_STUDIO_NOT_BUILT)
#   --download URL        use a prebuilt archive instead of building: a .tar.gz with bin/mosio, bin/mosio-agent,
#                         toolchain.lock.json and the kit (scripts/, primitives/, skills/); needs --sha256
#   --sha256 HEX          SHA-256 of the archive (required with --download)
# Environment: MOSIO_REPO (git URL, piped installs), MOSIO_REF (branch or tag to clone), MOSIO_HOME (toolchain dir).
#
# Platform: Linux x86-64, Debian 13 (see docs/INSTALL.md). macOS is not supported by this script: use `npm i -g @usemosio/cli` there. The
# MCP wiring itself (`mosio mcp install`) is portable.
set -euo pipefail

log() { printf '[install] %s\n' "$*" >&2; }
die() { printf '[install] ERROR: %s\n' "$*" >&2; exit 1; }

TMP=""
cleanup() { [ -z "$TMP" ] || rm -rf "$TMP"; }
trap cleanup EXIT

usage() {
  cat <<'USAGE'
Install Mosio and wire it into Claude Code, Codex and Cursor over MCP.

  scripts/install.sh [options]
  curl -fsSL <url-of-this-script> | MOSIO_REPO=<git-url> bash -s -- [options]

Options:
  --yes                 do not ask before privileged steps or before changing agent configs
  --client C            claude | codex | cursor | antigravity | all   (default all: the clients found on this machine)
  --scope S             user | project                  (default user; project writes into the current directory)
  --prefix DIR          where a piped install keeps the clone and build (default ~/.local/share/mosio)
  --skip-toolchain      do not run bootstrap.sh (toolchain already installed)
  --apparmor yes|no|ask AppArmor profile for Chromium's sandbox where user namespaces are restricted (skipped unless
                        MOSIO_SANDBOX=1 or this flag is yes|ask; no prints the commands; also MOSIO_INSTALL_APPARMOR)
  --no-mcp              install and build only; do not touch agent configs
  --no-recipes          deprecated, does nothing (recipes are part of the mosio-engine skill)
  --no-studio           do not build the Studio (Node packages from npm); `mosio studio` needs it
  --download URL        use a prebuilt .tar.gz (bin/mosio, bin/mosio-agent, toolchain.lock.json, the kit); needs --sha256
  --sha256 HEX          SHA-256 of the archive
Environment: MOSIO_REPO (git URL, piped installs), MOSIO_REF (branch or tag to clone), MOSIO_HOME (toolchain dir),
             MOSIO_INSTALL_APPARMOR (yes | no | ask).
USAGE
}

# Ask on the terminal (stdin may be the script itself). Without a terminal the answer is no, unless --yes.
confirm() {
  [ "$YES" -eq 1 ] && return 0
  if { : </dev/tty; } 2>/dev/null; then
    local ans=""
    printf '[install] %s [y/N] ' "$1" >&2
    read -r ans </dev/tty || ans=n
    case "$ans" in y|Y|yes|YES) return 0 ;; *) return 1 ;; esac
  fi
  log "no terminal to ask on; re-run with --yes to approve: $1"
  return 1
}

# Node 22.12+ for the Studio: PATH, else the pinned one scripts/bootstrap-node.sh unpacks under $MOSIO_HOME/node.
node_ok() { "$1" -e 'const [a,b]=process.versions.node.split(".").map(Number);process.exit(a>22||(a===22&&b>=12)?0:1)' 2>/dev/null; }
build_studio() {
  local repo="$1" home="${MOSIO_HOME:-$1/.mosio-home}" node=""
  if command -v node >/dev/null 2>&1 && node_ok node; then node="$(command -v node)"; fi
  if [ -z "$node" ]; then
    log "Studio: no Node 22.12+ on PATH; installing the pinned Node (scripts/bootstrap-node.sh, SHA-256 checked)"
    MOSIO_HOME="$home" "$repo/scripts/bootstrap-node.sh" </dev/null >&2
    node="$(ls -d "$home"/node/node-v*/bin/node 2>/dev/null | sort | tail -1)"
  fi
  [ -n "$node" ] || die "Studio: no Node found after scripts/bootstrap-node.sh (or re-run with --no-studio)"
  log "Studio: npm ci and build (Node $("$node" --version))"
  (cd "$repo" && PATH="$(dirname "$node"):$PATH" npm ci --no-audit --no-fund </dev/null >&2 && PATH="$(dirname "$node"):$PATH" npm run build:studio </dev/null >&2) \
    || die "Studio build failed (re-run with --no-studio to install without it)"
}

# Where AppArmor restricts unprivileged user namespaces (Ubuntu 23.10+), offer the profile that lets the pinned
# Chromium start its sandbox. Never fatal: the answer, or a failure, only changes what is printed.
apparmor_step() {
  local repo="$1" home="${MOSIO_HOME:-$1/.mosio-home}" chrome=""
  if [ ! -f "$repo/scripts/lib/apparmor-userns.sh" ] || ! command -v jq >/dev/null 2>&1; then return 0; fi
  chrome="$home/browsers/chrome-headless-shell-$(jq -r .chrome_headless_shell.version "$repo/toolchain.lock.json")/$(jq -r .chrome_headless_shell.binary_relpath "$repo/toolchain.lock.json")"
  # shellcheck source=lib/apparmor-userns.sh
  . "$repo/scripts/lib/apparmor-userns.sh"
  aa_setup "$chrome" "${MOSIO_INSTALL_APPARMOR:-ask}" </dev/null || true
}

main() {
  local ORIG_ARGS=("$@")
  YES=0; local CLIENT=all SCOPE=user PREFIX="${HOME:-/root}/.local/share/mosio" SKIP_TOOLCHAIN=0 NO_MCP=0 NO_RECIPES=0 NO_STUDIO=0 DL_URL="" DL_SHA=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --yes|-y) YES=1 ;;
      --client) CLIENT="${2:?--client needs a value}"; shift ;;
      --scope) SCOPE="${2:?--scope needs a value}"; shift ;;
      --prefix) PREFIX="${2:?--prefix needs a value}"; shift ;;
      --skip-toolchain) SKIP_TOOLCHAIN=1 ;;
      --apparmor) MOSIO_INSTALL_APPARMOR="${2:?--apparmor needs yes, no or ask}"; shift ;;
      --no-mcp) NO_MCP=1 ;;
      --no-recipes) NO_RECIPES=1 ;;
      --no-studio) NO_STUDIO=1 ;;
      --download) DL_URL="${2:?--download needs a URL}"; shift ;;
      --sha256) DL_SHA="${2:?--sha256 needs a value}"; shift ;;
      -h|--help) usage; return 0 ;;
      *) die "unknown option $1 (see --help)" ;;
    esac
    shift
  done

  case "$(uname -s)" in
    Linux) ;;
    Darwin) die "macOS is not supported by this script. Use npm i -g @usemosio/cli, Linux, or a container: docker build -t mosio ." ;;
    *) die "unsupported OS $(uname -s)" ;;
  esac
  [ "$(uname -m)" = "x86_64" ] || die "only x86-64 is supported (found $(uname -m))"
  command -v curl >/dev/null 2>&1 || die "curl is required"
  # As root the install is split: apt as root, then everything else (build, .mosio-home, links, MCP) as a normal
  # user, so nothing in the checkout ends up root-owned. Preferred: just run this as a normal user (sudo is used for apt).
  local AS_ROOT=0; [ "$(id -u)" -ne 0 ] || AS_ROOT=1

  local BIN_DIR="${HOME:-/root}/.local/bin"
  local here=""
  if [ -n "${BASH_SOURCE[0]:-}" ] && [ -f "${BASH_SOURCE[0]}" ]; then here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"; fi
  local in_checkout=0
  [ -n "$here" ] && [ -f "$here/toolchain.lock.json" ] && [ -f "$here/Cargo.toml" ] && in_checkout=1

  # ---------- what is about to happen, and the question, before anything privileged ----------
  if [ -n "$DL_URL" ]; then
    [ -n "$DL_SHA" ] || die "--download needs --sha256 (the install never runs an unverified binary)"
    command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required"
    log "plan: download $DL_URL, verify its SHA-256, unpack under $PREFIX/dist, link mosio and mosio-agent into $BIN_DIR"
    confirm "download and unpack this archive?" || die "stopped before downloading"
  else
    local steps="build mosio and mosio-agent (cargo, release), link them into $BIN_DIR"
    [ "$NO_STUDIO" -eq 1 ] || steps="$steps; build the Studio (npm ci installs its packages from the npm registry)"
    [ "$in_checkout" -eq 1 ] || steps="clone ${MOSIO_REPO:-<MOSIO_REPO>} into $PREFIX/src; $steps"
    if [ "$SKIP_TOOLCHAIN" -eq 0 ]; then
      log "plan: install the pinned toolchain with scripts/bootstrap.sh. That step"
      log "  - runs apt-get install for pinned ffmpeg, x264, font and Chromium runtime packages (uses sudo unless you are root)"
      log "  - downloads Chromium (checked against a SHA-256) into \$MOSIO_HOME or the checkout"
      log "  - installs the Rust toolchain through rustup (downloads and runs https://sh.rustup.rs as you)"
      log "then: $steps"
      confirm "run the toolchain step with these privileges and downloads?" || die "stopped before the toolchain step (use --skip-toolchain if it is already installed)"
    else
      log "plan: $steps"
      [ "$in_checkout" -eq 1 ] || confirm "clone and build?" || die "stopped before cloning"
    fi
  fi

  if [ "$AS_ROOT" -eq 1 ] && [ -z "${MOSIO_INSTALL_AS_USER:-}" ]; then
    [ "$in_checkout" -eq 1 ] && [ -z "$DL_URL" ] || die "running as root: run this as a normal user instead (it uses sudo only for apt), or run it from a checkout so it can drop to one"
    local U="${SUDO_USER:-mosio}"
    [ "$U" != root ] || U=mosio
    id "$U" >/dev/null 2>&1 || useradd -m "$U"
    local UHOME; UHOME="$(getent passwd "$U" | cut -d: -f6)"
    if [ "$SKIP_TOOLCHAIN" -eq 0 ]; then
      log "as root: installing system packages only (apt), the rest runs as user $U"
      APT_ONLY=1 "$here/scripts/bootstrap.sh" </dev/null
    fi
    log "handing over to user $U (chown of $here and ${MOSIO_HOME:-the toolchain dir} to $U)"
    chown -R "$U":"$(id -gn "$U")" "$here"
    [ -z "${MOSIO_HOME:-}" ] || { mkdir -p "$MOSIO_HOME"; chown -R "$U":"$(id -gn "$U")" "$MOSIO_HOME"; }
    chmod o+rx "$(dirname "$here")" 2>/dev/null || true
    exec runuser -u "$U" -- env HOME="$UHOME" MOSIO_INSTALL_AS_USER=1 MOSIO_APT_DONE=1 ${MOSIO_HOME:+MOSIO_HOME="$MOSIO_HOME"} \
      PATH="/usr/local/bin:/usr/bin:/bin" bash "$here/scripts/install.sh" "${ORIG_ARGS[@]}"
  fi

  mkdir -p "$BIN_DIR"
  local ROOT MOSIO_EXE AGENT_EXE
  if [ -n "$DL_URL" ]; then
    local dist="$PREFIX/dist"; mkdir -p "$PREFIX"
    TMP="$(mktemp -d)"
    log "downloading $DL_URL"
    curl -fsSL --retry 3 --proto '=https,file' --proto-redir '=https' -o "$TMP/mosio.tar.gz" "$DL_URL" </dev/null
    [ "$(sha256sum "$TMP/mosio.tar.gz" | cut -d' ' -f1)" = "$DL_SHA" ] || die "SHA-256 mismatch for $DL_URL"
    mkdir -p "$TMP/new"; tar -xzf "$TMP/mosio.tar.gz" -C "$TMP/new" </dev/null
    [ -x "$TMP/new/bin/mosio" ] && [ -x "$TMP/new/bin/mosio-agent" ] || die "the archive has no bin/mosio and bin/mosio-agent (the current install was not touched)"
    rm -rf "$dist"; mv "$TMP/new" "$dist"
    ROOT="$dist"; MOSIO_EXE="$dist/bin/mosio"; AGENT_EXE="$dist/bin/mosio-agent"
  else
    local REPO
    if [ "$in_checkout" -eq 1 ]; then
      REPO="$here"
    else
      [ -n "${MOSIO_REPO:-}" ] || die "not run from a Mosio checkout: set MOSIO_REPO to the git URL to clone"
      command -v git >/dev/null 2>&1 || die "git is required to clone MOSIO_REPO"
      REPO="$PREFIX/src"
      if [ -d "$REPO/.git" ]; then
        log "updating $REPO"
        git -C "$REPO" fetch --depth 1 origin "${MOSIO_REF:-HEAD}" </dev/null && git -C "$REPO" checkout -q FETCH_HEAD </dev/null
      else
        log "cloning into $REPO"; mkdir -p "$PREFIX"
        git clone --depth 1 ${MOSIO_REF:+--branch "$MOSIO_REF"} -- "$MOSIO_REPO" "$REPO" </dev/null
      fi
    fi
    ROOT="$REPO"
    if [ "$SKIP_TOOLCHAIN" -eq 0 ]; then
      log "toolchain: scripts/bootstrap.sh"
      skip_apt=0; [ "${SKIP_APT:-0}" = 1 ] || [ "${MOSIO_APT_DONE:-0}" = 1 ] && skip_apt=1
      MOSIO_APPARMOR_SKIP=1 SKIP_APT="$skip_apt" "$REPO/scripts/bootstrap.sh" </dev/null
    fi
    apparmor_step "$REPO"
    # bootstrap installs rustup for this user (or finds a system one through CARGO_HOME)
    # shellcheck disable=SC1091
    [ -f "${CARGO_HOME:-$HOME/.cargo}/env" ] && . "${CARGO_HOME:-$HOME/.cargo}/env"
    command -v cargo >/dev/null 2>&1 || die "cargo not found: run without --skip-toolchain, or install the Rust toolchain from rust-toolchain.toml"
    log "building mosio and mosio-agent (release)"
    (cd "$REPO" && cargo build --release --locked -p mosio -p mosio-agent </dev/null)
    MOSIO_EXE="$REPO/target/release/mosio"; AGENT_EXE="$REPO/target/release/mosio-agent"
    # bootstrap.sh left this marker when the pinned Debian FFmpeg/Inter were unavailable (STATIC_FALLBACK)
    local mh="${MOSIO_HOME:-$REPO/.mosio-home}"
    if [ -f "$mh/.static-toolchain" ]; then
      log "static FFmpeg and fonts into $mh (mosio setup --no-browser)"
      MOSIO_HOME="$mh" "$MOSIO_EXE" setup --no-browser >/dev/null </dev/null || die "mosio setup (static FFmpeg and fonts) failed"
    fi
    [ "$NO_STUDIO" -eq 1 ] || build_studio "$REPO"
  fi

  local b
  for b in mosio:"$MOSIO_EXE" mosio-agent:"$AGENT_EXE"; do
    local name="${b%%:*}" target="${b#*:}"
    if [ -e "$BIN_DIR/$name" ] && [ ! -L "$BIN_DIR/$name" ]; then
      log "not replacing $BIN_DIR/$name (a regular file, not a link made by this installer); the MCP entry uses $target"
    else
      ln -sf "$target" "$BIN_DIR/$name"
    fi
  done
  log "binaries: $MOSIO_EXE and $AGENT_EXE (links in $BIN_DIR)"
  case ":$PATH:" in *":$BIN_DIR:"*) ;; *) log "note: $BIN_DIR is not on PATH; add it to your shell profile" ;; esac
  export MOSIO_KIT="$ROOT"
  "$MOSIO_EXE" --version </dev/null >&2 || die "the built mosio does not run"
  if [ "$AS_ROOT" -eq 0 ] || [ -n "${MOSIO_INSTALL_AS_USER:-}" ]; then
    log "toolchain check (mosio doctor): $("$MOSIO_EXE" doctor </dev/null 2>/dev/null | { jq -r '[.checks[]? | select(.status != "ok" and .status != "info")] | length | if . == 0 then "all ok" else "\(.) check(s) not ok: run mosio doctor" end' 2>/dev/null || echo "run mosio doctor"; })"
  fi

  # ---------- agent configs ----------
  if [ "$NO_MCP" -eq 1 ]; then log "done (--no-mcp). Start a project: mosio init ./my-video, then mosio studio ./my-video"; return 0; fi
  local MCP_ARGS=(mcp install --client "$CLIENT" --scope "$SCOPE" --kit "$ROOT")
  [ "$NO_RECIPES" -eq 0 ] || MCP_ARGS+=(--no-recipes)
  log "agent CLIs: what would change"
  local plan
  plan="$("$MOSIO_EXE" "${MCP_ARGS[@]}" --dry-run </dev/null)"
  if command -v jq >/dev/null 2>&1; then
    echo "$plan" | jq -r '"server: \(.server.command) \(.server.args | join(" "))", "clients found: \(.detected | join(", ") | if . == "" then "none" else . end)", (.actions[] | "  \(.client)\t\(.kind)\t\(.action)\t\(.path)\(if .note then "  (" + .note + ")" else "" end)"), (.notes[]? | "note: " + .)' >&2
  else
    echo "$plan" >&2
  fi
  if echo "$plan" | grep -Eq '"actions": ?\[\]'; then log "no agent CLI found; install Claude Code, Codex or Cursor and run: mosio mcp install"; return 0; fi
  if ! confirm "apply these changes (existing files are backed up as <file>.mosio-bak)?"; then
    log "not applied. To apply later: mosio ${MCP_ARGS[*]}"; return 0
  fi
  "$MOSIO_EXE" "${MCP_ARGS[@]}" </dev/null >&2
  log "Studio: mosio studio <project-dir>"
  log "done. Restart your agent CLI. To remove (MCP entry and skills): mosio mcp uninstall --client $CLIENT --scope $SCOPE"
}

main "$@"
