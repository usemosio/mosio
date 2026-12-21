# shellcheck shell=bash
# AppArmor and unprivileged user namespaces (Ubuntu 23.10+, and containers on such hosts).
#
# With kernel.apparmor_restrict_unprivileged_userns=1 the pinned chrome-headless-shell cannot start its sandbox
# ("No usable sandbox", reported by mosio as E_BROWSER_SANDBOX_USERNS). The sandbox is optional (off by default, MOSIO_SANDBOX=1 turns it on): the fix is an AppArmor
# profile that grants `userns` to that one binary. Sourced by scripts/install.sh and scripts/bootstrap.sh.
#
#   aa_setup CHROME [MODE]   detect; MODE ask|yes|no (default $MOSIO_INSTALL_APPARMOR, else ask)
#                            yes: install the profile (sudo unless root); no: print the commands; ask: confirm first
#                            Only ever writes /etc/apparmor.d/mosio-chrome, and only when it is absent, identical or
#                            carries our marker line. Other profiles are never touched. Safe to run again.
#
# Test overrides: MOSIO_AA_SYSCTL, MOSIO_AA_FILE, MOSIO_AA_ROOT_DIR (where /.dockerenv etc. are looked up).

AA_MARKER='# managed by mosio: allows unprivileged user namespaces for the pinned Chromium'
AA_NAME=mosio-chrome
AA_CONTAINER_NAME=mosio-container

aa_log() { printf '[apparmor] %s\n' "$*" >&2; }

aa_restricted() {
  [ "$(cat "${MOSIO_AA_SYSCTL:-/proc/sys/kernel/apparmor_restrict_unprivileged_userns}" 2>/dev/null)" = "1" ]
}

aa_in_container() {
  local r="${MOSIO_AA_ROOT_DIR:-}"
  [ -e "$r/.dockerenv" ] || [ -e "$r/run/.containerenv" ] && return 0
  grep -Eq 'docker|kubepods|containerd|libpod|lxc' "$r/proc/1/cgroup" 2>/dev/null
}

# Escape a path for an AppArmor profile header (glob characters), and quote it when it has whitespace.
aa_path() {
  local e
  e="$(printf '%s' "$1" | sed -e 's/[][*?{}^,"\\]/\\&/g')"
  case "$1" in *[[:space:]]*) printf '"%s"' "$e" ;; *) printf '%s' "$e" ;; esac
}

aa_profile_text() {
  printf '%s\nabi <abi/4.0>,\ninclude <tunables/global>\n\nprofile %s %s flags=(unconfined) {\n  userns,\n  include if exists <local/%s>\n}\n' \
    "$AA_MARKER" "$AA_NAME" "$(aa_path "$1")" "$AA_NAME"
}

aa_container_profile_text() {
  printf '%s\nabi <abi/4.0>,\ninclude <tunables/global>\n\nprofile %s flags=(unconfined) {\n  userns,\n}\n' "$AA_MARKER" "$AA_CONTAINER_NAME"
}

aa_file() { printf '%s' "${MOSIO_AA_FILE:-/etc/apparmor.d/$AA_NAME}"; }

# Trial launch with the sandbox on. 0 = launches, 1 = fails with the sandbox/namespace message, 2 = anything else.
aa_probe() {
  local out
  out="$(timeout 30 "$1" --headless --disable-gpu --dump-dom 'data:text/html,<p id=ok>sandbox-probe-ok</p>' 2>&1 </dev/null)" || true
  case "$out" in
    *sandbox-probe-ok*) return 0 ;;
    *"No usable sandbox"*|*"Failed to move to new namespace"*) return 1 ;;
    *) return 2 ;;
  esac
}

aa_print_fix() {
  local chrome="$1" file
  file="$(aa_file)"
  if aa_in_container; then
    aa_log "this looks like a container: AppArmor is applied by the host kernel, so it cannot be fixed from inside."
    aa_log "On the HOST, load a profile for the container and start the container with it:"
    {
      printf "  sudo tee /etc/apparmor.d/%s >/dev/null <<'EOF'\n" "$AA_CONTAINER_NAME"
      aa_container_profile_text
      printf 'EOF\n  sudo apparmor_parser -r /etc/apparmor.d/%s\n' "$AA_CONTAINER_NAME"
      printf '  docker run --security-opt apparmor=%s ...   # the container is then not confined by docker-default\n' "$AA_CONTAINER_NAME"
      printf '  # or apply the per-binary profile below on the host (path = the browser path on the host):\n'
    } >&2
  fi
  {
    printf "  sudo tee %s >/dev/null <<'EOF'\n" "$file"
    aa_profile_text "$chrome"
    printf 'EOF\n  sudo apparmor_parser -r %s\n' "$file"
  } >&2
}

# Write (when needed) and load the profile. Returns 1 without touching anything it does not own.
aa_install_profile() {
  local chrome="$1" file text sudo=""
  file="$(aa_file)"
  [ "$(id -u)" -eq 0 ] || sudo="sudo"
  command -v apparmor_parser >/dev/null 2>&1 || { aa_log "apparmor_parser not found (install the apparmor package); not installing"; return 1; }
  text="$(aa_profile_text "$chrome")"
  if [ -e "$file" ]; then
    if [ "$(cat "$file")" = "$text" ]; then
      aa_log "$file is already up to date"
    elif [ "$(head -n 1 "$file")" = "$AA_MARKER" ]; then
      aa_log "updating $file (written by mosio for another browser path)"
      printf '%s\n' "$text" | $sudo tee "$file" >/dev/null
    else
      aa_log "$file exists and was not written by mosio; leaving it alone. Name the profile differently and load that one."
      return 1
    fi
  else
    aa_log "writing $file"
    printf '%s\n' "$text" | $sudo tee "$file" >/dev/null
  fi
  # -r replaces the loaded profile of the same name; it is a no-op when nothing changed
  $sudo apparmor_parser -r "$file" || { aa_log "apparmor_parser failed on $file"; return 1; }
}

aa_sandbox_wanted() {
  case "$(printf '%s' "${MOSIO_SANDBOX:-}" | tr '[:upper:]' '[:lower:]')" in 1|true|yes|on) return 0 ;; esac
  case "${MOSIO_INSTALL_APPARMOR:-}" in yes|ask) return 0 ;; esac
  return 1
}

aa_setup() {
  local chrome="$1" mode="${2:-${MOSIO_INSTALL_APPARMOR:-ask}}" rc=0
  case "$mode" in yes|no|ask) ;; *) aa_log "MOSIO_INSTALL_APPARMOR must be yes, no or ask (got '$mode'); using ask"; mode=ask ;; esac
  aa_restricted || return 0
  # The browser sandbox is off by default (mosio launches with --no-sandbox), so there is nothing to set up unless it
  # is wanted: MOSIO_SANDBOX=1, or an explicit --apparmor yes|ask / MOSIO_INSTALL_APPARMOR=yes|ask.
  if ! aa_sandbox_wanted; then
    aa_log "the browser sandbox is off by default, so no AppArmor profile is needed (MOSIO_SANDBOX=1 turns it on; then re-run with --apparmor yes)"
    return 0
  fi
  [ -x "$chrome" ] || return 0
  aa_probe "$chrome" || rc=$?
  case "$rc" in
    0) aa_log "AppArmor restricts user namespaces, but the browser launches with its sandbox on: nothing to do"; return 0 ;;
    1) ;;
    *) aa_log "kernel.apparmor_restrict_unprivileged_userns=1 on this host. If rendering fails with E_BROWSER_SANDBOX_USERNS, run: mosio doctor"; return 0 ;;
  esac
  aa_log "AppArmor blocks the user namespace Chromium's sandbox needs (kernel.apparmor_restrict_unprivileged_userns=1)."
  aa_log "The sandbox stays on. Mosio needs a profile that allows userns for $chrome"
  if aa_in_container; then aa_print_fix "$chrome"; return 0; fi
  case "$mode" in
    no) aa_log "skipped (MOSIO_INSTALL_APPARMOR=no). To fix it yourself:"; aa_print_fix "$chrome"; return 0 ;;
    ask)
      if ! { declare -F confirm >/dev/null && confirm "install the AppArmor profile $(aa_file) (uses sudo)?"; }; then
        aa_log "not installed. To fix it yourself:"; aa_print_fix "$chrome"; return 0
      fi ;;
  esac
  if aa_install_profile "$chrome"; then
    if aa_probe "$chrome"; then aa_log "done: the browser now launches with its sandbox on"; else aa_log "the browser still fails to start its sandbox; run: mosio doctor"; fi
  else
    aa_log "could not install the profile. To fix it yourself:"; aa_print_fix "$chrome"
  fi
  return 0
}
