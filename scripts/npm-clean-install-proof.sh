#!/usr/bin/env bash
# Prove the npm packages work on a clean machine: install the packed tarballs as an unprivileged user with no
# repository checkout, no pinned toolchain and no FFmpeg or Inter font on the system, then run the first-run flow.
#
#   MOSIO_PROOF_DESTRUCTIVE=1 scripts/npm-clean-install-proof.sh <dir with usemosio-cli-*.tgz> [<evidence dir>]
#
# RUN IT ONLY IN A DISPOSABLE Debian 13 x86-64 sandbox or container, as root: it REMOVES the system ffmpeg and the
# fonts packages, hides /opt/mosio and creates the user `npmuser`. Needs node 22.12+ and npm on PATH, and the
# Chromium runtime libraries (scripts/bootstrap.sh installs them in the CI image; a plain image needs the apt line
# that `mosio doctor` prints). Every step's output and exit code go to the evidence directory; the script's own exit
# code is non-zero when any step failed.
set -uo pipefail
[ "${MOSIO_PROOF_DESTRUCTIVE:-}" = 1 ] || { echo "refusing: this script removes system packages; set MOSIO_PROOF_DESTRUCTIVE=1 in a disposable sandbox" >&2; exit 2; }
[ "$(id -u)" -eq 0 ] || { echo "run as root (it creates an unprivileged user and runs the proof as that user)" >&2; exit 2; }
SRC="$(cd "${1:?usage: $0 <tarball dir> [evidence dir]}" && pwd)"
EV="${2:-/tmp/npm-proof}"
mkdir -p "$EV"; chmod 755 "$EV"

# ---- make the machine clean ----
export DEBIAN_FRONTEND=noninteractive
apt-get remove -y -qq ffmpeg libx264-164 fonts-inter fonts-dejavu-core >/dev/null 2>&1 || true
apt-get autoremove -y -qq >/dev/null 2>&1 || true
# `ip` lets the Kit proof bring loopback up inside its network-less namespace; the proof notes it when it is missing
apt-get install -y -qq iproute2 >/dev/null 2>&1 || true
[ ! -e /opt/mosio ] || mv /opt/mosio /opt/mosio.hidden
rm -rf /work/mosio /work/.mosio-provenance.json 2>/dev/null || true
pkill -9 -u npmuser >/dev/null 2>&1; sleep 1; userdel -rf npmuser >/dev/null 2>&1; rm -rf /home/npmuser
useradd -m -s /bin/bash npmuser || { echo "cannot create npmuser" >&2; exit 2; }
mkdir -p /home/npmuser/pkgs && cp "$SRC"/*.tgz /home/npmuser/pkgs/ && chown -R npmuser: /home/npmuser/pkgs
{
  echo "whoami-user: npmuser (uid $(id -u npmuser))"
  echo "ffmpeg on PATH: $(command -v ffmpeg || echo none)"; echo "ffprobe on PATH: $(command -v ffprobe || echo none)"
  echo "fc-list Inter: $(fc-list :family=Inter 2>/dev/null | wc -l) faces"
  echo "/opt/mosio: $(ls -d /opt/mosio 2>&1)"; echo "repo checkout: $(ls -d /work/mosio 2>&1)"
  echo "node $(node --version) npm $(npm --version)"
} | tee "$EV/00-machine.txt"

FAIL=0
# step <name> <expected exit code> <command...>: run as npmuser with a clean environment, record output and code
step() {
  local name="$1" want="$2"; shift 2
  local t0; t0=$(date +%s%N)
  runuser -u npmuser -- env -i HOME=/home/npmuser USER=npmuser LANG=C.UTF-8 \
    PATH=/home/npmuser/.npm-global/bin:/usr/local/bin:/usr/bin:/bin NPM_CONFIG_PREFIX=/home/npmuser/.npm-global \
    NPM_CONFIG_CACHE=/home/npmuser/.npm-cache NPM_CONFIG_UPDATE_NOTIFIER=false NPM_CONFIG_FUND=false NPM_CONFIG_AUDIT=false \
    ${STEP_ENV:-} bash -c "cd /home/npmuser/work && $*" >"$EV/$name.out" 2>"$EV/$name.err"
  local rc=$?
  local ms=$(( ($(date +%s%N) - t0) / 1000000 )) dt; dt="$((ms / 1000)).$(( (ms % 1000) / 100 ))"
  local verdict=PASS; [ "$rc" -eq "$want" ] || { verdict=FAIL; FAIL=1; }
  printf '%-4s %-22s exit %-3s (want %s) %6ss  $ %s\n' "$verdict" "$name" "$rc" "$want" "$dt" "$*" | tee -a "$EV/summary.txt"
}
install -d -o npmuser -g npmuser /home/npmuser/work
P=/home/npmuser/pkgs

step 01-npm-install-g 0 "npm i -g $P/usemosio-cli-[0-9]*.tgz $P/usemosio-cli-linux-x64-*.tgz"
step 02-which-version 0 'command -v mosio && mosio --version && node -e "console.log(require(\"fs\").realpathSync(process.argv[1]))" "$(command -v mosio)"'
step 03-doctor-before 1 'mosio doctor'
step 04-setup-check-before 1 'mosio setup --check'
step 05-init 0 'mosio init ./v'
step 06-check 0 'mosio check ./v'
step 07-render-first-run 0 'time mosio render ./v -o v.mp4'
step 08-ffprobe 0 '~/.local/share/mosio/home/ffmpeg/bin/ffprobe -v error -show_entries stream=codec_name,width,height,r_frame_rate,nb_frames:format=duration,size -of default=nw=1 v.mp4'
step 09-doctor-after 0 'mosio doctor'
step 10-setup-check-after 0 'mosio setup --check'
step 11-studio-help 0 'mosio studio --help'
step 11b-agent-help 0 'mosio-agent --help | head -3'
step 12-render-again 0 'time mosio render ./v --engine chromium -o v2.mp4'
# mnext, the renderer without a browser that the Linux package carries, and WebGL on the libraries beside it (bin/gl)
step 12a-mnext 0 'mosio render ./v --engine mnext -o v3.mp4'
step 12a-mnext-webgl 0 "cp -r v g && sed -i 's#</body>#<canvas></canvas><script>document.querySelector(\"canvas\").getContext(\"webgl\").clear(16384)</script>#' g/scenes/main.html && mosio render ./g --engine mnext -o g.mp4"
# Kits are local first: init, check, list, use, render with the network cut, use --none, and the sync commands refusing
# with E_KIT_LOGIN, all with an empty HOME and no login (the toolchain of the renders above is reached through MOSIO_HOME)
install -m 755 "$(dirname "$0")/kit-offline-proof.sh" /home/npmuser/kit-offline-proof.sh
step 12b-kit-offline 0 'bash /home/npmuser/kit-offline-proof.sh mosio /home/npmuser/kit-proof'
cat "$EV/12b-kit-offline.out" 2>/dev/null
step 13-studio-run 0 ': ; mosio studio ./v --port 4377 > studio.json & pid=$!; for i in $(seq 1 40); do sleep 0.5; grep -q url studio.json 2>/dev/null && break; done; cat studio.json; url=$(node -e "console.log(JSON.parse(require(\"fs\").readFileSync(\"studio.json\",\"utf8\").split(\"\n\")[0]).url)"); curl -fsS -o /dev/null -w "studio GET / -> %{http_code} %{size_download} bytes\n" "$url"; rc=$?; kill $pid; wait $pid 2>/dev/null; exit $rc'
# npx-style: nothing installed globally is used, the packages come from the tarballs through the npx cache
step 14-npx-init 0 "npx --yes --package $P/usemosio-cli-[0-9]*.tgz --package $P/usemosio-cli-linux-x64-*.tgz -- mosio init ./w && ls w"
step 15-npx-check 0 "npx --yes --package $P/usemosio-cli-[0-9]*.tgz --package $P/usemosio-cli-linux-x64-*.tgz -- mosio check ./w"
# mcp install from an npx run must not leave the npx cache path in the agent config
step 16-npx-mcp-install 0 "mkdir -p ~/.claude && echo '{}' > ~/.claude.json && npx --yes --package $P/usemosio-cli-[0-9]*.tgz --package $P/usemosio-cli-linux-x64-*.tgz -- mosio mcp install --client claude --scope user && cat ~/.claude.json"
step 17-mcp-path-stable 0 'grep -q _npx ~/.claude.json && { echo "npx cache path leaked into the config"; exit 1; }; node -e "const c=JSON.parse(require(\"fs\").readFileSync(process.env.HOME+\"/.claude.json\",\"utf8\")); const s=c.mcpServers.mosio; console.log(s.command, s.args.join(\" \")); require(\"fs\").accessSync(s.command)"'
step 18-stable-mcp-serve 0 'MOSIO_NO_FETCH=1 ~/.local/share/mosio/npm/*/bin/mosio --version'
step 19-uninstall 0 'npm rm -g @usemosio/cli @usemosio/cli-linux-x64 && ! command -v mosio'
{
  echo "--- sizes ---"; ls -l "$SRC"/*.tgz
  echo "--- installed (before first run) ---"
  du -sh /home/npmuser/.local/share/mosio/home /home/npmuser/.local/share/mosio/npm /home/npmuser/.npm-cache 2>/dev/null
} | tee "$EV/99-sizes.txt"
echo; cat "$EV/summary.txt" | awk '{print $1}' | sort | uniq -c
exit $FAIL
