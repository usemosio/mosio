#!/usr/bin/env bash
# Review-notes acceptance (mosio.notes/1), through real CLI processes and a real Chromium. Run as root in the sandbox;
# Mosio runs as `mosio`.
#   notes-1 add: a note on a box at 2.0 s stores the frame, the region, the element under it (with scene file:line)
#           and a capture PNG with the region drawn on it; the edit is a revision and the tree is clean afterwards
#   notes-2 list/show: open first, counts, the capture path; show carries the scene source line
#   notes-3 an agent replies and resolves against HEAD: status, resolution revision, replies; each step is a revision
#   notes-4 a stale base is E_REVISION_CONFLICT and a bad revision/time/shape is refused without writing anything
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
W=/home/mosio/acc-notes
u "rm -rf $W && mkdir -p $W && cp -r $REPO/fixtures/w3-promo $W/p"
P=$W/p
u "mosio commit $P --message=base > $W/base.json"
# where the hook title is at 2.0 s (frame 60): a box around it
u "mosio preview $P --scene hook --frames 60 -o $W/prev > $W/prev.json"
rect=$(jq -c '[.stills[0].boxes[]|select(.id=="hook/title")][0].rect' $W/prev.json)
echo "  hook/title at 2.0 s: $rect"
bx=$(jq -r '"\(.x + 4),\(.y + 4),\(.width - 8),\(.height - 8)"' <<<"$rect")
u "mosio notes add $P --time 2.0 --box $bx --text 'Title is too small' --author human:studio > $W/add.json"
echo "  add: $(jq -c '{id:.note.id,frame:.note.time.frame,t:.note.time.time_s,scene:.note.scene,element:.note.element.id,at:.note.element.at,cap:.note.capture,rev:.revision}' $W/add.json)"
cap=$P/$(jq -r .note.capture.path $W/add.json)
u "mosio status $P > $W/status.json"

head=$(jq -r .head $W/status.json); tree=$(jq -r .tree $W/status.json)
log_rev=$(u "mosio log $P" | jq -r '.revisions[-1].message')
if [ "$(jq -r .note.id $W/add.json)" = n1 ] && [ "$(jq -r .note.time.frame $W/add.json)" = 60 ] \
   && jq -e ".note.time.time_s == 2" $W/add.json >/dev/null && [ "$(jq -r .note.element.id $W/add.json)" = hook/title ] \
   && jq -e '.note.element.at | startswith("scenes/01-hook.html:")' $W/add.json >/dev/null \
   && [ "$(jq -r .note.scene.id $W/add.json)" = hook ] && [ "$(jq -r .note.shape.kind $W/add.json)" = box ] \
   && u "head -c 8 $cap | od -An -c | tr -d ' ' | grep -q 'PNG'" && [ "$(u "stat -c %s $cap")" -gt 1000 ] \
   && [ "$(jq -r .dirty $W/status.json)" = false ] && [ "$head" = "$(jq -r .revision $W/add.json)" ] && [ "$log_rev" = "notes: add n1" ]; then R[notes-1]=PASS; else R[notes-1]=FAIL; fi
echo "  head=$head tree=$tree last revision message='$log_rev' capture=$(u "stat -c %s $cap") bytes"

u "mosio notes add $P --frame 200 --end-frame 230 --point 960,540 --text 'Pause here' --author human:studio > $W/add2.json"
u "mosio notes list $P > $W/list.json"
u "mosio notes show $P n1 > $W/show.json"
if [ "$(jq -r .counts.open $W/list.json)" = 2 ] && [ "$(jq -r '.notes|length' $W/list.json)" = 2 ] \
   && [ "$(jq -r '.notes[0].id' $W/list.json)" = n1 ] && [ "$(jq -r .note.id $W/add2.json)" = n2 ] \
   && [ "$(jq -r .note.time.end_frame $W/add2.json)" = 230 ] \
   && jq -e '.source.at | startswith("scenes/01-hook.html:")' $W/show.json >/dev/null \
   && [ "$(jq -r .project.changed_since_note $W/show.json)" = false ]; then R[notes-2]=PASS; else R[notes-2]=FAIL; fi
echo "  list: counts=$(jq -c .counts $W/list.json) order=$(jq -c '[.notes[].id]' $W/list.json) source=$(jq -r .source.at $W/show.json)"

u "mosio edit $P text -- hook/title 'A much bigger title' > /dev/null && mosio commit $P --message='bigger title' --author agent:test > $W/fix.json"
fix=$(jq -r .revision $W/fix.json)
u "mosio notes reply $P n1 --text 'Making it bigger' --author agent:test > $W/reply.json"
u "mosio notes resolve $P n1 --revision $fix --text 'Done in bigger title' --author agent:test > $W/resolve.json"
u "mosio notes list $P --status open > $W/open.json"
u "mosio notes show $P n1 > $W/show1.json"
u "mosio log $P" > $W/log.json
if [ "$(jq -r .note.status $W/resolve.json)" = resolved ] && [ "$(jq -r .note.resolution.revision $W/resolve.json)" = "$fix" ] \
   && [ "$(jq -r '.note.replies|length' $W/resolve.json)" = 2 ] && [ "$(jq -r '.note.replies[0].author.kind' $W/resolve.json)" = agent ] \
   && [ "$(jq -r '.notes|length' $W/open.json)" = 1 ] && [ "$(jq -r .counts.resolved $W/open.json)" = 1 ] \
   && [ "$(jq -r .note.status $W/show1.json)" = resolved ] && [ "$(jq -r .project.changed_since_note $W/show1.json)" = true ] \
   && [ "$(jq -r '.revisions[-1].message' $W/log.json)" = "notes: resolved n1" ] \
   && [ "$(jq -r '.revisions[-2].message' $W/log.json)" = "notes: reply n1" ]; then R[notes-3]=PASS; else R[notes-3]=FAIL; fi
echo "  resolve: $(jq -c '{status:.note.status,res:.note.resolution}' $W/resolve.json); log: $(jq -c '[.revisions[-4:][].message]' $W/log.json)"

# guards: nothing is written when the request is refused
before=$(u "mosio status $P" | jq -r .tree)
u "mosio notes add $P --time 2.0 --text x --base-tree 0000000000000000 > $W/stale.json"; stale_code=$(jq -r .code $W/stale.json)
u "mosio notes add $P --time 9999 --text x > $W/late.json"; late_code=$(jq -r .code $W/late.json)
u "mosio notes add $P --time 1 --box 1,2,3 --text x > $W/shape.json"; shape_code=$(jq -r .code $W/shape.json)
u "mosio notes resolve $P n2 --revision nope > $W/badrev.json"; rev_code=$(jq -r .code $W/badrev.json)
u "mosio notes resolve $P n1 --revision HEAD > $W/closed.json"; closed_code=$(jq -r .code $W/closed.json)
after=$(u "mosio status $P" | jq -r .tree)
echo "  refused: stale=$stale_code late=$late_code shape=$shape_code revision=$rev_code closed=$closed_code; tree unchanged: $([ "$before" = "$after" ] && echo yes || echo NO)"
if [ "$stale_code" = E_REVISION_CONFLICT ] && [ "$late_code" = E_NOTE_TIME ] && [ "$shape_code" = E_NOTE_SHAPE ] \
   && [ "$rev_code" = E_NOTE_REVISION ] && [ "$closed_code" = E_NOTE_CLOSED ] && [ "$before" = "$after" ]; then R[notes-4]=PASS; else R[notes-4]=FAIL; fi

for k in notes-1 notes-2 notes-3 notes-4; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg N1 "${R[notes-1]}" --arg N2 "${R[notes-2]}" --arg N3 "${R[notes-3]}" --arg N4 "${R[notes-4]}" > /tmp/acc-notes.json
cp /tmp/acc-notes.json $W/summary.json
! grep -q FAIL $W/summary.json
