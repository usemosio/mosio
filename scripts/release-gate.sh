#!/usr/bin/env bash
# Stop an npm publish or a GitHub release unless every other job of this workflow run passed, in its latest attempt.
#   scripts/release-gate.sh "JOB NAME THAT MAY STILL BE RUNNING" ...
# The named jobs (this one and the ones after it) are left out; every other job must have finished with success.
# needs.<job>.result is not enough on its own: the combined result of a matrix job with one leg cancelled and the other
# green passed `!contains(needs.*.result, 'cancelled')`, and a release went out without its darwin-arm64 install proof.
# The API's latest attempt lists every job, the ones a rerun (gh run rerun --failed) carried over included.
# Needs GH_TOKEN with actions: read, GITHUB_REPOSITORY and GITHUB_RUN_ID (both set in GitHub Actions).
set -euo pipefail
: "${GITHUB_REPOSITORY:?}" "${GITHUB_RUN_ID:?}"

skip=$(printf '%s\n' "$@" | jq -R . | jq -sc .)
rows=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=latest&per_page=100" \
  --jq ".jobs[] | select(.name as \$n | $skip | index(\$n) | not) | [.conclusion // .status, .name] | @tsv")
[ -n "$rows" ] || { echo "::error::no jobs to check in run $GITHUB_RUN_ID"; exit 1; }

bad=$(printf '%s\n' "$rows" | awk -F'\t' '$1 != "success"')
printf '%s\n' "$rows" | sed 's/^/  /'
if [ -n "$bad" ]; then
  printf '%s\n' "$bad" | while IFS=$'\t' read -r result name; do echo "::error::$name: $result"; done
  echo "::error::not every build and proof job of this run passed; stopping"
  exit 1
fi
echo "all $(printf '%s\n' "$rows" | wc -l | tr -d ' ') jobs passed"
