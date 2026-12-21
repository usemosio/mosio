#!/usr/bin/env node
// Build the `mosio-engine-blender` E2B template: `mosio-engine-ci` plus the optional 3D toolchain (pinned Blender,
// three.js, Mesa llvmpipe/lavapipe + EGL for headless EEVEE, Xvfb). bubblewrap is already in mosio-engine-ci.
// Inputs come from a checkout that has the 3D lock entries (`blender`, `libraries.three`) and scripts/bootstrap-3d.sh.
//
//   E2B_API_KEY=… node scripts/e2b/template/build-blender.mjs [--src <checkout>] [--name mosio-engine-blender]
//                                                             [--from mosio-engine-ci] [--cpu 8] [--memory-mb 8192]
import { createRequire } from 'node:module'
import fs from 'node:fs'
import { homedir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const prefix = process.env.E2B_SDK_PREFIX || path.join(homedir(), '.local', 'e2b')
const { Template, defaultBuildLogger } = createRequire(path.join(prefix, 'package.json'))('e2b')

const args = process.argv.slice(2)
const opt = (name, dflt) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : dflt }
const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..')
const src = path.resolve(opt('--src', repo))
const name = opt('--name', 'mosio-engine-blender')
const from = opt('--from', 'mosio-engine-ci')
const cpuCount = Number(opt('--cpu', 8)), memoryMB = Number(opt('--memory-mb', 8192))
if (!process.env.E2B_API_KEY) { console.error('E2B_API_KEY is not set'); process.exit(2) }
const lock = JSON.parse(fs.readFileSync(path.join(src, 'toolchain.lock.json'), 'utf8'))
if (!lock.blender || !lock.libraries?.three || !fs.existsSync(path.join(src, 'scripts/bootstrap-3d.sh'))) {
  console.error(`${src} has no 3D toolchain (toolchain.lock.json blender + libraries.three, scripts/bootstrap-3d.sh)`); process.exit(2)
}

const S = '/opt/mosio-3d-src'
const t = Template({ fileContextPath: src })
  .fromTemplate(from)
  .setUser('root')
  .copy('toolchain.lock.json', `${S}/`)
  .copy('scripts/bootstrap.sh', `${S}/scripts/`, { mode: 0o755 })
  .copy('scripts/bootstrap-3d.sh', `${S}/scripts/`, { mode: 0o755 })
  // libraries (three, GSAP) with the 3D lock's bootstrap; apt, Rust and the browser are already in the base template
  // bootstrap.sh downloads libraries into $MOSIO_HOME/downloads but only creates it on the browser path
  .runCmd(`bash -lc 'mkdir -p /opt/mosio/downloads && SKIP_APT=1 SKIP_RUST=1 ${S}/scripts/bootstrap.sh && ${S}/scripts/bootstrap-3d.sh && ` +
          `rm -rf /opt/mosio/downloads && chmod -R a+rX /opt/mosio && apt-get clean && rm -rf /var/lib/apt/lists/* && ` +
          `echo "blender: $(/opt/mosio/blender/${lock.blender.binary_relpath} --version | head -1)" >> /etc/mosio-ci/versions.txt && ` +
          `echo "three: ${lock.libraries.three.version}" >> /etc/mosio-ci/versions.txt && cat /etc/mosio-ci/versions.txt'`)
  .setWorkdir('/work')

const t0 = Date.now()
const info = await Template.build(t, name, {
  cpuCount, memoryMB,
  onBuildLogs: defaultBuildLogger({ minLevel: process.env.E2B_BUILD_LOG_LEVEL || 'info' }),
})
console.log(JSON.stringify({ ...info, from, cpuCount, memoryMB, src_lock_blender: lock.blender.version,
  three: lock.libraries.three.version, build_seconds: Math.round((Date.now() - t0) / 1000) }))
