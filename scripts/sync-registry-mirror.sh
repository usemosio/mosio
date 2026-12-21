#!/usr/bin/env bash
# Copy the built registry (what mosio.me/r/ serves) into a checkout of usemosio/registry and commit it there.
# The CLI falls back to https://raw.githubusercontent.com/usemosio/registry/main/r/ when mosio.me is unreachable
# (crates/mosio/src/regns/mirror.rs), so the layout under r/ must stay identical to mosio.me/r/.
#
# Usage: scripts/sync-registry-mirror.sh <src> <mirror-checkout> [--push]
#   src              a built registry folder (registry.json, <name>.json, gfonts/, registries.json), or an
#                    https:// base URL of a published one (default idea: https://mosio.me/r/)
#   mirror-checkout  a git checkout of usemosio/registry (files are written to its r/ folder)
#   --push           push the commit (the workflow passes it; it needs a token with write access)
# Hand-written hashes are not involved: the CLI still verifies every item against the sha256 of the index it read.
set -euo pipefail

[ $# -ge 2 ] || { sed -n 2,13p "$0"; exit 2; }
src="$1"; mirror="$2"; push="${3:-}"
[ -d "$mirror/.git" ] || { echo "not a git checkout: $mirror" >&2; exit 1; }

if [[ "$src" == https://* ]]; then
  base="${src%/}/"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  for ns in "" gfonts/; do
    mkdir -p "$tmp/$ns"
    curl -fsS --retry 3 "${base}${ns}registry.json" -o "$tmp/${ns}registry.json"
    python3 -I -c 'import json,sys
for i in json.load(open(sys.argv[1]))["items"]: print(i["name"])' "$tmp/${ns}registry.json" \
      | xargs -P 8 -I{} curl -fsS --retry 3 "${base}${ns}{}.json" -o "$tmp/${ns}{}.json"
  done
  curl -fsS --retry 3 "${base}registries.json" -o "$tmp/registries.json"
  src="$tmp"
fi
[ -f "$src/registry.json" ] || { echo "no registry.json in $src" >&2; exit 1; }

mkdir -p "$mirror/r"
rsync -a --delete "$src"/ "$mirror/r/"

cd "$mirror"
git add -A r
if git diff --cached --quiet; then
  echo "mirror already up to date"
  exit 0
fi
git -c user.name="${GIT_AUTHOR_NAME:-mosio-registry-mirror}" -c user.email="${GIT_AUTHOR_EMAIL:-mirror@usemosio.invalid}" \
  commit -q -m "sync registry from ${1}"
echo "committed: $(git rev-parse --short HEAD)"
[ "$push" = "--push" ] && git push origin HEAD:main
exit 0
