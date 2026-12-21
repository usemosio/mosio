#!/usr/bin/env bash
# Determinism double render of one converted primitive: its three golden frames rendered twice must hash the same.
# usage (root, repo root): scripts/catalogue-det.sh ID GALLERY WORKDIR OUTDIR   (prints "ID<TAB>reason" on failure)
id=$1; G=$2; W=$3; OUT=$4
fr=$(jq -r '.golden.frames | join(",")' primitives/$id/primitive.json)
for r in a b; do scripts/as-user.sh "mosio frames $G --scene $id --frames $fr --out $W/$id-$r.json" > /dev/null 2> "$OUT/$id.$r.err"; done
if [ -s "$W/$id-a.json" ] && [ "$(jq -c .frames "$W/$id-a.json")" = "$(jq -c .frames "$W/$id-b.json")" ]; then :; else printf '%s\tdeterminism: frames differ or did not render\n' "$id"; fi
