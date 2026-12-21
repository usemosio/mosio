#!/usr/bin/env bash
# the project-lock contract token parity: the Core's `mosio status` tree vs the token `mosio media edit` checks (reported in
# details.current of a deliberate --base-tree conflict, which writes nothing). Run in a sandbox from the repo root:
#
#   scripts/nm-token-parity.sh core-src.tgz      # a `git archive` of the Core branch to compare with
#
# Cases: plain fixture; + tracked file; + names both versions skip (.tmp*, symlink, out/, expect.json); + the
# Ignore list (.git, node_modules, .DS_Store, 4913, ._x, x~, .x.swp); after a Core commit.
# Evidence: out/nm-ci/token-parity.json
set -uo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"; cd "$REPO"
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
OUT="$REPO/out/nm-ci"; mkdir -p "$OUT"
C=/tmp/core-src; rm -rf $C && mkdir -p $C && tar xzf "$1" -C $C
(cd $C && CARGO_TARGET_DIR=/tmp/core-target cargo build --release --locked -q) || { echo '{"ok":false,"error":"core build failed"}' > "$OUT/token-parity.json"; exit 1; }
cargo build --release --locked -q
CORE=/tmp/core-target/release/mosio NM="$REPO/target/release/mosio" P=/tmp/parity
rm -rf $P && cp -r fixtures/w3-promo $P && rm -rf $P/.mosio
jg() { python3 -c "import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1]))" "$1"; }
rows=()
par() {
  local c n; c=$($CORE status $P | jg 'd.get("tree")'); n=$($NM media edit $P --base-tree x mute v 2>/dev/null | jg 'd.get("details",{}).get("current")')
  rows+=("{\"case\":\"$1\",\"core\":\"$c\",\"nm\":\"$n\",\"match\":$([ "$c" = "$n" ] && echo true || echo false)}")
}
par plain
mkdir -p $P/sub $P/out; echo k > $P/sub/real.txt; par added-file
echo h > $P/sub/.tmp-z; ln -s mosio.json $P/link.json; echo i > $P/out/o; echo j > $P/expect.json; par shared-skips
mkdir -p $P/.git $P/node_modules/x; echo a > $P/.git/HEAD; echo b > $P/node_modules/x/i.js; echo c > $P/sub/.DS_Store
echo d > $P/4913; echo e > $P/sub/x~; echo f > $P/._y; echo g > $P/.y.swp; par r2-04-ignore-list
$CORE commit $P -m parity >/dev/null 2>&1; par after-core-commit
core_rev=$(tar xzOf "$1" COMMIT 2>/dev/null || echo unknown)
python3 - "$OUT/token-parity.json" "$core_rev" "$(cat COMMIT 2>/dev/null)" "${rows[@]}" <<'PY'
import json, sys
out, core_rev, nm_rev, *rows = sys.argv[1:]
r = [json.loads(x) for x in rows]
json.dump({"core_commit": core_rev, "nm_commit": nm_rev, "cases": r, "all_match": all(x["match"] for x in r)}, open(out, "w"), indent=1)
PY
cat "$OUT/token-parity.json"
