#!/usr/bin/env bash
# Hub phase 0 acceptance (docs/design/HUB.md): `mosio remote serve ROOT --hub` through real CLI processes, each with its own
# token in MOSIO_REMOTE_TOKEN. Run as root in the sandbox; the CLI runs as the `mosio` user.
#   hub-1 tokens: `remote hub-token` prints a token once and stores only its hash (access.json mode 600); no token or an
#         unknown one is E_REMOTE_AUTH
#   hub-2 a writer pushes acme/promo, which the push creates; a reader of acme/* clones it byte-identical (fsck clean) and
#         pulls a later push fast-forward; the reflog on the Hub names the writer's user, not what the client sent
#   hub-3 roles: the reader cannot push (E_HUB_FORBIDDEN, nothing moves); a project the token cannot read is E_HUB_NOT_FOUND
#         whether it exists or not; a writer's push --force is E_HUB_FORBIDDEN, an admin's goes through
#   hub-4 quota: an owner over its quota_bytes is refused (E_HUB_QUOTA with used and limit) and a second owner is not
#   hub-5 the server's limit (GET /v1/limits) refuses a file over MOSIO_SYNC_MAX_BLOB before anything is sent (E_SYNC_LIMIT)
#   hub-6 the reference protocol is unchanged: the same project pushed to a plain `remote serve` and to the Hub clones to the
#         same files from both
#   hub-7 render API: a reader's render request is E_HUB_FORBIDDEN, an unknown revision E_RENDER_REVISION; a writer's render
#         of a pushed revision finishes, its video (token) and share link (no token) are the same MP4 and byte-identical to
#         `mosio render` of the same tree; the second render of that revision takes every segment from the Hub's cache;
#         a `quality: "draft"` render is byte-identical to `mosio render --draft` (half size), an unknown quality is refused
#   hub-8 review links: a done render has a review_url; its page (no token) is HTML with a strict CSP; two comments are posted
#         without a token, a credential-looking text and a frame past the video are refused, a visitor over the rate gets 429
#         with Retry-After; `mosio notes pull-review` adds two human notes at the rendered revision (the owner's token),
#         running it again adds nothing and records no revision
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-hub
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W"

# a Hub in $W/$1 (optional access.json extras in $2, a JSON object); prints its base URL. $3: extra env for the server
hub() {
  local root=$W/$1 log=$W/hub-$1.log
  u "mkdir -p $root && echo '${2:-{\}}' | jq '. + {tokens: []}' > $root/access.json && chmod 600 $root/access.json"
  u "(${3:-} nohup mosio remote serve $root --hub --listen 127.0.0.1:0 > $log 2>&1 &); for i in \$(seq 100); do grep -q listening $log 2>/dev/null && break; sleep 0.1; done"
  echo "http://$(jq -r .listening $log)"
}
tok() { u "mosio remote hub-token $W/$1 --user $2 $3" | jq -r .token; } # tok HUBDIR USER "--grant a/b=role ..."
as() { u "export MOSIO_REMOTE_TOKEN=$1; $2"; } # as TOKEN 'commands'
newp() { u "mosio init $1 --name acc > /dev/null && mkdir -p $1/assets && head -c $2 /dev/urandom > $1/assets/media.bin && mosio commit $1 -m media > /dev/null"; }
code_of() { jq -r '.code // "none"' "$1" 2>/dev/null || echo unreadable; }

# hub-1
H=$(hub h1)
T1=$(tok h1 ana "--grant acme/promo=write")
mode=$(stat -c %a $W/h1/access.json)
u "mosio remote hub-token $W/h1 --user budi --grant acme/promo=read > $W/h1-tok2.json"
newp $W/p1 2000000
u "mosio remote add $W/p1 origin $H/sync/acme/promo > /dev/null"
u "mosio push $W/p1 --json > $W/h1-anon.out 2>&1"
as mhub_0000 "mosio push $W/p1 --json > $W/h1-wrong.out 2>&1"
if [ "${#T1}" = 69 ] && [ "$mode" = 600 ] && ! grep -q "$T1" $W/h1/access.json && ! grep -q "$(jq -r .token $W/h1-tok2.json)" $W/h1/access.json \
   && [ "$(code_of $W/h1-anon.out)" = E_REMOTE_AUTH ] && [ "$(code_of $W/h1-wrong.out)" = E_REMOTE_AUTH ]; then
  R[hub-1]=PASS; else R[hub-1]=FAIL; fi
echo "  hub-1: token=${#T1} chars, access.json mode $mode, anon=$(code_of $W/h1-anon.out) wrong=$(code_of $W/h1-wrong.out)"

# hub-2 (the writer, a reader of acme/* and an admin share one Hub for hub-2 and hub-3)
H=$(hub h2)
TW=$(tok h2 ana "--grant acme/promo=write")
TR=$(tok h2 budi "--grant acme/*=read")
TA=$(tok h2 citra "--grant acme/promo=admin")
newp $W/p2 3000000
u "mosio remote add $W/p2 origin $H/sync/acme/promo > /dev/null"
as "$TW" "mosio push $W/p2 --json > $W/h2-push1.json; echo \$? > $W/h2-push1.rc"
as "$TR" "mosio clone $H/sync/acme/promo $W/c2 --json > $W/h2-clone.json; echo \$? > $W/h2-clone.rc; mosio fsck $W/c2 --json > $W/h2-fsck.json"
u "echo '<p>two</p>' >> $W/p2/scenes/\$(ls $W/p2/scenes | head -1) && mosio commit $W/p2 -m two > /dev/null"
as "$TW" "mosio push $W/p2 --json > $W/h2-push2.json"
as "$TR" "mosio pull $W/c2 --json > $W/h2-pull.json; echo \$? > $W/h2-pull.rc"
same=0; diff -r -x .mosio $W/p2 $W/c2 > /dev/null && same=1
who=$(jq -r '.msg // empty' $W/h2/projects/acme/promo/logs/refs/heads/main.jsonl 2>/dev/null | sort -u | tr '\n' ' ')
if [ "$(cat $W/h2-push1.rc)" = 0 ] && [ "$(cat $W/h2-clone.rc)" = 0 ] && [ "$(cat $W/h2-pull.rc)" = 0 ] && [ $same = 1 ] \
   && jq -e '.ok' $W/h2-fsck.json > /dev/null && [ "$(u "mosio status $W/c2" | jq -r .head)" = "$(u "mosio status $W/p2" | jq -r .head)" ] \
   && [ -n "$who" ] && ! echo "$who" | tr ' ' '\n' | grep -v '^$' | grep -qv '^push$\|^by$\|^hub:ana$'; then
  R[hub-2]=PASS; else R[hub-2]=FAIL; fi
echo "  hub-2: push=$(cat $W/h2-push1.rc) clone=$(cat $W/h2-clone.rc) pull=$(cat $W/h2-pull.rc) same_files=$same reflog_who=[$who]"

# hub-3
u "echo '<p>three</p>' >> $W/c2/scenes/\$(ls $W/c2/scenes | head -1) && mosio commit $W/c2 -m three > /dev/null"
before=$(cat $W/h2/projects/acme/promo/refs/heads/main 2>/dev/null)
as "$TR" "mosio push $W/c2 --json > $W/h3-reader.out 2>&1"
after=$(cat $W/h2/projects/acme/promo/refs/heads/main 2>/dev/null)
as "$TR" "mosio clone $H/sync/acme/secret $W/c3a --json > $W/h3-missing.out 2>&1"
as "$TW" "mosio clone $H/sync/beta/promo $W/c3b --json > $W/h3-other.out 2>&1"
# a diverged history: another clone of the writer moves main on, then p2 (behind, with its own revision) needs --force
as "$TW" "mosio clone $H/sync/acme/promo $W/c3w --json > /dev/null && echo '<p>ahead</p>' >> $W/c3w/scenes/\$(ls $W/c3w/scenes | head -1) && mosio commit $W/c3w -m ahead > /dev/null && mosio push $W/c3w --json > /dev/null"
u "echo '<p>alt</p>' >> $W/p2/scenes/\$(ls $W/p2/scenes | head -1) && mosio commit $W/p2 -m alt > /dev/null"
as "$TW" "mosio push $W/p2 --json > $W/h3-diverged.out 2>&1"
as "$TW" "mosio push $W/p2 --force --json > $W/h3-force-writer.out 2>&1"
as "$TA" "mosio push $W/p2 --force --json > $W/h3-force-admin.json 2>&1; echo \$? > $W/h3-force-admin.rc"
if [ "$(code_of $W/h3-reader.out)" = E_HUB_FORBIDDEN ] && [ "$before" = "$after" ] \
   && [ "$(code_of $W/h3-missing.out)" = E_HUB_NOT_FOUND ] && [ "$(code_of $W/h3-other.out)" = E_HUB_NOT_FOUND ] \
   && [ "$(code_of $W/h3-diverged.out)" = E_SYNC_DIVERGED ] && [ "$(code_of $W/h3-force-writer.out)" = E_HUB_FORBIDDEN ] \
   && [ "$(cat $W/h3-force-admin.rc)" = 0 ] && jq -e '.forced == true' $W/h3-force-admin.json > /dev/null; then
  R[hub-3]=PASS; else R[hub-3]=FAIL; fi
echo "  hub-3: reader push=$(code_of $W/h3-reader.out) ref_moved=$([ "$before" = "$after" ] && echo no || echo YES) missing=$(code_of $W/h3-missing.out) other=$(code_of $W/h3-other.out) diverged=$(code_of $W/h3-diverged.out) force(writer)=$(code_of $W/h3-force-writer.out) force(admin)=$(cat $W/h3-force-admin.rc)"

# hub-4
H=$(hub h4 '{"quota_bytes": {"acme": 1000000}}')
T4=$(tok h4 ana "--grant acme/*=write --grant beta/*=write")
newp $W/p4 3000000
u "mosio remote add $W/p4 origin $H/sync/acme/big > /dev/null && mosio remote add $W/p4 beta $H/sync/beta/big > /dev/null"
as "$T4" "mosio push $W/p4 --json > $W/h4-over.out 2>&1"
as "$T4" "mosio push $W/p4 beta --json > $W/h4-beta.json 2>&1; echo \$? > $W/h4-beta.rc"
if [ "$(code_of $W/h4-over.out)" = E_HUB_QUOTA ] && jq -e '.details.limit == 1000000 and (.details.used | type == "number")' $W/h4-over.out > /dev/null \
   && [ "$(cat $W/h4-beta.rc)" = 0 ]; then
  R[hub-4]=PASS; else R[hub-4]=FAIL; fi
echo "  hub-4: acme=$(code_of $W/h4-over.out) $(jq -c .details $W/h4-over.out 2>/dev/null) beta_rc=$(cat $W/h4-beta.rc)"

# hub-5: a Hub with a 1 MiB single-file limit; a 2 MB unchunkable file is refused by the client before any upload
H=$(hub h5 '{}' "MOSIO_SYNC_MAX_BLOB=1M")
T5=$(tok h5 ana "--grant acme/promo=write")
u "mosio init $W/p5 --name acc > /dev/null && mkdir -p $W/p5/assets && head -c 2000000 /dev/urandom | gzip -1 > $W/p5/assets/clip.gz && mosio commit $W/p5 -m gz > /dev/null && mosio remote add $W/p5 origin $H/sync/acme/promo > /dev/null"
as "$T5" "mosio push $W/p5 --json > $W/h5.out 2>&1"
objs=$(find $W/h5/projects -type f 2>/dev/null | wc -l)
if [ "$(code_of $W/h5.out)" = E_SYNC_LIMIT ] && [ "$objs" -le 2 ]; then R[hub-5]=PASS; else R[hub-5]=FAIL; fi
echo "  hub-5: $(code_of $W/h5.out), files on the Hub after the refusal: $objs"

# hub-6: the same project through a plain reference server and through the Hub
H=$(hub h6)
T6=$(tok h6 ana "--grant acme/promo=write")
u "(nohup mosio remote serve $W/plain --listen 127.0.0.1:0 > $W/plain.log 2>&1 &); for i in \$(seq 100); do grep -q listening $W/plain.log 2>/dev/null && break; sleep 0.1; done"
P="http://$(jq -r .listening $W/plain.log)"
newp $W/p6 2500000
u "mosio remote add $W/p6 plain $P > /dev/null && mosio remote add $W/p6 hub $H/sync/acme/promo > /dev/null"
u "mosio push $W/p6 plain --json > $W/h6-plain.json; mosio clone $P $W/c6p --json > /dev/null"
as "$T6" "mosio push $W/p6 hub --json > $W/h6-hub.json; mosio clone $H/sync/acme/promo $W/c6h --json > /dev/null"
s6=0; diff -r -x .mosio $W/c6p $W/c6h > /dev/null && diff -r -x .mosio $W/p6 $W/c6h > /dev/null && s6=1
if [ $s6 = 1 ] && jq -e '.ok' $W/h6-plain.json $W/h6-hub.json > /dev/null; then R[hub-6]=PASS; else R[hub-6]=FAIL; fi
echo "  hub-6: plain and Hub clones identical to the source: $s6"

# hub-7
H=$(hub h7)
T7W=$(tok h7 ana "--grant acme/promo=write")
T7R=$(tok h7 budi "--grant acme/promo=read")
u "mosio init $W/p7 --name acc > /dev/null && mosio commit $W/p7 -m one > /dev/null && mosio remote add $W/p7 origin $H/sync/acme/promo > /dev/null && mosio render $W/p7 -o $W/ref7.mp4 > /dev/null && mosio render $W/p7 --draft -o $W/ref7d.mp4 > /dev/null"
as "$T7W" "mosio push $W/p7 --json > $W/h7-push.json"
rev=$(jq -r .new $W/h7-push.json)
api() { u "curl -sS -H 'Authorization: Bearer $1' $2"; } # api TOKEN 'curl args'
api "$T7R" "-X POST -d '{\"revision\":\"$rev\"}' $H/api/v1/projects/acme/promo/renders" > $W/h7-reader.json
api "$T7W" "-X POST -d '{\"revision\":\"0123456789abcdef\"}' $H/api/v1/projects/acme/promo/renders" > $W/h7-norev.json
wait_job() { # wait_job TOKEN ID OUT
  for i in $(seq 240); do api "$1" "$H/api/v1/renders/$2" > "$3"; s=$(jq -r .job.state "$3"); [ "$s" = done ] || [ "$s" = failed ] && return; sleep 1; done
}
id1=$(api "$T7W" "-X POST -d '{\"revision\":\"$rev\",\"priority\":\"final\"}' $H/api/v1/projects/acme/promo/renders" | jq -r .job.id)
wait_job "$T7W" "$id1" $W/h7-job1.json
api "$T7R" "-o $W/h7-video.mp4 $H/api/v1/renders/$id1/video" > /dev/null
u "curl -sS -o $W/h7-share.mp4 $H$(jq -r .job.share_url $W/h7-job1.json)"
id2=$(api "$T7W" "-X POST -d '{\"revision\":\"$rev\"}' $H/api/v1/projects/acme/promo/renders" | jq -r .job.id)
wait_job "$T7W" "$id2" $W/h7-job2.json
id3=$(api "$T7W" "-X POST -d '{\"revision\":\"$rev\",\"quality\":\"draft\"}' $H/api/v1/projects/acme/promo/renders" | jq -r .job.id)
wait_job "$T7W" "$id3" $W/h7-job3.json
api "$T7W" "-o $W/h7-draft.mp4 $H/api/v1/renders/$id3/video" > /dev/null
api "$T7W" "-X POST -d '{\"revision\":\"$rev\",\"quality\":\"low\"}' $H/api/v1/projects/acme/promo/renders" > $W/h7-badq.json
sha() { sha256sum "$1" | cut -d' ' -f1; }
if [ "$(code_of $W/h7-reader.json)" = E_HUB_FORBIDDEN ] && [ "$(code_of $W/h7-norev.json)" = E_RENDER_REVISION ] \
   && jq -e '.job.state == "done"' $W/h7-job1.json > /dev/null && [ -s $W/h7-video.mp4 ] \
   && [ "$(sha $W/h7-video.mp4)" = "$(sha $W/h7-share.mp4)" ] && [ "$(sha $W/h7-video.mp4)" = "$(sha $W/ref7.mp4)" ] \
   && jq -e '.job.state == "done" and .job.segments_cached == .job.segments_total and .job.segments_total >= 1' $W/h7-job2.json > /dev/null \
   && jq -e '.job.state == "done" and .job.quality == "draft"' $W/h7-job3.json > /dev/null && [ "$(sha $W/h7-draft.mp4)" = "$(sha $W/ref7d.mp4)" ] \
   && [ "$(sha $W/h7-draft.mp4)" != "$(sha $W/ref7.mp4)" ] && [ "$(code_of $W/h7-badq.json)" = E_SYNC_PROTOCOL ]; then
  R[hub-7]=PASS; else R[hub-7]=FAIL; fi
echo "  hub-7: reader=$(code_of $W/h7-reader.json) norev=$(code_of $W/h7-norev.json) job1=$(jq -c '.job|{state,segments_total,segments_cached,error_code}' $W/h7-job1.json) same_as_local=$([ "$(sha $W/h7-video.mp4)" = "$(sha $W/ref7.mp4)" ] && echo yes || echo NO) job2=$(jq -c '.job|{state,segments_cached}' $W/h7-job2.json) draft=$(jq -c '.job|{state,quality,error_code}' $W/h7-job3.json) draft_same_as_local=$([ "$(sha $W/h7-draft.mp4)" = "$(sha $W/ref7d.mp4)" ] && echo yes || echo NO) badq=$(code_of $W/h7-badq.json)"

# hub-8: the per-IP rate is 6 comments a minute here, so the last of the extra posts below is refused
H=$(hub h8 '{}' "MOSIO_HUB_REVIEW_IP_PER_MINUTE=6")
T8W=$(tok h8 ana "--grant acme/promo=write")
u "mosio init $W/p8 --name acc > /dev/null && mosio commit $W/p8 -m one > /dev/null && mosio remote add $W/p8 origin $H/sync/acme/promo > /dev/null"
as "$T8W" "mosio push $W/p8 --json > $W/h8-push.json"
rev8=$(jq -r .new $W/h8-push.json)
id8=$(api "$T8W" "-X POST -d '{\"revision\":\"$rev8\"}' $H/api/v1/projects/acme/promo/renders" | jq -r .job.id)
wait_job "$T8W" "$id8" $W/h8-job.json
share8=$(jq -r .job.share $W/h8-job.json)
u "curl -sS -D $W/h8-page.hdr -o $W/h8-page.html $H/review/$share8"
post8() { u "curl -sS -o $2 -w '%{http_code}' -X POST -d '$1' $H/review/$share8/comments"; } # post8 JSON OUTFILE -> status
K="sk-ant-api03-"; K+="A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6"
s1=$(post8 '{"name":"Budi","text":"Title is too small","frame":0}' $W/h8-c1.json)
s2=$(post8 '{"name":"Citra","text":"Cut this scene shorter","frame":1}' $W/h8-c2.json)
s3=$(post8 "{\"name\":\"Budi\",\"text\":\"log in with $K\",\"frame\":0}" $W/h8-secret.json)
s4=$(post8 '{"name":"Budi","text":"too late","frame":99999}' $W/h8-frame.json)
u "curl -sS $H/review/$share8/comments" > $W/h8-list.json
u "mosio notes pull-review $W/p8 --hub $H --render $id8 > $W/h8-noauth.out 2>&1"
as "$T8W" "mosio notes pull-review $W/p8 --hub $H --render $id8 > $W/h8-pull1.json 2>&1"
head8=$(u "mosio status $W/p8" | jq -r .head)
as "$T8W" "mosio notes pull-review $W/p8 --hub $H --render $id8 > $W/h8-pull2.json 2>&1"
head8b=$(u "mosio status $W/p8" | jq -r .head)
u "mosio notes list $W/p8 --full" > $W/h8-notes.json
s5=$(post8 '{"name":"Spam","text":"a","frame":0}' $W/h8-s5.json); s6=$(post8 '{"name":"Spam","text":"b","frame":0}' $W/h8-s6.json)
s7=$(post8 '{"name":"Spam","text":"c","frame":0}' $W/h8-s7.json)
u "curl -sS -D $W/h8-rate.hdr -o /dev/null -X POST -d '{}' $H/review/$share8/comments"
if jq -e '.job.state == "done" and .job.review_url == "/review/'$share8'"' $W/h8-job.json > /dev/null \
   && grep -qi '^content-security-policy: default-src .none.' $W/h8-page.hdr && grep -qi '^content-type: text/html' $W/h8-page.hdr \
   && grep -q '<video' $W/h8-page.html && ! grep -v 'href="https://mosio.me"' $W/h8-page.html | grep -q 'https\?://' \
   && [ "$s1" = 201 ] && [ "$s2" = 201 ] && [ "$s3" = 422 ] && [ "$(code_of $W/h8-secret.json)" = E_SECRET_IN_TEXT ] \
   && [ "$s4" = 400 ] && [ "$(code_of $W/h8-frame.json)" = E_HUB_INVALID ] \
   && jq -e '.comments | length == 2' $W/h8-list.json > /dev/null \
   && jq -e '.ok and (.added | length == 2) and .commit != null' $W/h8-pull1.json > /dev/null \
   && jq -e '.ok and (.added | length == 0) and .already_imported == 2 and .commit == null' $W/h8-pull2.json > /dev/null \
   && [ "$head8" = "$head8b" ] && [ "$(code_of $W/h8-noauth.out)" = E_REMOTE_AUTH ] \
   && jq -e --arg rev "$rev8" '.notes | length == 2' $W/h8-notes.json > /dev/null \
   && [ "$(u "mosio notes show $W/p8 n1" | jq -r '[.note.author.kind, .note.author.id, .note.text, .note.revision.id, .note.review.comment[0:1]] | join("|")')" = "human|Budi|Title is too small|$rev8|c" ] \
   && [ "$s7" = 429 ] && grep -qi '^retry-after: [0-9]' $W/h8-rate.hdr; then
  R[hub-8]=PASS; else R[hub-8]=FAIL; fi
echo "  hub-8: page=$(head -1 $W/h8-page.hdr | tr -d '\r') posts=$s1/$s2 secret=$s3 frame=$s4 pull1=$(jq -c '{added: (.added|length), commit: (.commit != null)}' $W/h8-pull1.json 2>/dev/null) pull2=$(jq -c '{added: (.added|length), already: .already_imported}' $W/h8-pull2.json 2>/dev/null) head_same=$([ "$head8" = "$head8b" ] && echo yes || echo NO) rate=$s7"

u "pkill -u mosio -f 'mosio remote serv[e]' || true"
for k in hub-1 hub-2 hub-3 hub-4 hub-5 hub-6 hub-7 hub-8; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg h1 "${R[hub-1]}" --arg h2 "${R[hub-2]}" --arg h3 "${R[hub-3]}" --arg h4 "${R[hub-4]}" --arg h5 "${R[hub-5]}" --arg h6 "${R[hub-6]}" --arg h7 "${R[hub-7]}" --arg h8 "${R[hub-8]}" > $W/summary.json
! grep -q FAIL $W/summary.json
