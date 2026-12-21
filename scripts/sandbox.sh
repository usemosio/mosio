#!/usr/bin/env bash
# Run this repo in a Daytona sandbox (Daytona CLI `daytona`, logged in). The sandbox is an execution environment
# only: the local Git repo is the source of truth and results are pulled back. Mirrors scripts/e2b.sh.
#
# One-shot (preferred): create, push, bootstrap, run detached with polled logs, pull evidence, delete — also on
# failure or Ctrl-C:
#   scripts/sandbox.sh run [--cpu 4] [--memory 8] [--label NAME] [--out DIR] [--pull REMOTE]... [--dirty] -- '<command>'
#     e.g. scripts/sandbox.sh run --pull out/ci -- scripts/ci.sh build test
#
# Step by step (the sandbox id is remembered per checkout, or set MOSIO_SANDBOX):
#   scripts/sandbox.sh create [--label NAME] [--cpu 4] [--memory 8] [--disk 30] [--auto-stop 30] [--lifetime 3h]
#                             [--image NAME] [--no-bootstrap]
#   scripts/sandbox.sh push [--dirty]               # upload `git archive HEAD` to $REMOTE_DIR + .mosio-provenance.json
#   scripts/sandbox.sh bootstrap                    # provision.sh: the same toolchain as the E2B template (idempotent)
#   scripts/sandbox.sh exec '<command>'             # run as root in $REMOTE_DIR, detached + polled (nice'd)
#   scripts/sandbox.sh pull <remote> <local-dir>    # remote is relative to $REMOTE_DIR or absolute
#   scripts/sandbox.sh delete [<id>]                # alias: kill
#   scripts/sandbox.sh list                         # sandboxes labelled tag=mosio-engine
#
# Defaults: 4 cores (= 8 vCPU) / 8 GiB / 30 GiB disk; idle auto-delete after 30 min (--auto-stop MIN), lifetime cap 3 h
# (--lifetime, then auto-delete); image `mosio-engine-trixie-slim` (debian:trixie-slim, imported on first use); labels tag=mosio-engine, label=<NAME>, git=<sha>. --memory is in GiB.
# Provenance: `push`/`run` upload the committed tree (git archive HEAD) and refuse a dirty working tree unless --dirty
# is given (then the run is recorded as dirty). Commit, tree and archive sha256 go to <REMOTE_DIR>/.mosio-provenance.json
# and the run summary <out>/daytona-run.json (with sandbox id, wall_s and est. cost; ≈ $0.0504/vCPU-h + $0.0162/GiB-h).
# Legacy: `run '<command>'` (no `--`) with MOSIO_SANDBOX set still means `exec`.
# Env: MOSIO_SANDBOX, REMOTE_DIR (default /work/mosio), DAYTONA (CLI path), DAYTONA_POLL_S (default 10).
# The host needs only git, tar, sha256sum, base64, python3 (JSON) and the `daytona` CLI.
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd)"
REMOTE_DIR="${REMOTE_DIR:-/work/mosio}"
DT="${DAYTONA:-daytona}"
JOBS=/work/jobs
TAG=mosio-engine
POLL_S="${DAYTONA_POLL_S:-10}"
RATE_VCPU_H=0.0504 RATE_GIB_H=0.0162     # daytona.io/pricing; disk beyond the free tier is not counted
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}/mosio-daytona"
STATE="$STATE_DIR/$(printf %s "$REPO" | sha256sum | cut -c1-12)"
PLUS='$(printf "\053")'                   # the exec transport turns a literal "+" into a space, in commands and data

log() { printf '[daytona %s] %s\n' "$(date -u +%T)" "$*" >&2; }
die() { printf 'sandbox: %s\n' "$1" >&2; exit "${2:-1}"; }
now() { date +%s; }
qq() { printf '%q' "$1"; }
sbx_id() {
  local id="${SBX:-${MOSIO_SANDBOX:-}}"
  [ -z "$id" ] && [ -f "$STATE" ] && id="$(cat "$STATE")"
  [ -n "$id" ] || die "no sandbox: run \`scripts/sandbox.sh create\` or set MOSIO_SANDBOX" 2
  printf %s "$id"
}
# rx <shell string>: run as root in the sandbox (stdin closed, so nothing reads our stdin)
rx() { "$DT" sandbox exec "$SBX" --user root --timeout "${T:-10m}" -- bash -c "$1" </dev/null; }
json_get() { python3 -c 'import json,sys; d=json.load(sys.stdin)
for k in sys.argv[1].split("."): d=d[k]
print(d)' "$1"; }

# ---------- provenance ----------
# sets PROV_COMMIT PROV_TREE PROV_DIRTY PROV_SOURCE PROV_DIFF; refuses a dirty tree unless $1 = 1
provenance() {
  PROV_COMMIT="$(git -C "$REPO" rev-parse HEAD)"; PROV_TREE="$(git -C "$REPO" rev-parse 'HEAD^{tree}')"
  local status; status="$(git -C "$REPO" status --porcelain --untracked-files=normal)"
  PROV_DIRTY=false PROV_SOURCE=commit PROV_DIFF=""
  if [ -n "$status" ]; then
    [ "${1:-0}" = 1 ] || die "working tree is dirty; commit first (evidence must be tied to a commit) or pass --dirty to upload the working tree and have the run recorded as dirty:
$status" 2
    PROV_DIRTY=true PROV_SOURCE=worktree
    PROV_DIFF="$( { git -C "$REPO" diff HEAD --binary; printf %s "$status"; } | sha256sum | cut -d' ' -f1)"
  fi
}
write_prov() { # <file> <archive sha256>
  python3 - "$1" "$PROV_COMMIT" "$PROV_TREE" "$PROV_SOURCE" "$PROV_DIRTY" "$PROV_DIFF" "$2" <<'PY'
import json, sys
f, commit, tree, source, dirty, diff, sha = sys.argv[1:]
p = {"commit": commit, "tree": tree, "source": source, "dirty": dirty == "true", "archive_sha256": sha}
if diff: p["dirty_diff_sha256"] = diff
open(f, "w").write(json.dumps(p, indent=2) + "\n")
PY
}

# ---------- transfer ----------
# upload_file <local> <remote>: the toolbox file API (cp) has returned intermittent 401s: retry, then fall back to
# exec + numbered base64 chunks, checked by SHA-256
upload_file() {
  local src="$1" dst="$2" up=0 tmp; tmp="$(mktemp -d)"
  for _ in 1 2 3; do "$DT" sandbox cp -q "$src" "$SBX:$dst" 2>/dev/null && { up=1; break; }; sleep 2; done
  if [ "$up" = 0 ]; then
    log "cp failed; uploading $(basename "$src") via exec"
    rx 'mkdir -p /tmp/mosio-up && find /tmp/mosio-up -type f -delete' >/dev/null
    local n=0 ok f got chunk want
    # URL-safe alphabet, because of the "+" quirk above (hence \\053 below)
    base64 -w0 "$src" | tr '+/' '-_' | fold -w 8000 > "$tmp/chunks"
    while IFS= read -r chunk || [ -n "$chunk" ]; do   # the last chunk has no trailing newline
      n=$((n + 1)); ok=0; f=/tmp/mosio-up/$(printf %06d $n)
      for _ in 1 2 3 4 5; do
        got=$(rx "printf %s '$chunk' > $f && wc -c < $f" 2>/dev/null | tr -dc 0-9 || true)
        [ "$got" = "${#chunk}" ] && { ok=1; break; }
        sleep 2
      done
      [ "$ok" = 1 ] || { rm -rf "$tmp"; die "chunk $n failed to upload"; }
    done < "$tmp/chunks"
    want=$(sha256sum "$src" | cut -d' ' -f1)
    got=$(rx "cat /tmp/mosio-up/* | tr -- \"-_\" \"\\\\053/\" | base64 -d > $dst && sha256sum $dst | cut -d' ' -f1")
    [ "$got" = "$want" ] || { rm -rf "$tmp"; die "upload checksum mismatch ($n chunks): $got != $want"; }
  fi
  rm -rf "$tmp"
}

cmd_push() {
  local dirty=0; [ "${1:-}" = --dirty ] && dirty=1
  SBX="$(sbx_id)"
  provenance "$dirty"
  local tmp; tmp="$(mktemp -d)"
  if [ "$PROV_SOURCE" = commit ]; then
    git -C "$REPO" archive --format=tar.gz -o "$tmp/src.tgz" "$PROV_COMMIT"
  else
    (cd "$REPO" && git ls-files -co --exclude-standard -z | tar --null -czf "$tmp/src.tgz" -T -)
  fi
  local sha; sha="$(sha256sum "$tmp/src.tgz" | cut -d' ' -f1)"
  write_prov "$tmp/prov.json" "$sha"
  upload_file "$tmp/src.tgz" /tmp/mosio-src.tgz
  # replace the tree but keep build output, pinned binaries and run output; -m: mtime = now, so cargo always sees
  # pushed sources as newer than the artifacts it already has. No "+" in this command (transport quirk).
  rx "set -e; [ \"\$(sha256sum /tmp/mosio-src.tgz | cut -d' ' -f1)\" = $sha ] || { echo checksum mismatch; exit 1; }
    mkdir -p $(qq "$REMOTE_DIR") && cd $(qq "$REMOTE_DIR")
    find . -mindepth 1 -maxdepth 1 ! -name target ! -name .mosio-home ! -name out -exec rm -rf {} \\;
    tar -xzmf /tmp/mosio-src.tgz && rm -f /tmp/mosio-src.tgz && echo pushed \$(find . -path ./target -prune -o -path ./out -prune -o -type f -print | wc -l) files"
  upload_file "$tmp/prov.json" "$REMOTE_DIR/.mosio-provenance.json"
  log "pushed to $REMOTE_DIR ($(($(stat -c %s "$tmp/src.tgz") / 1024)) KiB, sha256 ${sha:0:12}, $PROV_SOURCE ${PROV_COMMIT:0:12}$([ "$PROV_DIRTY" = true ] && echo ' DIRTY'))"
  PROV_SHA="$sha"
  rm -rf "$tmp"
}

# ---------- detached jobs, polled ----------
# run_job <command> [local log]: start detached, follow until the exit status file appears; returns the job's status
run_job() {
  local cmd="$1" logf="${2:-}" job="j$(date +%s)$RANDOM" tmp; tmp="$(mktemp -d)"
  printf '%s\n' "cd $(qq "$REMOTE_DIR") && nice -n 10 bash -c $(qq "$cmd")" > "$tmp/$job.sh"
  cat > "$tmp/$job.launch.sh" <<EOF
echo \$\$ > $JOBS/$job.pid
bash $JOBS/$job.sh > $JOBS/$job.log 2>&1
echo \$? > $JOBS/$job.rc.tmp; mv $JOBS/$job.rc.tmp $JOBS/$job.rc
EOF
  rx "mkdir -p $JOBS" >/dev/null
  upload_file "$tmp/$job.sh" "$JOBS/$job.sh"; upload_file "$tmp/$job.launch.sh" "$JOBS/$job.launch.sh"
  rm -rf "$tmp"
  rx "touch $JOBS/$job.log; setsid nohup bash -lc 'bash $JOBS/$job.launch.sh' >/dev/null 2>&1 </dev/null & echo started" >/dev/null
  log "job $job started (detached; \`scripts/sandbox.sh attach $job\` to follow again)"
  JOB="$job"; follow "$job" "$logf"
}
follow() { # <job> [local log]
  local job="$1" logf="${2:-}" off=0 misses=0 r rc b64 chunk_len f="$JOBS/$1"
  [ -n "$logf" ] && : >> "$logf"
  while :; do
    if ! r="$(T=3m rx "[ -f $f.log ] || { echo NOJOB; exit 0; }
      if [ -f $f.rc ]; then cat $f.rc; elif [ -f $f.pid ] && ! kill -0 \$(cat $f.pid) 2>/dev/null; then echo DEAD; else echo -; fi
      tail -c $PLUS$((off + 1)) $f.log | head -c 3000000 | base64 -w0" 2>/dev/null)"; then
      misses=$((misses + 1)); [ "$misses" -gt 10 ] && die "polling failed 10 times in a row"
      log "poll failed, retrying"; sleep "$POLL_S"; continue
    fi
    misses=0
    rc="$(printf '%s\n' "$r" | sed -n 1p | tr -d '\r')"; b64="$(printf '%s\n' "$r" | sed -n 2p | tr -d '\r\n ')"
    [ "$rc" = NOJOB ] && die "no such job $job"
    chunk_len=0
    if [ -n "$b64" ]; then
      local tmpc; tmpc="$(mktemp)"; printf %s "$b64" | base64 -d > "$tmpc"
      chunk_len="$(stat -c %s "$tmpc")"; cat "$tmpc"; [ -n "$logf" ] && cat "$tmpc" >> "$logf"; rm -f "$tmpc"
      off=$((off + chunk_len))
    fi
    if [ "$rc" = DEAD ]; then log "job $job ended without an exit status (killed?)"; return 137; fi
    if [ "$rc" != - ] && [ "$chunk_len" -lt 3000000 ]; then return "$rc"; fi
    [ "$chunk_len" -lt 3000000 ] && sleep "$POLL_S"
  done
}

cmd_pull() {
  [ $# -ge 2 ] || die "usage: pull <remote-path> <local-dir>" 2
  SBX="$(sbx_id)"
  local abs="$1" local_dir="$2" tmp want got; tmp="$(mktemp -d)"
  case "$abs" in /*) ;; *) abs="$REMOTE_DIR/$abs" ;; esac
  want="$(T=10m rx "tar czf /tmp/pull.tgz -C $(qq "$(dirname "$abs")") $(qq "$(basename "$abs")") && sha256sum /tmp/pull.tgz | cut -d' ' -f1")" \
    || { log "pull $abs: nothing to pull"; rm -rf "$tmp"; return 1; }
  want="$(printf %s "$want" | tr -d '\r\n ')"
  T=10m rx "base64 -w0 /tmp/pull.tgz; rm -f /tmp/pull.tgz" | base64 -d > "$tmp/pull.tgz"
  got="$(sha256sum "$tmp/pull.tgz" | cut -d' ' -f1)"
  [ "$got" = "$want" ] || { rm -rf "$tmp"; die "pull $abs: checksum mismatch ($got != $want)"; }
  mkdir -p "$local_dir"; tar xzf "$tmp/pull.tgz" -C "$local_dir"
  log "pulled $abs -> $local_dir/$(basename "$abs") ($(($(stat -c %s "$tmp/pull.tgz") / 1024)) KiB)"
  rm -rf "$tmp"
}

# ---------- lifecycle ----------
# cmd_create [opts]; sets SBX (and prints it). Needs a clean-ish git for the git label only.
cmd_create() {
  local label=manual cpu=4 mem=8 disk=30 stop=30 life=3h image=mosio-engine-trixie-slim boot=1
  while [ $# -gt 0 ]; do case "$1" in
    --label) label="$2"; shift 2 ;; --cpu) cpu="$2"; shift 2 ;; --memory) mem="$2"; shift 2 ;; --disk) disk="$2"; shift 2 ;;
    --auto-stop) stop="$2"; shift 2 ;; --lifetime) life="$2"; shift 2 ;; --image) image="$2"; shift 2 ;;
    --no-bootstrap) boot=0; shift ;; *) die "create: unknown option $1" 2 ;; esac; done
  case "$life" in *h|*m|*s) ;; *) die "bad --lifetime '$life' (e.g. 90m, 3h)" 2 ;; esac
  local secs; secs=$(python3 -c 'import sys,re; m=re.fullmatch(r"(\d+)([smh])",sys.argv[1]); print(int(m[1])*{"s":1,"m":60,"h":3600}[m[2]])' "$life") || die "bad --lifetime" 2
  [ "$secs" -le 10800 ] || die "lifetime $life is above the 3h maximum" 2
  local git=unknown; git="$(git -C "$REPO" rev-parse HEAD 2>/dev/null || echo unknown)"
  [ -n "$(git -C "$REPO" status --porcelain 2>/dev/null)" ] && git="$git-dirty"
  # create takes an image NAME, not a registry ref: the default one is debian:trixie-slim (toolchain.lock.json os.base_image), imported once
  if [ "$image" = mosio-engine-trixie-slim ] && ! "$DT" image get "$image" </dev/null >/dev/null 2>&1; then
    log "importing image $image (debian:trixie-slim, once per account)"
    "$DT" image create "$image" --ref debian:trixie-slim </dev/null >/dev/null || die "image import failed"
  fi
  local name="mosio-engine-$(printf %s "$label" | tr -c 'a-zA-Z0-9' '-' | cut -c1-24)-$(date -u +%H%M%S)"
  local out; out="$("$DT" sandbox create -q -o json --name "$name" --image "$image" --user root \
    --cpu "$cpu" --cpu-max "$cpu" --memory $((mem * 1024)) --memory-max $((mem * 1024)) --disk $((disk * 1024)) --disk-max $((disk * 1024)) \
    --idle-timeout "${stop}m" --on-idle-timeout delete --lifecycle-timeout "$life" --on-lifecycle-timeout delete \
    --label "tag=$TAG" --label "label=$label" --label "git=$git" </dev/null)" || die "create failed: $out"
  SBX="$(printf %s "$out" | json_get id)"
  mkdir -p "$STATE_DIR"; echo "$SBX" > "$STATE"
  log "created $SBX ($name) image=$image $cpu cores / $mem GiB / $disk GiB, idle-delete ${stop}m, lifetime $life (≈ \$$(cost_of "$cpu" "$mem" 3600)/h)"
  echo "$SBX"
  CREATE_CPU="$cpu" CREATE_MEM="$mem"
  [ "$boot" = 1 ] && cmd_bootstrap || true
}
cost_of() { python3 -c 'import sys; c,m,s,rv,rg=map(float,sys.argv[1:]); print("%.4f" % (s/3600*(c*2*rv+m*rg)))' "$1" "$2" "$3" "$RATE_VCPU_H" "$RATE_GIB_H"; }

# the same toolchain as the E2B template: scripts/e2b/template/provision.sh (pinned FFmpeg, Chromium, Rust, Node, user mosio)
cmd_bootstrap() {
  SBX="$(sbx_id)"
  local t0; t0=$(now)
  # pushed tree is needed (lock files + scripts); push it if the work dir is empty
  rx "[ -f $(qq "$REMOTE_DIR")/toolchain.lock.json ]" >/dev/null 2>&1 || cmd_push "${PUSH_DIRTY:-}"
  run_job "[ -f /etc/mosio-ci/versions.txt ] && cat /etc/mosio-ci/versions.txt || bash scripts/e2b/template/provision.sh $(qq "$REMOTE_DIR")" "${BOOT_LOG:-}" >&2 \
    || die "bootstrap failed"
  log "bootstrap done in $(($(now) - t0)) s"
}

cmd_delete() {
  local ids=("$@"); [ ${#ids[@]} -eq 0 ] && ids=("$(sbx_id)")
  for id in "${ids[@]}"; do
    local ok=0
    for _ in 1 2 3; do "$DT" sandbox delete -y "$id" </dev/null >/dev/null 2>&1 && { ok=1; break; }; sleep 2; done
    if [ "$ok" = 1 ] || ! "$DT" sandbox get "$id" </dev/null >/dev/null 2>&1; then log "deleted $id"
    else log "COULD NOT DELETE $id: run \`daytona sandbox delete -y $id\`"; fi
    [ -f "$STATE" ] && [ "$(cat "$STATE")" = "$id" ] && rm -f "$STATE"
  done
}

cmd_list() {
  "$DT" sandbox list --all -o json </dev/null | python3 -c '
import json, sys
for s in json.load(sys.stdin).get("items", []):
    lab = s.get("labels") or {}
    if lab.get("tag") == "mosio-engine":
        print(s.get("id"), s.get("state") or s.get("status"), lab.get("label", "-"), lab.get("git", "-")[:12], s.get("created_at", ""))'
}

# ---------- one-shot ----------
cmd_run() {
  local label=run out="$REPO/out/daytona" dirty=0 pulls=() cargs=()
  while [ $# -gt 0 ]; do case "$1" in
    --) shift; break ;;
    --label) label="$2"; cargs+=(--label "$2"); shift 2 ;; --out) out="$2"; shift 2 ;; --pull) pulls+=("$2"); shift 2 ;;
    --dirty) dirty=1; shift ;;
    --cpu|--memory|--disk|--auto-stop|--lifetime|--image) cargs+=("$1" "$2"); shift 2 ;;
    *) die "run: unknown option $1 (the command goes after --)" 2 ;; esac; done
  local cmd="$*"; [ -n "$cmd" ] || die "run needs a command after --" 2
  provenance "$dirty"                                 # refuse a dirty tree before paying for a sandbox
  mkdir -p "$out"; PUSH_DIRTY=$([ "$dirty" = 1 ] && echo --dirty || echo "")
  local t0; t0=$(now) rc=1 job_rc="" interrupted=false SBX="" PROV_SHA="" boot_s="" fin=0
  finish() {
    local frc=$?; [ -n "$job_rc" ] && frc="$job_rc"
    [ "$fin" = 1 ] && return; fin=1; trap - EXIT INT TERM HUP
    if [ -n "$SBX" ]; then
      for p in "${pulls[@]:-}"; do [ -n "$p" ] && { cmd_pull "$p" "$out" || log "pull $p failed"; }; done
      cmd_delete "$SBX" || true
    fi
    local wall=$(($(now) - t0))
    python3 - "$out/daytona-run.json" "$SBX" "$label" "$PROV_COMMIT" "$PROV_TREE" "$PROV_SOURCE" "$PROV_DIRTY" "$PROV_SHA" \
        "$frc" "$interrupted" "${CREATE_CPU:-4}" "${CREATE_MEM:-8}" "$wall" "${boot_s:-}" "$(cost_of "${CREATE_CPU:-4}" "${CREATE_MEM:-8}" "$wall")" "$cmd" <<'PY'
import json, sys
f, sbx, label, commit, tree, source, dirty, sha, rc, intr, cpu, mem, wall, boot, cost, cmd = sys.argv[1:]
d = {"sandbox": sbx, "provider": "daytona", "label": label, "command": cmd,
     "provenance": {"commit": commit, "tree": tree, "source": source, "dirty": dirty == "true", "archive_sha256": sha},
     "rc": int(rc), "interrupted": intr == "true", "cores": float(cpu), "vcpu": 2 * float(cpu), "memory_gib": float(mem),
     "wall_s": int(wall), "est_cost_usd": float(cost)}
if boot: d["bootstrap_s"] = int(boot)
open(f, "w").write(json.dumps(d, indent=2) + "\n")
print("run summary: " + json.dumps(d), file=sys.stderr)
PY
    exit "$frc"
  }
  trap finish EXIT; trap 'interrupted=true; log "signal: pulling evidence, then deleting the sandbox"; exit 130' INT TERM HUP
  SBX="$(cmd_create "${cargs[@]}" --no-bootstrap | tail -n 1)" || die "create failed"
  [ -n "$SBX" ] || die "create returned no id"
  CREATE_CPU=4 CREATE_MEM=8
  local i=0 a; for a in "${cargs[@]}"; do i=$((i + 1)); [ "$a" = --cpu ] && CREATE_CPU="${cargs[$i]}"; [ "$a" = --memory ] && CREATE_MEM="${cargs[$i]}"; done
  cmd_push "$PUSH_DIRTY"
  local b0; b0=$(now)
  BOOT_LOG="$out/bootstrap.log" cmd_bootstrap
  boot_s=$(($(now) - b0))
  job_rc=1
  if run_job "$cmd" "$out/job.log"; then job_rc=0; else job_rc=$?; fi
  log "job exit $job_rc"
  exit "$job_rc"
}

sub="${1:-}"; [ $# -gt 0 ] && shift
case "$sub" in
  ""|-h|--help|help) sed -n '2,27p' "$0"; exit 0 ;;
esac
command -v "$DT" >/dev/null 2>&1 || die "the daytona CLI is required" 2
case "$sub" in
  create) cmd_create "$@" ;;
  push) cmd_push "$@" ;;
  bootstrap) cmd_bootstrap ;;
  exec) SBX="$(sbx_id)"; run_job "$*" ;;
  run)
    case " $* " in
      *" -- "*) cmd_run "$@" ;;
      *) [ -n "${MOSIO_SANDBOX:-}" ] || die "run: use \`run [opts] -- '<command>'\` (one-shot)" 2
         log "legacy: \`run '<cmd>'\` is now \`exec '<cmd>'\`"; SBX="$(sbx_id)"; run_job "$*" ;;
    esac ;;
  attach) SBX="$(sbx_id)"; follow "$1" "${2:-}" ;;
  pull) cmd_pull "$@" ;;
  delete|kill) cmd_delete "$@" ;;
  list) cmd_list ;;
  *) die "unknown subcommand '$sub'; see scripts/sandbox.sh --help" 2 ;;
esac
