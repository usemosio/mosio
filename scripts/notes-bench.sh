#!/usr/bin/env bash
# Time `mosio notes add`: the write alone, the synchronous capture, and (when the build has it) the deferred add plus
# the background capture. Run in the sandbox (as root; Mosio runs as `mosio`). Needs a release build and a Chromium.
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
W=/home/mosio/bench-notes
u "rm -rf $W && mkdir -p $W && cp -r $REPO/fixtures/w3-promo $W/p"
P=$W/p
u "mosio commit $P --message=base > /dev/null"
ms() { local s e; s=$(date +%s%N); u "$1" > "$W/out.json" || { echo "FAILED" >&2; cat "$W/out.json" >&2; }; e=$(date +%s%N); echo $(( (e - s) / 1000000 )); }
BOX="100,100,300,120"
echo "add --no-capture (write + revision only): $(ms "mosio notes add $P --time 2.0 --box $BOX --text a --no-capture") ms"
echo "add (cold capture, synchronous):          $(ms "mosio notes add $P --time 2.0 --box $BOX --text b") ms"
echo "add (second capture, synchronous):        $(ms "mosio notes add $P --time 2.0 --box $BOX --text c") ms"
if u "mosio notes add --help" | grep -q defer-capture; then
  echo "add --defer-capture (returns pending):    $(ms "mosio notes add $P --time 2.0 --box $BOX --text d --defer-capture") ms  capture=$(jq -r .capture $W/out.json)"
  id=$(jq -r .note.id $W/out.json)
  echo "notes capture $id (background work):        $(ms "mosio notes capture $P $id") ms  status=$(jq -r .capture $W/out.json)"
fi
