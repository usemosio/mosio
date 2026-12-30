#!/usr/bin/env bash
# Prove the npm packages work on a clean Windows machine: install the packed tarballs into a fresh npm prefix with a
# fresh %LOCALAPPDATA% (so no Mosio home, toolchain or cache exists yet), then run the first-run flow from PowerShell,
# the shell a Windows 11 user types into. The Windows counterpart of scripts/npm-clean-install-proof.sh.
#
#   scripts/npm-clean-install-proof-win.sh <dir with usemosio-cli-*.tgz> [<evidence dir>]
#
# Runs in Git Bash on a Windows runner (windows-latest). Every step's output and exit code go to the evidence
# directory; the script's own exit code is non-zero when any step failed.
set -uo pipefail
SRC="$(cd "${1:?usage: $0 <tarball dir> [evidence dir]}" && pwd)"
EV="${2:-$RUNNER_TEMP/npm-proof}"
mkdir -p "$EV"
ROOT=$(mktemp -d)
mkdir -p "$ROOT/prefix" "$ROOT/cache" "$ROOT/localappdata" "$ROOT/work"
W() { cygpath -w "$1"; }
P=$(W "$SRC")
LAUNCHER=$(W "$(ls "$SRC"/usemosio-cli-[0-9]*.tgz)")
PLATFORM=$(W "$(ls "$SRC"/usemosio-cli-win32-x64-*.tgz)")
{
  echo "windows: $(cmd //c ver | tr -d '\r' | grep -v '^$')"
  echo "node $(node --version) npm $(npm --version)"
  echo "ffmpeg on PATH: $(command -v ffmpeg || echo none)"
  echo "fresh LOCALAPPDATA: $(W "$ROOT/localappdata")"
  echo "tarballs: $P"
} | tee "$EV/00-machine.txt"

FAIL=0
# step <name> <expected exit code> <powershell command>: run in a fresh PowerShell with the fresh prefix first on PATH
step() {
  local name="$1" want="$2" cmd="$3"
  local t0; t0=$(date +%s%N)
  # no HOME: a PowerShell or cmd session on Windows has none (Git Bash sets one), and the CLI must not need it
  env -u HOME -u MOSIO_HOME -u MOSIO_LOCK -u MOSIO_KIT NPM_CONFIG_PREFIX="$(W "$ROOT/prefix")" NPM_CONFIG_CACHE="$(W "$ROOT/cache")" LOCALAPPDATA="$(W "$ROOT/localappdata")" \
    NPM_CONFIG_UPDATE_NOTIFIER=false NPM_CONFIG_FUND=false NPM_CONFIG_AUDIT=false \
    PATH="$ROOT/prefix:$PATH" \
    pwsh -NoProfile -NonInteractive -Command "Set-Location '$(W "$ROOT/work")'; \$ErrorActionPreference='Continue'; $cmd; exit \$LASTEXITCODE" \
    >"$EV/$name.out" 2>"$EV/$name.err"
  local rc=$?
  local ms=$(( ($(date +%s%N) - t0) / 1000000 )) dt; dt="$((ms / 1000)).$(( (ms % 1000) / 100 ))"
  local verdict=PASS; [ "$rc" -eq "$want" ] || { verdict=FAIL; FAIL=1; }
  printf '%-4s %-22s exit %-3s (want %s) %6ss  > %s\n' "$verdict" "$name" "$rc" "$want" "$dt" "$cmd" | tee -a "$EV/summary.txt"
}
FFPROBE="\$env:LOCALAPPDATA\\mosio\\home\\ffmpeg\\bin\\ffprobe.exe"

step 01-npm-install-g 0 "npm i -g '$LAUNCHER' '$PLATFORM'"
step 02-which-version 0 "(Get-Command mosio).Source; mosio --version"
step 03-doctor-before 1 "mosio doctor"
step 05-init 0 "mosio init ./v"
step 06-check 0 "mosio check ./v"
step 07-render-first-run 0 "Measure-Command { mosio render ./v -o v.mp4 | Out-Host } | Select-Object TotalSeconds; if (-not (Test-Path v.mp4)) { exit 1 }"
step 08-ffprobe 0 "& \"$FFPROBE\" -v error -show_entries stream=codec_name,width,height,r_frame_rate,nb_frames:format=duration,size -of default=nw=1 v.mp4"
step 09-doctor-after 0 "mosio doctor"
step 10-setup-check-after 0 "mosio setup --check"
step 11-studio-help 0 "mosio studio --help"
step 11b-agent-help 0 "mosio-agent --help | Select-Object -First 3"
step 12-render-again 0 "Measure-Command { mosio render ./v --engine chromium -o v2.mp4 | Out-Host } | Select-Object TotalSeconds; if (-not (Test-Path v2.mp4)) { exit 1 }"
# mnext, the renderer without a browser that the package carries, WebGL on the libraries beside it (bin\gl), and Chromium
step 12a-engines 0 "node (Join-Path (npm root -g) '@usemosio/cli-win32-x64/scripts/npm-engine-proof.mjs') \"\$env:LOCALAPPDATA\mosio\home\ffmpeg\bin\""
cat "$EV/12a-engines.out"
# an agent (Claude Code, Cursor, ...) starts the MCP server with Node's spawn, without a shell: the command that
# `mosio mcp install` writes must start that way
cat > "$ROOT/work/spawn.js" <<'JS'
const r = require("child_process").spawnSync(process.argv[2], ["--version"], { encoding: "utf8" });
console.log(process.argv[2], "->", r.error ? "ERROR " + r.error.message : "exit " + r.status + " " + r.stdout.trim());
process.exit(r.status === 0 ? 0 : 1);
JS
step 13-whoami 0 "mosio whoami"
step 14-mcp-dry-run 0 "mosio mcp install --dry-run --client claude"
step 15-mcp-command-starts 0 '$c = (mosio mcp install --dry-run --client claude | ConvertFrom-Json).server.command; node spawn.js $c'
step 16-kit-use 0 "mosio kit init demo --json | Out-Null; mosio kit use demo -p ./v"
step 17-check-not-a-project 2 "New-Item -ItemType Directory empty | Out-Null; mosio check ./empty"
step 19-uninstall 0 "npm rm -g @usemosio/cli @usemosio/cli-win32-x64; if (Get-Command mosio -ErrorAction SilentlyContinue) { exit 1 }"
{
  echo "--- sizes ---"; ls -l "$SRC"/*.tgz
  echo "--- installed ---"
  du -sh "$ROOT/localappdata/mosio/home" "$ROOT/localappdata/mosio/npm" "$ROOT/cache" 2>/dev/null
} | tee "$EV/99-sizes.txt"
echo; awk '{print $1}' "$EV/summary.txt" | sort | uniq -c
exit $FAIL
