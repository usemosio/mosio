#!/usr/bin/env bash
# Fails when a tracked .rs/.ts/.tsx file is longer than MAX lines, so files stay
# one responsibility each. Data, vendor and generated files are exempt by pattern;
# files still waiting to be split sit in ALLOWLIST (remove the line when you split
# one, never add to it).
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
MAX="${MAX_LINES:-800}"

EXEMPT='(^|/)shared/src/recipes[^/]*$|(^|/)shared/src/sfx-bank[^/]*$|(^|/)components/reui/|(^|/)generated/|\.generated\.|\.gen\.|(^|/)node_modules/|(^|/)target/'

ALLOWLIST=(
  # temporary: not yet split (remove a line when you split the file, never add)
  crates/mosio-agent/src/direct.rs
  crates/mosio-agent/src/proposals.rs
  crates/mosio-agent/src/tools.rs
  crates/mosio/src/artifact.rs
  crates/mosio/src/beats.rs
  crates/mosio/src/camera_inspect.rs
  crates/mosio/src/captions.rs
  crates/mosio/src/encode.rs
  crates/mosio/src/hub_serve.rs
  crates/mosio/src/inspect.rs
  crates/mosio/src/media.rs
  crates/mosio/src/media_edit.rs
  crates/mosio/src/merge/html.rs
  crates/mosio/src/registry.rs
  crates/mosio/src/regpublish.rs
  crates/mosio/tests/registry_ns_cli.rs
  crates/mosio/tests/registry_publish_cli.rs
  packages/player/src/player.ts
)

fail=0
while IFS= read -r f; do
  [[ -f "$f" ]] || continue
  [[ "$f" =~ $EXEMPT ]] && continue
  n=$(wc -l <"$f")
  (( n > MAX )) || continue
  for a in "${ALLOWLIST[@]}"; do [[ "$a" == "$f" ]] && continue 2; done
  echo "too long: $f has $n lines (max $MAX); split it by responsibility" >&2
  fail=1
done < <(git ls-files '*.rs' '*.ts' '*.tsx')
exit $fail
