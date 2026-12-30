#!/usr/bin/env bash
# Writes engine-fixes/<crate>.patch again from vendor/ and a fresh download of the same crates. The same vendor/ always
# gives the same bytes. The new patches are tried on the download first; engine-fixes/ changes only if they give vendor/.
set -euo pipefail
export LC_ALL=C
cd "$(dirname "$0")/.."
root=$PWD

die() { echo "vendor-diff.sh: $*" >&2; exit 1; }

[ -d vendor ] || die "there is no vendor/; run scripts/vendor.sh first"
diff -r engine-data/hyb vendor/parley/src/layout/hyb >&2 ||
  die "the dictionaries in vendor/ differ from engine-data/hyb; change them in engine-data/hyb"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/a" "$tmp/b" "$tmp/patches"
scripts/vendor.sh --pristine "$tmp/a/vendor"
cp -r engine-data/hyb "$tmp/a/vendor/parley/src/layout/hyb"
ln -s "$root/vendor" "$tmp/b/vendor"

# leftovers of editors, patch and cargo must not get into a patch (some crates ship a Cargo.toml.orig of their own)
stray=$(cd vendor && find . \( -name '*.orig' -o -name '*.rej' -o -name '*~' -o -name '*.bak' -o -name '*.sw?' \
  -o -name '.#*' -o -name .DS_Store -o -name Cargo.lock -o -name target \) -prune -print | sort |
  while read -r f; do [ -e "$tmp/a/vendor/$f" ] || echo "vendor/${f#./}"; done)
[ -z "$stray" ] || die "remove these first:"$'\n'"$stray"

cd "$tmp"
for dir in b/vendor/*/; do
  name=$(basename "$dir")
  [ -d "a/vendor/$name" ] || die "vendor/$name is not one of the crates in vendor.sh"
done
for dir in a/vendor/*/; do
  name=$(basename "$dir")
  [ -d "b/vendor/$name" ] || die "vendor/$name is missing"
  # diff ends with 1 when it finds changes; the times in the header lines go
  { diff -ruN "a/vendor/$name" "b/vendor/$name" || [ $? = 1 ]; } |
    sed -E 's/^((---|\+\+\+) [ab]\/vendor\/[^\t]+)\t[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:.]+ [+-][0-9]{4}$/\1/' > "patches/$name.patch"
  [ -s "patches/$name.patch" ] || die "vendor/$name has no changes; take it out of vendor.sh and Cargo.toml"
done

for p in patches/*.patch; do
  patch -s -p1 -N -E --fuzz=0 --no-backup-if-mismatch -d a -i "$tmp/$p" >&2 || die "$p does not apply to the download"
done
diff -r a/vendor b/vendor >&2 || die "the patches do not give vendor/ back (a binary or empty file?)"

rm -f "$root"/engine-fixes/*.patch
cp patches/*.patch "$root/engine-fixes/"
echo "engine-fixes/ written"
