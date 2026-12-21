#!/usr/bin/env bash
# Stop an npm publish or a GitHub release unless every other job of this workflow run passed, in its latest attempt.
#   scripts/release-gate.sh [--skipped-ok NAME_PREFIX]... "JOB NAME THAT MAY STILL BE RUNNING" ...
# The named jobs (this one and the ones after it) are left out; every other job must have finished with success, except
# that a job whose name starts with a --skipped-ok prefix may also be skipped (the macOS build path a run did not take).
# needs.<job>.result is not enough on its own: the combined result of a matrix job with one leg cancelled and the other
# green passed `!contains(needs.*.result, 'cancelled')`, and a release went out without its darwin-arm64 install proof.
# The API's latest attempt lists every job, the ones a rerun (gh run rerun --failed) carried over included.
# Needs GH_TOKEN with actions: read, GITHUB_REPOSITORY and GITHUB_RUN_ID (both set in GitHub Actions).
set -euo pipefail
: "${GITHUB_REPOSITORY:?}" "${GITHUB_RUN_ID:?}"

skipped_ok=()
while [ "${1:-}" = --skipped-ok ]; do skipped_ok+=("$2"); shift 2; done
skip=$(printf '%s\n' "$@" | jq -R . | jq -sc .)
rows=$(gh api "repos/$GITHUB_REPOSITORY/actions/runs/$GITHUB_RUN_ID/jobs?filter=latest&per_page=100" \
  --jq ".jobs[] | select(.name as \$n | $skip | index(\$n) | not) | [.conclusion // .status, .name] | @tsv")
[ -n "$rows" ] || { echo "::error::no jobs to check in run $GITHUB_RUN_ID"; exit 1; }

bad=""
while IFS=$'\t' read -r result name; do
  ok=false
  if [ "$result" = success ]; then ok=true
  elif [ "$result" = skipped ]; then
    for p in "${skipped_ok[@]+"${skipped_ok[@]}"}"; do case "$name" in "$p"*) ok=true;; esac; done
  fi
  echo "  $result	$name$([ "$ok" = true ] || echo '   <- not passed')"
  [ "$ok" = true ] || bad+="$name: $result"$'\n'
done <<< "$rows"
if [ -n "$bad" ]; then
  printf '%s' "$bad" | while IFS= read -r line; do echo "::error::$line"; done
  echo "::error::not every build and proof job of this run passed; stopping"
  exit 1
fi
echo "all $(printf '%s\n' "$rows" | wc -l | tr -d ' ') jobs passed"
