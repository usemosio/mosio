#!/usr/bin/env bash
# Runs INSIDE a throwaway container that emulates an agent sandbox (Claude.ai code execution, Codex, plain Docker):
# root, an empty MOSIO_HOME, storage.googleapis.com and mosio.me hosts blocked (the job adds --add-host ...), GitHub and npm open.
# The binary under test is the one the job built, mounted at /usr/local/bin/mosio with toolchain.lock.json beside it.
# Nothing here needs mosio.me; the registry needs it, so it is not exercised (a registry mirror is coming separately).
# It must set up from the GitHub mirror, render with the sandbox fallback and leave a readable MP4. See ci.yml, job
# `agent-sandbox`. Results go to /out for the assertions that follow on the host.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
# the system libraries Chromium needs (the list `mosio setup` prints), plus fontconfig
apt-get install -y -qq --no-install-recommends ca-certificates fontconfig libnss3 libatk1.0-0t64 libatk-bridge2.0-0t64 \
  libcups2t64 libdrm2 libxkbcommon0 libxcomposite1 libxdamage1 libxfixes3 libxrandr2 libgbm1 libpango-1.0-0 libcairo2 \
  libasound2t64 libxshmfence1 >/dev/null

[ "$(id -u)" = 0 ] || { echo "not root"; exit 1; }
for h in storage.googleapis.com mosio.me app.mosio.me mcp.mosio.me; do
  if getent ahosts "$h" | awk '{print $1}' | grep -qv -e '^0\.0\.0\.0$' -e '^127\.0\.0\.1$' -e '^::1$'; then
    echo "$h is not blocked"; getent ahosts "$h"; exit 1
  fi
done
export MOSIO_HOME=/root/.mosio
unset MOSIO_SANDBOX MOSIO_QUALITY
mkdir -p /out /work && cd /work

mosio setup >/out/setup.json 2>/out/setup.err || { cat /out/setup.err; tail -c 3000 /out/setup.json; exit 1; }
tail -n 5 /out/setup.err
mosio doctor >/out/doctor.json || { cat /out/doctor.json; exit 1; }
mosio init demo >/out/init.json
mosio render demo >/out/render.json 2>/out/render.err || { cat /out/render.err; cat /out/render.json; exit 1; }
cat /out/render.err

mp4=$(find demo -name '*.mp4' | head -n 1)
[ -n "$mp4" ] || { echo "no MP4 under demo/"; find demo -type f | head -50; exit 1; }
echo "$mp4" >/out/mp4-path
"$MOSIO_HOME/ffmpeg/bin/ffprobe" -v error -count_frames -select_streams v:0 \
  -show_entries stream=width,height,nb_read_frames -of json "$mp4" >/out/probe.json
stat -c '%a' "$mp4" >/out/mp4-mode
# a second render reuses the cached sandbox decision
test -f "$MOSIO_HOME/state/sandbox.json" && cp "$MOSIO_HOME/state/sandbox.json" /out/sandbox.json
cp demo/mosio.json /out/project.json
