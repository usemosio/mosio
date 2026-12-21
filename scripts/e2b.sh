#!/usr/bin/env bash
# Run this repo in an E2B sandbox built from the `mosio-engine-ci` template (scripts/e2b/template/).
# The sandbox is an execution environment only: the local Git repo is the source of truth and results are pulled back.
#
# One-shot (preferred): create, push, run detached with polled logs, pull evidence, kill — also on failure or Ctrl-C:
#   scripts/e2b.sh run [--timeout 30m] [--label NAME] [--out DIR] [--pull REMOTE]... -- '<command>'
#     e.g. scripts/e2b.sh run --timeout 1h --pull out/ci -- scripts/ci.sh
#
# Step by step (mirrors scripts/sandbox.sh; the sandbox id is remembered per checkout, or set MOSIO_E2B_SANDBOX):
#   scripts/e2b.sh create [--timeout 30m] [--label NAME]   # prints the sandbox id; killed by E2B when the timeout ends
#   scripts/e2b.sh push                                    # upload tracked + untracked (non-ignored) files to $REMOTE_DIR
#   scripts/e2b.sh exec '<command>'                        # run as root in $REMOTE_DIR, detached + polled (nice'd)
#   scripts/e2b.sh exec --fg '<command>'                   # short command, streamed (10 min cap, --timeout to change)
#   scripts/e2b.sh attach <job>                            # resume following a detached job
#   scripts/e2b.sh pull <remote> <local-dir>               # remote is relative to $REMOTE_DIR or absolute
#   scripts/e2b.sh extend [30m]                            # reset the timeout to N from now (max 3h)
#   scripts/e2b.sh kill [<id>... | --all]                  # alias: delete; --all = every sandbox tagged mosio-engine
#   scripts/e2b.sh list [--all]                            # our sandboxes (metadata tag=mosio-engine); --all = account-wide
#
# Timeouts: default 30m, maximum 3h. Commands run as root; scripts/as-user.sh drops to `mosio` for Chromium.
# Env: E2B_API_KEY (required; set it in your environment), MOSIO_E2B_TEMPLATE (default mosio-engine-ci; E2B_TEMPLATE is ignored on purpose, only mosio-engine* templates are accepted),
#      REMOTE_DIR (default /work/mosio), E2B_SDK_PREFIX (default ~/.local/e2b: `npm i --prefix ~/.local/e2b e2b`),
#      MOSIO_E2B_SANDBOX (sandbox id override), E2B_POLL_S (log poll interval, default 10).
# Provenance: `push`/`run` upload the committed tree (git archive HEAD) and refuse a dirty working tree unless
#      --dirty is given (then the run is recorded as dirty). The commit, tree and archive sha256 go into
#      e2b-run.json, the sandbox metadata and <REMOTE_DIR>/.mosio-provenance.json — evidence logs should quote them.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
prefix="${E2B_SDK_PREFIX:-$HOME/.local/e2b}"
command -v node >/dev/null 2>&1 || { echo "e2b: node is required on this host" >&2; exit 2; }
[ -f "$prefix/node_modules/e2b/package.json" ] || { echo "e2b: E2B SDK not found under $prefix (npm i --prefix $prefix e2b)" >&2; exit 2; }
case "${1:-}" in
  ""|-h|--help|help) sed -n '2,24p' "$0"; exit 0 ;;
esac
exec node "$here/e2b/sbx.mjs" "$@"
