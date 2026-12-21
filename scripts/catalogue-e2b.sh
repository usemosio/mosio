#!/usr/bin/env bash
# Acceptance for converted catalogue primitives, for a disposable sandbox (run as root from the repo root, after `cargo build --release`):
#   scripts/e2b.sh exec "scripts/catalogue-e2b.sh ID,ID,... REPORT.json"
# Per item: its scene checks and inspects with 0 errors, a determinism double render (the three golden frames rendered twice give
# identical hashes) and golden frames (written, then compared). Scenes with errors are pruned in rounds (one broken scene stops the
# whole gallery from rendering), then the survivors are rendered. Pruned items are removed from primitives/ and listed as rejected in
# REPORT.json with the reason. Evidence: out/catalogue/.
set -uo pipefail
cd "$(cd "$(dirname "$0")/.." && pwd)"; REPO=$PWD
[ -f /etc/profile.d/mosio-ci.sh ] && . /etc/profile.d/mosio-ci.sh
IDS="$1"; REPORT="$2"; OUT=$REPO/out/catalogue; W=/home/mosio/cat-work
rm -rf "$OUT" "$W"; mkdir -p "$OUT"; id mosio >/dev/null 2>&1 || useradd -m mosio; install -d -o mosio "$W"; chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
: > "$OUT/fail.tsv"
prune_ids() { # ids with a reason in fail.tsv are removed; $IDS is rebuilt
  local keep=()
  for id in ${IDS//,/ }; do
    why=$(awk -F'\t' -v id="$id" '$1==id {print $2; exit}' "$OUT/fail.tsv")
    if [ -n "$why" ]; then node scripts/convert-catalogue.mjs prune "$id" --reason "validation: $why" --report "$REPORT" >> "$OUT/prune.log"; else keep+=("$id"); fi
  done
  IDS=$(IFS=,; echo "${keep[*]}")
}
for round in 1 2 3 4; do
  [ -z "$IDS" ] && break
  node scripts/prim.mjs gallery "$W/gallery" --only "$IDS" > "$OUT/gallery.json" || exit 1
  chown -R mosio "$W"; chmod -R o+rX "$REPO"
  u "mosio inspect $W/gallery -o $W/inspect" > "$OUT/inspect.json" 2> "$OUT/inspect.err"
  jq -r '.findings[]? | select((.severity=="error" or .code=="W_LOW_CONTRAST") and .scene != null) | [.scene, (.detail | gsub("[\\n\\t]"; " ") | .[0:200])] | @tsv' "$OUT/inspect.json" 2>/dev/null | sort -u -k1,1 >> "$OUT/fail.tsv"
  n=$(jq '[.findings[]? | select(.severity=="error" or .code=="W_LOW_CONTRAST")] | length' "$OUT/inspect.json" 2>/dev/null || echo 99)
  [ "$n" = 0 ] && break
  if [ "$round" = 4 ] || ! awk -F'\t' '{print $1}' "$OUT/fail.tsv" | grep -q .; then
    # errors without a scene: nothing to prune per item
    jq -r '.findings[]? | select(.severity=="error" and .scene == null) | .code + ": " + .detail[0:160]' "$OUT/inspect.json" >> "$OUT/project-errors.txt"; fi
  prune_ids
done
# determinism double render, four items at a time
printf '%s\n' ${IDS//,/ } | xargs -P 4 -I{} scripts/catalogue-det.sh {} "$W/gallery" "$W" "$OUT" >> "$OUT/fail.tsv"
mkdir -p "$W/golden-out"; chown mosio "$W/golden-out"
u "cd $REPO && node scripts/prim-golden.mjs --gallery $W/gallery --out $W/golden-out --update --only $IDS" > "$OUT/golden.json" 2> "$OUT/golden.err"
for d in "$W"/golden-out/goldens/*/; do id=$(basename "$d"); mkdir -p "primitives/$id/golden"; cp "$d"*.png "primitives/$id/golden/"; done
node scripts/catalogue-contrast.mjs "$IDS" >> "$OUT/fail.tsv" 2>> "$OUT/contrast.err"
node scripts/prim.mjs validate --no-golden 2>&1 | jq -r '.problems[]? | capture("^(?<id>[a-z0-9-]+): (?<r>.*)") | [.id, "validate: " + .r] | @tsv' >> "$OUT/fail.tsv" 2>/dev/null
for id in ${IDS//,/ }; do [ -f "primitives/$id/golden/f$(printf '%03d' "$(jq '.golden.frames[0]' primitives/$id/primitive.json)").png" ] || printf '%s\tno golden frames\n' "$id" >> "$OUT/fail.tsv"; done
prune_ids
cut -f2 "$OUT/fail.tsv" | cut -c1-110 | sort | uniq -c | sort -rn | head -12
jq -c '{converted: (.converted|length), rejected: (.rejected|length)}' "$REPORT"
