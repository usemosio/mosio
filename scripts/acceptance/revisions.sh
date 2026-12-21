#!/usr/bin/env bash
# Revision acceptance: atomic revision validation and commit, through real CLI processes. Run as root in the sandbox.
#   revisions-1 edit vs edit from the same working-tree token: exactly one of 8 concurrent writers wins, the rest get
#               E_REVISION_CONFLICT {kind: tree}; the file holds the winner's text (lost-update protection)
#   revisions-2 commit vs edit racing from the same base: with tree tokens the second one processed is rejected
#   revisions-3 an external file modification invalidates the token
#   revisions-4 stale HEAD (--base-rev) is rejected for commit, rollback and render; render rejects before rendering
#   revisions-5 SIGKILL during a stream of edits never leaves a truncated scene; temp files are not tracked
#   revisions-6 `mosio status` creates no revision; tree == HEAD's tree exactly when clean
#   revisions-7 cross-process: a non-CLI writer holding flock(.mosio/lock) (util-linux `flock`) blocks the CLI, which
#               then sees the writer's change and rejects its stale token; without a base it waits and succeeds
#   revisions-9  commit vs edit, both carrying --base-tree and --base-rev, started together 20x: exactly one wins every time
#   revisions-10 external writers following the project-lock contract literally (flock -> mosio status -> compare -> write) race 8 CLI edits
#                from the same token: exactly one winner overall
#   revisions-11 lock hand-off: a parent holding flock runs `MOSIO_LOCK_FD=n mosio commit` without waiting; a wrong fd is
#                refused with E_PROJECT_LOCKED
#   revisions-12 stat cache: with a 5 GB asset, a warm `edit --base-tree` takes < 200 ms; touching the asset keeps the token
#   revisions-13 edits keep file modes; .git/, swap files and node_modules/ never change the token
#   revisions-14 rollback of a dirty tree keeps the uncommitted work in a pre-rollback snapshot
#   revisions-15 render parses the manifest of the revision it commits, under the lock (a mosio.json edit made while it
#                waits for the lock is in both the revision and the output)
#   revisions-16 `mosio fsck` and `mosio gc` on a rendered project (commit, edit, render, rollback, gc --dry-run, gc, fsck clean): the dry run
#                reports what the real run frees, no revision is damaged, and `mosio plan` still reports every unit as a hit
#   revisions-17 takes: two takes diverge, `take compare` reports the base, each side's revisions and the element diff, `take list`
#                gives ahead/behind, a diverged keep merges (here both edited the same title: E_MERGE_CONFLICT, nothing moves), a dirty switch is E_TAKE_DIRTY (nothing touched), and
#                `undo` after a bad rollback gives back the exact working-tree token
#   revisions-18 kill -9 between the reflog line and the ref write (MOSIO_FAULT=kill@write:3): the take did not move, `fsck` is clean,
#                `reflog` marks the extra line unapplied, and the next commit works
#   revisions-19 the revision id does not depend on message, prompt, model or time: the same files committed in two projects, with
#                different message/prompt/model and seconds apart, get the same id
#   revisions-30 chunked media and packs: a tracked large file is stored as content-defined chunks under the same whole-file digest `mosio media probe` reports,
#                an appended and an edited-in-place copy add only a few chunks, `gc --pack --expire 0` moves everything into packs, fsck (full) stays clean and a
#                rollback restores every file byte for byte from the packs
#   revisions-8 kill -9 between temp write and rename (MOSIO_FAULT=kill@write:n): scene edit and commit leave the project
#               in the old state (same token, HEAD unchanged, store loadable), never torn; the next mutation works; the
#               stray temp is ignored by the token, kept while younger than 10 min, swept once older
#   revisions-31 element-level merge: disjoint edits of one scene (and two style properties of one element) merge clean from two takes
#                into one two-parent revision with no conflict markers; the same title edited two ways is E_MERGE_CONFLICT with
#                {file, id, field} and nothing written (token and HEAD unchanged); `--resolve` answers it and records a revision whose
#                parents are both tips; fsck is clean afterwards
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-revisions; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W && cp -r $F/w3-promo $W/p && cd $W && mosio commit p -m base > /dev/null"
tree() { u "cd $W && mosio status p" | jq -r .tree; }
head() { u "cd $W && mosio status p" | jq -r .head; }

# R1: 8 concurrent writers with the same token
T=$(tree)
u "cd $W && for i in 1 2 3 4 5 6 7 8; do mosio edit p --base-tree $T text hook/title \"writer-\$i\" > r1-\$i.json 2>&1 & done; wait"
ok=$(cat $W/r1-*.json | jq -s '[.[] | select(.ok == true)] | length')
conf=$(cat $W/r1-*.json | jq -s '[.[] | select(.code == "E_REVISION_CONFLICT" and .details.kind == "tree")] | length')
winner=$(cat $W/r1-*.json | jq -rs '.[] | select(.ok == true) | .edited.file' | head -1)
txt=$(grep -o 'data-mosio-id="hook/title"[^<]*' $W/p/scenes/01-hook.html | sed 's/.*>//')
if [ "$ok" = 1 ] && [ "$conf" = 7 ] && [[ "$txt" == writer-* ]]; then R[revisions-1]=PASS; else R[revisions-1]=FAIL; fi
echo "  R1: winners=$ok conflicts=$conf title='$txt' ($winner)"

# R2: commit and edit race; each carries the token it last saw (after its own read)
T=$(tree); H=$(head)
u "cd $W && mosio edit p --base-tree $T text hook/kicker race-a > r2-pre.json"
TA=$(jq -r .tree $W/r2-pre.json)            # client A saw its own edit
u "cd $W && { mosio commit p -m race --base-tree $TA --base-rev $H > r2-commit.json 2>&1 & mosio edit p --base-tree $T text hook/kicker race-b > r2-edit.json 2>&1 & wait; }"
n=$(cat $W/r2-commit.json $W/r2-edit.json | jq -s '[.[] | select(.ok == true)] | length')
if [ "$n" = 1 ] && jq -e '.code == "E_REVISION_CONFLICT"' $W/r2-edit.json >/dev/null; then R[revisions-2]=PASS; else R[revisions-2]=FAIL; fi
echo "  R2: fulfilled=$n commit=$(jq -c '{ok,code}' $W/r2-commit.json) edit=$(jq -c '{ok,code}' $W/r2-edit.json)"

# R3: external modification
T=$(tree)
u "cd $W && sed -i 's/<body/<!-- external --><body/' p/scenes/01-hook.html && mosio edit p --base-tree $T text hook/title after-external > r3.json 2>&1"
if jq -e '.code == "E_REVISION_CONFLICT" and .details.kind == "tree"' $W/r3.json >/dev/null; then R[revisions-3]=PASS; else R[revisions-3]=FAIL; fi
echo "  R3: $(jq -c '{code, details}' $W/r3.json)"

# R4: stale HEAD
H0=$(head); u "cd $W && mosio commit p -m move-head > /dev/null"
u "cd $W && mosio commit p -m stale --base-rev $H0 > r4-commit.json 2>&1; mosio rollback p $H0 --base-rev $H0 > r4-rollback.json 2>&1;
   mosio render p --base-rev $H0 -o out/never.mp4 > r4-render.json 2>&1"
if jq -s -e 'all(.[]; .code == "E_REVISION_CONFLICT" and .details.kind == "revision")' $W/r4-commit.json $W/r4-rollback.json $W/r4-render.json >/dev/null \
   && [ ! -e $W/out/never.mp4 ]; then R[revisions-4]=PASS; else R[revisions-4]=FAIL; fi
echo "  R4: commit=$(jq -r .code $W/r4-commit.json) rollback=$(jq -r .code $W/r4-rollback.json) render=$(jq -r .code $W/r4-render.json) rendered=$([ -e $W/out/never.mp4 ] && echo YES || echo no)"

# R5: SIGKILL during edits
u "cd $W && { (for i in \$(seq 1 400); do mosio edit p text hook/title \"kill-\$i-\$(seq -s x 1 800)\" > /dev/null 2>&1; done) & loop=\$!; sleep 3; pkill -KILL -u mosio -x mosio; kill \$loop 2>/dev/null; wait; true; }"
complete=$(tail -c 20 $W/p/scenes/01-hook.html | grep -c '</html>')
st=$(u "cd $W && mosio status p")
stray=$(echo "$st" | jq '[.changed[] | select(.file | contains(".tmp"))] | length')
if [ "$complete" = 1 ] && [ "$stray" = 0 ] && echo "$st" | jq -e .ok >/dev/null; then R[revisions-5]=PASS; else R[revisions-5]=FAIL; fi
echo "  R5: scene complete=$complete stray_tracked_temp=$stray temp_files_on_disk=$(find $W/p -name '.tmp*' | wc -l)"

# R6: status is side-effect free
n0=$(u "cd $W && mosio log p" | jq '.revisions | length')
s1=$(u "cd $W && mosio status p"); n1=$(u "cd $W && mosio log p" | jq '.revisions | length')
u "cd $W && mosio commit p -m clean > /dev/null"; s2=$(u "cd $W && mosio status p")
if [ "$n0" = "$n1" ] && echo "$s1" | jq -e '.dirty == true' >/dev/null && echo "$s2" | jq -e '.dirty == false and .tree == .head_tree' >/dev/null; then R[revisions-6]=PASS; else R[revisions-6]=FAIL; fi
echo "  R6: log $n0 -> $n1 after status; dirty=$(echo "$s1" | jq .dirty) then clean: $(echo "$s2" | jq -c '{dirty, tree, head}')"

# R7: cross-process writer holding the same flock
T=$(tree)
u "cd $W && { flock p/.mosio/lock -c 'sleep 2; echo \"<!-- other writer -->\" >> p/scenes/02-product.html' & sleep 0.3;
   s=\$(date +%s%N); mosio edit p --base-tree $T text hook/title from-cli > r7a.json 2>&1; echo \$(( (\$(date +%s%N)-s)/1000000 )) > r7a.ms; wait; }"
T2=$(tree)
u "cd $W && { flock p/.mosio/lock -c 'sleep 2' & sleep 0.3; s=\$(date +%s%N); mosio edit p --base-tree $T2 text hook/title from-cli-2 > r7b.json 2>&1;
   echo \$(( (\$(date +%s%N)-s)/1000000 )) > r7b.ms; wait; }"
a_ms=$(cat $W/r7a.ms); b_ms=$(cat $W/r7b.ms)
if jq -e '.code == "E_REVISION_CONFLICT" and .details.kind == "tree"' $W/r7a.json >/dev/null && [ "$a_ms" -ge 1500 ] \
   && jq -e .ok $W/r7b.json >/dev/null && [ "$b_ms" -ge 1500 ]; then R[revisions-7]=PASS; else R[revisions-7]=FAIL; fi
echo "  R7: stale-after-wait=$(jq -r .code $W/r7a.json) waited_ms=$a_ms; fresh-token waited_ms=$b_ms ok=$(jq -r .ok $W/r7b.json)"

# R8: kill -9 between temp write and rename
u "cd $W && mosio commit p -m pre-kill > /dev/null"
T=$(tree); H=$(head); before=$(sha256sum $W/p/scenes/01-hook.html | cut -d' ' -f1)
u "cd $W && MOSIO_FAULT=kill@write:1 mosio edit p text hook/title torn > r8a.json 2>&1; echo \$? > r8a.rc"
after=$(sha256sum $W/p/scenes/01-hook.html | cut -d' ' -f1); T_after=$(tree); tmpa=$(find $W/p -name '.tmp*' | wc -l)
u "cd $W && mosio edit p text hook/title changed-for-commit > /dev/null"
young=$(find $W/p -name '.tmp*' | wc -l)   # a young temp may still belong to a writer staging a copy: kept
find $W/p -name '.tmp*' -exec touch -d '-11 minutes' {} +
u "cd $W && mosio edit p text hook/title changed-for-commit-2 > /dev/null"
swept=$(find $W/p -name '.tmp*' | wc -l)   # once older than 10 minutes, the next locked mutation removes it
T_mid=$(tree)
# commit writes: revision json (1), log (2), HEAD (3): die before HEAD is renamed
u "cd $W && MOSIO_FAULT=kill@write:3 mosio commit p -m killed > r8b.json 2>&1; echo \$? > r8b.rc"
H_after=$(head); log_ok=$(u "cd $W && mosio log p" | jq -r .ok)
u "cd $W && mosio commit p -m after-kill > r8c.json 2>&1"
if [ "$(cat $W/r8a.rc)" = 137 ] && [ "$before" = "$after" ] && [ "$T" = "$T_after" ] && [ "$young" -ge 1 ] && [ "$swept" = 0 ] && [ "$(cat $W/r8b.rc)" = 137 ] \
   && [ "$H_after" = "$H" ] && [ "$log_ok" = true ] && jq -e '.ok and .tree == "'"$T_mid"'"' $W/r8c.json >/dev/null; then R[revisions-8]=PASS; else R[revisions-8]=FAIL; fi
echo "  R8: edit killed rc=$(cat $W/r8a.rc) scene_unchanged=$([ "$before" = "$after" ] && echo yes || echo NO) token_unchanged=$([ "$T" = "$T_after" ] && echo yes || echo NO) stray_tmp_after_kill=$tmpa kept_while_young=$([ "$young" -ge 1 ] && echo yes || echo NO) swept_once_stale=$([ "$swept" = 0 ] && echo yes || echo NO);"
echo "      commit killed before HEAD rc=$(cat $W/r8b.rc) head_unchanged=$([ "$H_after" = "$H" ] && echo yes || echo NO) log_loads=$log_ok next_commit=$(jq -c '{ok,revision}' $W/r8c.json)"

# R9: a real commit-vs-edit race (both tokens on both sides)
r9=PASS; wins=""
for i in $(seq 1 20); do
  # start every round from a dirty tree, so the commit really moves HEAD (committing a clean tree is a no-op that
  # rightly conflicts with nobody)
  u "cd $W && mosio edit p text hook/title round-$i > /dev/null"
  T=$(tree); H=$(head)
  u "cd $W && { mosio commit p -m race-\$\$ --base-tree $T --base-rev $H > r9c.json 2>&1 & mosio edit p --base-tree $T --base-rev $H text hook/kicker race-$i > r9e.json 2>&1 & wait; }"
  n=$(cat $W/r9c.json $W/r9e.json | jq -s '[.[] | select(.ok == true)] | length')
  wins="$wins $n"; [ "$n" = 1 ] || r9=FAIL
  # a winning edit leaves the tree dirty; a winning commit leaves it clean: both are fine for the next round
done
R[revisions-9]=$r9
echo "  R9: winners per round:$wins"

# R10: external writers that follow the project-lock contract (reference implementation in shell) against CLI edits
T=$(tree)
cat > $W/ext-writer.sh <<'EXT'
#!/usr/bin/env bash
# the project-lock contract reference external writer: lock, then check the token, then write (temp + rename), then release.
p=$1; want=$2; id=$3
exec 9>>"$p/.mosio/lock"; flock -x 9
now=$(mosio status "$p" | jq -r .tree)            # status does not lock, so it can run while we hold the lock
if [ "$now" = "$want" ]; then
  f="$p/scenes/01-hook.html"; t="$p/scenes/.tmp-ext-$id"
  sed "s|<body|<!-- ext-$id --><body|" "$f" > "$t" && mv "$t" "$f" && echo won > "$p/../ext-$id.won"
fi
flock -u 9
EXT
chmod +x $W/ext-writer.sh
u "cd $W && rm -f ext-*.won r10-*.json && for i in 1 2 3 4 5 6 7 8; do ./ext-writer.sh p $T \$i & mosio edit p --base-tree $T text hook/title cli-\$i > r10-\$i.json 2>&1 & done; wait"
ext=$(ls $W/ext-*.won 2>/dev/null | wc -l); cli=$(cat $W/r10-*.json | jq -s '[.[] | select(.ok == true)] | length')
[ $((ext + cli)) = 1 ] && R[revisions-10]=PASS || R[revisions-10]=FAIL
echo "  R10: external winners=$ext cli winners=$cli (exactly one expected)"

# R11: lock hand-off
u "cd $W && mosio edit p text hook/title handoff > /dev/null"
u "cd $W && { exec 9>>p/.mosio/lock; flock -x 9; s=\$(date +%s%N); MOSIO_LOCK_FD=9 mosio commit p -m handoff > r11a.json 2>&1;
   echo \$(( (\$(date +%s%N)-s)/1000000 )) > r11a.ms; exec 8</etc/hostname; MOSIO_LOCK_FD=8 mosio commit p -m wrongfd > r11b.json 2>&1; flock -u 9; }"
if jq -e .ok $W/r11a.json >/dev/null && [ "$(cat $W/r11a.ms)" -lt 5000 ] && jq -e '.code == "E_PROJECT_LOCKED"' $W/r11b.json >/dev/null; then R[revisions-11]=PASS; else R[revisions-11]=FAIL; fi
echo "  R11: hand-off commit ok=$(jq -r .ok $W/r11a.json) in $(cat $W/r11a.ms) ms; wrong fd -> $(jq -r .code $W/r11b.json)"

# R12: stat cache with a 5 GB asset (sparse file: hashing it once still reads 5 GB)
u "cd $W && truncate -s 5G p/assets/big.bin && s=\$(date +%s%N); mosio status p > r12-cold.json; echo \$(( (\$(date +%s%N)-s)/1000000 )) > r12-cold.ms; sleep 2.5;
   mosio status p > /dev/null; T=\$(jq -r .tree r12-cold.json);
   s=\$(date +%s%N); mosio edit p --base-tree \$T text hook/title warm > r12-edit.json; echo \$(( (\$(date +%s%N)-s)/1000000 )) > r12-warm.ms;
   T2=\$(jq -r .tree r12-edit.json); touch p/assets/big.bin; mosio status p | jq -r .tree > r12-touch.tree; echo \$T2 > r12-before.tree"
warm=$(cat $W/r12-warm.ms)
if jq -e .ok $W/r12-edit.json >/dev/null && [ "$warm" -lt 200 ] && cmp -s $W/r12-touch.tree $W/r12-before.tree; then R[revisions-12]=PASS; else R[revisions-12]=FAIL; fi
echo "  R12: 5 GB tracked; cold status $(cat $W/r12-cold.ms) ms; warm edit --base-tree ${warm} ms; token after touch unchanged=$(cmp -s $W/r12-touch.tree $W/r12-before.tree && echo yes || echo NO)"
u "rm -f $W/p/assets/big.bin"

# R13: modes and ignored files
u "cd $W && chmod 664 p/scenes/01-hook.html && mosio edit p text hook/title mode > /dev/null"
mode=$(stat -c %a $W/p/scenes/01-hook.html)
T=$(tree)
u "cd $W && mkdir -p p/.git p/node_modules/x && echo x > p/.git/HEAD && echo x > p/node_modules/x/a.js && echo x > p/scenes/.01-hook.html.swp && echo x > p/scenes/01-hook.html~"
T2=$(tree)
u "rm -rf $W/p/.git $W/p/node_modules $W/p/scenes/.01-hook.html.swp $W/p/scenes/01-hook.html~"
[ "$mode" = 664 ] && [ "$T" = "$T2" ] && R[revisions-13]=PASS || R[revisions-13]=FAIL
echo "  R13: mode after edit=$mode (was 664); token unchanged by .git/node_modules/swap/backup files=$([ "$T" = "$T2" ] && echo yes || echo NO)"

# R14: rollback keeps uncommitted work
u "cd $W && mosio commit p -m base14 > r14-base.json && mosio edit p text hook/title r14 > /dev/null && echo precious > p/assets/new.bin && mosio rollback p \$(jq -r .revision r14-base.json | head -c 16) > r14.json"
snap=$(jq -r .snapshot $W/r14.json)
u "cd $W && mosio rollback p $snap > r14b.json"
if [ "$snap" != null ] && [ ! -e $W/p/assets/never ] && [ "$(cat $W/p/assets/new.bin 2>/dev/null)" = precious ]; then R[revisions-14]=PASS; else R[revisions-14]=FAIL; fi
echo "  R14: snapshot=$snap; new.bin restored from it=$([ "$(cat $W/p/assets/new.bin 2>/dev/null)" = precious ] && echo yes || echo NO)"
u "rm -f $W/p/assets/new.bin"

# R15: render reads the manifest of its own revision, under the lock
u "rm -rf $W/w1 && cp -r $F/w1-kinetic $W/w1 && cd $W && mosio commit w1 -m base > /dev/null"
u "cd $W && { flock w1/.mosio/lock -c 'sleep 2; jq \".scenes[0].frames = 270\" w1/mosio.json > w1/m.json && mv w1/m.json w1/mosio.json' & sleep 0.3; mosio render w1 -o out/r15.mp4 > r15.json 2>&1; wait; }"
rev=$(jq -r .revision $W/r15.json)
rframes=$(u "cd $W && mosio show w1 $rev" | jq '[.manifest.scenes[].frames] | add')
total=$(jq -r .total_frames $W/r15.json)
[ "$total" = 270 ] && [ "$rframes" = 270 ] && R[revisions-15]=PASS || R[revisions-15]=FAIL
echo "  R15: output total_frames=$total, frames in the reported revision's mosio.json=$rframes (edit landed during the lock wait)"

# R16: fsck and gc on a real rendered project: commit, edit, render, rollback, gc --dry-run, gc, fsck clean, the render cache still hits
misses() { u "cd $W && mosio plan w1" | jq '[.units[] | select(.status == "miss")] | length'; }
u "cd $W && mosio commit w1 -m r16-base > /dev/null && mosio render w1 -o out/r16a.mp4 > r16a.json"
base16=$(jq -r .revision $W/r16a.json)
u "cd $W && jq '.scenes[0].frames = 240' w1/mosio.json > w1/m.json && mv w1/m.json w1/mosio.json && mosio render w1 -o out/r16b.mp4 > r16b.json && mosio rollback w1 $base16 > r16-rb.json"
m0=$(misses)
u "cd $W && mosio gc w1 --dry-run --json > r16-dry.json; echo \$? > r16-dry.rc; mosio gc w1 --json > r16-gc.json; echo \$? > r16-gc.rc; mosio fsck w1 --json > r16-fsck.json; echo \$? > r16-fsck.rc"
m1=$(misses)
dry=$(jq -c '.would_free' $W/r16-dry.json); real=$(jq -c '.freed' $W/r16-gc.json)
# a second pass with no grace: only what the current render uses survives, and it still hits
u "cd $W && mosio render w1 -o out/r16c.mp4 > r16c.json && mosio gc w1 --expire 0 --dry-run --json > r16-dry0.json && mosio gc w1 --expire 0 --json > r16-gc0.json; echo \$? > r16-gc0.rc; mosio fsck w1 --json > r16-fsck0.json; echo \$? > r16-fsck0.rc"
m2=$(misses)
dry0=$(jq -c '.would_free' $W/r16-dry0.json); real0=$(jq -c '.freed' $W/r16-gc0.json)
if [ "$m0" = 0 ] && [ "$m1" = 0 ] && [ "$m2" = 0 ] && [ "$dry" = "$real" ] && [ "$dry0" = "$real0" ] && jq -e '.freed.blobs > 0 and .cache_entries.dropped > 0' $W/r16-gc0.json >/dev/null && [ "$(cat $W/r16-dry.rc $W/r16-gc.rc $W/r16-fsck.rc $W/r16-gc0.rc $W/r16-fsck0.rc | tr -d '\n')" = 00000 ] \
   && jq -e '.ok and .summary.errors == 0' $W/r16-fsck.json $W/r16-fsck0.json >/dev/null; then R[revisions-16]=PASS; else R[revisions-16]=FAIL; fi
echo "  R16: misses before gc=$m0, after gc=$m1, after gc --expire 0=$m2; dry-run $dry == freed $real; fsck errors=$(jq -r .summary.errors $W/r16-fsck.json)/$(jq -r .summary.errors $W/r16-fsck0.json); expire 0: dry-run $dry0 == freed $real0, dropped $(jq -r .cache_entries.dropped $W/r16-gc0.json) cache entries"

# R17: takes, compare, dirty switch, undo after a bad rollback
u "cd $W && mosio commit p -m r17-base > r17-base.json && mosio take new p warm --title warmer > r17-new.json"
base17=$(jq -r .revision $W/r17-base.json)
u "cd $W && mosio edit p text hook/title main-side > /dev/null && mosio commit p -m main-side > r17-m.json"
main17=$(jq -r .revision $W/r17-m.json)
u "cd $W && mosio take switch p warm > r17-sw.json && mosio edit p text hook/title warm-side > /dev/null && mosio commit p -m warm-side > r17-w.json"
warm17=$(jq -r .revision $W/r17-w.json)
u "cd $W && mosio take compare p main warm > r17-cmp.json; mosio take list p > r17-list.json; mosio take keep p warm --into main > r17-keep.json; echo \$? > r17-keep.rc"
u "cd $W && mosio edit p text hook/title unsaved > /dev/null; mosio take switch p main > r17-dirty.json; echo \$? > r17-dirty.rc"
dirty_txt=$(grep -o 'data-mosio-id="hook/title"[^<]*' $W/p/scenes/01-hook.html | sed 's/.*>//')
u "cd $W && mosio take switch p main --discard > r17-disc.json"
T17=$(tree)
u "cd $W && mosio rollback p $base17 > r17-rb.json && mosio undo p > r17-undo.json"
if jq -e '.merge == "merge" and .base == ["'"$base17"'"] and .a_only == ["'"$main17"'"] and .b_only == ["'"$warm17"'"] and ([.diff.changes[] | select(.id == "hook/title" and .before == "main-side" and .after == "warm-side")] | length) == 1' $W/r17-cmp.json >/dev/null \
   && jq -e '[.takes[] | select(.name == "warm" and .ahead == 1 and .behind == 1)] | length == 1' $W/r17-list.json >/dev/null \
   && jq -e '.code == "E_MERGE_CONFLICT"' $W/r17-keep.json >/dev/null && jq -e '.code == "E_TAKE_DIRTY"' $W/r17-dirty.json >/dev/null && [ "$dirty_txt" = unsaved ] \
   && jq -e '.ok and .undone == "rollback" and .to == "'"$main17"'"' $W/r17-undo.json >/dev/null && [ "$(tree)" = "$T17" ] && [ "$(head)" = "$main17" ]; then R[revisions-17]=PASS; else R[revisions-17]=FAIL; fi
echo "  R17: compare=$(jq -c '{merge,base}' $W/r17-cmp.json) keep=$(jq -r .code $W/r17-keep.json) dirty_switch=$(jq -r .code $W/r17-dirty.json) undo=$(jq -c '{undone,to}' $W/r17-undo.json) token_restored=$([ "$(tree)" = "$T17" ] && echo yes || echo NO)"

# R18: kill -9 between the reflog line and the ref write
u "cd $W && mosio edit p text hook/title r18 > /dev/null"
H18=$(head)
u "cd $W && MOSIO_FAULT=kill@write:3 mosio commit p -m r18-killed > r18-kill.json 2>&1; echo \$? > r18-kill.rc"
H18b=$(head)
u "cd $W && mosio fsck p --json > r18-fsck.json; echo \$? > r18-fsck.rc; mosio reflog p > r18-reflog.json; mosio commit p -m r18-after > r18-after.json; mosio fsck p --json > r18-fsck2.json; echo \$? > r18-fsck2.rc"
if [ "$(cat $W/r18-kill.rc)" = 137 ] && [ "$H18" = "$H18b" ] && jq -e '.ok and .summary.errors == 0' $W/r18-fsck.json $W/r18-fsck2.json >/dev/null \
   && [ "$(cat $W/r18-fsck.rc $W/r18-fsck2.rc | tr -d '\n')" = 00 ] && jq -e '.unapplied == 1' $W/r18-reflog.json >/dev/null && jq -e '.ok' $W/r18-after.json >/dev/null; then R[revisions-18]=PASS; else R[revisions-18]=FAIL; fi
echo "  R18: kill rc=$(cat $W/r18-kill.rc) head_unchanged=$([ "$H18" = "$H18b" ] && echo yes || echo NO) fsck_errors=$(jq -r .summary.errors $W/r18-fsck.json) unapplied=$(jq -r .unapplied $W/r18-reflog.json) next_commit=$(jq -c '{ok,revision}' $W/r18-after.json) fsck_after_errors=$(jq -r .summary.errors $W/r18-fsck2.json)"

# R19: the id is the tree and the parents, nothing else
u "cd $W && rm -rf q1 q2 && cp -r $F/w3-promo q1 && cp -r $F/w3-promo q2 && mosio commit q1 -m 'first words' --prompt 'make it pop' --model model-a > r19-a.json && sleep 2 && mosio commit q2 -m 'quite other words' > r19-b.json"
if [ "$(jq -r .revision $W/r19-a.json)" = "$(jq -r .revision $W/r19-b.json)" ] && jq -e '.revision | length == 16' $W/r19-a.json >/dev/null; then R[revisions-19]=PASS; else R[revisions-19]=FAIL; fi
echo "  R19: ids $(jq -r .revision $W/r19-a.json) vs $(jq -r .revision $W/r19-b.json)"

# R30: chunked media, packs, zstd text: digests stay v1's, edits add few chunks, gc --pack keeps every byte readable
cnt() { find $W/c30/.mosio/cache/cas/chunks -type f 2>/dev/null | wc -l; }
# seeded bytes (not /dev/urandom): chunk boundaries, and so the chunk counts checked below, are the same every run
printf '%s\n' '#!/usr/bin/env python3' 'import random, sys' 'sys.stdout.buffer.write(random.Random(int(sys.argv[1])).randbytes(int(sys.argv[2])))' > $W/rnd30 && chmod 755 $W/rnd30
u "cd $W && rm -rf c30 *.orig && cp -r $F/w3-promo c30 && mkdir -p c30/assets && ffmpeg -hide_banner -loglevel error -nostdin -y -f lavfi -i 'testsrc2=size=1280x720:rate=30,noise=alls=60:allf=t' -t 5 -c:v libx264 -preset ultrafast -b:v 14M c30/assets/clip.mp4 && $W/rnd30 1 25165824 > c30/assets/blob.bin && cp c30/assets/clip.mp4 clip30.orig && cp c30/assets/blob.bin blob30a.orig && mosio commit c30 -m c30-a > c30a.json"
revA=$(jq -r .revision $W/c30a.json); a=$(cnt)
u "cd $W && $W/rnd30 2 2097152 > extra30 && cat extra30 >> c30/assets/blob.bin && cp c30/assets/blob.bin blob30b.orig && mosio commit c30 -m c30-b > c30b.json"
b=$(cnt)
u "cd $W && cp blob30a.orig c30/assets/blob.bin && $W/rnd30 3 204800 | dd of=c30/assets/blob.bin bs=1k seek=9000 count=200 conv=notrunc iflag=fullblock status=none && cp c30/assets/blob.bin blob30c.orig && mosio commit c30 -m c30-c > c30c.json"
c=$(cnt)
dg=$(jq -r '.entries["assets/clip.mp4"].digest' $W/c30/.mosio/index.json); [ -f $W/c30/.mosio/cache/cas/${dg:0:2}/$dg.m ] || dg=no-manifest-under-v1-digest; v1=$(u "cd $W && mosio media probe c30/assets/clip.mp4" | jq -r .media.blake3)
textz=$(find $W/c30/.mosio/cache/cas -name '*.z' | wc -l)
u "cd $W && mosio gc c30 --pack --expire 0 --dry-run --json > c30-dry.json; mosio gc c30 --pack --expire 0 --json > c30-gc.json; echo \$? > c30-gc.rc; mosio fsck c30 --json > c30-fsck.json; echo \$? > c30-fsck.rc"
left=$(cnt); packs=$(ls $W/c30/.mosio/cache/cas/packs/*.pack 2>/dev/null | wc -l)
u "cd $W && mosio rollback c30 $revA > c30-rb.json; cmp c30/assets/blob.bin blob30a.orig && cmp c30/assets/clip.mp4 clip30.orig && echo same > c30-same"
if [ "$a" -ge 15 ] && [ $((b - a)) -le 6 ] && [ $((c - b)) -le 5 ] && [ "$dg" = "$v1" ] && [ -n "$dg" ] && [ "$textz" -ge 1 ] \
   && jq -e '.ok and .dry_run' $W/c30-dry.json >/dev/null \
   && jq -e --argjson d "$(jq .packs.would_pack.objects $W/c30-dry.json)" '.ok and .packs.packed.objects == $d and $d > 0' $W/c30-gc.json >/dev/null \
   && [ "$left" = 0 ] && [ "$packs" -ge 1 ] && [ "$(cat $W/c30-gc.rc $W/c30-fsck.rc | tr -d '\n')" = 00 ] && jq -e '.ok and .summary.errors == 0 and .stats.packs >= 1' $W/c30-fsck.json >/dev/null \
   && [ "$(cat $W/c30-same 2>/dev/null)" = same ]; then R[revisions-30]=PASS; else R[revisions-30]=FAIL; fi
echo "  R30: chunks A=$a, +append=$((b - a)), +edit=$((c - b)); clip digest $dg == v1 $v1; text blobs zstd=$textz; packed $(jq -c .packs.packed $W/c30-gc.json), loose chunks left=$left, packs=$packs; fsck errors=$(jq -r .summary.errors $W/c30-fsck.json); rollback byte-identical=$(cat $W/c30-same 2>/dev/null || echo NO)"

# R31: element-level merge
u "rm -rf $W/m31 && cp -r $F/w3-promo $W/m31 && cd $W && mosio commit m31 -m base > r31-base.json && mosio take new m31 feat > /dev/null"
u "cd $W && mosio edit m31 text hook/kicker main-kicker > /dev/null && mosio edit m31 style hook/price top 12px > /dev/null && mosio commit m31 -m main > r31-main.json"
u "cd $W && mosio take switch m31 feat > /dev/null && mosio edit m31 text hook/title feat-title > /dev/null && mosio edit m31 style hook/price left 30px > /dev/null && mosio commit m31 -m feat > r31-feat.json && mosio take switch m31 main > /dev/null"
u "cd $W && mosio status m31" > $W/r31-st0.json
u "cd $W && mosio merge m31 feat --dry-run > r31-dry.json; mosio status m31 > r31-st1.json; mosio merge m31 feat > r31-merge.json; echo \$? > r31-merge.rc; mosio fsck m31 --json > r31-fsck1.json; echo \$? >> r31-merge.rc"
S31=$W/m31/scenes/01-hook.html
c1=0; grep -q 'main-kicker' $S31 && grep -q 'feat-title' $S31 && grep -q 'top: *12px' $S31 && grep -q 'left: *30px' $S31 && c1=1
# the same title edited two ways
u "cd $W && mosio take new m31 c1 > /dev/null && mosio edit m31 text hook/title main-title > /dev/null && mosio commit m31 -m main-title > /dev/null && mosio take switch m31 c1 > /dev/null && mosio edit m31 text hook/title c1-title > /dev/null && mosio commit m31 -m c1-title > /dev/null && mosio take switch m31 main > /dev/null"
u "cd $W && mosio status m31" > $W/r31-st2.json
u "cd $W && mosio merge m31 c1 > r31-conf.json; echo \$? > r31-conf.rc; mosio status m31 > r31-st3.json"
markers=$(grep -rlE '^(<<<<<<<|>>>>>>>|=======)' $W/m31/scenes $W/m31/mosio.json 2>/dev/null | wc -l)
u "cd $W && mosio merge m31 c1 --resolve 'scenes/01-hook.html#hook/title.text=theirs' > r31-res.json; mosio fsck m31 --json > r31-fsck2.json; echo \$? > r31-fsck2.rc"
if jq -e '.merge == "clean" and .dry_run == true and (.conflicts | length) == 0' $W/r31-dry.json >/dev/null \
   && [ "$(jq -r .head $W/r31-st0.json)" = "$(jq -r .head $W/r31-st1.json)" ] && [ "$(jq -r .tree $W/r31-st0.json)" = "$(jq -r .tree $W/r31-st1.json)" ] \
   && jq -e '.ok and .merge == "clean" and (.parents | length) == 2' $W/r31-merge.json >/dev/null && [ "$(tr -d '\n' < $W/r31-merge.rc)" = 00 ] && [ "$c1" = 1 ] \
   && [ "$(jq -r .code $W/r31-conf.json)" = E_MERGE_CONFLICT ] && [ "$(cat $W/r31-conf.rc)" = 2 ] \
   && jq -e '.conflicts | length == 1 and (.[0] | .kind == "edit_edit" and .file == "scenes/01-hook.html" and .id == "hook/title" and .field == "text" and .ours == "main-title" and .theirs == "c1-title")' $W/r31-conf.json >/dev/null \
   && [ "$(jq -r .head $W/r31-st2.json)" = "$(jq -r .head $W/r31-st3.json)" ] && [ "$(jq -r .tree $W/r31-st2.json)" = "$(jq -r .tree $W/r31-st3.json)" ] && [ "$markers" = 0 ] \
   && jq -e '.ok and .merge == "clean" and (.parents | length) == 2' $W/r31-res.json >/dev/null && grep -q 'c1-title' $S31 \
   && jq -e '.ok and .summary.errors == 0' $W/r31-fsck1.json $W/r31-fsck2.json >/dev/null && [ "$(cat $W/r31-fsck2.rc)" = 0 ]; then R[revisions-31]=PASS; else R[revisions-31]=FAIL; fi
echo "  R31: dry=$(jq -c '{merge,dry_run}' $W/r31-dry.json) merge=$(jq -c '{merge,parents}' $W/r31-merge.json) both_edits_in_file=$c1 conflict=$(jq -c '[.code, (.conflicts[0] | [.kind,.file,.id,.field])]' $W/r31-conf.json) unchanged_on_conflict=$([ "$(jq -r .tree $W/r31-st2.json)" = "$(jq -r .tree $W/r31-st3.json)" ] && echo yes || echo NO) markers=$markers resolved=$(jq -c '{merge,parents}' $W/r31-res.json)"


for k in revisions-1 revisions-2 revisions-3 revisions-4 revisions-5 revisions-6 revisions-7 revisions-8 revisions-9 revisions-10 revisions-11 revisions-12 revisions-13 revisions-14 revisions-15 revisions-16 revisions-17 revisions-18 revisions-19 revisions-30 revisions-31; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg R1 "${R[revisions-1]}" --arg R2 "${R[revisions-2]}" --arg R3 "${R[revisions-3]}" \
  --arg R4 "${R[revisions-4]}" --arg R5 "${R[revisions-5]}" --arg R6 "${R[revisions-6]}" \
  --arg R7 "${R[revisions-7]}" --arg R8 "${R[revisions-8]}" --arg R9 "${R[revisions-9]}" --arg R10 "${R[revisions-10]}" \
  --arg R11 "${R[revisions-11]}" --arg R12 "${R[revisions-12]}" --arg R13 "${R[revisions-13]}" --arg R14 "${R[revisions-14]}" \
  --arg R15 "${R[revisions-15]}" --arg R16 "${R[revisions-16]}" --arg R17 "${R[revisions-17]}" --arg R18 "${R[revisions-18]}" \
  --arg R19 "${R[revisions-19]}" --arg R30 "${R[revisions-30]}" --arg R31 "${R[revisions-31]}" > /tmp/acc-revisions.json
cp /tmp/acc-revisions.json $W/summary.json
! grep -q FAIL $W/summary.json
