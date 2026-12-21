#!/usr/bin/env node
// Builds crates/mosio/src/adapters/mosio.min.js (served built in at /_lib/mosio/mosio.min.js) from mosio.js.
//   node scripts/build-mosio-lib.mjs          (needs esbuild: npm ci, or `npx esbuild@0.27.0` on PATH as esbuild)
// The banner carries the sha256 of the source; `cargo test -p mosio mosio_lib` fails when the two drift apart.
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import { createRequire } from 'node:module'

const src = new URL('../crates/mosio/src/adapters/mosio.js', import.meta.url)
const out = new URL('../crates/mosio/src/adapters/mosio.min.js', import.meta.url)
const code = fs.readFileSync(src, 'utf8')
const sha = createHash('sha256').update(code).digest('hex')
const version = /const VERSION = "([^"]+)"/.exec(code)[1]

let min
try {
  const esbuild = createRequire(import.meta.url)('esbuild')
  min = esbuild.transformSync(code, { minify: true, target: 'es2020', legalComments: 'none' }).code
} catch {
  min = execFileSync('esbuild', ['--minify', '--target=es2020', '--legal-comments=none', '--loader=js'], { input: code, encoding: 'utf8' })
}
fs.writeFileSync(out, `/*! mosio ${version} (scene primitives on GSAP) | src sha256 ${sha} | built by scripts/build-mosio-lib.mjs from mosio.js */\n${min}`)
console.log(`mosio.min.js: ${min.length} bytes from ${code.length} (src sha256 ${sha.slice(0, 12)})`)
