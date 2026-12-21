#!/usr/bin/env bash
# Pre-warm the npm cache (for the root package-lock.json) and the Playwright browsers, so `npm ci` and
# `npx playwright test` do not download from scratch. Nothing is left in the work dir: only the caches stay.
#
#   warm-node.sh <src>   # <src> holds package.json, package-lock.json and every workspace's package.json
#
# Caches (also exported by /etc/profile.d/mosio-ci.sh and /usr/local/etc/npmrc, writable by every user):
#   /opt/npm-cache      npm cache (npm_config_cache)
#   /opt/ms-playwright  Playwright browsers (PLAYWRIGHT_BROWSERS_PATH), chromium + headless shell for the locked version
set -euo pipefail
SRC="${1:?usage: warm-node.sh <dir with package.json and package-lock.json>}"
NPM_CACHE=/opt/npm-cache PW=/opt/ms-playwright
. /etc/profile.d/mosio-ci.sh
export npm_config_cache=$NPM_CACHE PLAYWRIGHT_BROWSERS_PATH=$PW

mkdir -p "$NPM_CACHE" "$PW"
cd "$SRC"
npm ci --no-audit --no-fund
npx --no-install playwright --version
npx --no-install playwright install chromium
rm -rf "$SRC"

chmod -R a+rwX "$NPM_CACHE" "$PW"
mkdir -p /usr/local/etc && echo "cache=$NPM_CACHE" > /usr/local/etc/npmrc
cat >> /etc/profile.d/mosio-ci.sh <<EOT
export npm_config_cache=$NPM_CACHE PLAYWRIGHT_BROWSERS_PATH=$PW
EOT
du -sh "$NPM_CACHE" "$PW" >&2
