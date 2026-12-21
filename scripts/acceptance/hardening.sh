#!/usr/bin/env bash
# Phase 0 hardening acceptance (failure injection). Run as root in the sandbox; rendering runs as `mosio`.
#   hardening-1 renderer crash during `frames` (no retry): typed E_RENDERER_CRASHED quickly, not after the 25 s timeout
#   hardening-2 renderer crash during export: one retry, output identical to a clean render
#   hardening-3 cancellation at prepare / frame / decode / encode / finalize (x3): exit 130 + E_CANCELLED, previous
#               output untouched, no staged files, no temp dirs, no child processes
#   hardening-4 committed cache units survive a cancel: the next render reuses them and equals a clean render
#   hardening-5 external SIGTERM mid-render: exits promptly with E_CANCELLED and cleans up
#   hardening-6 SIGKILL of mosio mid-render: Chromium and FFmpeg die with it (PDEATHSIG); the next run sweeps stale temp
#   hardening-7 SIGINT/SIGTERM to the whole process group (Ctrl-C, kill -- -PGID, cgroup kill), 10x each: always
#               E_CANCELLED + exit 130, never a crash code; no staged files, temp dirs or children
#   hardening-8 cancel latency in a blocking wait: SIGTERM while a page waits on a font held back 60 s by the asset
#               origin; mosio must exit with E_CANCELLED within 1.5 s (CDP waits poll the token every 50 ms)
#   hardening-9 SIGTERM while one scene renders on two pages (after its first progress event): as hardening-5
#   hardening-10 SIGKILL while one scene renders on two pages: as hardening-6
set -uo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd)"; cd "$REPO"
W=/home/mosio/acc-hardening; F="$REPO/fixtures"
cargo build --release --locked 2>&1 | tail -1
chmod -R o+rX "$REPO"
u() { scripts/as-user.sh "$1"; }
now() { date +%s.%N; }
ms() { python3 -c "print(round(($2-$1)*1000))"; }
# live Chromium/FFmpeg processes of the mosio user (process names, so this never matches its own command line)
procs() { pgrep -u mosio -c -x 'chrome-headless|ffmpeg' || true; }
temps() { find /tmp -maxdepth 1 -user mosio \( -name 'mosio-work-*' -o -name 'mosio-chrome-*' -o -name 'mosio-clean-*' \) | wc -l; }
wait_procs_gone() { for _ in $(seq 1 100); do [ "$(procs)" = 0 ] && return 0; sleep 0.05; done; return 1; }
declare -A R
u "rm -rf $W && mkdir -p $W && cp -r $F/w1-kinetic $W/w1 && cp -r $F/w4-effects $W/w4"
# a 20 s copy of w1 for the parallel signal checks: one scene, so its run is split over pages
u "cp -r $W/w1 $W/w1long && jq '.scenes[0].frames = 600' $W/w1/mosio.json > $W/w1long/mosio.json"
find /tmp -maxdepth 1 -user mosio -name 'mosio-*' -exec rm -rf {} + 2>/dev/null

# H1: crash in `frames` (no retry): fail fast with the typed code
t0=$(now); u "cd $W && MOSIO_FAULT=crash@frame:40 mosio frames w1 --frames 0..100 > h1.json 2>&1"; t1=$(now)
h1_ms=$(ms $t0 $t1); wait_procs_gone; h1_left=$(procs)
code=$(jq -r .code $W/h1.json 2>/dev/null)
if [ "$code" = E_RENDERER_CRASHED ] && [ "$h1_ms" -lt 8000 ] && [ "$h1_left" = 0 ]; then R[hardening-1]=PASS; else R[hardening-1]=FAIL; fi
echo "  H1: code=$code wall_ms=$h1_ms (process incl. browser launch) left_processes=$h1_left"

# H2: crash during export: retried once, output == clean
u "cd $W && mosio render w1 --no-cache -o out/w1-clean.mp4 > h2-clean.json"
t0=$(now); u "cd $W && MOSIO_FAULT=crash@frame:40 mosio render w1 --no-cache -o out/w1-crash.mp4 > h2.json 2>&1"; t1=$(now)
u "cd $W && mosio oracle compare out/w1-clean.frames.json out/w1-crash.frames.json > h2.cmp.json"
if jq -e '.ok and .profile.retries == 1' $W/h2.json >/dev/null && jq -e .equal $W/h2.cmp.json >/dev/null; then R[hardening-2]=PASS; else R[hardening-2]=FAIL; fi
echo "  H2: ok=$(jq -r .ok $W/h2.json) retries=$(jq -r .profile.retries $W/h2.json) wall_ms=$(ms $t0 $t1) clean_wall_ms=$(jq -r '.profile.wall_ms|floor' $W/h2-clean.json) equal=$(jq -r .equal $W/h2.cmp.json)"

# H3: cancellation at every stage. One good output first; each cancelled run starts from an empty cache.
u "cd $W && mosio render w4 --workers 1 -o out/w4.mp4 > h3-base.json && cp out/w4.frames.json out/w4-base.frames.json"
base_sha=$(sha256sum $W/out/w4.mp4 | cut -d' ' -f1)
h3=PASS
for stage in prepare:2 frame:150 decode:150 encode:120 finalize:1 finalize:2 finalize:3; do
  u "rm -rf $W/w4/.mosio/cache"
  t0=$(now); u "cd $W && MOSIO_FAULT=cancel@$stage mosio render w4 --workers 1 -o out/w4.mp4 > h3-$stage.json 2>&1; echo \$? > h3-$stage.rc"; t1=$(now)
  wait_procs_gone
  rc=$(cat $W/h3-$stage.rc); code=$(jq -r .code $W/h3-$stage.json 2>/dev/null)
  sha=$(sha256sum $W/out/w4.mp4 | cut -d' ' -f1)
  staged=$(find $W/out -name '.*.tmp-*' | wc -l); left=$(procs); tmp=$(temps)
  ok=yes
  [ "$rc" = 130 ] && [ "$code" = E_CANCELLED ] && [ "$sha" = "$base_sha" ] && [ "$staged" = 0 ] && [ "$left" = 0 ] && [ "$tmp" = 0 ] || { ok=no; h3=FAIL; }
  echo "  H3 cancel@$stage: rc=$rc code=$code wall_ms=$(ms $t0 $t1) output_preserved=$([ "$sha" = "$base_sha" ] && echo yes || echo NO) staged=$staged processes=$left temp_dirs=$tmp -> $ok"
done
R[hardening-3]=$h3

# H4: cancel after some scenes were committed; the next render reuses them and equals the clean render
u "rm -rf $W/w4/.mosio/cache"
u "cd $W && MOSIO_FAULT=cancel@frame:300 mosio render w4 --workers 1 -o out/w4.mp4 > h4-cancel.json 2>&1"
u "cd $W && mosio render w4 --workers 1 -o out/w4.mp4 > h4.json && mosio oracle compare out/w4-base.frames.json out/w4.frames.json > h4.cmp.json"
if jq -e '.ok and .segments_reused >= 1 and .segments_rendered >= 1' $W/h4.json >/dev/null && jq -e .equal $W/h4.cmp.json >/dev/null; then R[hardening-4]=PASS; else R[hardening-4]=FAIL; fi
echo "  H4: cancelled=$(jq -r .code $W/h4-cancel.json) then reused=$(jq -r .segments_reused $W/h4.json) rendered=$(jq -r .segments_rendered $W/h4.json) equal=$(jq -r .equal $W/h4.cmp.json)"

# H5: external SIGTERM mid-render, one worker. The signal waits for the first progress event (a frame is encoded) on
# the 20 s copy, not a fixed sleep: a fast render could otherwise finish before it
u "cd $W && { mosio render w1long --no-cache --workers 1 --progress jsonl -o out/w1-term.mp4 > h5.json 2> h5.jsonl & pid=\$!;
   for t in \$(seq 1 1200); do grep -q '\"progress\"' h5.jsonl 2>/dev/null && break; sleep 0.05; done;
   date +%s.%N > h5.t0; kill -TERM \$pid; wait \$pid; echo \$? > h5.rc; date +%s.%N > h5.t1; }"
wait_procs_gone; t2=$(now)
rc=$(cat $W/h5.rc); code=$(jq -r .code $W/h5.json 2>/dev/null); left=$(procs); tmp=$(temps)
exit_ms=$(ms "$(cat $W/h5.t0)" "$(cat $W/h5.t1)"); gone_ms=$(ms "$(cat $W/h5.t0)" "$t2")
if [ "$rc" = 130 ] && [ "$code" = E_CANCELLED ] && [ "$left" = 0 ] && [ "$tmp" = 0 ] && [ ! -e $W/out/w1-term.mp4 ] && [ "$exit_ms" -lt 3000 ]; then R[hardening-5]=PASS; else R[hardening-5]=FAIL; fi
echo "  H5: rc=$rc code=$code exit_ms=$exit_ms all_children_gone_ms=$gone_ms temp_dirs=$tmp partial_output=$([ -e $W/out/w1-term.mp4 ] && echo YES || echo no)"

# H6: SIGKILL: children must not outlive mosio; the next run removes the stale temp dirs (one worker, as H5)
# Kill after the first progress event on the 20 s copy (as H5): a fixed sleep let a fast render finish before the kill
u "cd $W && { mosio render w1long --no-cache --workers 1 --progress jsonl -o out/w1-kill.mp4 > /dev/null 2> h6.jsonl & pid=\$!;
   for t in \$(seq 1 1200); do grep -q '\"progress\"' h6.jsonl 2>/dev/null && break; sleep 0.05; done;
   kill -KILL \$pid; wait \$pid 2>/dev/null; true; }"
t0=$(now); wait_procs_gone; t1=$(now); left=$(procs); stale=$(temps)
u "cd $W && mosio render w4 --workers 1 -o out/w4-after.mp4 > h6-next.json 2>&1"
after=$(temps)
if [ "$left" = 0 ] && [ "$stale" -ge 1 ] && [ "$after" = 0 ] && jq -e .ok $W/h6-next.json >/dev/null; then R[hardening-6]=PASS; else R[hardening-6]=FAIL; fi
echo "  H6: children_gone_after_kill_ms=$(ms $t0 $t1) left=$left stale_temp_dirs=$stale after_next_run=$after next_ok=$(jq -r .ok $W/h6-next.json)"

# H7: group signals, gated on real progress (not a fixed sleep)
cat > $W/group.sh <<'GRP'
#!/usr/bin/env bash
# Start a render as the leader's child in a new session, wait for its first progress event, then signal the WHOLE
# process group (what a terminal Ctrl-C, `kill -- -PGID` or a cgroup kill does). The shell ignores the signal only
# after mosio has started, so mosio keeps default dispositions until it installs its own handlers.
sig=$1
rm -f g.json g.jsonl g.rc
mosio render w1 --no-cache --progress jsonl -o out/g.mp4 > g.json 2> g.jsonl & m=$!
trap '' INT TERM
for t in $(seq 1 600); do grep -q '"progress"' g.jsonl 2>/dev/null && break; sleep 0.05; done
kill -"$sig" -- -$$
wait $m; echo $? > g.rc
GRP
chmod 755 $W/group.sh
h7=PASS; codes=""
for sig in INT TERM; do
  for i in $(seq 1 10); do
    u "cd $W && setsid -w ./group.sh $sig"
    wait_procs_gone
    c=$(jq -r .code $W/g.json 2>/dev/null); rc=$(cat $W/g.rc 2>/dev/null || echo none)
    staged=$(find $W/out -name '.*.tmp-*' | wc -l); left=$(procs); tmp=$(temps)
    codes="$codes $sig:$c/$rc"
    [ "$c" = E_CANCELLED ] && [ "$rc" = 130 ] && [ "$staged" = 0 ] && [ "$left" = 0 ] && [ "$tmp" = 0 ] && [ ! -e $W/out/g.mp4 ] || h7=FAIL
  done
done
R[hardening-7]=$h7
echo "  H7: $(echo $codes | tr ' ' '\n' | sort | uniq -c | tr '\n' ' ')"

# H8: cancel while blocked in a long CDP wait (font held back by the asset origin)
u "rm -rf $W/f1 && cp -r $F/faults/f1-slow-font $W/f1"
u "cd $W && { mosio render f1 --no-cache --timeout-ms 90000 --delay /assets/fonts/Inter-Bold.otf=60000 --progress jsonl -o out/f1.mp4 > h8.json 2> h8.jsonl & m=\$!;
   for t in \$(seq 1 300); do grep -q segment h8.jsonl 2>/dev/null && break; sleep 0.05; done; sleep 1.5;
   s=\$(date +%s%N); kill -TERM \$m; wait \$m; echo \$? > h8.rc; echo \$(( (\$(date +%s%N)-s)/1000000 )) > h8.ms; }"
wait_procs_gone
h8_ms=$(cat $W/h8.ms); code=$(jq -r .code $W/h8.json 2>/dev/null)
if [ "$code" = E_CANCELLED ] && [ "$(cat $W/h8.rc)" = 130 ] && [ "$h8_ms" -lt 1500 ] && [ "$(procs)" = 0 ]; then R[hardening-8]=PASS; else R[hardening-8]=FAIL; fi
echo "  H8: blocked in the font barrier; SIGTERM -> exit in ${h8_ms} ms code=$code rc=$(cat $W/h8.rc)"

# H9/H10: SIGTERM and SIGKILL while one scene renders on two pages. The signal waits for the first progress event (a
# frame is encoded) instead of a fixed sleep; the plan event must report two workers, so both pages were working.
par_run() { # $1 = signal, $2 = name
  u "cd $W && { MOSIO_RUN_PAGES=2 mosio render w1long --no-cache --workers 2 --progress jsonl -o out/$2.mp4 > $2.json 2> $2.jsonl & m=\$!;
     for t in \$(seq 1 1200); do grep -q '\"progress\"' $2.jsonl 2>/dev/null && break; sleep 0.05; done;
     date +%s.%N > $2.t0; kill -$1 \$m; wait \$m 2>/dev/null; echo \$? > $2.rc; date +%s.%N > $2.t1; true; }"
}
par_run TERM h9
wait_procs_gone; t2=$(now)
rc=$(cat $W/h9.rc); code=$(jq -r .code $W/h9.json 2>/dev/null); left=$(procs); tmp=$(temps)
pw=$(grep '"plan"' $W/h9.jsonl | head -1 | jq -r .workers 2>/dev/null)
exit_ms=$(ms "$(cat $W/h9.t0)" "$(cat $W/h9.t1)")
if [ "$pw" = 2 ] && [ "$rc" = 130 ] && [ "$code" = E_CANCELLED ] && [ "$left" = 0 ] && [ "$tmp" = 0 ] && [ ! -e $W/out/h9.mp4 ] && [ "$exit_ms" -lt 3000 ]; then R[hardening-9]=PASS; else R[hardening-9]=FAIL; fi
echo "  H9: plan_workers=$pw rc=$rc code=$code exit_ms=$exit_ms all_children_gone_ms=$(ms "$(cat $W/h9.t0)" "$t2") temp_dirs=$tmp partial_output=$([ -e $W/out/h9.mp4 ] && echo YES || echo no)"

find /tmp -maxdepth 1 -user mosio -name 'mosio-*' -exec rm -rf {} + 2>/dev/null
par_run KILL h10
t0=$(now); wait_procs_gone; t1=$(now); left=$(procs); stale=$(temps)
pw=$(grep '"plan"' $W/h10.jsonl | head -1 | jq -r .workers 2>/dev/null)
u "cd $W && mosio render w4 --workers 1 -o out/w4-after10.mp4 > h10-next.json 2>&1"
after=$(temps)
if [ "$pw" = 2 ] && [ "$left" = 0 ] && [ "$stale" -ge 1 ] && [ "$after" = 0 ] && [ ! -e $W/out/h10.mp4 ] && jq -e .ok $W/h10-next.json >/dev/null; then R[hardening-10]=PASS; else R[hardening-10]=FAIL; fi
echo "  H10: plan_workers=$pw children_gone_after_kill_ms=$(ms $t0 $t1) left=$left stale_temp_dirs=$stale after_next_run=$after next_ok=$(jq -r .ok $W/h10-next.json)"

for k in hardening-1 hardening-2 hardening-3 hardening-4 hardening-5 hardening-6 hardening-7 hardening-8 hardening-9 hardening-10; do echo "== $k ${R[$k]}"; done
jq -n '$ARGS.named' --arg H1 "${R[hardening-1]}" --arg H2 "${R[hardening-2]}" --arg H3 "${R[hardening-3]}" \
  --arg H4 "${R[hardening-4]}" --arg H5 "${R[hardening-5]}" --arg H6 "${R[hardening-6]}" \
  --arg H7 "${R[hardening-7]}" --arg H8 "${R[hardening-8]}" --arg H9 "${R[hardening-9]}" --arg H10 "${R[hardening-10]}" > /tmp/acc-hardening.json
cp /tmp/acc-hardening.json $W/summary.json
! grep -q FAIL $W/summary.json
