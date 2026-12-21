#!/usr/bin/env bash
# Print the GitHub release notes of one version: its `## [VERSION] - date` section of CHANGELOG.md plus an install footer.
#   scripts/release-notes.sh 0.1.0-next.16 [CHANGELOG.md]
set -euo pipefail
V=${1:?usage: release-notes.sh VERSION [CHANGELOG.md]}
V=${V#v}
LOG=${2:-$(dirname "$0")/../CHANGELOG.md}

body=$(awk -v v="$V" '
  /^## \[/ { if (on) exit; on = (index($0, "## [" v "]") == 1); next }
  on { print }
' "$LOG" | sed -e :a -e '/^[[:space:]]*$/{$d;N;ba' -e '}' | sed '/./,$!d')
[ -n "$body" ] || body="See [CHANGELOG.md](https://github.com/usemosio/mosio/blob/main/CHANGELOG.md)."

printf '%s\n\n' "$body"
cat <<FOOT
---

Install

\`\`\`sh
npm i -g @usemosio/cli                                                              # Node 22.12+
curl -fsSL https://raw.githubusercontent.com/usemosio/mosio/main/install.sh | sh    # Linux x86-64, macOS (no Node)
irm https://raw.githubusercontent.com/usemosio/mosio/main/install.ps1 | iex         # Windows (PowerShell)
\`\`\`

Pin this version with \`MOSIO_VERSION=v$V\`. The assets are the platform archives the installers download (\`mosio-linux-x64.tar.gz\`,
\`mosio-darwin-arm64.tar.gz\`, \`mosio-darwin-x64.tar.gz\`, \`mosio-win32-x64.zip\`), checked against \`SHA256SUMS\`. They carry the same files as
the \`@usemosio/cli-<platform>\` npm packages. The first run of \`mosio setup\` downloads Chromium and FFmpeg (about 200 MB, SHA-256 checked).
FOOT
