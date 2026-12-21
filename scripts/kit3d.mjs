#!/usr/bin/env node
// 3D authoring kit tooling (no dependencies). Kit: primitives/3d/ (docs/3d/KIT.md).
//   node scripts/kit3d.mjs list                         id, summary of the example packages
//   node scripts/kit3d.mjs validate [--no-golden]       manifests, files, house rules (determinism, tokens), golden frames present
//   node scripts/kit3d.mjs project OUT [--size 1280x720] [--only a,b]   a runnable project with the example scenes (fonts copied from the system Inter)
//   node scripts/kit3d.mjs golden --project DIR --out DIR [--update] [--only a,b]   render each manifest's 3 frames, compare with golden/
import fs from 'node:fs'
import path from 'node:path'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { bundle, copyFonts, ROOT as PRIM_ROOT } from './prim.mjs'
import { decodePng, diffImages } from './prim-golden.mjs'

export const KIT = path.join(PRIM_ROOT, '3d')
const read = (p) => fs.readFileSync(p, 'utf8')
const SIZES = { '1280x720': { fsDisplay: 74, fsBody: 32, margin: 80, radius: 10 }, '640x360': { fsDisplay: 44, fsBody: 20, margin: 36, radius: 10 } }

export const ids = () => fs.readdirSync(KIT, { withFileTypes: true }).filter((d) => d.isDirectory() && fs.existsSync(path.join(KIT, d.name, 'primitive.json'))).map((d) => d.name).sort()
export const manifest = (id) => JSON.parse(read(path.join(KIT, id, 'primitive.json')))
export const manifests = () => ids().map(manifest)

// determinism rules for kit code and scenes: time only from Mosio, no randomness, no timers
const HOUSE = [
  [/Math\.random|\bcrypto\./, 'no randomness'],
  [/Date\.now|performance\.now|setTimeout|setInterval|requestAnimationFrame|new\s+(?:THREE\.)?Clock\b/, 'no wall clock, timers or Clock'],
  [/AnimationMixer|\.fadeIn\(|\.fadeOut\(|crossFade/, 'no history-dependent mixer fades'],
  [/\brepeat\s*:\s*-1|\binfinite\b/i, 'no endless loops'],
]

export function validate({ golden = true } = {}) {
  const problems = [], bad = (id, m) => problems.push(`${id}: ${m}`)
  const tokens = new Set([...read(path.join(PRIM_ROOT, 'shared', 'tokens.css')).matchAll(/--([a-z0-9-]+)\s*:/g)].map((m) => m[1]))
  const all = ids()
  if (all.length < 3) bad('kit', `expected 3-4 example packages, found ${all.length}`)
  for (const f of ['mosio-kit-3d.js', 'demo-product.js']) {
    const src = read(path.join(KIT, 'shared', f)).replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '').replace(/\s\/\/ .*$/gm, '')
    for (const [re, why] of HOUSE) if (re.test(src)) bad(f, why)
  }
  for (const m of manifests()) {
    const id = m.id, dir = path.join(KIT, id)
    if (m.schema !== 'mosio.primitive3d/1') bad(id, 'schema must be mosio.primitive3d/1')
    if (path.basename(dir) !== id) bad(id, 'id must equal the directory name')
    if (m.kind !== '3d') bad(id, 'kind must be 3d')
    for (const f of ['title', 'summary', 'usage', 'api']) if (typeof m[f] !== 'string' || !m[f].trim()) bad(id, `${f} is required`)
    for (const f of ['use_when', 'avoid_when', 'pairs_with', 'helpers']) if (!Array.isArray(m[f]) || !m[f].length) bad(id, `${f} needs at least one entry`)
    for (const p of m.pairs_with || []) if (!all.includes(p)) bad(id, `pairs_with '${p}' is not an example`)
    for (const t of m.tokens || []) if (!tokens.has(t)) bad(id, `token --${t} is not in primitives/shared/tokens.css`)
    if (!(m.libraries || []).includes('mosio-three@0.1.0') || !(m.libraries || []).includes('three@0.187.0')) bad(id, 'libraries must include three@0.187.0 and mosio-three@0.1.0')
    if (!(m.requires || []).includes('webgl2')) bad(id, 'requires must include webgl2')
    const g = m.golden || {}
    if (!Array.isArray(g.frames) || g.frames.length !== 3 || g.frames.some((f) => !Number.isInteger(f) || f < 0 || f >= g.scene_frames)) bad(id, 'golden.frames must be 3 frame numbers inside the scene')
    for (const f of ['scene.html', 'primitive.json']) if (!fs.existsSync(path.join(dir, f))) bad(id, `missing ${f}`)
    if (golden) for (const f of g.frames || []) if (!fs.existsSync(path.join(dir, 'golden', `f${String(f).padStart(3, '0')}.png`))) bad(id, `missing golden frame ${f}`)
    const scene = fs.existsSync(path.join(dir, 'scene.html')) ? read(path.join(dir, 'scene.html')) : ''
    for (const [re, why] of HOUSE) if (re.test(scene)) bad(id, `scene.html: ${why}`)
    if (!/\/shared\/mosio-kit-3d\.js/.test(scene)) bad(id, 'scene.html must import /shared/mosio-kit-3d.js')
    if (/#[0-9a-fA-F]{3,8}\b|\brgba?\(/.test(scene)) bad(id, 'scene.html: colours come from theme tokens, not literals')
    for (const l of m.shared || []) if (!/^shared\/[\w.-]+$/.test(l)) bad(id, `bad shared path ${l}`)
  }
  return problems
}

/** Build a runnable project from the examples (all, or `only`) at `size`. */
export function project(out, { size = '1280x720', only, fontsFrom } = {}) {
  const dims = SIZES[size] || (() => { throw new Error(`size must be one of ${Object.keys(SIZES).join(', ')}`) })()
  const [W, H] = size.split('x').map(Number)
  const pick = manifests().filter((m) => !only || only.includes(m.id))
  if (!pick.length) throw new Error('no example selected')
  fs.rmSync(out, { recursive: true, force: true })
  const sh = path.join(out, 'shared')
  fs.mkdirSync(path.join(out, 'scenes'), { recursive: true }); fs.mkdirSync(sh, { recursive: true })
  fs.writeFileSync(path.join(sh, 'tokens.css'), read(path.join(PRIM_ROOT, 'shared', 'tokens.css')) +
    `:root { --w: ${W}px; --h: ${H}px; --fs-display: ${dims.fsDisplay}px; --fs-body: ${dims.fsBody}px; --margin: ${dims.margin}px; --radius: ${dims.radius}px; }\n`)
  fs.copyFileSync(path.join(PRIM_ROOT, 'shared', 'prim.css'), path.join(sh, 'prim.css'))
  fs.writeFileSync(path.join(sh, 'mosio-prims.js'), bundle(['lower-third']))
  for (const f of ['mosio-kit-3d.js', 'demo-product.js']) fs.copyFileSync(path.join(KIT, 'shared', f), path.join(sh, f))
  const assets = copyFonts(out, fontsFrom)
  for (const f of fs.readdirSync(path.join(KIT, 'fonts'))) { fs.copyFileSync(path.join(KIT, 'fonts', f), path.join(out, 'assets', 'fonts', f)); assets.push(`assets/fonts/${f}`) }
  const scenes = pick.map((m) => { fs.copyFileSync(path.join(KIT, m.id, 'scene.html'), path.join(out, 'scenes', `${m.id}.html`)); return { id: m.id, src: `scenes/${m.id}.html`, frames: m.golden.scene_frames } })
  const libraries = ['gsap@3.15.1', 'mosio-three@0.1.0', 'three@0.187.0']
  const proj = { mosio: 1, name: 'mosio-3d-kit-examples', width: W, height: H, fps: 30, seed: 1, background: '#0b1020', libraries,
    shared: ['shared/tokens.css', 'shared/prim.css', 'shared/mosio-prims.js', 'shared/mosio-kit-3d.js', 'shared/demo-product.js'], assets, requires: ['webgl2'], scenes, transitions: [], audio: [] }
  fs.writeFileSync(path.join(out, 'mosio.json'), JSON.stringify(proj, null, 2) + '\n')
  return { out, size, scenes: scenes.map((s) => s.id) }
}

function main(argv) {
  const [cmd, ...rest] = argv, pos = [], flags = {}
  for (let i = 0; i < rest.length; i++) { if (rest[i].startsWith('--')) { const k = rest[i].slice(2); flags[k] = rest[i + 1] && !rest[i + 1].startsWith('--') ? rest[++i] : true } else pos.push(rest[i]) }
  const only = typeof flags.only === 'string' ? flags.only.split(',') : undefined
  const print = (o) => console.log(typeof o === 'string' ? o : JSON.stringify(o, null, 2))
  switch (cmd) {
    case 'list': return print(manifests().map((m) => `${m.id.padEnd(22)} ${m.summary}`).join('\n'))
    case 'validate': { const p = validate({ golden: !flags['no-golden'] }); print({ ok: p.length === 0, problems: p }); if (p.length) process.exitCode = 1; return }
    case 'project': return print(project(pos[0], { size: flags.size || '1280x720', only, fontsFrom: flags['fonts-from'] }))
    case 'golden': return golden({ project: flags.project, out: flags.out, update: !!flags.update, only })
    default: console.error('usage: kit3d.mjs list|validate|project|golden'); process.exitCode = 2
  }
}

function golden({ project: proj, out, update, only }) {
  if (!proj || !out) { console.error('usage: kit3d.mjs golden --project DIR --out DIR [--update] [--only a,b]'); process.exit(2) }
  fs.mkdirSync(out, { recursive: true })
  const report = []; let failed = 0
  for (const m of manifests()) {
    if (only && !only.includes(m.id)) continue
    const dir = path.join(out, 'frames', m.id)
    fs.rmSync(dir, { recursive: true, force: true })
    const r = spawnSync('mosio', ['frames', proj, '--scene', m.id, '--frames', m.golden.frames.join(','), '--png-dir', dir], { encoding: 'utf8', maxBuffer: 1 << 26 })
    if (r.status !== 0) { failed++; report.push({ id: m.id, ok: false, error: (r.stderr || r.stdout || '').slice(0, 600) }); continue }
    for (const f of m.golden.frames) {
      const name = `f${String(f).padStart(3, '0')}.png`, got = path.join(dir, `${m.id}-${String(f).padStart(5, '0')}.png`), gold = path.join(KIT, m.id, 'golden', name)
      if (update) { const dest = path.join(out, 'goldens', m.id, name); fs.mkdirSync(path.dirname(dest), { recursive: true }); fs.copyFileSync(got, dest); report.push({ id: m.id, frame: f, updated: true, bytes: fs.statSync(dest).size }); continue }
      if (!fs.existsSync(gold)) { failed++; report.push({ id: m.id, frame: f, ok: false, error: 'no golden' }); continue }
      const d = diffImages(decodePng(fs.readFileSync(got)), decodePng(fs.readFileSync(gold)))
      const tol = m.golden.tolerance, ok = d.mean_abs <= tol.mean_abs && d.outlier_share <= tol.outlier_share
      if (!ok) failed++
      report.push({ id: m.id, frame: f, ok, mean_abs: +d.mean_abs.toFixed(4), outlier_share: +d.outlier_share.toFixed(5), reason: d.reason })
    }
  }
  fs.writeFileSync(path.join(out, 'golden-report.json'), JSON.stringify({ updated: update, failed, results: report }, null, 2))
  console.log(JSON.stringify({ updated: update, checked: report.length, failed }))
  process.exitCode = failed ? 1 : 0
}
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(process.argv.slice(2)) } catch (e) { console.error(JSON.stringify({ error: e.code || 'E_KIT3D', message: e.message })); process.exitCode = 1 }
}
