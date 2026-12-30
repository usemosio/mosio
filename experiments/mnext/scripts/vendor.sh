#!/usr/bin/env bash
# Fetches the engine crates mnext patches into vendor/ and applies engine-fixes/<crate>.patch to each. Run once before
# `cargo build`; it starts from scratch, so save edits in vendor/ with scripts/vendor-diff.sh first. Needs GNU patch.
#   scripts/vendor.sh                  fetch and patch into vendor/
#   scripts/vendor.sh --pristine DIR   only fetch the unpatched crates into DIR (used by vendor-diff.sh)
set -euo pipefail
export LC_ALL=C
# the crates, their pinned versions and the order the patches are applied in
crates="blitz-dom:0.3.0-beta.8 blitz-paint:0.3.0-beta.8 stylo_taffy:0.3.0-beta.8 taffy:0.17.0 stylo:0.26.0 anyrender_skia:0.14.0 anyrender_svg:0.17.0 parley:0.14.0"

die() { echo "vendor.sh: $*" >&2; exit 1; }

fetch() { # DIR
  local c name ver
  for c in $crates; do
    name=${c%%:*} ver=${c#*:}
    curl -fsSL "https://static.crates.io/crates/$name/$name-$ver.crate" | tar xz -C "$1"
    mv "$1/$name-$ver" "$1/$name"
    rm -f "$1/$name/Cargo.lock"
  done
}

if [ "${1:-}" = --pristine ]; then
  [ -n "${2:-}" ] || die "--pristine needs a folder"
  mkdir -p "$2"
  fetch "$2"
  exit
fi
[ $# = 0 ] || die "unknown argument: $1"

cd "$(dirname "$0")/.."
# every crate has a patch and every patch has a crate, or something is missing: check before touching vendor/
for c in $crates; do
  [ -s "engine-fixes/${c%%:*}.patch" ] || die "engine-fixes/${c%%:*}.patch is missing"
done
for p in engine-fixes/*.patch; do
  name=$(basename "$p" .patch)
  case " $crates" in *" $name:"*) ;; *) die "$p is for a crate that is not in the list" ;; esac
done

rm -rf vendor && mkdir vendor
fetch vendor
for c in $crates; do
  p=engine-fixes/${c%%:*}.patch
  # no fuzz; the versions are pinned, so a hunk that only fits at another line is an error as well
  if ! log=$(patch -p1 -N -E --fuzz=0 --no-backup-if-mismatch -i "$p" 2>&1) || grep -q '^Hunk' <<<"$log"; then
    echo "$log" >&2
    die "$p does not apply cleanly; vendor/ is incomplete, do not build it"
  fi
done
# files that are not text and so cannot be in a patch: hyphenation dictionaries
cp -r engine-data/hyb vendor/parley/src/layout/hyb
echo "vendor/ ready"
