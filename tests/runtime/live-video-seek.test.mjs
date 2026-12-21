// Browser test for the Core runtime's video seek (crates/mosio/src/runtime.js), run in a sandbox:
//   MOSIO_CHROME=<chrome-headless-shell> node --test tests/runtime/live-video-seek.test.mjs
// Needs ffmpeg (VP9 WebM fixture, generated here) and playwright-core. Skips when either is missing.
// Pins two things: the exact path is unchanged (awaited seek, exact position, deterministic bytes) and the live path
// never waits for `seeked`. LIVE_SEEK_MEASURE=1 also prints per-frame seek latency, live vs exact (1080p VP9).
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const RUNTIME = fs.readFileSync(new URL('../../crates/mosio/src/runtime.js', import.meta.url), 'utf8')
const FPS = 30
const MEASURE = process.env.LIVE_SEEK_MEASURE === '1'
const SIZE = MEASURE ? '1920x1080' : '640x360'
const SECONDS = MEASURE ? 6 : 3

let pw = null
try { pw = require('playwright-core') } catch { try { pw = require('playwright') } catch { /* skipped below */ } }
const ff = spawnSync('ffmpeg', ['-version'])
const skip = !pw || ff.status !== 0 ? 'needs playwright-core and ffmpeg' : false

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'live-seek-'))
const vid = path.join(dir, 'v.webm')
if (!skip) {
  const r = spawnSync('ffmpeg', ['-y', '-v', 'error', '-f', 'lavfi', '-i', `testsrc2=size=${SIZE}:rate=${FPS}:duration=${SECONDS}`,
    '-c:v', 'libvpx-vp9', '-b:v', '4M', '-g', String(FPS * 2), '-pix_fmt', 'yuv420p', '-deadline', 'realtime', '-cpu-used', '8', vid])
  assert.equal(r.status, 0, String(r.stderr))
}
const HTML = '<!doctype html><meta charset=utf-8><body style="margin:0"><video id=v src="/v.webm" muted playsinline style="width:640px"></video>'

async function open() {
  const browser = await pw.chromium.launch({ headless: true, executablePath: process.env.MOSIO_CHROME || undefined, args: ['--no-sandbox', '--autoplay-policy=no-user-gesture-required'] })
  const page = await browser.newPage({ viewport: { width: 640, height: 360 } })
  await page.route('**/*', (route) => {
    const u = new URL(route.request().url())
    if (u.pathname === '/v.webm') {
      // byte ranges are required: without a 206 the element reports nothing seekable
      const buf = fs.readFileSync(vid)
      const m = /bytes=(\d+)-(\d*)/.exec(route.request().headers().range || '')
      if (!m) return route.fulfill({ body: buf, contentType: 'video/webm', headers: { 'accept-ranges': 'bytes' } })
      const from = Number(m[1]), to = m[2] ? Math.min(Number(m[2]), buf.length - 1) : buf.length - 1
      return route.fulfill({ status: 206, body: buf.subarray(from, to + 1), contentType: 'video/webm', headers: { 'accept-ranges': 'bytes', 'content-range': `bytes ${from}-${to}/${buf.length}` } })
    }
    return route.fulfill({ body: HTML, contentType: 'text/html' })
  })
  await page.addInitScript(`window.__MOSIO_CFG = ${JSON.stringify({ fps: FPS, seed: 1, timeoutMs: 20000 })};\n${RUNTIME}`)
  await page.goto('http://mosio.test/')
  const ready = await page.evaluate(() => window.__mosio._ready())
  assert.equal(ready.ok, true, JSON.stringify(ready))
  return { browser, page }
}

// page.waitForFunction polls with the page's timers/rAF, both virtual under the runtime: poll from Node instead
async function until(page, expr, ms = 8000) {
  for (const t0 = Date.now(); Date.now() - t0 < ms; await new Promise((r) => setTimeout(r, 20))) if (await page.evaluate(expr)) return
  throw new Error('timed out waiting for ' + expr)
}
const stat = (xs) => { const s = [...xs].sort((a, b) => a - b); return { p50: s[Math.floor(s.length / 2)], p95: s[Math.floor(s.length * 0.95)], max: s[s.length - 1] } }

test('exact path is unchanged: awaited, exact position, same result for boolean, options and no argument', { skip }, async () => {
  const { browser, page } = await open()
  try {
    const probe = (call) => page.evaluate(async (c) => {
      const v = document.getElementById('v')
      const r = await eval(c)
      return { ok: r.ok, t: v.currentTime, rs: v.readyState, seeking: v.seeking }
    }, call)
    const target = (f) => Math.min(f / FPS + 0.5 / FPS, 2.9)
    for (const f of [30, 7, 61]) {
      for (const call of [`window.__mosio._seek(${f})`, `window.__mosio._seek(${f}, false)`, `window.__mosio._seek(${f}, {})`, `window.__mosio._seek(${f}, { live: false })`]) {
        const r = await probe(call)
        assert.equal(r.ok, true)
        assert.ok(Math.abs(r.t - target(f)) < 1e-6, `${call}: currentTime ${r.t}`)
        assert.ok(r.rs >= 2 && !r.seeking, `${call}: not settled`)
      }
    }
    // replay (boolean and options form) leaves the video alone, even with live set
    for (const call of ['window.__mosio._seek(80, true)', 'window.__mosio._seek(80, { replay: true })', 'window.__mosio._seek(80, { replay: true, live: true })']) {
      const r = await probe(call)
      assert.ok(Math.abs(r.t - target(61)) < 1e-6, `${call}: moved the video to ${r.t}`)
    }
    // determinism: the same frame twice produces the same pixels
    const shot = async (f) => { await page.evaluate((f) => window.__mosio._seek(f), f); return (await page.screenshot()).toString('base64') }
    assert.equal(await shot(45), await shot(45))
  } finally { await browser.close() }
})

test('live path never waits for seeked, skips in-flight and near targets, then converges', { skip: skip || MEASURE && 'behaviour tests run on the small fixture' }, async () => {
  const { browser, page } = await open()
  try {
    const out = await page.evaluate(async () => {
      const v = document.getElementById('v')
      await window.__mosio._seek(0)
      let seekedSeen = 0
      v.addEventListener('seeked', () => { seekedSeen++ })
      const a = await window.__mosio._seek(60, { live: true })
      const afterFirst = { seeking: v.seeking, seekedSeen }       // returned with the seek still pending
      const tFirst = v.currentTime
      await window.__mosio._seek(61, { live: true })              // a seek is in flight: left alone
      const unchanged = Math.abs(v.currentTime - tFirst) < 1 / 30  // not re-targeted to frame 61 (a finished seek may land on the frame pts)
      while (v.seeking) await new Promise((r) => setTimeout(r, 5))  // a short clip may finish before a listener attaches
      const near = v.currentTime
      await window.__mosio._seek(61, { live: true })              // within 1.5 frames of 60: no new seek
      const stillNear = v.currentTime === near && !v.seeking
      await window.__mosio._seek(75, { live: true })              // drifted: seek again
      return { a: a.ok, afterFirst, unchanged, stillNear, moved: Math.abs(v.currentTime - near) > 0.2 || v.seeking }
    })
    assert.equal(out.a, true)
    assert.equal(out.afterFirst.seekedSeen, 0)
    assert.equal(out.afterFirst.seeking, true)
    assert.ok(out.unchanged && out.stillNear && out.moved, JSON.stringify(out))
  } finally { await browser.close() }
})

test('play and correct: consecutive live frames play natively, a jump seeks, non-live pauses and is exact', { skip: skip || MEASURE && 'behaviour tests run on the small fixture' }, async () => {
  const { browser, page } = await open()
  try {
    const st = () => page.evaluate(() => { const v = document.getElementById('v'); return { paused: v.paused, seeking: v.seeking, t: v.currentTime, ended: v.ended } })
    const live = (f) => page.evaluate((f) => window.__mosio._seek(f, { live: true }), f)
    const settle = () => until(page, "!document.getElementById('v').seeking")
    const target = (f) => f / FPS + 0.5 / FPS

    await live(10)                                   // first live frame: not consecutive -> hold and seek
    assert.equal((await st()).paused, true)
    await settle()
    await live(11)                                   // consecutive -> plays
    assert.equal((await st()).paused, false, 'consecutive frame did not start playback')
    const t0 = (await st()).t
    await page.waitForTimeout(250)                   // native playback advances on the real clock (virtual timers do not stop it)
    const adv = (await st()).t - t0
    assert.ok(adv > 0.1, `video did not advance while playing: ${adv}`)
    await live(13)                                   // last+2 is still consecutive; drift < 0.25 s: left alone, still playing
    assert.equal((await st()).paused, false)

    await live(2)                                    // backwards: pause and seek
    assert.equal((await st()).paused, true)
    await settle()
    assert.ok(Math.abs((await st()).t - target(2)) < 0.05)
    await live(3); assert.equal((await st()).paused, false)
    await live(60)                                   // forward jump: pause and seek
    assert.equal((await st()).paused, true)
    await settle()
    assert.ok(Math.abs((await st()).t - target(60)) < 0.05)

    await live(61); assert.equal((await st()).paused, false)
    const r = await page.evaluate(() => window.__mosio._seek(30))          // non-live: paused and exact
    assert.equal(r.ok, true)
    const s2 = await st()
    assert.equal(s2.paused, true)
    assert.ok(Math.abs(s2.t - target(30)) < 1e-6, `non-live seek not exact: ${s2.t}`)
    await live(31); assert.equal((await st()).paused, true, 'first live frame after a non-live one must seek, not play')
    await settle()
    await live(32); assert.equal((await st()).paused, false)
    await page.evaluate(() => window.__mosio._seek(40, true))              // replay also pauses
    assert.equal((await st()).paused, true)
    await page.waitForTimeout(150)
    assert.equal((await st()).paused, true)
  } finally { await browser.close() }
})

test('a video shorter than the scene stays clamped on its last frame', { skip: skip || MEASURE && 'behaviour tests run on the small fixture' }, async () => {
  const { browser, page } = await open()
  try {
    const live = (f) => page.evaluate((f) => window.__mosio._seek(f, { live: true }), f)
    await live(80); await until(page, "!document.getElementById('v').seeking")
    for (const f of [81, 82, 83]) assert.equal((await live(f)).ok, true)
    await until(page, "document.getElementById('v').ended || document.getElementById('v').currentTime > 2.9")
    for (const f of [84, 95, 120]) assert.equal((await live(f)).ok, true)  // past the end, scene keeps going
    const v = await page.evaluate(() => { const v = document.getElementById('v'); return { t: v.currentTime, d: v.duration, err: !!v.error } })
    assert.ok(!v.err && v.t <= v.d + 1e-6 && v.t > v.d - 0.2, JSON.stringify(v))
  } finally { await browser.close() }
})

test('measure: per-frame seek time while playing, live vs exact', { skip: skip || !MEASURE }, async () => {
  const { browser, page } = await open()
  try {
    // timed from Node: the page's performance.now() and Date are virtual clocks under the Core runtime
    const run = async (opts) => {
      const lat = []
      const drifts = []
      let late = 0
      await page.evaluate(() => window.__mosio._seek(0))
      const t0 = performance.now()
      for (let f = 1; f <= SECONDS * FPS - 2; f++) {
        const s = performance.now()
        const drift = await page.evaluate(async ([f, o, fps]) => {
          await window.__mosio._seek(f, o)
          const v = document.getElementById('v')
          return Math.abs(v.currentTime - (f / fps + 0.5 / fps))
        }, [f, opts, FPS])
        const now = performance.now()
        lat.push(now - s)
        drifts.push(drift * 1000)
        if (now - t0 > (f + 1) * 1000 / FPS) late++ // the frame missed its slot at fps
        const wait = t0 + f * 1000 / FPS - now
        if (wait > 0) await new Promise((r) => setTimeout(r, wait))
      }
      return { lat, late, drifts }
    }
    const exact = await run(undefined)
    const live = await run({ live: true })
    const row = (n, r) => ({ mode: n, frames: r.lat.length, late_frames: r.late, ...Object.fromEntries(Object.entries(stat(r.lat)).map(([k, v]) => [k + '_ms', +v.toFixed(1)])), visual_drift_ms: Object.fromEntries(Object.entries(stat(r.drifts)).map(([k, v]) => [k, +v.toFixed(1)])) })
    console.log('LIVE_SEEK_MEASURE ' + JSON.stringify({ size: SIZE, fps: FPS, codec: 'vp9', results: [row('exact', exact), row('live', live)] }))
  } finally { await browser.close() }
})
