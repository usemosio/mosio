// Node-only tests for the motion primitives: manifests, drift against the code, house rules, timing maths, tooling.
// No browser needed. The rendered checks (golden frames, check/inspect of the example) run in scripts/prims-e2b.sh.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'
import vm from 'node:vm'
import { ids, manifest, manifests, validate, bundle, loadApi, gallery, install, particlesPerf, ROOT } from '../../scripts/prim.mjs'
import { decodePng, diffImages } from '../../scripts/prim-golden.mjs'

const EXPECTED = ['fade', 'rise', 'slide', 'pop', 'blur-in', 'clip-reveal', 'count-up', 'ken-burns', 'split-reveal', 'per-word-rise',
  'title-card', 'lower-third', 'cta-lockup', 'cursor-click', 'bar-chart-reveal', 'stat-counter', 'iris', 'zoom-through', 'blur-swap', 'dip-to-color',
  'letter-cascade', 'highlight-sweep', 'underline-draw', 'mask-reveal', 'word-swap', 'typewriter', 'whip-pan', 'shape-wipe', 'split-screen', 'glitch-cut',
  'arrow-draw', 'focus-box', 'zoom-to', 'line-draw', 'ring-progress', 'device-frame',
  'notification-stack', 'indonesia-map', 'slot-machine-roll']

// primitives converted from the permissively licensed catalogue carry a `source` block and are covered by the generic checks
const handWritten = () => ids().filter((i) => !manifest(i).source)
const COMMERCE = ['receipt-print', 'voucher-ticket', 'qr-pay-scan', 'order-tracker', 'product-callouts', 'rating-summary', 'price-drop',
  'review-card-stack', 'loyalty-stamp-card', 'bundle-builder', 'product-grid-reveal', 'variant-picker', 'store-location-pin', 'open-sign-flip',
  'payment-methods-row', 'scroll-menu-phone', 'glass-price-card', 'hud-viewfinder', 'before-after-wipe', 'split-screen-compare', 'step-explainer', 'nested-zoom-words', 'chat-review-typed', 'flash-sale-burst', 'menu-price-board']
const PARTICLES = ['confetti-burst', 'confetti-rain', 'sparks', 'snow', 'dust-drift', 'smoke-puff']
const CHARACTER = ['stick-figure', 'impact-burst']

test('the 39 motion, 6 particle, 25 commerce and 2 character primitives exist', () => { assert.deepEqual(handWritten().sort(), [...EXPECTED, ...PARTICLES, ...COMMERCE, ...CHARACTER].sort()) })

test('manifests, files, drift against the code and house rules are clean', () => {
  assert.deepEqual(validate({ golden: false }), [])
})

test('every primitive has typed vars with defaults and use/avoid/pairs lists', () => {
  for (const m of manifests()) {
    assert.ok(Object.keys(m.vars).length >= 2, m.id)
    for (const [k, v] of Object.entries(m.vars)) assert.ok(v.type && v.description && 'default' in v, `${m.id}.${k}`)
    assert.ok(m.use_when.length && m.avoid_when.length && m.pairs_with.length, m.id)
  }
})

test('bundles are deterministic and selective', () => {
  assert.equal(bundle(), bundle())
  const two = bundle(['fade', 'iris'])
  assert.match(two, /define\("fade"/); assert.match(two, /define\("iris"/); assert.doesNotMatch(two, /define\("pop"/)
  assert.throws(() => bundle(['nope']), /unknown primitive/)
})

test('the committed example carries the current bundle and CSS', () => {
  const E = path.join(ROOT, 'example', 'shared')
  assert.equal(fs.readFileSync(path.join(E, 'mosio-prims.js'), 'utf8'), bundle(handWritten()))
  assert.equal(fs.readFileSync(path.join(E, 'prim.css'), 'utf8'), fs.readFileSync(path.join(ROOT, 'shared', 'prim.css'), 'utf8'))
  assert.equal(fs.readFileSync(path.join(E, 'tokens.css'), 'utf8'), fs.readFileSync(path.join(ROOT, 'shared', 'tokens.css'), 'utf8'))
})

test('timing: extra time becomes hold, a short slot shrinks motion, exit is 0.6 x entrance', () => {
  const api = loadApi()   // plan() reads fps through __mosio; the bare VM has none, so 30 is the fallback
  const a = api.plan({ at: 0, duration: 2, motion: null, exit: true }, 0.6)
  const b = api.plan({ at: 0, duration: 6, motion: null, exit: true }, 0.6)
  assert.equal(a.entrance, b.entrance, 'a longer slot must not stretch the entrance')
  assert.ok(b.result.hold_s > a.result.hold_s + 3.9)
  assert.ok(Math.abs(b.exitDur - 0.6 * b.entrance) <= 1 / 30 + 1e-9)
  const s = api.plan({ at: 0, duration: 0.5, motion: null, exit: true }, 0.6)
  assert.ok(s.entrance < 0.6 && s.entrance + s.exitDur <= 0.5 + 1 / 30)
  assert.equal(b.end, 6)
})

test('hold formula: max(1.2, 0.4 + 0.32 x words)', () => {
  const P = loadApi()
  assert.equal(P.readTime(0), 1.2); assert.equal(P.readTime(2), 1.2)
  assert.ok(Math.abs(P.readTime(10) - 3.6) < 1e-9)
})

test('unknown vars and bad timelines fail loudly', () => {
  const P = loadApi()
  assert.throws(() => P.fade({ fromTo() {} }, null, { speed: 2 }), /E_PRIM_VAR/)
  assert.throws(() => P.fade({}, null, {}), /E_PRIM_TIMELINE/)
})

test('notification-stack, indonesia-map and slot-machine-roll validate typed vars (E_PRIM_VAR) before touching the page', () => {
  const P = loadApi(), tl = { fromTo() {} }
  const bad = (fn, vars, re) => assert.throws(() => fn(tl, null, vars), re, JSON.stringify(vars))
  bad(P.notificationStack, { maxVisible: 0 }, /E_PRIM_VAR notification-stack: maxVisible/)
  bad(P.notificationStack, { maxVisible: 2.5 }, /E_PRIM_VAR notification-stack: maxVisible/)
  bad(P.notificationStack, { interval: 0.1 }, /E_PRIM_VAR notification-stack: interval/)
  bad(P.notificationStack, { clear: 'yes' }, /E_PRIM_VAR notification-stack: clear/)
  bad(P.notificationStack, { items: [] }, /E_PRIM_TARGET/)   // validation of items runs once the root exists
  bad(P.indonesiaMap, { highlight: ['ID-XX'] }, /E_PRIM_VAR indonesia-map: highlight\[0\]/)
  bad(P.indonesiaMap, { highlight: ['ID-JK', 'ID-JK'] }, /twice/)
  bad(P.indonesiaMap, { highlight: ['ID-JK'], values: { 'ID-JI': '1' } }, /not in highlight/)
  bad(P.indonesiaMap, { highlight: ['ID-JK'], values: { 'ID-JK': NaN } }, /values\[/)
  for (const h of ['ID-KU', 'ID-PE', 'ID-PS', 'ID-PT', 'ID-PD']) bad(P.indonesiaMap, { highlight: [h] }, /is not in the map data/)
  bad(P.indonesiaMap, { highlight: ['ID-JK'], values: { 'ID-JK': 'x'.repeat(15) } }, /longer than 14/)
  bad(P.slotMachineRoll, { stagger: 0.6 }, /E_PRIM_VAR slot-machine-roll: stagger/)
  bad(P.indonesiaMap, { interval: 0 }, /E_PRIM_VAR indonesia-map: interval/)
  bad(P.slotMachineRoll, { spins: 0 }, /E_PRIM_VAR slot-machine-roll: spins/)
  bad(P.slotMachineRoll, { spins: 1.5 }, /E_PRIM_VAR slot-machine-roll: spins/)
  bad(P.slotMachineRoll, { charset: 'x' }, /E_PRIM_VAR slot-machine-roll: charset/)
  bad(P.slotMachineRoll, { charset: 'aA' }, /E_PRIM_VAR slot-machine-roll: charset/)
  bad(P.slotMachineRoll, { settle: 1 }, /E_PRIM_VAR slot-machine-roll: settle/)
})

test('no two primitives share a CSS class root: slot-machine-roll uses .mp-reel, word-swap keeps .mp-slot', () => {
  const css = fs.readFileSync(path.join(ROOT, 'shared', 'prim.css'), 'utf8')
  assert.equal([...css.matchAll(/^\.mp-slot\s*\{/gm)].length, 1)
  assert.match(css, /^\.mp-reel\s*\{/m)
})

test('indonesia-map: 33 provinces with ISO 3166-2:ID ids, small data, no hex or randomness', () => {
  const src = fs.readFileSync(path.join(ROOT, 'indonesia-map', 'indonesia-map.js'), 'utf8')
  const data = JSON.parse(src.match(/\/\*DATA\*\/([\s\S]*?)\/\*END\*\//)[1])
  assert.equal(data.p.length, 33)
  for (const p of data.p) { assert.match(p.id, /^ID-[A-Z]{2}$/, p.id); assert.ok(p.d.length >= 1 && p.d.every((d) => /^M[-\d. L]+Z$/.test(d)), p.id); assert.ok(p.c[0] > 0 && p.c[0] < data.w && p.c[1] > 0 && p.c[1] < data.h, p.id) }
  assert.equal(new Set(data.p.map((p) => p.id)).size, 33)
  assert.ok(src.length < 90000, `indonesia-map.js is ${src.length} bytes`)
})

test('line-draw refuses data it cannot draw, and keeps flat or huge-but-drawable data', () => {
  const P = loadApi(), tl = { fromTo() {} }
  assert.throws(() => P.lineDraw(tl, null, { data: [-1e308, 1e308] }), /E_PRIM_VAR line-draw: the data range/)
  assert.throws(() => P.lineDraw(tl, null, { data: [1, NaN] }), /E_PRIM_VAR line-draw: data/)
  assert.throws(() => P.lineDraw(tl, null, { data: [3] }), /E_PRIM_VAR line-draw: data/)
  // these pass validation and only fail on the missing target (no DOM in this VM)
  for (const data of [[1e17, 1e17, 1e17], [5, 5], [0, 1e300]]) assert.throws(() => P.lineDraw(tl, null, { data }), /E_PRIM_TARGET/, JSON.stringify(data))
})

test('number formatting is locale-free', () => {
  const P = loadApi()
  assert.equal(P.fmtNumber(12480, 0, ','), '12,480')
  assert.equal(P.fmtNumber(1234567.891, 2, '.'), '1.234.567,89')
  assert.equal(P.fmtNumber(98, 0, ''), '98')
})

test('gallery project has one scene per primitive and valid JSON', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'prim-gallery-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  const fonts = fs.mkdtempSync(path.join(os.tmpdir(), 'prim-fonts-'))
  t.after(() => fs.rmSync(fonts, { recursive: true, force: true }))
  for (const f of ['Inter-Regular.otf', 'Inter-Bold.otf', 'Inter-ExtraBold.otf']) fs.writeFileSync(path.join(fonts, f), 'x')
  gallery(dir, { fontsFrom: fonts })
  const p = JSON.parse(fs.readFileSync(path.join(dir, 'mosio.json'), 'utf8'))
  assert.equal(p.scenes.length, ids().length)
  for (const s of p.scenes) assert.ok(fs.existsSync(path.join(dir, s.src)))
})

test('install declares the shared files and gsap', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'prim-install-'))
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }))
  fs.writeFileSync(path.join(dir, 'mosio.json'), JSON.stringify({ mosio: 0, libraries: [], shared: [], scenes: [] }))
  const r = install(dir, ['rise', 'pop'])
  assert.deepEqual(r.installed, ['rise', 'pop'])
  const j = JSON.parse(fs.readFileSync(path.join(dir, 'mosio.json'), 'utf8'))
  assert.ok(j.libraries.includes('gsap@3.15.1') && j.shared.includes('shared/mosio-prims.js'))
  install(dir, ['rise'])   // idempotent
  assert.equal(JSON.parse(fs.readFileSync(path.join(dir, 'mosio.json'), 'utf8')).shared.length, 3)
})

test('PNG decoder and diff: identical images are equal, a changed pixel is seen', async () => {
  const zlib = await import('node:zlib')
  const png = (w, h, fill) => {
    const raw = Buffer.alloc(h * (1 + w * 3)); for (let y = 0; y < h; y++) { raw[y * (1 + w * 3)] = 0; for (let x = 0; x < w * 3; x++) raw[y * (1 + w * 3) + 1 + x] = fill(x, y) }
    const chunk = (t, d) => { const b = Buffer.alloc(12 + d.length); b.writeUInt32BE(d.length, 0); b.write(t, 4, 'latin1'); d.copy(b, 8); b.writeInt32BE(0, 8 + d.length); return b }
    const ih = Buffer.alloc(13); ih.writeUInt32BE(w, 0); ih.writeUInt32BE(h, 4); ih[8] = 8; ih[9] = 2
    return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk('IHDR', ih), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))])
  }
  const a = decodePng(png(8, 8, () => 10)), b = decodePng(png(8, 8, (x, y) => (x === 0 && y === 0 ? 200 : 10)))
  assert.equal(diffImages(a, a).mean_abs, 0)
  assert.ok(diffImages(a, b).outlier_share > 0)
})

// ---- particle primitives: closed-form, seekable, deterministic (the rendered golden frames run in scripts/prims-e2b.sh) ----
let engine
const fx = () => (engine ||= loadApi().particles)
const SIZE = [640, 360]
const state = (id, vars, t) => JSON.stringify(fx().sample(id, vars, SIZE[0], SIZE[1], t))
const TIMES = [0, 0.1, 0.5, 1, 1.37, 2, 3.3, 5, 9.99, 15]

test('particles: the state at t depends on (seed, vars, t) only: forwards, backwards and shuffled give the same state', () => {
  for (const id of PARTICLES) {
    const vars = { seed: 7, count: 120, at: 0.4 }
    const forward = TIMES.map((t) => state(id, vars, t))
    const backward = [...TIMES].reverse().map((t) => state(id, vars, t)).reverse()
    const order = [3, 8, 0, 9, 1, 7, 2, 6, 4, 5], shuffled = []
    for (const k of order) { state(PARTICLES[(k + 1) % 6], { seed: k }, k); shuffled[k] = state(id, vars, TIMES[k]) }
    assert.deepEqual(backward, forward, id + ' backward')
    assert.deepEqual(shuffled, forward, id + ' shuffled, with other effects drawn in between')
    assert.ok(forward.some((x) => x.length > 2), id + ' has live particles at some of the times')
  }
})

test('particles: another seed gives another arrangement, the same seed the same one', () => {
  for (const id of PARTICLES) {
    assert.equal(state(id, { seed: 1, count: 80 }, 1.2), state(id, { seed: 1, count: 80 }, 1.2))
    assert.notEqual(state(id, { seed: 1, count: 80 }, 1.2), state(id, { seed: 2, count: 80 }, 1.2))
  }
})

test('particles: the closed-form motion matches a numeric integration of gravity, drag and wind', () => {
  const { axis } = fx()
  for (const [p0, v0, acc, u, k] of [[100, 300, 1500, 0, 1.7], [50, -800, -110, 25, 1.1], [0, 0, 95, 30, 1.5], [10, 40, 0, -20, 0.35]]) {
    let p = p0, v = v0
    const dt = 1e-5
    for (let a = 0; a < 2; a += dt) { v += (acc - k * (v - u)) * dt; p += v * dt }
    assert.ok(Math.abs(p - axis(p0, v0, acc, u, k, 2)) < 0.5, `acc ${acc} k ${k}: ${p} vs ${axis(p0, v0, acc, u, k, 2)}`)
  }
})

test('particles: lifecycle of bursts and streams', () => {
  const live = (id, vars, t) => fx().sample(id, vars, ...SIZE, t).length
  assert.equal(live('confetti-burst', { count: 100, at: 1 }, 0.99), 0)
  assert.ok(live('confetti-burst', { count: 100, at: 1 }, 1.5) > 90)
  assert.equal(live('confetti-burst', { count: 100, at: 1 }, 1 + 0.08 + 3.4 * 1.25 + 0.01), 0)
  assert.ok(live('snow', { count: 200 }, 0) > 190, 'snow is in flight at frame 0 (prewarm)')
  assert.equal(live('snow', { count: 200, duration: 2, life: 4 }, 2 + 4 * 1.15 + 0.1), 0, 'emission stops after the slot and the last flake lands')
  assert.ok(live('sparks', { count: 100, mode: 'stream', duration: 3 }, 1.5) > 40)
  assert.equal(live('sparks', { count: 100, mode: 'stream', at: 2 }, 1.9), 0)
})

test('particles: caps, typed vars and theme-token colours', () => {
  const { resolveVars, cap, MAX_PARTICLES, BUDGET_PARTICLES } = fx()
  assert.equal(MAX_PARTICLES, 4000); assert.equal(BUDGET_PARTICLES, 2000); assert.equal(cap('smoke-puff'), 150); assert.equal(cap('snow'), 4000)
  assert.throws(() => resolveVars('smoke-puff', { count: 151 }), /E_PRIM_VAR smoke-puff: count must be an integer from 1 to 150/)
  assert.doesNotThrow(() => resolveVars('snow', { count: 4000 }))
  assert.throws(() => resolveVars('snow', { count: 4001 }), /E_PRIM_VAR snow: count/)
  assert.throws(() => resolveVars('snow', { count: 1.5 }), /E_PRIM_VAR/)
  assert.throws(() => resolveVars('snow', { colours: ['--text'] }), /unknown var 'colours'/)
  assert.throws(() => resolveVars('snow', { mode: 'burst' }), /unknown var 'mode'/)
  assert.throws(() => resolveVars('snow', { colors: ['rgb(0,0,0)'] }), /theme token names/)
  assert.throws(() => resolveVars('snow', { colors: [] }), /theme token names/)
  assert.throws(() => resolveVars('sparks', { mode: 'loop' }), /mode must be/)
  assert.throws(() => resolveVars('confetti-burst', { origin: [50] }), /origin/)
  assert.throws(() => resolveVars('smoke-puff', { life: 0 }), /life/)
  for (const m of manifests().filter((x) => x.kind === 'particles')) assert.ok(m.vars.count.default <= BUDGET_PARTICLES && m.vars.count.max === cap(m.id), m.id)
})

// A recording canvas: every call and property write goes to a log, so the whole drawing of a frame can be compared.
function harness() {
  const log = []
  const rec = (name) => new Proxy({}, {
    get: (_, k) => (k === 'canvas' ? { id: name } : (...a) => { log.push([k, ...a.map((x) => (x && x.__sprite ? x.__sprite : x))].join(' ')); return k === 'createRadialGradient' ? { addColorStop() {} } : undefined }),
    set: (_, k, v) => { log.push(`${String(k)}=${v}`); return true },
  })
  let sprites = 0
  const mkCanvas = () => { const id = 'sprite' + sprites++; return { nodeType: 1, tagName: 'CANVAS', __sprite: id, width: 0, height: 0, style: {}, getContext: () => rec(id), setAttribute() {}, getAttribute: () => null, getBoundingClientRect: () => ({ width: 0, height: 0 }) } }
  const canvas = mkCanvas(); canvas.__sprite = 'main'; canvas.width = 640; canvas.height = 360; canvas.getBoundingClientRect = () => ({ width: 640, height: 360 }); canvas.getContext = () => rec('main')
  const palette = { 'var(--accent)': 'rgb(245, 158, 11)', 'var(--main)': 'rgb(56, 189, 248)', 'var(--text)': 'rgb(248, 250, 252)', 'var(--text-dim)': 'rgb(170, 175, 185)', 'var(--surface)': 'rgb(30, 36, 52)' }
  const document = { createElement: () => { const c = mkCanvas(); c.remove = () => {}; return c }, body: { appendChild() {} } }
  let seek
  const window = {}
  const ctx = { window, globalThis: window, console, document, getComputedStyle: (el) => ({ color: palette[el.style.color] }), __mosio: { fps: 30, onSeek: (fn) => { seek = fn } } }
  vm.runInNewContext(bundle(), ctx, { filename: 'mosio-prims.js' })
  const tl = { fromTo() {}, to() {} }
  return { api: window.MosioPrims, canvas, tl, frame: (t) => { log.length = 0; seek(t); return log.join('\n') } }
}

test('particles: drawing frames in any order on a canvas gives identical draw calls', () => {
  for (const id of PARTICLES) {
    const h = harness(), call = id.replace(/-([a-z])/g, (_, c) => c.toUpperCase())
    h.api[call](h.tl, h.canvas, { seed: 5, count: 60, at: 0.2 })
    const ts = [0, 0.4, 1, 2.2, 3, 4.5]
    const fwd = ts.map((t) => h.frame(t)), again = ts.map((t) => h.frame(t))
    const rev = [...ts].reverse().map((t) => h.frame(t)).reverse()
    const mix = []; for (const k of [4, 1, 5, 0, 3, 2]) mix[k] = h.frame(ts[k])
    assert.deepEqual(again, fwd, id + ' twice'); assert.deepEqual(rev, fwd, id + ' reversed'); assert.deepEqual(mix, fwd, id + ' shuffled')
    assert.ok(fwd.some((f) => f.length > 200), id + ' draws something')
    assert.ok(fwd.every((f) => !/NaN|Infinity|undefined/.test(f)), id + ' has no NaN in its draw calls')
  }
})

test('particles: bundle carries the engine only when a particle primitive is chosen', () => {
  assert.doesNotMatch(bundle(['fade']), /counter-based hash/)
  assert.match(bundle(['snow']), /counter-based hash/); assert.match(bundle(['snow']), /install\("snow"\)/); assert.doesNotMatch(bundle(['snow']), /install\("sparks"\)/)
})

test('particles perf project: one 1080p scene per preset', (t) => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'prim-perf-')), fonts = fs.mkdtempSync(path.join(os.tmpdir(), 'prim-fonts-'))
  t.after(() => { fs.rmSync(dir, { recursive: true, force: true }); fs.rmSync(fonts, { recursive: true, force: true }) })
  for (const f of ['Inter-Regular.otf', 'Inter-Bold.otf', 'Inter-ExtraBold.otf']) fs.writeFileSync(path.join(fonts, f), 'x')
  const r = particlesPerf(dir, { count: 2000, fontsFrom: fonts })
  assert.equal(r.scenes, 6)
  const proj = JSON.parse(fs.readFileSync(path.join(dir, 'mosio.json'), 'utf8'))
  assert.deepEqual([proj.width, proj.height], [1920, 1080])
  for (const sc of proj.scenes) assert.match(fs.readFileSync(path.join(dir, sc.src), 'utf8'), sc.id === 'smoke-puff' ? /count: 150\b/ : /count: 2000\b/)   // smoke-puff: its own cap
})
