#!/usr/bin/env bash
# Publish a downloadable pack as GitHub Release assets on usemosio/mosio-packs.
#
# Usage: scripts/publish-pack.sh <kind> <main-file> [extra-file ...]
#   kind       registry | sfx | modnet | birefnet-lite | onnxruntime-<version> ...
#   main-file  the pack exactly as pinned in toolchain.lock.json (same bytes)
#   extra      LICENSE / NOTICE files that travel with the asset
#
# Tag naming: <kind>-<first 8 hex of the main file's sha256>, e.g. registry-45354fc7.
# Assets are immutable per tag: the script refuses to touch an existing tag. To ship
# new bytes, publish a new tag and update the lock; never overwrite an asset.
#
# After publishing, update toolchain.lock.json: set the pack's "url" to
#   https://github.com/usemosio/mosio-packs/releases/download/<tag>/<main-file name>
# and keep sha256/bytes unchanged (they must match the bytes you uploaded), then run
# `mosio registry fetch` / `mosio media sfx fetch` / `mosio media cutout --fetch` in a
# sandbox to confirm the download verifies. Update the doc that names the URL.
#
# Needs GITHUB_TOKEN (push access to usemosio/mosio-packs): set it in your environment.
set -euo pipefail

REPO="${PACKS_REPO:-usemosio/mosio-packs}"
[ $# -ge 2 ] || { sed -n 2,8p "$0"; exit 2; }
kind="$1"; main="$2"; shift 2
[ -f "$main" ] || { echo "no such file: $main" >&2; exit 1; }
: "${GITHUB_TOKEN:?set GITHUB_TOKEN}"

sha="$(sha256sum "$main" | cut -d' ' -f1)"
tag="${kind}-${sha:0:8}"
api="https://api.github.com/repos/$REPO"
auth=(-H "Authorization: Bearer $GITHUB_TOKEN" -H "Accept: application/vnd.github+json")

if curl -fs "${auth[@]}" "$api/releases/tags/$tag" -o /dev/null; then
  echo "release $tag already exists; assets are immutable, not touching it" >&2
  exit 1
fi

body="Pack: $(basename "$main")
sha256: $sha
bytes: $(stat -c%s "$main")

Each asset set carries its own LICENSE/NOTICE files; see the repository README."
rel="$(curl -fsS "${auth[@]}" -X POST "$api/releases" \
  -d "$(python3 -I -c 'import json,sys;print(json.dumps({"tag_name":sys.argv[1],"name":sys.argv[1],"body":sys.argv[2],"target_commitish":"main"}))' "$tag" "$body")")"
upload="$(printf '%s' "$rel" | python3 -I -c 'import json,sys;print(json.load(sys.stdin)["upload_url"].split("{")[0])')"

for f in "$main" "$@"; do
  curl -fsS "${auth[@]}" -H "Content-Type: application/octet-stream" \
    --data-binary @"$f" "$upload?name=$(basename "$f")" -o /dev/null
  echo "uploaded $(basename "$f")"
done
echo "https://github.com/$REPO/releases/download/$tag/$(basename "$main")"
