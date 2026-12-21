#!/usr/bin/env bash
# The local flow a new user follows, on a machine set up by scripts/install.sh:
#   mosio init DIR --width 1080 --height 1920 -> mosio check -> mosio studio DIR (URL opens the project) -> edit -> mosio render
# Run as root from the repository root of a fresh sandbox (e.g. scripts/e2b.sh run -- scripts/acceptance/local-flow.sh).
# Step 1 runs scripts/install.sh as root (toolchain, release build, Studio build, no agent configs). The flow itself runs as
# the unprivileged `mosio` user with a clean environment (no MOSIO_* variables), the binary linked into ~/.local/bin.
# LOCAL_FLOW_SKIP_INSTALL=1 reuses an existing install. Evidence: out/local-flow/ (status.tsv, logs, studio.json, the MP4 probe).
set -uo pipefail
cd "$(dirname "$0")/../.."
REPO="$PWD"
OUT="$REPO/out/local-flow"
mkdir -p "$OUT"
: > "$OUT/status.tsv"
fail=0
ok() { printf '%s\tPASS\t%s\n' "$1" "${2:-}" | tee -a "$OUT/status.tsv"; }
bad() { printf '%s\tFAIL\t%s\n' "$1" "${2:-}" | tee -a "$OUT/status.tsv"; fail=$((fail + 1)); }

[ "$(id -u)" -eq 0 ] || { echo "run as root (installs the toolchain, then drops to the mosio user)" >&2; exit 2; }

# ---------- 1. install (as a user would: the toolchain, the build, the Studio) ----------
if [ "${LOCAL_FLOW_SKIP_INSTALL:-0}" != 1 ]; then
  t0=$SECONDS
  # a clean MOSIO_HOME: the install downloads and checks its own Chromium into <repo>/.mosio-home
  if env -u MOSIO_HOME -u MOSIO_LOCK scripts/install.sh --yes --no-mcp > "$OUT/install.log" 2>&1; then
    ok install "$((SECONDS - t0))s"
  else
    bad install "see install.log"; tail -40 "$OUT/install.log"; exit 1
  fi
fi
id mosio >/dev/null 2>&1 || useradd -m mosio
chmod -R a+rX "$REPO" 2>/dev/null
chmod o+rx "$(dirname "$REPO")"
install -d -o mosio /home/mosio/.local/bin
ln -sfn "$REPO/target/release/mosio" /home/mosio/.local/bin/mosio

# everything below: the mosio user, a login-like clean environment
cat > /home/mosio/flow.sh <<'FLOW'
set -uo pipefail
cd "$HOME"
rm -rf my-video lf && mkdir -p lf
st() { printf '%s\t%s\t%s\n' "$1" "$2" "${3:-}"; }
j() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }

v=$(mosio --version 2>&1) && st version PASS "$v" || st version FAIL "$v"

mosio init ./my-video --width 1080 --height 1920 > lf/init.json 2>&1 \
  && [ "$(j 'd["ok"]' < lf/init.json)" = True ] && st init PASS || st init FAIL "$(cat lf/init.json)"
mosio check ./my-video > lf/check.json 2>&1 && st check PASS || st check FAIL "$(head -c 400 lf/check.json)"

# a folder without mosio.json is refused with a typed error
mkdir -p not-a-project
mosio studio ./not-a-project > lf/studio-bad.json 2>&1
grep -q E_NOT_A_PROJECT lf/studio-bad.json && st studio-refuses-non-project PASS || st studio-refuses-non-project FAIL "$(cat lf/studio-bad.json)"

# ---------- studio ----------
mosio studio ./my-video --port 4410 > lf/studio.json 2> lf/studio.err &
sp=$!
for _ in $(seq 1 120); do [ -s lf/studio.json ] && break; sleep 0.5; done
if [ -s lf/studio.json ]; then
  url=$(head -1 lf/studio.json | j 'd["url"]'); token=$(head -1 lf/studio.json | j 'd["token"]'); proj=$(head -1 lf/studio.json | j 'd.get("project","")')
  case "$url" in "http://127.0.0.1:4410/?project="*) st studio-url PASS "$url" ;; *) st studio-url FAIL "$url" ;; esac
  [ "$proj" = "$(realpath my-video)" ] && st studio-project PASS "$proj" || st studio-project FAIL "$proj"
  code=$(curl -s -o lf/index.html -w '%{http_code}' "$url")
  [ "$code" = 200 ] && grep -q "$token" lf/index.html && st studio-curl PASS "$code" || st studio-curl FAIL "$code"
  # the project is in recents (so ?project=<dir> opens without the confirmation dialog) and its bridge is up
  curl -s -H "x-mosio-studio-token: $token" http://127.0.0.1:4410/__studio/api/info > lf/info.json
  python3 -c "import json,sys; d=json.load(open('lf/info.json')); sys.exit(0 if any(r['projectId']=='$proj' for r in d['recents']) else 1)" \
    && st studio-recents PASS || st studio-recents FAIL "$(head -c 400 lf/info.json)"
  # an unknown folder named in ?project= still needs confirmation: the API refuses it without confirmOutside
  mkdir -p other && cp my-video/mosio.json other/
  code=$(curl -s -o lf/open-other.json -w '%{http_code}' -H "x-mosio-studio-token: $token" -H 'content-type: application/json' \
    -d "{\"dir\":\"$(realpath other)\"}" http://127.0.0.1:4410/__studio/api/open)
  [ "$code" = 403 ] && grep -q E_OUTSIDE_WORKSPACE lf/open-other.json && st studio-outside-still-guarded PASS || st studio-outside-still-guarded FAIL "$code $(cat lf/open-other.json)"
else
  st studio-start FAIL "$(tail -5 lf/studio.err)"
fi

# ---------- edit, then render ----------
mosio edit ./my-video text main/title "Halo dari Mosio" > lf/edit.json 2>&1 && grep -q '"ok": true' lf/edit.json \
  && grep -q "Halo dari Mosio" my-video/scenes/main.html && st edit PASS || st edit FAIL "$(cat lf/edit.json)"
mosio render ./my-video > lf/render.json 2> lf/render.err
mp4=$(python3 -c "
import json,glob
d=json.load(open('lf/render.json'))
print(d.get('output') or d.get('out') or next(iter(glob.glob('my-video/**/*.mp4', recursive=True)), ''))" 2>/dev/null)
if [ -n "$mp4" ] && [ -f "$mp4" ]; then
  dims=$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0 "$mp4")
  [ "$dims" = "1080,1920" ] && st render PASS "$mp4 $dims" || st render FAIL "$mp4 $dims"
else
  st render FAIL "$(head -c 600 lf/render.json) $(tail -3 lf/render.err)"
fi
kill "$sp" 2>/dev/null; wait "$sp" 2>/dev/null
FLOW
chown mosio /home/mosio/flow.sh
runuser -u mosio -- env -i HOME=/home/mosio USER=mosio PATH="/home/mosio/.local/bin:/usr/local/bin:/usr/bin:/bin" \
  XDG_RUNTIME_DIR=/tmp bash /home/mosio/flow.sh | tee "$OUT/flow.tsv"
cp -r /home/mosio/lf "$OUT/" 2>/dev/null
cat "$OUT/flow.tsv" >> "$OUT/status.tsv"
grep -q $'\tFAIL\t' "$OUT/flow.tsv" && fail=$((fail + 1))
echo "local-flow: $fail failure(s)"
[ "$fail" -eq 0 ]
