#!/usr/bin/env bash
# Sync acceptance (`mosio push`, `fetch`, `pull`, `clone`, `fsck --remote`) through real CLI processes, against both
# kinds of remote: a bare store in a directory (file) and the reference server `mosio remote serve` (http).
# Run as root in the sandbox.
#   revisions-60 chunk-level dedupe: the second push of a project whose large media file grew sends only the changed chunks
#                (counts and bytes from --json); a push with nothing new sends nothing
#   revisions-61 an interrupted push (killed after N uploads) resumes: the rerun sends exactly what the first run did not
#   revisions-62 two clients racing one ref: exactly one compare-and-swap wins, the loser gets E_SYNC_DIVERGED with the
#                current tip, both revisions are in the remote store, and the loser's pull merges them into one revision
#   revisions-63 a tampered object is refused (E_SYNC_HASH) and nothing is published; the server also refuses wrong bytes
#                sent by a client that is not this CLI
#   revisions-64 `fsck --remote` is clean on a good remote and reports a missing and a corrupt chunk on a damaged one
#   revisions-65 `clone --lazy-media` leaves the large files out; a render (stills) and a revision export fetch them on
#                demand and produce the same pixels as the source project
#   revisions-66 clone, fetch, pull (fast-forward), a diverged take (E_SYNC_DIVERGED for push, a clean pull merges it) and push --force
#                with its reflog entry on the remote; `remote add|list|rm`
#   revisions-67 bearer tokens: the server refuses without one, accepts MOSIO_REMOTE_TOKEN or a private credentials file,
#                refuses a credentials file others can read, and refuses to listen beyond loopback without a token
#   revisions-68 tags: push sends them, clone and fetch bring them (--no-tags leaves them), a tag of this project at another
#                revision is refused on the remote (E_SYNC_TAG_EXISTS, nothing moves) and moves only with --force, which the
#                remote's tag reflog records as push-force; fsck --remote walks the tags
#   revisions-69 a single unchunked file of 310 MiB (over the old 288 MiB limit; generated here, never committed): pushed and
#                cloned as a stream with the client's anonymous memory far below the file size, byte-identical on both sides,
#                fsck --remote clean; MOSIO_SYNC_MAX_BLOB below the file refuses it before anything is sent (E_SYNC_LIMIT)
#   revisions-70 parallel uploads: --jobs 8 and MOSIO_SYNC_JOBS=1 land the same objects and refs on two remotes, fsck --remote is
#                clean on both, and a bad worker count is E_ARGS
#   revisions-71 resume: the client is killed (SIGKILL) while it streams the 310 MiB file; no ref has moved; the rerun sends
#                only the bytes the remote did not hold (bytes.resumed), the remote's copy is byte-identical and fsck --remote
#                is clean
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-revisions-sync; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
declare -A R
u "rm -rf $W && mkdir -p $W"

# a remote of the given kind for test NAME: prints its URL (the store is $W/store-NAME-KIND)
mk() {
  local store=$W/store-$2-$1 log=$W/srv-$2-$1.log
  if [ "$1" = file ]; then echo "$store"; return; fi
  u "(nohup mosio remote serve $store --listen 127.0.0.1:0 ${3:+--token $3} > $log 2>&1 &); for i in \$(seq 100); do grep -q listening $log 2>/dev/null && break; sleep 0.1; done"
  echo "http://$(jq -r .listening $log)"
}
newp() { u "mosio init $1 --name acc > /dev/null && mkdir -p $1/assets && head -c $2 /dev/urandom > $1/assets/media.bin && mosio commit $1 -m media > /dev/null && mosio remote add $1 origin $3 > /dev/null"; }
head_of() { u "mosio status $1" | jq -r .head; }
sent() { jq '.objects.sent + .chunks.sent + .revisions.sent' "$1"; }

# R60: dedupe
ok=1; note=""
for t in file http; do
  url=$(mk $t r60); p=$W/r60-$t
  newp $p 12000000 $url
  u "mosio push $p --json > $W/r60-$t-1.json; head -c 300000 /dev/urandom >> $p/assets/media.bin && mosio commit $p -m longer > /dev/null && mosio push $p --json > $W/r60-$t-2.json; mosio push $p --json > $W/r60-$t-3.json"
  jq -e '.chunks.total >= 8 and .chunks.sent == .chunks.total and .revisions.sent == 2' $W/r60-$t-1.json > /dev/null || ok=0
  jq -e '.revisions.sent == 1 and .chunks.sent <= 3 and (.chunks.skipped + 3 >= .chunks.total) and .bytes.sent < 2000000' $W/r60-$t-2.json > /dev/null || ok=0
  jq -e '.up_to_date == true and .bytes.sent == 0' $W/r60-$t-3.json > /dev/null || ok=0
  note="$note $t: first=$(jq -c '{c:.chunks,b:.bytes.sent}' $W/r60-$t-1.json) second=$(jq -c '{c:.chunks,b:.bytes.sent}' $W/r60-$t-2.json);"
done
[ $ok = 1 ] && R[revisions-60]=PASS || R[revisions-60]=FAIL
echo "  R60:$note"

# R61: interrupted upload resumes (one upload worker, so that "killed after N uploads" is exactly N objects on the remote)
ok=1; note=""
for t in file http; do
  ua=$(mk $t r61a); ub=$(mk $t r61b); p=$W/r61-$t
  newp $p 12000000 $ua
  u "mosio push $p --json > $W/r61-$t-full.json; mosio remote add $p second $ub > /dev/null"
  total=$(sent $W/r61-$t-full.json)
  u "MOSIO_SYNC_JOBS=1 MOSIO_SYNC_DIE_AFTER=6 mosio push $p second --json > $W/r61-$t-die.out 2>&1; echo \$? > $W/r61-$t-die.rc"
  [ -z "$(ls $W/store-r61b-$t/refs/heads 2>/dev/null)" ] && nref=0 || nref=1
  u "mosio push $p second --json > $W/r61-$t-resume.json; echo \$? > $W/r61-$t-resume.rc; mosio fsck $p --remote second --json > $W/r61-$t-fsck.json; echo \$? > $W/r61-$t-fsck.rc"
  resumed=$(sent $W/r61-$t-resume.json)
  [ "$(cat $W/r61-$t-die.rc)" = 137 ] && [ $nref = 0 ] || ok=0
  [ "$resumed" = $((total - 6)) ] && [ "$(cat $W/r61-$t-resume.rc)" = 0 ] || ok=0
  [ "$(cat $W/r61-$t-fsck.rc)" = 0 ] && [ "$(cat $W/store-r61b-$t/refs/heads/main)" = "$(head_of $p)" ] || ok=0
  note="$note $t: total=$total killed_after=6 resumed=$resumed die_rc=$(cat $W/r61-$t-die.rc) resume_rc=$(cat $W/r61-$t-resume.rc) fsck_rc=$(cat $W/r61-$t-fsck.rc) refs=$(ls $W/store-r61b-$t/refs/heads 2>/dev/null | tr '\n' ' ');"
done
[ $ok = 1 ] && R[revisions-61]=PASS || R[revisions-61]=FAIL
echo "  R61:$note"

# R62: two clients race one ref
ok=1; note=""
for t in file http; do
  url=$(mk $t r62); a=$W/r62a-$t; b=$W/r62b-$t
  newp $a 3000000 $url
  u "mosio push $a > /dev/null && mosio clone $url $b > /dev/null && echo a > $a/note-a.txt && mosio commit $a -m a > /dev/null && echo b > $b/note-b.txt && mosio commit $b -m b > /dev/null"
  ha=$(head_of $a); hb=$(head_of $b)
  u "MOSIO_SYNC_HOLD_MS=1500 mosio push $a --json > $W/r62a-$t.out 2>&1; echo \$? > $W/r62a-$t.rc" &
  u "MOSIO_SYNC_HOLD_MS=1500 mosio push $b --json > $W/r62b-$t.out 2>&1; echo \$? > $W/r62b-$t.rc" &
  wait
  ra=$(cat $W/r62a-$t.rc); rb=$(cat $W/r62b-$t.rc)
  if [ "$ra" = 0 ] && [ "$rb" != 0 ]; then win=$ha; lose=$W/r62b-$t.out; elif [ "$rb" = 0 ] && [ "$ra" != 0 ]; then win=$hb; lose=$W/r62a-$t.out; else win=""; ok=0; fi
  if [ -n "$win" ]; then
    jq -e --arg w "$win" '.code == "E_SYNC_DIVERGED" and .details.current == $w' $lose > /dev/null || ok=0
    [ "$(cat $W/store-r62-$t/refs/heads/main)" = "$win" ] || ok=0
  fi
  [ -f $W/store-r62-$t/revs/$ha.json ] && [ -f $W/store-r62-$t/revs/$hb.json ] || ok=0
  # the loser pulls: one merge revision with both as parents, then pushes it; no revision is lost
  if [ "$ra" = 0 ]; then loser=$b; else loser=$a; fi
  u "mosio pull $loser --json > $W/r62-pull-$t.json; mosio push $loser --json > $W/r62-merge-$t.json; echo \$? > $W/r62-merge-$t.rc"
  mh=$(head_of $loser)
  jq -e '.action == "merged"' $W/r62-pull-$t.json > /dev/null && [ "$(cat $W/r62-merge-$t.rc)" = 0 ] && [ "$(cat $W/store-r62-$t/refs/heads/main)" = "$mh" ] \
    && jq -e --arg a "$ha" --arg b "$hb" '.parents | sort == ([$a, $b] | sort)' $W/store-r62-$t/revs/$mh.json > /dev/null || ok=0
  note="$note $t: rc=$ra/$rb loser=$(jq -r .code ${lose:-/dev/null} 2>/dev/null);"
done
[ $ok = 1 ] && R[revisions-62]=PASS || R[revisions-62]=FAIL
echo "  R62:$note"

# R63: tampered upload
ok=1; note=""
for t in file http; do
  url=$(mk $t r63); p=$W/r63-$t
  newp $p 6000000 $url
  u "MOSIO_SYNC_TAMPER=1 mosio push $p --json > $W/r63-$t.out 2>&1; echo \$? > $W/r63-$t.rc"
  jq -e '.code == "E_SYNC_HASH"' $W/r63-$t.out > /dev/null || ok=0
  [ "$(cat $W/r63-$t.rc)" != 0 ] && [ -z "$(ls $W/store-r63-$t/refs/heads 2>/dev/null)" ] || ok=0
  if [ $t = http ]; then
    code=$(curl -s -o $W/r63-put.json -w '%{http_code}' -X PUT --data-binary tampered "$url/v1/objects/chunk/$(printf '%064x' 1)")
    [ "$code" = 422 ] && jq -e '.code == "E_SYNC_HASH"' $W/r63-put.json > /dev/null || ok=0
    note="$note direct PUT of wrong bytes: HTTP $code;"
  fi
  u "mosio push $p > /dev/null; echo \$? > $W/r63-$t.rc2"
  [ "$(cat $W/r63-$t.rc2)" = 0 ] || ok=0
  note="$note $t: $(jq -r .code $W/r63-$t.out);"
done
[ $ok = 1 ] && R[revisions-63]=PASS || R[revisions-63]=FAIL
echo "  R63:$note"

# R64: fsck --remote
ok=1; note=""
for t in file http; do
  url=$(mk $t r64); p=$W/r64-$t; s=$W/store-r64-$t
  newp $p 12000000 $url
  u "mosio push $p > /dev/null; mosio fsck $p --remote origin --json > $W/r64-$t-good.json; echo \$? > $W/r64-$t-good.rc"
  jq -e '.ok == true and .stats.chunks >= 8' $W/r64-$t-good.json > /dev/null && [ "$(cat $W/r64-$t-good.rc)" = 0 ] || ok=0
  c1=$(find $s/objects/chunks -type f | sort | sed -n 1p); c2=$(find $s/objects/chunks -type f | sort | sed -n 2p)
  printf '\377' | dd of=$c1 bs=1 seek=5 conv=notrunc 2> /dev/null; rm -f $c2
  u "mosio fsck $p --remote origin --json > $W/r64-$t-bad.json; echo \$? > $W/r64-$t-bad.rc; mosio fsck $p --remote origin --quick --json > $W/r64-$t-quick.json; echo \$? > $W/r64-$t-quick.rc"
  jq -e '[.findings[].code] | (index("E_FSCK_REMOTE_CHUNK_CORRUPT") != null and index("E_FSCK_REMOTE_CHUNK_MISSING") != null)' $W/r64-$t-bad.json > /dev/null && [ "$(cat $W/r64-$t-bad.rc)" = 1 ] || ok=0
  jq -e '[.findings[].code] == ["E_FSCK_REMOTE_CHUNK_MISSING"]' $W/r64-$t-quick.json > /dev/null || ok=0
  note="$note $t: good=ok bad=$(jq -c '[.findings[].code]' $W/r64-$t-bad.json) quick=$(jq -c '[.findings[].code]' $W/r64-$t-quick.json);"
done
[ $ok = 1 ] && R[revisions-64]=PASS || R[revisions-64]=FAIL
echo "  R64:$note"

# R65: lazy media
ok=1; note=""
for t in file http; do
  url=$(mk $t r65); src=$W/r65src-$t; lazy=$W/r65-lazy-$t; lazy2=$W/r65-lazy2-$t
  u "cp -r $F/w3-promo $src && head -c 6000000 /dev/urandom > $src/assets/extra.bin && mosio commit $src -m base > /dev/null && mosio remote add $src origin $url > /dev/null && mosio push $src > /dev/null"
  u "mosio stills $src --at scene.start,scene.end -o $W/r65-src-$t > $W/r65-src-$t.json"
  u "mosio clone $url $lazy --lazy-media --json > $W/r65-clone-$t.json; mosio status $lazy > $W/r65-status-$t.json; mosio fsck $lazy --json > $W/r65-fsck-$t.json; echo \$? > $W/r65-fsck-$t.rc"
  jq -e '.lazy == true and .lazy_files >= 1' $W/r65-clone-$t.json > /dev/null || ok=0
  [ ! -e $lazy/assets/extra.bin ] && [ -f $lazy/mosio.json ] || ok=0
  jq -e '.dirty == false' $W/r65-status-$t.json > /dev/null && [ "$(cat $W/r65-fsck-$t.rc)" = 0 ] || ok=0
  # a render reads the media: it is fetched, and the pixels are the source's
  u "mosio stills $lazy --at scene.start,scene.end -o $W/r65-lazy-$t-img > $W/r65-lazy-$t.json; mosio status $lazy > $W/r65-status2-$t.json"
  want=$(jq -c '[.stills[] | {scene, frame, hash}]' $W/r65-src-$t.json); got=$(jq -c '[.stills[] | {scene, frame, hash}]' $W/r65-lazy-$t.json)
  [ -n "$want" ] && [ "$want" = "$got" ] && cmp -s $src/assets/extra.bin $lazy/assets/extra.bin || ok=0
  jq -e '.dirty == false' $W/r65-status2-$t.json > /dev/null || ok=0
  # an export of a revision (the path of checkout, rollback and --revision previews) fetches what it reads too
  u "mosio clone $url $lazy2 --lazy-media > /dev/null"
  u "mosio stills $lazy2 --revision $(head_of $lazy2) --at scene.start,scene.end -o $W/r65-lazy2-$t-img > $W/r65-lazy2-$t.json"
  got2=$(jq -c '[.stills[] | {scene, frame, hash}]' $W/r65-lazy2-$t.json)
  [ "$want" = "$got2" ] && [ ! -e $lazy2/assets/extra.bin ] || ok=0
  note="$note $t: lazy_files=$(jq -r .lazy_files $W/r65-clone-$t.json) stills=$(jq '.stills|length' $W/r65-lazy-$t.json) equal=$([ "$want" = "$got" ] && echo yes || echo NO); lazy2=$(head -c 200 $W/r65-lazy2-$t.json | tr '\n' ' ');"
done
[ $ok = 1 ] && R[revisions-65]=PASS || R[revisions-65]=FAIL
echo "  R65:$note"

# R66: clone, fetch, pull, diverge, force; remote add|list|rm
ok=1; note=""
for t in file http; do
  url=$(mk $t r66); a=$W/r66a-$t; b=$W/r66b-$t; s=$W/store-r66-$t
  newp $a 1500000 $url
  u "mosio push $a > /dev/null && mosio clone $url $b --json > $W/r66-clone-$t.json && mosio fsck $b > /dev/null; echo \$? > $W/r66-fsck-$t.rc"
  [ "$(cat $W/r66-fsck-$t.rc)" = 0 ] && cmp -s $a/assets/media.bin $b/assets/media.bin || ok=0
  u "echo two > $a/two.txt && mosio commit $a -m two > /dev/null && mosio push $a > /dev/null && mosio fetch $b --json > $W/r66-fetch-$t.json && mosio pull $b --json > $W/r66-pull-$t.json"
  jq -e '.action == "fast-forward"' $W/r66-pull-$t.json > /dev/null && [ "$(cat $b/two.txt)" = two ] && [ "$(head_of $a)" = "$(head_of $b)" ] || ok=0
  u "echo mine > $b/mine.txt && mosio commit $b -m mine > /dev/null && echo theirs > $a/theirs.txt && mosio commit $a -m theirs > /dev/null && mosio push $a > /dev/null"
  hb=$(head_of $b); ha=$(head_of $a)
  u "mosio push $b --json > $W/r66-div-$t.out 2>&1; echo \$? > $W/r66-div-$t.rc"
  jq -e --arg ha "$ha" '.code == "E_SYNC_DIVERGED" and .details.current == $ha' $W/r66-div-$t.out > /dev/null && [ "$(cat $W/r66-div-$t.rc)" != 0 ] || ok=0
  # the files differ, so the pull merges them: a merge revision with both tips as parents, then a plain push
  u "mosio pull $b --json > $W/r66-pdiv-$t.out 2>&1; mosio push $b > /dev/null; echo \$? > $W/r66-mpush-$t.rc"
  jq -e '.action == "merged"' $W/r66-pdiv-$t.out > /dev/null && [ "$(cat $W/r66-mpush-$t.rc)" = 0 ] && [ -f $b/theirs.txt ] && [ -f $b/mine.txt ] || ok=0
  # a second divergence, overwritten with --force (the remote's reflog records it)
  u "echo m2 > $b/m2.txt && mosio commit $b -m m2 > /dev/null && mosio pull $a > /dev/null && echo t2 > $a/t2.txt && mosio commit $a -m t2 > /dev/null && mosio push $a > /dev/null"
  hb=$(head_of $b)
  u "mosio push $b --force --json > $W/r66-force-$t.json"
  jq -e '.forced == true' $W/r66-force-$t.json > /dev/null && [ "$(cat $s/refs/heads/main)" = "$hb" ] && tail -1 $s/logs/refs/heads/main.jsonl | grep -q '"event":"push-force"' || ok=0
  u "mosio remote list $b > $W/r66-list-$t.json; mosio remote add $b nas /mnt/nas/store > /dev/null; mosio remote rm $b nas > $W/r66-rm-$t.json; mosio remote list $b > $W/r66-list2-$t.json; mosio fsck $b > /dev/null; echo \$? > $W/r66-fsck2-$t.rc"
  jq -e '.remotes | length == 1 and .[0].name == "origin"' $W/r66-list2-$t.json > /dev/null && [ "$(cat $W/r66-fsck2-$t.rc)" = 0 ] || ok=0
  note="$note $t: pull=$(jq -r .action $W/r66-pull-$t.json) diverged=$(jq -r .code $W/r66-div-$t.out);"
done
[ $ok = 1 ] && R[revisions-66]=PASS || R[revisions-66]=FAIL
echo "  R66:$note"

# R67: tokens
ok=1
url=$(mk http r67 s3cret); p=$W/r67; store=$W/store-r67-http
newp $p 1000000 $url
u "mosio push $p --json > $W/r67-anon.out 2>&1; echo \$? > $W/r67-anon.rc"
jq -e '.code == "E_REMOTE_AUTH"' $W/r67-anon.out > /dev/null && [ "$(cat $W/r67-anon.rc)" != 0 ] && ! grep -rq s3cret $W/r67-anon.out || ok=0
u "MOSIO_REMOTE_TOKEN=wrong mosio push $p --json > $W/r67-wrong.out 2>&1; MOSIO_REMOTE_TOKEN=s3cret mosio push $p --json > $W/r67-env.out 2>&1; echo \$? > $W/r67-env.rc"
jq -e '.code == "E_REMOTE_AUTH"' $W/r67-wrong.out > /dev/null && [ "$(cat $W/r67-env.rc)" = 0 ] || ok=0
host=${url#http://}
u "mkdir -p $W/cfg/mosio && printf '{\"$host\": \"s3cret\"}' > $W/cfg/mosio/credentials.json && chmod 600 $W/cfg/mosio/credentials.json && echo two > $p/two.txt && mosio commit $p -m two > /dev/null && XDG_CONFIG_HOME=$W/cfg mosio push $p --json > $W/r67-cred.out 2>&1; echo \$? > $W/r67-cred.rc; chmod 644 $W/cfg/mosio/credentials.json; echo three > $p/three.txt && mosio commit $p -m three > /dev/null && XDG_CONFIG_HOME=$W/cfg mosio push $p --json > $W/r67-open.out 2>&1; echo \$? > $W/r67-open.rc"
[ "$(cat $W/r67-cred.rc)" = 0 ] && jq -e '.code == "E_REMOTE_AUTH"' $W/r67-open.out > /dev/null && [ "$(cat $W/r67-open.rc)" != 0 ] || ok=0
u "mosio remote serve $W/store-r67-open --listen 0.0.0.0:0 > $W/r67-public.out 2>&1; echo \$? > $W/r67-public.rc"
jq -e '.code == "E_REMOTE_AUTH"' $W/r67-public.out > /dev/null && [ "$(cat $W/r67-public.rc)" != 0 ] || ok=0
[ $ok = 1 ] && R[revisions-67]=PASS || R[revisions-67]=FAIL
echo "  R67: anon=$(jq -r .code $W/r67-anon.out) wrong=$(jq -r .code $W/r67-wrong.out) env_rc=$(cat $W/r67-env.rc) cred_rc=$(cat $W/r67-cred.rc) open_file=$(jq -r .code $W/r67-open.out) public=$(jq -r .code $W/r67-public.out)"

# R68: tags
ok=1; note=""
for t in file http; do
  url=$(mk $t r68); a=$W/r68a-$t; b=$W/r68b-$t; s=$W/store-r68-$t
  newp $a 1500000 $url
  r1=$(head_of $a)
  u "mosio tag add $a v1 > /dev/null && echo two > $a/two.txt && mosio commit $a -m two > /dev/null && mosio tag add $a v2 > /dev/null"
  r2=$(head_of $a)
  u "mosio push $a --json > $W/r68-push-$t.json; mosio fsck $a --remote origin --json > $W/r68-fsck-$t.json; echo \$? > $W/r68-fsck-$t.rc"
  jq -e '.tags.total == 2 and .tags.sent == 2' $W/r68-push-$t.json > /dev/null && jq -e '.ok == true and .stats.tags == 2' $W/r68-fsck-$t.json > /dev/null && [ "$(cat $W/r68-fsck-$t.rc)" = 0 ] || ok=0
  [ "$(cat $s/refs/tags/v1)" = "$r1" ] && [ "$(cat $s/refs/tags/v2)" = "$r2" ] && [ "$(cat $s/refs/heads/main)" = "$r2" ] || ok=0
  # a clone brings the tags; a later tag arrives with fetch, and --no-tags leaves it
  u "mosio clone $url $b --json > $W/r68-clone-$t.json; mosio tag list $b > $W/r68-tags-$t.json"
  jq -e --arg r1 $r1 --arg r2 $r2 '[.tags[] | {name, revision}] | sort_by(.name) == [{name: "v1", revision: $r1}, {name: "v2", revision: $r2}]' $W/r68-tags-$t.json > /dev/null || ok=0
  u "echo three > $a/three.txt && mosio commit $a -m three > /dev/null && mosio tag add $a v3 > /dev/null && mosio push $a > /dev/null && mosio fetch $b --no-tags > /dev/null && mosio tag list $b > $W/r68-nt-$t.json; mosio fetch $b --json > $W/r68-f-$t.json; mosio tag list $b > $W/r68-tl-$t.json"
  r3=$(head_of $a)
  jq -e '.tags | length == 2' $W/r68-nt-$t.json > /dev/null && jq -e '.tags.created == ["v3"]' $W/r68-f-$t.json > /dev/null && jq -e '.tags | length == 3' $W/r68-tl-$t.json > /dev/null || ok=0
  # v1 moved locally: the remote keeps its v1 and says so; --force moves it and the remote's reflog marks it
  u "mosio tag delete $a v1 > /dev/null; mosio tag add $a v1 $r3 > /dev/null; mosio push $a --json > $W/r68-nf-$t.out 2>&1; echo \$? > $W/r68-nf-$t.rc"
  jq -e '.code == "E_SYNC_TAG_EXISTS" and .details.tags[0].name == "v1" and .details.reason == "exists"' $W/r68-nf-$t.out > /dev/null && [ "$(cat $W/r68-nf-$t.rc)" != 0 ] && [ "$(cat $s/refs/tags/v1)" = "$r1" ] || ok=0
  u "mosio push $a --force --json > $W/r68-force-$t.json; mosio fsck $a --remote origin > /dev/null; echo \$? > $W/r68-fsck2-$t.rc"
  jq -e '.tags.forced == ["v1"]' $W/r68-force-$t.json > /dev/null && [ "$(cat $s/refs/tags/v1)" = "$r3" ] && [ "$(cat $W/r68-fsck2-$t.rc)" = 0 ] || ok=0
  tail -1 $s/logs/refs/tags/v1.jsonl | grep -q '"event":"push-force"' && head -1 $s/logs/refs/tags/v1.jsonl | grep -q '"event":"push"' && [ "$(wc -l < $s/logs/refs/tags/v2.jsonl)" = 1 ] || ok=0
  note="$note $t: pushed=$(jq -r .tags.sent $W/r68-push-$t.json) refused=$(jq -r .code $W/r68-nf-$t.out) forced=$(jq -c .tags.forced $W/r68-force-$t.json);"
done
[ $ok = 1 ] && R[revisions-68]=PASS || R[revisions-68]=FAIL
echo "  R68:$note"

# R69 and R71 share a project: one random file of 310 MiB (over the old 288 MiB limit), generated here and never committed,
# stored the way a git import or a store from before chunking holds it (one raw blob, no chunk list)
SZ=325058560
cat > $W/peak.py <<'PY'
# usage: peak.py OUT CMD...  runs CMD, writes the highest anonymous resident set (KiB) the process reached to OUT
import subprocess, sys, time
p = subprocess.Popen(sys.argv[2:])
peak = 0
while p.poll() is None:
    try:
        for line in open(f"/proc/{p.pid}/status"):
            if line.startswith("RssAnon:"):
                peak = max(peak, int(line.split()[1]))
    except OSError:
        pass
    time.sleep(0.02)
open(sys.argv[1], "w").write(str(peak))
sys.exit(p.returncode)
PY
chmod a+r $W/peak.py
ok69=1; ok71=1; note69=""; note71=""
for t in file http; do
  ua=$(mk $t r69a); ub=$(mk $t r69b); p=$W/r69-$t; sa=$W/store-r69a-$t; sb=$W/store-r69b-$t; c=$W/r69c-$t
  u "mosio init $p --name acc > /dev/null && mkdir -p $p/assets && head -c $SZ /dev/urandom > $p/assets/big.bin && mosio commit $p -m big > /dev/null && mosio remote add $p origin $ua > /dev/null && mosio remote add $p second $ub > /dev/null"
  man=$(ls $p/.mosio/cache/cas/*/*.m | head -1); dig=$(basename $man .m); sub=${dig:0:2}
  u "cp $p/assets/big.bin $p/.mosio/cache/cas/$sub/$dig && rm $man"
  [ -f $p/.mosio/cache/cas/$sub/$dig ] && [ ! -e $man ] && [ "$(stat -c %s $p/.mosio/cache/cas/$sub/$dig)" = $SZ ] || ok69=0
  # R69: up as a stream (the anonymous memory stays far below the file), down as a stream, bytes equal, remote clean
  u "python3 $W/peak.py $W/r69-$t-up.rss mosio push $p origin --json > $W/r69-$t-push.json; echo \$? > $W/r69-$t-push.rc; mosio fsck $p --remote origin --json > $W/r69-$t-fsck.json; echo \$? > $W/r69-$t-fsck.rc"
  jq -e --argjson sz $SZ '.objects.streamed == 1 and .chunks.total == 0 and .bytes.sent >= $sz and .bytes.resumed == 0' $W/r69-$t-push.json > /dev/null && [ "$(cat $W/r69-$t-push.rc)" = 0 ] || ok69=0
  jq -e '.ok == true' $W/r69-$t-fsck.json > /dev/null && [ "$(cat $W/r69-$t-fsck.rc)" = 0 ] && cmp -s $sa/objects/$sub/$dig $p/assets/big.bin || ok69=0
  u "python3 $W/peak.py $W/r69-$t-down.rss mosio clone $ua $c --json > $W/r69-$t-clone.json; echo \$? > $W/r69-$t-clone.rc; mosio fsck $c > /dev/null; echo \$? > $W/r69-$t-cfsck.rc; mosio status $c > $W/r69-$t-cstatus.json"
  [ "$(cat $W/r69-$t-clone.rc)" = 0 ] && [ "$(cat $W/r69-$t-cfsck.rc)" = 0 ] && cmp -s $c/assets/big.bin $p/assets/big.bin && jq -e '.dirty == false' $W/r69-$t-cstatus.json > /dev/null || ok69=0
  up=$(cat $W/r69-$t-up.rss); down=$(cat $W/r69-$t-down.rss)
  [ "$up" -lt 122880 ] && [ "$down" -lt 122880 ] || ok69=0
  # a limit below the file: refused before a byte is sent, nothing on the remote
  u "MOSIO_SYNC_MAX_BLOB=100M mosio push $p second --json > $W/r69-$t-limit.out 2>&1; echo \$? > $W/r69-$t-limit.rc"
  jq -e '.code == "E_SYNC_LIMIT"' $W/r69-$t-limit.out > /dev/null && [ "$(cat $W/r69-$t-limit.rc)" != 0 ] && [ -z "$(ls $sb/revs 2>/dev/null)" ] && [ -z "$(ls $sb/objects/partial 2>/dev/null)" ] || ok69=0
  note69="$note69 $t: size=$SZ up_rss_anon=${up}KiB down_rss_anon=${down}KiB streamed=$(jq -r .objects.streamed $W/r69-$t-push.json) limit=$(jq -r .code $W/r69-$t-limit.out);"
  rm -rf $c
  # R71: kill the client with SIGKILL while it streams to a second remote, then run it again
  u "(MOSIO_SYNC_STREAM_DELAY_MS=15 mosio push $p second --json > $W/r71-$t-kill.out 2>&1 &)"
  for i in $(seq 1200); do sz=$(cat $sb/objects/partial/*.part 2> /dev/null | wc -c); [ "${sz:-0}" -ge 104857600 ] && break; sleep 0.05; done
  pkill -9 -f "^mosio push $p second"; sleep 1.5
  held=$(cat $sb/objects/partial/*.part 2> /dev/null | wc -c)
  [ "$held" -ge 104857600 ] && [ "$held" -lt $SZ ] && [ -z "$(ls $sb/refs/heads 2>/dev/null)" ] && [ -z "$(ls $sb/revs 2>/dev/null)" ] || ok71=0
  u "mosio push $p second --json > $W/r71-$t-resume.json; echo \$? > $W/r71-$t-resume.rc; mosio fsck $p --remote second --json > $W/r71-$t-fsck.json; echo \$? > $W/r71-$t-fsck.rc"
  jq -e --argjson held $held --argjson sz $SZ '.bytes.resumed == $held and .bytes.sent >= ($sz - $held) and .bytes.sent < ($sz - $held + 100000) and .objects.streamed == 1' $W/r71-$t-resume.json > /dev/null && [ "$(cat $W/r71-$t-resume.rc)" = 0 ] || ok71=0
  jq -e '.ok == true' $W/r71-$t-fsck.json > /dev/null && [ "$(cat $W/r71-$t-fsck.rc)" = 0 ] && cmp -s $sb/objects/$sub/$dig $p/assets/big.bin && [ "$(cat $sb/refs/heads/main)" = "$(head_of $p)" ] && [ -z "$(ls $sb/objects/partial 2>/dev/null)" ] || ok71=0
  note71="$note71 $t: killed_with=$held of $SZ held=$(jq -r .bytes.resumed $W/r71-$t-resume.json) resent=$(jq -r .bytes.sent $W/r71-$t-resume.json) fsck_rc=$(cat $W/r71-$t-fsck.rc);"
  rm -rf $p $sa $sb
done
[ $ok69 = 1 ] && R[revisions-69]=PASS || R[revisions-69]=FAIL
[ $ok71 = 1 ] && R[revisions-71]=PASS || R[revisions-71]=FAIL
echo "  R69:$note69"
echo "  R71:$note71"

# R70: parallel uploads
ok=1; note=""
for t in file http; do
  ua=$(mk $t r70a); ub=$(mk $t r70b); p=$W/r70-$t; sa=$W/store-r70a-$t; sb=$W/store-r70b-$t
  u "mosio init $p --name acc > /dev/null && mkdir -p $p/assets && for i in 1 2 3 4 5 6; do head -c 6000000 /dev/urandom > $p/assets/m\$i.bin; done && mosio commit $p -m media > /dev/null && mosio remote add $p origin $ua > /dev/null && mosio remote add $p second $ub > /dev/null"
  u "mosio push $p origin --jobs 8 --json > $W/r70-$t-many.json; MOSIO_SYNC_JOBS=1 mosio push $p second --json > $W/r70-$t-one.json; mosio fsck $p --remote origin > /dev/null; echo \$? > $W/r70-$t-fsck-a.rc; mosio fsck $p --remote second > /dev/null; echo \$? > $W/r70-$t-fsck-b.rc"
  jq -e '.jobs == 8 and .chunks.total >= 20 and .chunks.sent == .chunks.total' $W/r70-$t-many.json > /dev/null && jq -e '.jobs == 1' $W/r70-$t-one.json > /dev/null || ok=0
  [ "$(jq -c '[.objects.sent, .chunks.sent, .bytes.sent, .revisions.sent]' $W/r70-$t-many.json)" = "$(jq -c '[.objects.sent, .chunks.sent, .bytes.sent, .revisions.sent]' $W/r70-$t-one.json)" ] || ok=0
  [ "$(cd $sa && find objects revs -type f | sort)" = "$(cd $sb && find objects revs -type f | sort)" ] && [ "$(cat $sa/refs/heads/main)" = "$(cat $sb/refs/heads/main)" ] || ok=0
  [ "$(cat $W/r70-$t-fsck-a.rc)" = 0 ] && [ "$(cat $W/r70-$t-fsck-b.rc)" = 0 ] || ok=0
  u "mosio push $p origin --jobs 0 --json > $W/r70-$t-bad.out 2>&1; echo \$? > $W/r70-$t-bad.rc; MOSIO_SYNC_JOBS=abc mosio push $p origin --json > $W/r70-$t-bad2.out 2>&1; echo \$? > $W/r70-$t-bad2.rc"
  jq -e '.code == "E_ARGS"' $W/r70-$t-bad.out > /dev/null && jq -e '.code == "E_ARGS"' $W/r70-$t-bad2.out > /dev/null && [ "$(cat $W/r70-$t-bad.rc)" != 0 ] && [ "$(cat $W/r70-$t-bad2.rc)" != 0 ] || ok=0
  note="$note $t: jobs=8 chunks=$(jq -r .chunks.sent $W/r70-$t-many.json) same_as_jobs=1=$([ "$(cd $sa && find objects revs -type f | sort | md5sum)" = "$(cd $sb && find objects revs -type f | sort | md5sum)" ] && echo yes || echo NO);"
done
[ $ok = 1 ] && R[revisions-70]=PASS || R[revisions-70]=FAIL
echo "  R70:$note"

pkill -f "^mosio remote serve $W/" 2> /dev/null || true
for k in 60 61 62 63 64 65 66 67 68 69 70 71; do echo "== revisions-$k ${R[revisions-$k]}"; done
jq -n '$ARGS.named' $(for k in 60 61 62 63 64 65 66 67 68 69 70 71; do printf -- "--arg R%s %s " $k "${R[revisions-$k]}"; done) > $W/summary.json
cp $W/summary.json /tmp/acc-revisions-sync.json
! grep -q FAIL $W/summary.json
