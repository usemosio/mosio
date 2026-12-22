#!/usr/bin/env bash
# Cut a release of the CLI from usemosio/mosio main with one command:
#
#   scripts/release.sh VERSION [--dry-run] [--no-npm]   e.g. scripts/release.sh 0.1.0
#
#   1. checks that this is a clean, up-to-date checkout of usemosio/mosio main and that `gh` is signed in,
#   2. when CHANGELOG.md has no `## [VERSION]` section yet, turns `## [Unreleased]` into `## [VERSION] - <today>` (a new empty
#      `## [Unreleased]` stays on top), commits "Release VERSION" and pushes it to main,
#   3. starts .github/workflows/npm-package.yml on main with publish=true, version=VERSION and dist_tag latest (next for a
#      version with a `-`). That run builds and proves every platform, publishes @usemosio/cli and its four platform
#      packages to npm, then creates the GitHub release vVERSION (platform archives, SHA256SUMS, a build-provenance
#      attestation) and updates the Homebrew tap when HOMEBREW_TAP_DEPLOY_KEY is set.
#
# --dry-run changes nothing locally or on GitHub except the workflow run, which packs and runs `npm publish --dry-run`
# (no npm publish, no GitHub release). --no-npm makes only the GitHub release (archives, SHA256SUMS, attestation): no npm,
# no Homebrew; rerun later without it to publish the same version to npm.
set -euo pipefail

V=""; dry=0; npm=true
for a in "$@"; do
  case "$a" in
    --dry-run) dry=1 ;;
    --no-npm) npm=false ;;
    -h|--help) sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "unknown option: $a" >&2; exit 2 ;;
    *) [ -z "$V" ] || { echo "only one version" >&2; exit 2; }; V="${a#v}" ;;
  esac
done
[[ "$V" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || { echo "usage: $0 VERSION [--dry-run]   (VERSION like 0.1.0)" >&2; exit 2; }
REPO=usemosio/mosio
cd "$(git rev-parse --show-toplevel)"

[ "$(gh repo view --json nameWithOwner -q .nameWithOwner)" = "$REPO" ] || { echo "refusing: this checkout is not $REPO" >&2; exit 1; }
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || { echo "refusing: check out main first" >&2; exit 1; }
[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "refusing: uncommitted changes" >&2; exit 1; }
git fetch -q origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || { echo "refusing: main is not origin/main (pull or push first)" >&2; exit 1; }
if [ "$npm" = false ] && gh release view "v$V" -R "$REPO" >/dev/null 2>&1; then echo "refusing: release v$V already exists" >&2; exit 1; fi

tag=latest; case "$V" in *-*) tag=next ;; esac

if ! grep -q "^## \[$V\]" CHANGELOG.md; then
  grep -q '^## \[Unreleased\]' CHANGELOG.md || { echo "CHANGELOG.md has neither ## [$V] nor ## [Unreleased]" >&2; exit 1; }
  if [ "$dry" -eq 1 ]; then
    echo "dry run: would rename ## [Unreleased] to ## [$V] - $(date -u +%F) in CHANGELOG.md, commit and push to main"
  else
    awk -v v="$V" -v d="$(date -u +%F)" '!done && /^## \[Unreleased\]/ { print; print ""; print "## [" v "] - " d; done=1; next } { print }' \
      CHANGELOG.md > CHANGELOG.md.tmp && mv CHANGELOG.md.tmp CHANGELOG.md
    git commit -q -m "Release $V" -- CHANGELOG.md
    git push -q origin main || { echo "push to main refused (branch protection?): open a PR with this commit, merge it, then rerun" >&2; exit 1; }
    echo "pushed: Release $V ($(git rev-parse --short HEAD))"
  fi
fi

gh workflow run npm-package.yml -R "$REPO" --ref main \
  -f publish=true -f dry_run="$([ "$dry" -eq 1 ] && echo true || echo false)" -f version="$V" -f dist_tag="$tag" -f npm="$npm"
sleep 5
echo "started npm-package.yml for $V (npm $npm, dist-tag $tag$([ "$dry" -eq 1 ] && echo ', dry run')):"
gh run list -R "$REPO" --workflow npm-package.yml --event workflow_dispatch --limit 1 --json url -q '.[0].url'
