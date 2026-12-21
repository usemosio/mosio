// Browser test for the Core runtime's script and stylesheet load failures (crates/mosio/src/runtime.js):
//   MOSIO_CHROME=<chrome-headless-shell> node --test tests/runtime/script-load-errors.test.mjs
// Needs playwright-core. Skips when it is missing.
// A scene whose library does not load (prj_34113020f0ae45c4: /_lib/gsap and /_lib/three answered 404 in the Studio
// preview) runs no timeline, throws nothing, and showed every headline on top of each other while every check
// passed. `_ready` and every `_seek` must fail with a typed code that names the URL and why it failed.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const RUNTIME = fs.readFileSync(new URL('../../crates/mosio/src/runtime.js', import.meta.url), 'utf8')
let pw = null
try { pw = require('playwright-core') } catch { try { pw = require('playwright') } catch { /* skipped below */ } }
const skip = pw ? false : 'needs playwright-core'

const JS = 'text/javascript'
const page = (body, head = '') => `<!doctype html><html><head><meta charset=utf-8>${head}</head><body><h1 id=a>One prompt.</h1><h1 id=b>Mosio</h1>${body}</body></html>`

/** Open `files['/']` with the runtime injected as the Core does; `files` maps a path to [status, type, body]. */
async function ready(files, headers = {}) {
  const browser = await pw.chromium.launch({ headless: true, executablePath: process.env.MOSIO_CHROME || undefined, args: ['--no-sandbox'] })
  try {
    const p = await browser.newPage()
    await p.route('**/*', (route) => {
      const u = new URL(route.request().url())
      const f = u.host === 'mosio.test' ? files[u.pathname] : files[u.href]
      if (!f) return route.fulfill({ status: 404, contentType: 'text/plain', body: 'not found' })
      return route.fulfill({ status: f[0], contentType: f[1], body: f[2], headers: u.pathname === '/' ? headers : {} })
    })
    await p.addInitScript(`window.__MOSIO_CFG = ${JSON.stringify({ fps: 30, seed: 1, timeoutMs: 10000 })};\n${RUNTIME}`)
    await p.goto('http://mosio.test/')
    const r = await p.evaluate(() => window.__mosio._ready())
    const s = await p.evaluate(() => window.__mosio._seek(5))
    return { ready: r, seek: s }
  } finally {
    await browser.close()
  }
}

test('a classic library script that answers 404 fails ready and every seek, naming the URL', { skip }, async () => {
  const { ready: r, seek } = await ready({
    '/': [200, 'text/html', page('<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>gsap.set("#b", { opacity: 0 })</script>')],
  })
  assert.equal(r.ok, false)
  assert.equal(r.code, 'E_SCRIPT_LOAD', JSON.stringify(r))
  assert.match(r.detail, /^\/_lib\/gsap@3\.15\.1\/gsap\.min\.js \(HTTP 404\): the scene's script did not run/)
  assert.equal(seek.ok, false)
  assert.equal(seek.code, 'E_SCRIPT_LOAD', 'a frame drawn without the scene code is never accepted')
})

test('a module whose import fails names the import that failed, not the file that loaded', { skip }, async () => {
  const { ready: r } = await ready({
    '/': [200, 'text/html', page('<script type="module">import * as THREE from "/_lib/three@0.187.0/build/three.module.js"; window.ok = THREE</script>')],
    '/_lib/three@0.187.0/build/three.module.js': [200, JS, 'export * from "./three.core.js";'],
  })
  assert.equal(r.code, 'E_SCRIPT_LOAD', JSON.stringify(r))
  assert.match(r.detail, /^\/_lib\/three@0\.187\.0\/build\/three\.core\.js \(HTTP 404\)/)
  assert.doesNotMatch(r.detail, /three\.module\.js/)
})

test('a module script served with a type the browser refuses names the type', { skip }, async () => {
  const { ready: r } = await ready({
    '/': [200, 'text/html', page('<script type="module" src="/scene.js"></script>')],
    '/scene.js': [200, 'text/html', '<!doctype html><p>an SPA fallback page</p>'],
  })
  assert.equal(r.code, 'E_SCRIPT_LOAD', JSON.stringify(r))
  assert.match(r.detail, /^\/scene\.js \(served as text\/html\)/)
})

test('a script the content security policy blocks says so', { skip }, async () => {
  const { ready: r } = await ready(
    { '/': [200, 'text/html', page('<script src="http://cdn.test/gsap.min.js"></script>')], 'http://cdn.test/gsap.min.js': [200, JS, 'window.gsap = {}'] },
    { 'content-security-policy': "script-src 'self' 'unsafe-inline' 'unsafe-eval'" },
  )
  assert.equal(r.code, 'E_SCRIPT_LOAD', JSON.stringify(r))
  assert.match(r.detail, /^http:\/\/cdn\.test\/gsap\.min\.js \(blocked by the content security policy\)/)
})

test('a stylesheet that answers 404 fails with its own code', { skip }, async () => {
  const { ready: r } = await ready({ '/': [200, 'text/html', page('', '<link rel="stylesheet" href="/styles/scene.css">')] })
  assert.equal(r.code, 'E_STYLESHEET_LOAD', JSON.stringify(r))
  assert.match(r.detail, /^\/styles\/scene\.css \(HTTP 404\): the scene's styles are missing/)
})

test('a scene whose scripts and styles all load is not flagged', { skip }, async () => {
  const { ready: r, seek } = await ready({
    '/': [200, 'text/html', page('<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script type="module">import { REVISION } from "/_lib/three@0.187.0/build/three.module.js"; window.rev = REVISION</script>', '<link rel="stylesheet" href="/s.css">')],
    '/_lib/gsap@3.15.1/gsap.min.js': [200, JS, 'window.gsap = {}'],
    '/_lib/three@0.187.0/build/three.module.js': [200, JS, 'export * from "./three.core.js";'],
    '/_lib/three@0.187.0/build/three.core.js': [200, JS, 'export const REVISION = "187";'],
    '/s.css': [200, 'text/css', 'h1 { color: green }'],
  })
  assert.equal(r.ok, true, JSON.stringify(r))
  assert.equal(seek.ok, true, JSON.stringify(seek))
})
