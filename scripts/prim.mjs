#!/usr/bin/env node
// Motion primitives tooling (no dependencies).
//   node scripts/prim.mjs list [--json]                       one line per primitive (id, kind, summary)
//   node scripts/prim.mjs show ID                             the manifest, as JSON
//   node scripts/prim.mjs validate [--no-golden]              manifests, files, drift against the code, house rules
//   node scripts/prim.mjs bundle [ID,ID,...] [--out FILE]     core + the chosen primitives (default all) as one script
//   node scripts/prim.mjs install PROJECT [ID,ID,...] [--fonts-from DIR]   copy the bundle, prim.css and tokens sized for
//     the project (if absent) into PROJECT/shared; Inter is copied in when found, else prim.css has no @font-face
//                                                             and declare them and the gsap library in PROJECT/mosio.json
//   node scripts/prim.mjs gallery OUT [--fonts-from DIR] [--size WxH] [--only ID,ID] [--name N]   a test project with one scene per primitive (default 640x360, all)
//   node scripts/prim.mjs particles-perf OUT [--count N]      a 1920x1080 project, one scene per particle preset (performance test)
import fs from 'node:fs'
import path from 'node:path'
import vm from 'node:vm'
import { fileURLToPath } from 'node:url'

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', 'primitives')
export const GSAP = 'gsap@3.15.1'
const KINDS = ['motion', 'text', 'structure', 'data', 'transition', 'particles', 'commerce', 'character']
const read = (p) => fs.readFileSync(p, 'utf8')
const fail = (msg) => { const e = new Error(msg); e.code = 'E_PRIM'; throw e }

export function ids() {
  return fs.readdirSync(ROOT, { withFileTypes: true }).filter((d) => d.isDirectory() && fs.existsSync(path.join(ROOT, d.name, 'primitive.json'))).map((d) => d.name).sort()
}
export const manifest = (id) => JSON.parse(read(path.join(ROOT, id, 'primitive.json')))
export const manifests = () => ids().map(manifest)

/** shared/prim.css plus the CSS of every converted primitive (primitives/<id>/prim.css, each under its own .mp-c-<id> root class). */
export function primCss() {
  const extra = ids().map((i) => path.join(ROOT, i, 'prim.css')).filter((f) => fs.existsSync(f)).map((f) => read(f).trimEnd())
  return read(path.join(ROOT, 'shared', 'prim.css')) + (extra.length ? `\n${extra.join('\n')}\n` : '')
}

export function bundle(only) {
  const all = ids(), pick = only && only.length ? only : all
  for (const i of pick) if (!all.includes(i)) fail(`unknown primitive '${i}' (known: ${all.join(', ')})`)
  const chosen = all.filter((i) => pick.includes(i))
  const parts = chosen.map((i) => read(path.join(ROOT, i, `${i}.js`)).trimEnd())
  // the particle engine is loaded (once) after the core, and only when a particle primitive is chosen
  const fx = chosen.some((i) => manifest(i).kind === 'particles') ? `${read(path.join(ROOT, 'shared', 'particles.js')).trimEnd()}\n` : ''
  return `/* mosio-prims bundle: ${chosen.join(', ')} */\n${read(path.join(ROOT, 'shared', 'mosio-prims.js')).trimEnd()}\n${fx}${parts.join('\n')}\n`
}

/** Load the bundle in a bare VM (no DOM) and return the registry: used to compare manifests with the code. */
export function loadApi(src = bundle()) {
  const window = {}
  vm.runInNewContext(src, { window, globalThis: window, console }, { filename: 'mosio-prims.js' })
  return window.MosioPrims
}

function tokenNames() {
  return new Set([...read(path.join(ROOT, 'shared', 'tokens.css')).matchAll(/--([a-z0-9-]+)\s*:/g)].map((m) => m[1]))
}

export function validate({ golden = true } = {}) {
  const problems = []
  const bad = (id, m) => problems.push(`${id}: ${m}`)
  const all = ids(), mans = manifests(), tokens = tokenNames()
  let api
  try { api = loadApi() } catch (e) { bad('bundle', `does not load: ${e.message}`); return problems }
  for (const m of mans) {
    const id = m.id, dir = path.join(ROOT, id)
    if (m.schema !== 'mosio.primitive/1') bad(id, 'schema must be mosio.primitive/1')
    if (!all.includes(id) || path.basename(dir) !== id) bad(id, 'id must equal the directory name')
    if (!KINDS.includes(m.kind)) bad(id, `kind must be one of ${KINDS.join(', ')}`)
    for (const f of ['title', 'summary', 'usage', 'api', 'target']) if (typeof m[f] !== 'string' || !m[f].trim()) bad(id, `${f} is required`)
    for (const f of ['use_when', 'avoid_when', 'pairs_with']) if (!Array.isArray(m[f]) || !m[f].length) bad(id, `${f} needs at least one entry`)
    for (const p of m.pairs_with || []) if (!all.includes(p)) bad(id, `pairs_with '${p}' is not a primitive`)
    if (m.timing?.elastic !== true) bad(id, 'timing.elastic must be true')
    for (const t of m.tokens || []) if (!tokens.has(t)) bad(id, `token --${t} is not in shared/tokens.css`)
    for (const [k, v] of Object.entries(m.vars || {})) {
      if (!('default' in v) || !v.type || !v.description) bad(id, `var ${k} needs type, default and description`)
      if (v.enum && !v.enum.includes(v.default)) bad(id, `var ${k} default is not in its enum`)
    }
    const g = m.golden || {}
    if (!Array.isArray(g.frames) || g.frames.length !== 3 || g.frames.some((f) => !Number.isInteger(f) || f < 0 || f >= g.scene_frames)) bad(id, 'golden.frames must be 3 frame numbers inside the scene')
    for (const f of [`${id}.js`, 'scene.html', 'primitive.json']) if (!fs.existsSync(path.join(dir, f))) bad(id, `missing ${f}`)
    if (golden) for (const f of g.frames || []) if (!fs.existsSync(path.join(dir, 'golden', `f${String(f).padStart(3, '0')}.png`))) bad(id, `missing golden frame ${f}`)
    // drift: the defaults the code applies are the defaults the manifest documents
    if (m.kind === 'particles') {
      const mx = api.particles?.cap(id), bud = api.particles?.BUDGET_PARTICLES
      const c = m.vars.count
      if (!c || c.max !== mx) bad(id, `var count must declare max ${mx} (the engine cap of this preset)`)
      if (c && c.default > bud) bad(id, `default count ${c.default} is above the scene budget ${bud}`)
      if (!m.vars.seed || m.vars.seed.type !== 'integer') bad(id, 'var seed (integer) is required')
      for (const t of m.vars.colors?.default || []) if (!tokens.has(t.replace(/^--/, ''))) bad(id, `default colour ${t} is not a token in shared/tokens.css`)
      if (!m.tokens?.length) bad(id, 'tokens must list the colour tokens it reads')
    }
    const meta = api.meta[id]
    if (!meta) bad(id, 'the script does not define this primitive')
    else {
      const want = Object.fromEntries(Object.entries(m.vars).map(([k, v]) => [k, v.default]))
      if (JSON.stringify(sortKeys(want)) !== JSON.stringify(sortKeys(meta.defaults))) bad(id, `manifest defaults differ from the code: manifest ${JSON.stringify(sortKeys(want))} code ${JSON.stringify(sortKeys(meta.defaults))}`)
    }
    // house rules
    const js = read(path.join(dir, `${id}.js`)), scene = read(path.join(dir, 'scene.html'))
    for (const [re, why] of HOUSE) {
      if (!re.test(js)) continue
      // a primitive may drive a frame clock (a tween of a counter with onUpdate: a jump's flight, a run's distance) with a linear ease: that is a clock, not motion
      if (/linear ease/.test(why) && [...js.matchAll(new RegExp(re.source, 'g'))].every((x) => /onUpdate/.test(js.slice(Math.max(0, x.index - 220), x.index + 220)))) continue
      bad(id, `${id}.js: ${why}`)
    }
    if (/#[0-9a-fA-F]{3,8}\b/.test(js)) bad(id, `${id}.js: colours come from theme tokens, not hex`)
    if (/#[0-9a-fA-F]{3,8}\b|rgba?\(/.test(scene)) bad(id, 'scene.html: colours come from theme tokens (var(--...)), not literals')
    if (!/__mosio\.timeline\(tl\)/.test(scene)) bad(id, 'scene.html must register its timeline with __mosio.timeline(tl)')
    if (!/gsap\.timeline\(\{\s*paused:\s*true\s*\}\)/.test(scene)) bad(id, 'scene.html must build a paused timeline')
  }
  for (const f of ['mosio-prims.js', 'particles.js']) {
    const src = read(path.join(ROOT, 'shared', f))
    for (const [re, why] of HOUSE) if (re.test(src)) problems.push(`${f}: ${why}`)
    if (/#[0-9a-fA-F]{3,8}\b/.test(src)) problems.push(`${f}: colours come from theme tokens, not hex`)
  }
  if (/#[0-9a-fA-F]{3,8}\b/.test(primCss())) problems.push('prim.css: colours come from theme tokens, not hex')
  if (mans.length < 70) problems.push(`expected at least the 70 hand-written primitives, found ${mans.length}`)
  return problems
}
const HOUSE = [
  [/Math\.random|\bcrypto\./, 'no randomness'],
  [/\brepeat\s*:\s*-1|\binfinite\b/i, 'no endless loops'],
  [/Date\.now|performance\.now|setTimeout|setInterval|requestAnimationFrame/, 'no wall clock or timers'],
  [/utils\.random|"random\(|'random\(/, 'no gsap random'],
  [/ease\s*:\s*["'](none|linear)["']/, 'no linear ease'],
]
const sortKeys = (o) => Object.fromEntries(Object.keys(o).sort().map((k) => [k, o[k]]))

export function install(project, only, { fontsFrom } = {}) {
  const mp = path.join(project, 'mosio.json')
  if (!fs.existsSync(mp)) fail(`${mp} not found`)
  const j = JSON.parse(read(mp))
  const sh = path.join(project, 'shared')
  fs.mkdirSync(sh, { recursive: true })
  fs.writeFileSync(path.join(sh, 'mosio-prims.js'), bundle(only))
  // tokens sized for this canvas: --w/--h and the type scale follow the project (a 9:16 project gets 1080x1920)
  if (!fs.existsSync(path.join(sh, 'tokens.css'))) fs.writeFileSync(path.join(sh, 'tokens.css'), tokensFor(j.width || 1920, j.height || 1080))
  // Inter: copy it in and declare it when this machine has it; otherwise leave the @font-face rules out, so nothing
  // reads a missing file (E_UNDECLARED_READ) and the primitives use the project's --font-* tokens
  const assets = j.assets || (j.assets = [])
  let fonts = FONTS.every((f) => fs.existsSync(path.join(project, 'assets', 'fonts', f)))
  if (!fonts && fontDir(fontsFrom)) { copyFonts(project, fontsFrom); fonts = true }
  if (fonts) for (const f of FONTS) if (!assets.includes(`assets/fonts/${f}`)) assets.push(`assets/fonts/${f}`)
  fs.writeFileSync(path.join(sh, 'prim.css'), fonts ? primCss() : primCss().replace(/^@font-face[^\n]*\n/gm, ''))
  for (const f of ['shared/tokens.css', 'shared/prim.css', 'shared/mosio-prims.js']) if (!(j.shared || (j.shared = [])).includes(f)) j.shared.push(f)
  if (!(j.libraries || (j.libraries = [])).includes(GSAP)) j.libraries.push(GSAP)
  fs.writeFileSync(mp, JSON.stringify(j, null, 2) + '\n')
  return { installed: only?.length ? only : ids(), shared: j.shared, libraries: j.libraries, size: [j.width, j.height],
    fonts: fonts ? 'Inter copied to assets/fonts and declared' : 'Inter not found here (use --fonts-from DIR): prim.css has no @font-face; set --font-display/--font-body in shared/tokens.css to your fonts' }
}

/** shared/tokens.css for a W x H canvas: the sizes scale with the shorter side (1080 is the reference). */
export function tokensFor(W, H) {
  const k = Math.min(W, H) / 1080, px = (n) => `${Math.round(n * k)}px`
  return read(path.join(ROOT, 'shared', 'tokens.css')).replace(/--w: \d+px;/, `--w: ${W}px;`).replace(/--h: \d+px;/, `--h: ${H}px;`)
    .replace(/--fs-display: \d+px;/, `--fs-display: ${px(112)};`).replace(/--fs-body: \d+px;/, `--fs-body: ${px(48)};`)
    .replace(/--margin: \d+px;/, `--margin: ${px(W < H ? 72 : 140)};`).replace(/--radius: \d+px;/, `--radius: ${px(16)};`)
}

const FONTS = ['Inter-Regular.otf', 'Inter-Bold.otf', 'Inter-ExtraBold.otf']
const fontDirs = (fontsFrom) => [fontsFrom, process.env.MOSIO_FONT_DIR, process.env.FONT_DIR, '/usr/share/fonts/opentype/inter'].filter(Boolean)
const fontDir = (fontsFrom) => fontDirs(fontsFrom).find((d) => FONTS.every((f) => fs.existsSync(path.join(d, f))))
export function copyFonts(dest, fontsFrom) {
  const dir = fontDir(fontsFrom)
  if (!dir) fail(`Inter fonts not found in ${fontDirs(fontsFrom).join(', ')} (use --fonts-from DIR)`)
  fs.mkdirSync(path.join(dest, 'assets', 'fonts'), { recursive: true })
  for (const f of FONTS) fs.copyFileSync(path.join(dir, f), path.join(dest, 'assets', 'fonts', f))
  return FONTS.map((f) => `assets/fonts/${f}`)
}

export function gallery(out, { fontsFrom, size = [640, 360], only, name = 'primitives-gallery' } = {}) {
  const [W, H] = size, f = W / 640
  fs.rmSync(out, { recursive: true, force: true })
  fs.mkdirSync(path.join(out, 'scenes'), { recursive: true })
  const sh = path.join(out, 'shared')
  fs.mkdirSync(sh, { recursive: true })
  fs.writeFileSync(path.join(sh, 'tokens.css'), read(path.join(ROOT, 'shared', 'tokens.css')) + `:root { --w: ${W}px; --h: ${H}px; --fs-display: ${Math.round(44 * f)}px; --fs-body: ${Math.round(20 * f)}px; --margin: ${Math.round(36 * f)}px; --radius: ${Math.round(10 * f)}px; }\n`)
  fs.writeFileSync(path.join(sh, 'prim.css'), primCss())
  fs.writeFileSync(path.join(sh, 'mosio-prims.js'), bundle())
  const assets = copyFonts(out, fontsFrom)
  const scenes = manifests().filter((m) => !only?.length || only.includes(m.id)).map((m) => {
    fs.copyFileSync(path.join(ROOT, m.id, 'scene.html'), path.join(out, 'scenes', `${m.id}.html`))
    return { id: m.id, src: `scenes/${m.id}.html`, frames: m.golden.scene_frames }
  })
  const proj = { mosio: 0, name, width: W, height: H, fps: 30, seed: 1, background: '#0b1020', libraries: [GSAP],
    shared: ['shared/tokens.css', 'shared/prim.css', 'shared/mosio-prims.js'], assets, scenes, transitions: [], audio: [] }
  fs.writeFileSync(path.join(out, 'mosio.json'), JSON.stringify(proj, null, 2) + '\n')
  return { out, scenes: scenes.length }
}

/** A 1920x1080 project with one 4 s scene per particle preset at `count` particles each, or the preset's cap when that is lower (performance budget test). */
export function particlesPerf(out, { count = 2000, fontsFrom } = {}) {
  fs.rmSync(out, { recursive: true, force: true })
  fs.mkdirSync(path.join(out, 'scenes'), { recursive: true })
  const sh = path.join(out, 'shared')
  fs.mkdirSync(sh, { recursive: true })
  fs.writeFileSync(path.join(sh, 'tokens.css'), read(path.join(ROOT, 'shared', 'tokens.css')))
  fs.writeFileSync(path.join(sh, 'prim.css'), primCss())
  fs.writeFileSync(path.join(sh, 'mosio-prims.js'), bundle())
  const assets = copyFonts(out, fontsFrom)
  const ps = manifests().filter((m) => m.kind === 'particles')
  const scenes = ps.map((m) => {
    const call = `MosioPrims.${m.id.replace(/-([a-z])/g, (_, c) => c.toUpperCase())}(tl, '.mp-fx-host', { count: ${Math.min(count, m.vars.count.max)}${m.id === 'sparks' ? ", mode: 'stream'" : ''} })`
    fs.writeFileSync(path.join(out, 'scenes', `${m.id}.html`), `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><link rel="stylesheet" href="/shared/tokens.css"><link rel="stylesheet" href="/shared/prim.css">
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script src="/shared/mosio-prims.js"></script></head>
<body><div class="mp-scene" data-mosio-id="${m.id}/scene"><div class="mp-fx-host" data-mosio-id="${m.id}/host" style="position:absolute;inset:0"></div></div>
<script>const tl = gsap.timeline({ paused: true }); ${call}; __mosio.timeline(tl)</script></body></html>
`)
    return { id: m.id, src: `scenes/${m.id}.html`, frames: 120 }
  })
  const proj = { mosio: 0, name: 'particles-perf', width: 1920, height: 1080, fps: 30, seed: 1, background: '#0b1020', libraries: [GSAP],
    shared: ['shared/tokens.css', 'shared/prim.css', 'shared/mosio-prims.js'], assets, scenes, transitions: [], audio: [] }
  fs.writeFileSync(path.join(out, 'mosio.json'), JSON.stringify(proj, null, 2) + '\n')
  return { out, scenes: scenes.length, count }
}

function main(argv) {
  const [cmd, ...rest] = argv
  const pos = [], flags = {}
  for (let i = 0; i < rest.length; i++) { if (rest[i].startsWith('--')) { const k = rest[i].slice(2); flags[k] = rest[i + 1] && !rest[i + 1].startsWith('--') ? rest[++i] : true } else pos.push(rest[i]) }
  const list = (s) => (typeof s === 'string' ? s.split(',').filter(Boolean) : [])
  const print = (o) => console.log(typeof o === 'string' ? o : JSON.stringify(o, null, 2))
  switch (cmd) {
    case 'list': {
      const ms = manifests()
      return print(flags.json ? ms.map((m) => ({ id: m.id, kind: m.kind, summary: m.summary, use_when: m.use_when, avoid_when: m.avoid_when, pairs_with: m.pairs_with })) : ms.map((m) => `${m.id.padEnd(18)} ${m.kind.padEnd(10)} ${m.summary}`).join('\n'))
    }
    case 'show': return print(manifest(pos[0]))
    case 'validate': { const p = validate({ golden: !flags['no-golden'] }); print({ ok: p.length === 0, problems: p }); if (p.length) process.exitCode = 1; return }
    case 'bundle': { const s = bundle(list(pos[0])); if (flags.out) fs.writeFileSync(flags.out, s); else process.stdout.write(s); return }
    case 'install': return print(install(pos[0], list(pos[1]), { fontsFrom: flags['fonts-from'] }))
    case 'particles-perf': return print(particlesPerf(pos[0], { count: Number(flags.count) || 2000, fontsFrom: flags['fonts-from'] }))
    case 'gallery': return print(gallery(pos[0], { fontsFrom: flags['fonts-from'], size: typeof flags.size === 'string' ? flags.size.split('x').map(Number) : undefined, only: list(flags.only), name: flags.name === true ? undefined : flags.name }))
    default: console.error('usage: prim.mjs list|show|validate|bundle|install|gallery (see the header of this file)'); process.exitCode = 2
  }
}
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(process.argv.slice(2)) } catch (e) { console.error(JSON.stringify({ error: e.code || 'E_PRIM', message: e.message })); process.exitCode = 1 }
}
