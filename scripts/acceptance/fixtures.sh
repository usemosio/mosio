#!/usr/bin/env bash
# Fixture reproducibility evidence: generate every fixture asset pinned to 1 CPU, 2 CPUs and all CPUs and compare
# the SHA-256 of every file between the runs and with fixtures/assets.lock.
#   fixtures-1 identical bytes on 1, 2 and all CPUs, and equal to the lock
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
# same file set as gen-assets.sh: native-media fixtures (nm-*) are generated and verified by gen-media-fixtures.sh
h() { (cd fixtures && find . -path '*/assets/*' -not -path './nm-*' -type f | LC_ALL=C sort | xargs sha256sum); }
N=$(nproc); ALL="0-$((N - 1))"
echo "host: $(nproc) CPUs online, cgroup cpu.max: $(cat /sys/fs/cgroup/cpu.max 2>/dev/null || echo n/a), $(ffmpeg -hide_banner -version | head -1)"
for cpus in 0 0-1 "$ALL"; do
  taskset -c "$cpus" scripts/gen-assets.sh > /tmp/fx-$cpus.log 2>&1; echo "  taskset -c $cpus: gen-assets rc=$? ($(tail -1 /tmp/fx-$cpus.log))"
  h > /tmp/fx-$cpus.sha
done
same=yes; for c in 0-1 "$ALL"; do cmp -s /tmp/fx-0.sha /tmp/fx-$c.sha || same=no; done
lock=$(diff <(grep -v '^#' fixtures/assets.lock) /tmp/fx-0.sha >/dev/null && echo yes || echo no)
echo "  files: $(wc -l < /tmp/fx-0.sha); identical across 1/2/$N CPUs: $same; equal to assets.lock: $lock"
[ "$same" = yes ] && [ "$lock" = yes ] && { echo "== fixtures-1 PASS"; exit 0; } || { echo "== fixtures-1 FAIL"; exit 1; }
