#!/usr/bin/env bash
# Publish the tree of HEAD to another repository as ONE orphan commit (no history).
#
#   scripts/publish-fresh.sh [--dry-run] [--export DIR] [--force] [--yes] TARGET_REMOTE
#
# TARGET_REMOTE is a git URL, a path or a remote name, for example git@github.com:usemosio/mosio.git. The script
#   1. refuses to run when the working tree has uncommitted or untracked files,
#   2. builds one orphan commit "Mosio 0.1.0" from the tree of HEAD minus the paths in scripts/publish-exclude.txt (this
#      repository's history, index and branches are not touched). Author and committer come from PUBLISH_AUTHOR_NAME and
#      PUBLISH_AUTHOR_EMAIL, default "bedulweb <34524528+bedulweb@users.noreply.github.com>",
#   3. asks you to type "yes" (skipped with --yes), then pushes it to TARGET_REMOTE as `main`.
# --dry-run builds the commit, prints what would be pushed and exits without contacting the remote.
# --export DIR also writes the published tree into DIR (which must not exist), to build and test it as a stranger would.
# The push is never forced unless --force is given; without it a target that already has a `main` refuses the push.
set -euo pipefail

AUTHOR_NAME="${PUBLISH_AUTHOR_NAME:-bedulweb}"
AUTHOR_EMAIL="${PUBLISH_AUTHOR_EMAIL:-34524528+bedulweb@users.noreply.github.com}"
MESSAGE="Mosio 0.1.0"

dry=0; force=0; yes=0; target=""; export_dir=""; want_export=0
for a in "$@"; do
  if [ "$want_export" -eq 1 ]; then export_dir="$a"; want_export=0; continue; fi
  case "$a" in
    --dry-run) dry=1 ;;
    --export) want_export=1 ;;
    --force) force=1 ;;
    --yes) yes=1 ;;
    -h|--help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "unknown option: $a" >&2; exit 2 ;;
    *) [ -z "$target" ] || { echo "only one target remote is allowed" >&2; exit 2; }; target="$a" ;;
  esac
done
[ "$want_export" -eq 0 ] || { echo "--export needs a directory" >&2; exit 2; }
[ -n "$target" ] || { echo "usage: $0 [--dry-run] [--export DIR] [--force] [--yes] TARGET_REMOTE" >&2; exit 2; }
[ -z "$export_dir" ] || [ ! -e "$export_dir" ] || { echo "--export: $export_dir already exists" >&2; exit 2; }

cd "$(git rev-parse --show-toplevel)"

if [ -n "$(git status --porcelain --untracked-files=all)" ]; then
  echo "refusing: the working tree is not clean (commit or remove these first):" >&2
  git status --short >&2
  exit 1
fi

# the published tree: HEAD's tree minus the excluded paths, built in a throwaway index
idx="$(mktemp)"; trap 'rm -f "$idx"' EXIT
GIT_INDEX_FILE="$idx" git read-tree HEAD
excluded=0
while IFS= read -r p; do
  case "$p" in ''|'#'*) continue ;; esac
  n="$(GIT_INDEX_FILE="$idx" git ls-files -- "$p" | wc -l | tr -d ' ')"
  [ "$n" -gt 0 ] || { echo "warning: scripts/publish-exclude.txt: $p matches no file" >&2; continue; }
  GIT_INDEX_FILE="$idx" git rm -r -q --cached -- "$p"
  excluded=$((excluded + n))
done < scripts/publish-exclude.txt
tree="$(GIT_INDEX_FILE="$idx" git write-tree)"
files="$(git ls-tree -r --name-only "$tree" | wc -l | tr -d ' ')"
commit="$(GIT_AUTHOR_NAME="$AUTHOR_NAME" GIT_AUTHOR_EMAIL="$AUTHOR_EMAIL" \
          GIT_COMMITTER_NAME="$AUTHOR_NAME" GIT_COMMITTER_EMAIL="$AUTHOR_EMAIL" \
          git commit-tree "$tree" -m "$MESSAGE")"

echo "Publish plan:"
echo "  source tree : HEAD ($(git rev-parse --short HEAD)), $files files ($excluded excluded by scripts/publish-exclude.txt)"
echo "  target      : $target"
echo "  commit      : $commit (orphan) \"$MESSAGE\" by $AUTHOR_NAME <$AUTHOR_EMAIL>"
echo "  push        : to refs/heads/main$([ "$force" -eq 1 ] && echo ' (FORCED: an existing main on the target is replaced)')"

if [ -n "$export_dir" ]; then
  mkdir -p "$export_dir"
  git archive "$commit" | tar -xf - -C "$export_dir"
  echo "  exported    : $export_dir"
fi

if [ "$dry" -eq 1 ]; then
  echo "dry run: nothing was pushed"
  exit 0
fi

if [ "$yes" -ne 1 ]; then
  printf 'Type "yes" to continue: '
  read -r answer
  [ "$answer" = "yes" ] || { echo "aborted"; exit 1; }
fi

if [ "$force" -eq 1 ]; then
  git push --force "$target" "$commit:refs/heads/main"
else
  git push "$target" "$commit:refs/heads/main"
fi
echo "published $commit to $target (main)"
