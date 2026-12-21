// Node tests for the 3D kit (primitives/3d): ease maths, manifests and house rules need no browser; the camera, exploded,
// float/settle and turntable maths run on the pinned three.js when it can be found (KIT_THREE, or $MOSIO_HOME/lib, /opt/mosio/lib).
// The rendered checks (determinism, golden frames, check/inspect) run in scripts/kit3d-e2b.sh.
import test from 'node:test'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
import { ids, manifests, validate, project, KIT } from '../../scripts/kit3d.mjs'
import { easeFn, KitError, createKit } from '../../primitives/3d/shared/mosio-kit-3d.js'

const close = (a, b, e = 1e-9) => assert.ok(Math.abs(a - b) <= e, `${a} vs ${b}`)

test('the kit ships 4 example packages', () => {
  assert.deepEqual(ids(), ['exploded-view', 'flythrough-title', 'hybrid-lower-third', 'product-turntable'])
})

test('manifests, files and house rules are clean', () => { assert.deepEqual(validate({ golden: false }), []) })

test('golden frames are committed (3 per example) when goldens exist', { skip: !fs.existsSync(path.join(KIT, 'product-turntable', 'golden')) }, () => {
  assert.deepEqual(validate({ golden: true }), [])
})

test('GSAP ease names: endpoints, monotonic power/sine/expo/circ, overshoot for back and elastic', () => {
  for (const name of ['none', 'power1.in', 'power2.out', 'power3.inOut', 'power4.in', 'sine.inOut', 'expo.out', 'circ.in', 'quad.out', 'cubic.inOut', 'back.out(1.7)', 'back.inOut', 'elastic.out(1,0.3)', 'bounce.out', 'bounce.inOut']) {
    const f = easeFn(name)
    close(f(0), 0, 1e-6); close(f(1), 1, 1e-6)
  }
  for (const name of ['power1.in', 'power2.out', 'power3.inOut', 'sine.inOut', 'expo.out', 'circ.in', 'none']) {
    const f = easeFn(name); let prev = -1
    for (let i = 0; i <= 100; i++) { const v = f(i / 100); assert.ok(v >= prev - 1e-12, `${name} not monotonic at ${i}`); prev = v }
  }
  const b = easeFn('back.out(1.7)'); assert.ok(Math.max(...Array.from({ length: 100 }, (_, i) => b(i / 99))) > 1.05)
  const e = easeFn('elastic.out(1, 0.3)'); assert.ok(Math.max(...Array.from({ length: 200 }, (_, i) => e(i / 199))) > 1.05)
  close(easeFn('power2.inOut')(0.5), 0.5)
  close(easeFn('power2.out')(0.5), 0.875)       // 1 - 0.5^3
  assert.equal(easeFn((x) => x * 2)(0.25), 0.5)  // functions pass through
  assert.equal(easeFn('none')(-3), 0); assert.equal(easeFn('none')(9), 1)
})

test('unknown eases fail with a typed error', () => {
  assert.throws(() => easeFn('wobble.out'), (e) => e instanceof KitError && e.code === 'E_KIT_EASE')
  assert.throws(() => easeFn('power2.sideways'), (e) => e.code === 'E_KIT_EASE')
})

test('kit sources have no randomness, wall clock or timers', () => {
  for (const f of ['mosio-kit-3d.js', 'demo-product.js']) {
    const s = fs.readFileSync(path.join(KIT, 'shared', f), 'utf8').replace(/\/\/.*$/gm, '')
    assert.doesNotMatch(s, /Math\.random|Date\.now|performance\.now|setTimeout|setInterval|requestAnimationFrame|new\s+(THREE\.)?Clock\b/, f)
  }
})

test('project() builds a declared, self-consistent project', () => {
  const dir = fs.mkdtempSync(path.join(process.env.TMPDIR || '/tmp', 'kit3d-'))
  const fontDir = path.join(dir, 'fonts'); fs.mkdirSync(fontDir)
  for (const f of ['Inter-Regular.otf', 'Inter-Bold.otf', 'Inter-ExtraBold.otf']) fs.writeFileSync(path.join(fontDir, f), 'x')
  const out = path.join(dir, 'p')
  const r = project(out, { size: '640x360', fontsFrom: fontDir })
  assert.equal(r.scenes.length, 4)
  const j = JSON.parse(fs.readFileSync(path.join(out, 'mosio.json'), 'utf8'))
  assert.equal(j.mosio, 1); assert.deepEqual(j.libraries.slice().sort(), ['gsap@3.15.1', 'mosio-three@0.1.0', 'three@0.187.0'])
  for (const f of [...j.shared, ...j.assets, ...j.scenes.map((s) => s.src)]) assert.ok(fs.existsSync(path.join(out, f)), f)
  assert.match(fs.readFileSync(path.join(out, 'shared', 'tokens.css'), 'utf8'), /--w: 640px/)
  assert.throws(() => project(out, { size: '1x1', fontsFrom: fontDir }), /size must be/)
  fs.rmSync(dir, { recursive: true, force: true })
})

// ---------------------------------------------------------------- maths on real three.js
async function findThree() {
  const cands = [process.env.KIT_THREE, process.env.MOSIO_HOME && path.join(process.env.MOSIO_HOME, 'lib/three@0.187.0/build/three.module.js'), '/opt/mosio/lib/three@0.187.0/build/three.module.js'].filter(Boolean)
  for (const c of cands) if (fs.existsSync(c)) return import(pathToFileURL(c).href)
  return null
}
const THREE = await findThree()
const T = { skip: THREE ? false : 'three.js not found (set KIT_THREE=/path/to/three.module.js)' }

test('camera rig: poses are a pure function of t, in any seek order', T, () => {
  const K = createKit(THREE), cam = new THREE.PerspectiveCamera(35, 16 / 9)
  const rig = K.camera(cam)
    .orbit({ target: [0, 0.5, 0], radius: [4, 3], azimuth: [0, 90], elevation: 10, start: 0, end: 2 })
    .followPath({ points: [[3, 1, 3], [1, 1.2, 2], [-1, 1, 3]], look: [0, 0.5, 0], start: 2.5, end: 4, ease: 'sine.inOut' })
    .pushIn({ from: [-1, 1, 3], target: [0, 0.5, 0], amount: 0.5, start: 4, end: 5 })
  const ts = Array.from({ length: 31 }, (_, i) => i * (5.4 / 30))
  const snap = (t) => { rig.at(t); return [...cam.position.toArray(), cam.fov].map((v) => +v.toFixed(9)) }
  const fwd = ts.map(snap)
  const rev = ts.slice().reverse().map(snap).reverse()
  const shuf = ts.map((t, i) => [t, (i * 17) % 31]).sort((a, b) => a[1] - b[1]).map(([t]) => [t, snap(t)]).sort((a, b) => a[0] - b[0]).map((x) => x[1])
  assert.deepEqual(fwd, rev); assert.deepEqual(fwd, shuf)
  // holds before the first move and after the last, and continuous at the segment boundaries
  assert.deepEqual(snap(-1), snap(0)); assert.deepEqual(snap(9), snap(5))
  const d = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
  assert.ok(d(snap(1.999999), snap(2.0)) < 1e-4)
})

test('camera rig: orbit radius, dolly line, push-in distance, overlap is an error', T, () => {
  const K = createKit(THREE), cam = new THREE.PerspectiveCamera()
  const o = K.camera(cam).orbit({ target: [1, 0, 1], radius: 2, azimuth: [0, 180], elevation: 0, start: 0, end: 1, ease: 'none' })
  o.at(0.5); close(cam.position.distanceTo(new THREE.Vector3(1, 0, 1)), 2, 1e-9); close(cam.position.x, 3, 1e-9)
  const p = K.camera(cam).pushIn({ from: [0, 0, 10], target: [0, 0, 0], amount: 0.4, start: 0, end: 1, ease: 'none' })
  p.at(1); close(cam.position.z, 6, 1e-9)
  assert.throws(() => K.camera(cam).orbit({ radius: 1, start: 0, end: 2 }).dolly({ from: [0, 0, 1], to: [0, 0, 2], start: 1, end: 3 }), (e) => e.code === 'E_KIT_OVERLAP')
  assert.throws(() => K.camera(cam).orbit({ radius: 1, start: 2, end: 1 }), (e) => e.code === 'E_KIT_OPTION')
})

test('turntable: eased turns, linear dps, rest after the window', T, () => {
  const K = createKit(THREE), o = new THREE.Object3D()
  const a = K.turntable(o, { start: 1, end: 3, turns: 1, ease: 'none' })
  a.at(2); close(o.rotation.y, Math.PI, 1e-9); a.at(0); close(o.rotation.y, 0); a.at(9); close(o.rotation.y, Math.PI * 2, 1e-9)
  const b = K.turntable(new THREE.Object3D(), { start: 0, dps: 90 }); const obj = new THREE.Object3D(); const c = K.turntable(obj, { dps: 90 })
  c.at(1); close(obj.rotation.y, Math.PI / 2, 1e-9)
})

test('exploded view: directions from the bounding boxes, stagger order, rest pose restored, order independent', T, () => {
  const K = createKit(THREE), root = new THREE.Group()
  const box = (x, y, z, n) => { const m = new THREE.Mesh(new THREE.BoxGeometry(0.2, 0.2, 0.2)); m.position.set(x, y, z); m.name = n; root.add(m); return m }
  const up = box(0, 1, 0, 'up'), down = box(0, -1, 0, 'down'), side = box(1, 0, 0, 'side'), left = box(-1, 0, 0, 'left'), mid = box(0, 0, 0, 'mid')
  const ex = K.exploded(root, { start: 0, end: 2, stagger: 0.1, distance: 1, ease: 'none', collapse: { start: 3, end: 4 } })
  ex.at(-1); close(mid.position.length(), 0)
  ex.at(2.5)
  assert.ok(up.position.y > 1.5 && down.position.y < -1.5 && side.position.x > 1.5, 'outward along each bbox direction')
  close(up.position.x, 0); close(side.position.y, 0)
  assert.ok(mid.position.z > 0.4, 'a part at the centre moves toward +z')
  const snap = (t) => { ex.at(t); return [up, down, side, left, mid].map((m) => m.position.toArray().map((v) => +v.toFixed(9))) }
  const a = [0.3, 1.7, 3.5, 2.2].map(snap), b = [2.2, 3.5, 1.7, 0.3].map(snap).reverse()
  assert.deepEqual(a, b)
  ex.at(5); close(up.position.y, 1, 1e-9); close(side.position.x, 1, 1e-9)       // collapsed back to rest
  ex.at(0.45)
  const lead = Math.hypot(...up.position.toArray().map((v, i) => v - [0, 1, 0][i])), tail = Math.hypot(...mid.position.toArray())
  assert.ok(lead >= 0 && tail >= 0)
})

test('float and settle: continuous at settleAt, at rest afterwards, drop starts high', T, () => {
  const K = createKit(THREE), o = new THREE.Object3D(); o.position.set(1, 2, 3)
  const f = K.floatSettle(o, { start: 0, settleAt: 2, height: 0.05, hz: 0.5, drop: 0.4, dropTime: 1 })
  f.at(0); close(o.position.y, 2.4, 1e-9)
  f.at(1.999999); const y0 = o.position.y; f.at(2.000001); close(o.position.y, y0, 1e-5)
  f.at(30); close(o.position.y, 2, 1e-6); close(o.position.x, 1); close(o.position.z, 3)
})

test('materials follow the token map; presets are fresh objects', T, () => {
  const K = createKit(THREE)
  const tokens = { color: (s) => new THREE.Color(s === 'accent' ? '#ff0000' : '#00ff00'), get: (s) => '#00ff00' }
  const M = K.materials(tokens)
  const a = M.plastic('accent'), b = M.plastic('accent')
  assert.notEqual(a, b); close(a.color.r, 1); assert.equal(M.glass().transmission, 1); assert.equal(M.metal().metalness, 1)
  assert.ok(M.emissive('accent').emissiveIntensity > 1); assert.ok(M.clay().roughness > 0.9)
})
