#!/usr/bin/env node
// Build (or rebuild) the `mosio-engine-ci` E2B template with the E2B Template SDK (v2 build system).
// The build runs on E2B; this host only uploads the manifests, crates and scripts it needs.
// Layers: toolchain (provision.sh) -> npm cache + Playwright browsers (warm-node.sh) -> cargo deps (warm.sh).
//
//   E2B_API_KEY=… node scripts/e2b/template/build.mjs [--name mosio-engine-ci] [--cpu 8] [--memory-mb 8192]
//                                                     [--disk-mb 10240] [--no-cache] [--no-warm]
//
// SDK lookup: E2B_SDK_PREFIX (default ~/.local/e2b), i.e. `npm i --prefix ~/.local/e2b e2b`.
import fs from 'node:fs'
import { createRequire } from 'node:module'
import { homedir } from 'node:os'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const prefix = process.env.E2B_SDK_PREFIX || path.join(homedir(), '.local', 'e2b')
const { Template, defaultBuildLogger } = createRequire(path.join(prefix, 'package.json'))('e2b')

const args = process.argv.slice(2)
const opt = (name, dflt) => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : dflt }
const name = opt('--name', 'mosio-engine-ci')
const cpuCount = Number(opt('--cpu', 8))
const memoryMB = Number(opt('--memory-mb', 8192))
const minFreeDiskMb = Number(opt('--disk-mb', 10240))
const warm = !args.includes('--no-warm')
if (!process.env.E2B_API_KEY) { console.error('E2B_API_KEY is not set'); process.exit(2) }

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..')
const S = '/opt/mosio-src'
let t = Template({ fileContextPath: repo })
  .fromImage('debian:trixie-slim')            // toolchain.lock.json: os.base_image
  .setUser('root')
  .setEnvs({ DEBIAN_FRONTEND: 'noninteractive', MOSIO_HOME: '/opt/mosio',
             CARGO_HOME: '/usr/local/cargo', RUSTUP_HOME: '/usr/local/rustup',
             npm_config_cache: '/opt/npm-cache', PLAYWRIGHT_BROWSERS_PATH: '/opt/ms-playwright' })
  // layer 1: toolchain (cached until one of these files changes)
  .copy('toolchain.lock.json', `${S}/`)
  .copy('rust-toolchain.toml', `${S}/`)
  .copy('scripts/bootstrap.sh', `${S}/scripts/`, { mode: 0o755 })
  .copy('scripts/e2b/template/provision.sh', `${S}/scripts/e2b/template/`, { mode: 0o755 })
  .runCmd(`bash ${S}/scripts/e2b/template/provision.sh ${S}`)
if (warm) {
  // layer 2: npm cache + Playwright browsers for the root lock (cached until a package.json or the lock changes).
  // Only manifests are copied: `npm ci` needs every workspace's package.json, not its sources.
  const N = '/opt/mosio-warm-node'
  const rootPkg = JSON.parse(fs.readFileSync(path.join(repo, 'package.json'), 'utf8'))
  const manifests = ['package.json', 'package-lock.json']
  for (const w of rootPkg.workspaces || []) {
    const base = w.replace(/\/\*$/, '')
    for (const d of fs.readdirSync(path.join(repo, base)).sort()) {
      if (fs.existsSync(path.join(repo, base, d, 'package.json'))) manifests.push(`${base}/${d}/package.json`)
    }
  }
  for (const f of manifests) t = t.copy(f, `${N}/${path.posix.dirname(f)}/`)
  t = t
    .copy('scripts/e2b/template/warm-node.sh', '/usr/local/lib/mosio-ci/', { mode: 0o755 })
    .runCmd(`bash /usr/local/lib/mosio-ci/warm-node.sh ${N}`)
  // layer 3: cargo registry + dependency artifacts, release + debug/test + clippy (cached until Cargo.lock or the crate sources change)
  const W = '/opt/mosio-warm'
  t = t
    .copy('Cargo.toml', `${W}/`).copy('Cargo.lock', `${W}/`).copy('rust-toolchain.toml', `${W}/`)
    .copy('crates', `${W}/crates/`).copy('schemas', `${W}/schemas/`)
    .copy('scripts/e2b/template/warm.sh', '/usr/local/lib/mosio-ci/', { mode: 0o755 })
    .runCmd(`bash /usr/local/lib/mosio-ci/warm.sh ${W}`)
}
t = t.setWorkdir('/work')
if (args.includes('--no-cache')) t = t.skipCache()

const t0 = Date.now()
const info = await Template.build(t, name, {
  cpuCount, memoryMB, minFreeDiskMb,
  onBuildLogs: defaultBuildLogger({ minLevel: process.env.E2B_BUILD_LOG_LEVEL || 'info' }),
})
console.log(JSON.stringify({ ...info, cpuCount, memoryMB, minFreeDiskMb, warm, build_seconds: Math.round((Date.now() - t0) / 1000) }))
