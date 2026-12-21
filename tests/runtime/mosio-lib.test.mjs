// Browser test for the built-in scene primitives (crates/mosio/src/adapters/mosio.js, served as /_lib/mosio/mosio.min.js):
//   MOSIO_CHROME=<chrome-headless-shell> MOSIO_GSAP=<gsap.min.js> node --test tests/runtime/mosio-lib.test.mjs
// Needs playwright-core and GSAP 3.15.1 (MOSIO_GSAP, else $MOSIO_HOME/lib/gsap@3.15.1/gsap.min.js). Skips without them.
// What matters is determinism: every primitive is a pure function of the timeline's time, so a frame seeked to
// directly, or after a jump backwards, equals the same frame reached in order.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const MIN = fs.readFileSync(new URL('../../crates/mosio/src/adapters/mosio.min.js', import.meta.url), 'utf8')
const gsapPath = process.env.MOSIO_GSAP || (process.env.MOSIO_HOME && path.join(process.env.MOSIO_HOME, 'lib/gsap@3.15.1/gsap.min.js'))
const GSAP = gsapPath && fs.existsSync(gsapPath) ? fs.readFileSync(gsapPath, 'utf8') : null
let pw = null
try { pw = require('playwright-core') } catch { try { pw = require('playwright') } catch { /* skipped below */ } }
const skip = !pw ? 'needs playwright-core' : !GSAP ? 'needs GSAP (MOSIO_GSAP or MOSIO_HOME)' : false

const BODY = `<div id="root" data-composition-id="main" style="position:relative;width:1080px;height:1920px;overflow:hidden">
  <div id="far" style="position:absolute;inset:0"></div><div id="world" style="position:absolute;inset:0"></div>
  <div id="cap" style="position:absolute;left:80px;top:300px;width:920px;font:60px sans-serif"></div><b id="num"></b><i id="box"></i></div>`

let browser
test.before(async () => { if (!skip) browser = await pw.chromium.launch({ headless: true, executablePath: process.env.MOSIO_CHROME || undefined, args: ['--no-sandbox'] }) })
test.after(async () => { if (browser) await browser.close() })

/** A 1080×1920 page with GSAP and the built library; `script` runs in it and its value is returned. */
async function run(script) {
  const p = await browser.newPage({ viewport: { width: 1080, height: 1920 } })
  try {
    await p.setContent(`<!doctype html><html lang="id"><head><meta charset=utf-8><style>body{margin:0}</style></head><body>${BODY}</body></html>`)
    await p.addScriptTag({ content: GSAP })
    await p.addScriptTag({ content: MIN })
    return await p.evaluate(script)
  } finally { await p.close() }
}

test('captions: the reading clock, at() and a typo that throws', { skip }, async () => {
  const r = await run(() => {
    const cap = Mosio.captions(['Kenapa sarang lebah *{segi enam?}', ['Yang', 'bisa', 'nutup', 'rapat:']])
    let err = ''
    try { cap.at('segi delapan') } catch (e) { err = e.message }
    return { words: cap.words.map((w) => [w.text, w.t, w.key]), at: cap.at('segi enam?'), loose: cap.at('SEGI ENAM'), after: cap.after('Yang', 0.5), err, end: cap.end, phrases: cap.phrases.map((p) => [p.t0, p.t1]) }
  })
  // 0.2 + 1/2.5 per word; "segi enam?" is two words, long (+0.1) and the key (+0.25 hold)
  assert.deepEqual(r.words.map((w) => w[0]), ['Kenapa', 'sarang', 'lebah', 'segi enam?', 'Yang', 'bisa', 'nutup', 'rapat:'])
  assert.equal(r.at, 1.4)
  assert.equal(r.loose, 1.4, 'case and trailing punctuation are forgiven when the exact text is not found')
  assert.ok(Math.abs(r.after - (r.words[4][1] + 0.5)) < 1e-9)
  assert.ok(r.words.every((w) => Math.abs(w[1] * 30 - Math.round(w[1] * 30)) < 1e-6), 'word times are whole frames')
  assert.equal(r.words[3][2], true)
  assert.match(r.err, /E_CAPTION_WORD/)
  assert.equal(r.phrases[0][1], r.phrases[1][0], 'a phrase lasts until the next one starts')
})

test('every primitive is a pure function of time: random seeks equal the frames played in order', { skip }, async () => {
  const r = await run(() => {
    const tl = gsap.timeline({ paused: true })
    const cap = Mosio.captions(['Kenapa sarang lebah *{segi enam?}', 'Dinding segi enam *{paling sedikit.}'])
    cap.render(tl, '#cap', { onKey: (span) => span.classList.add('boxed') })
    const cam = Mosio.camera(tl, { layers: { '#far': 0.5, '#world': 1 } })
    cam.drift(0).pushIn(cap.at('segi enam?'), { x: 700, y: 900, zoom: 1.6, arrive: true }).pan(cap.at('Dinding'), { x: 1700, y: 820, zoom: 1 }).shake(4, { amp: 6 })
    const c = Mosio.counter(tl, '#num', { to: 4.56, decimals: 2 }, cap.at('Dinding'))
    Mosio.spring(tl, '#box', { x: 200, bounce: 0.4 }, 1)
    const snap = () => [document.querySelector('#far').style.transform, document.querySelector('#world').style.transform,
      document.querySelector('#num').textContent, getComputedStyle(document.querySelector('#box')).transform.replace('none', 'matrix(1, 0, 0, 1, 0, 0)'),
      [...document.querySelectorAll('#cap > div')].map((l) => l.style.visibility + (l.lastChild ? getComputedStyle(l.lastChild).opacity : '')).join(',')].join(' | ')
    const T = Array.from({ length: Math.ceil(tl.duration() * 30) + 1 }, (_, i) => i / 30)
    const inOrder = T.map((t) => (tl.totalTime(t || 1e-6), snap()))
    const order = T.map((_, i) => (i * 7919) % T.length) // a fixed scramble, every frame once
    const scrambled = []
    for (const i of order) { tl.totalTime(T[i] || 1e-6); scrambled[i] = snap() }
    tl.totalTime(c.end + 0.01)
    const last = document.querySelector('#num').textContent
    function r0() { return inOrder.findIndex((s, i) => s !== scrambled[i]) }
    return { a0: inOrder[r0()], b0: scrambled[r0()], same: inOrder.every((s, i) => s === scrambled[i]), firstDiff: inOrder.findIndex((s, i) => s !== scrambled[i]), last, boxed: document.querySelectorAll('.boxed').length, dur: tl.duration(), mid: cam.view(cap.at('segi enam?')) }
  })
  assert.equal(r.same, true, `frame ${r.firstDiff} differs when seeked out of order:\n${r.a0}\n${r.b0}`)
  assert.equal(r.last, '4,56', 'the last counter frame is the exact value, in the page locale')
  assert.ok(r.boxed >= 1)
  assert.ok(r.dur >= 4.35, `the timeline reaches the end of the last move (${r.dur})`)
  assert.deepEqual([r.mid.x, r.mid.y, r.mid.zoom], [700, 900, 1.6], 'arrive: the push-in lands on its word')
})

test('camera handoff: a path shared by two scenes ends in one where it starts in the next', { skip }, async () => {
  const r = await run(() => {
    const path = (cam) => cam.pushIn(0.5, { x: 600, y: 800, zoom: 1.5, duration: 1 }).pan(3.5, { x: 1600, y: 900, duration: 1.2 }).drift(4.7)
    const a = gsap.timeline({ paused: true }), b = gsap.timeline({ paused: true })
    const ca = path(Mosio.camera(a, { layers: '#world' })), cb = path(Mosio.camera(b, { sceneStart: 4 }))
    return { endA: ca.view(4), startB: cb.view(0), mid: cb.view(0.1), end: cb.end() }
  })
  assert.deepEqual(r.endA, r.startB)
  assert.ok(r.mid.x > r.startB.x, 'the pan keeps going in the next scene')
  assert.equal(r.end.x, 1600)
})

test('camera anchor: the focus sits on the anchor, parallax counts from where the camera starts', { skip }, async () => {
  const r = await run(() => {
    const tl = gsap.timeline({ paused: true })
    const cam = Mosio.camera(tl, { layers: { '#far': 0.5, '#world': 1 }, width: 1920, height: 1080, anchor: [1230, 540], start: { x: 540, y: 960 } })
    cam.to(0, { x: 700, y: 900, zoom: 1.4, duration: 1 })
    tl.totalTime(0.5)
    const mid = cam.view()
    tl.totalTime(1)
    return { focus: cam.toScreen(700, 900), far0: cam.toScreen(540, 960, 0, 0.5), mid, world: document.querySelector('#world').style.transform }
  })
  assert.deepEqual(r.focus, [1230, 540], 'the focus point lands on the anchor')
  assert.deepEqual(r.far0, [1230, 540], 'at the start every layer lines up')
  assert.ok(r.mid.x > 540 && r.mid.x < 700)
  assert.equal(r.world, 'translate(250px, -720px) scale(1.4)')
})

test('spring settles on 1, safe zones follow the guide, eases are registered', { skip }, async () => {
  const r = await run(() => {
    const s = Mosio.spring.ease({ bounce: 0.5 }), crit = Mosio.spring.ease({ stiffness: 200, damping: 2 * Math.sqrt(200) })
    let peak = 0
    for (let i = 0; i <= 100; i++) peak = Math.max(peak, s.ease(i / 100))
    const v = Mosio.safe(), tk = Mosio.safe({ platform: 'tiktok' }), w = Mosio.safe({ width: 1920, height: 1080 })
    return { end: s.ease(1), start: s.ease(0), peak, critPeak: Math.max(...Array.from({ length: 101 }, (_, i) => crit.ease(i / 100))), dur: s.duration,
      v: [v.aspect, v.top, v.right, v.bottom, v.left, v.width, v.height], tk: tk.right, w: [w.aspect, w.top, w.left, w.width],
      land: gsap.parseEase('mosio.land')(0.5) === gsap.parseEase('power3.out')(0.5), spring: typeof gsap.parseEase('mosio.spring'), names: Object.keys(Mosio.ease) }
  })
  assert.equal(r.end, 1)
  assert.equal(r.start, 0)
  assert.ok(r.peak > 1.05, 'bounce 0.5 overshoots')
  assert.ok(r.critPeak <= 1.0001, 'a critically damped spring does not')
  assert.ok(r.dur > 0.2 && r.dur < 3)
  assert.deepEqual(r.v, ['9:16', 250, 80, 420, 80, 920, 1250])
  assert.equal(r.tk, 140)
  assert.deepEqual(r.w, ['16:9', 80, 120, 1680])
  assert.equal(r.land, true)
  assert.equal(r.spring, 'function')
  assert.ok(r.names.includes('camera') && r.names.includes('land'))
})

test('kinetic captions lay a phrase out once and bring each word in on its time', { skip }, async () => {
  const r = await run(() => {
    const tl = gsap.timeline({ paused: true })
    const cap = Mosio.captions(['Satu dua *tiga', 'empat lima'])
    const lines = cap.render(tl, '#cap', { mode: 'kinetic' })
    const op = (t) => (tl.totalTime(t), [...lines[0].querySelectorAll('.mosio-cap-word')].map((s) => +getComputedStyle(s).opacity))
    return { lines: lines.length, before: op(cap.at('dua') - 0.01), after: op(cap.at('tiga') + 0.5), key: lines[0].querySelectorAll('.key').length, vis: (tl.totalTime(cap.at('empat') + 0.1), lines[0].style.visibility) }
  })
  assert.equal(r.lines, 2)
  assert.deepEqual(r.before.map((o) => o > 0.99), [true, false, false])
  assert.deepEqual(r.after, [1, 1, 1])
  assert.equal(r.key, 1)
  assert.equal(r.vis, 'hidden', 'the first phrase is gone once the next one plays')
})
