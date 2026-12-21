#!/usr/bin/env node
// Catalogue converter: turns items of a permissively licensed HTML + GSAP motion catalogue into engine primitives.
// Runs only in a sandbox (it executes the item's timeline recipe in a node vm with a recording stub, so the source tree is
// treated as untrusted input).
//
//   node scripts/convert-catalogue.mjs convert --src DIR --batch N [--only a,b] [--report FILE]
//   node scripts/convert-catalogue.mjs prune ID,ID,... [--reason TEXT] --report FILE   remove converted items that failed validation
//
// DIR holds registry/components/<id>/{registry-item.json,<id>.html} plus registry/LICENSE (the source licence text).
// For every item the tool writes primitives/<id>/{primitive.json,<id>.js,prim.css,scene.html}. The CSS of all primitives
// is appended to shared/prim.css by prim.mjs (primCss), each rule under its own `.mp-c-<id>` root class, so classes never
// collide with the hand-written ones (checked here against prim.css and every other primitive's prim.css).
// Items the tool cannot convert cleanly are listed in the report with a reason (rejected), items that need no work
// (same behaviour as an existing primitive) as skipped, excluded (brand imitations) and deferred (other batch) as such.
import fs from 'node:fs'
import path from 'node:path'
import vm from 'node:vm'
import { fileURLToPath } from 'node:url'

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const PRIMS = path.join(REPO, 'primitives')
const read = (p) => fs.readFileSync(p, 'utf8')
const camel = (id) => id.replace(/-([a-z])/g, (_, c) => c.toUpperCase())
const snake = (s) => s.replace(/([A-Z])/g, '_$1').replace(/-/g, '_').toLowerCase()

export const SOURCES = {
  registry: {
    origin: 'https://github.com/heygen-com/hyperframes', commit: '1071ff35a7ba803decfc1a6f8fcf810009e83018', licence: 'Apache-2.0',
    dir: 'registry/components', upstreamDir: 'registry/components',
  },
}
const EXCLUDED = (id) => /^(yt-|x-follow-card$|store-badge-lockup$|code-snippet-apple-terminal-pro$)/.test(id)
// behaviour already covered by an existing primitive: id -> [existing primitive, why]
const DUPES = {
  'blur-in': ['blur-in', 'same id and behaviour'], 'count-up': ['count-up', 'same id and behaviour'], typewriter: ['typewriter', 'same id and behaviour'],
  'per-word-rise': ['per-word-rise', 'same id and behaviour'], 'slot-machine-roll': ['slot-machine-roll', 'same id and behaviour'], 'cta-lockup': ['cta-lockup', 'same id and behaviour'],
  'staggered-fade-up': ['per-word-rise', 'words fade and lift in turn'], 'soft-blur-in': ['blur-in', 'blur and opacity resolve together'],
  'focus-blur-resolve': ['blur-in', 'blur and opacity resolve together'], 'top-down-letters': ['letter-cascade', 'letters drop in (from: top)'],
  'bottom-up-letters': ['letter-cascade', 'letters rise in (from: bottom)'], 'fade-through': ['dip-to-color', 'fade out, fade in the next layer'],
  'directional-wipe': ['shape-wipe', 'travelling edge reveals the next layer'], confetti: ['confetti-burst', 'confetti burst'],
  'per-word-crossfade': ['per-word-rise', 'words fade in with a short vertical drift'],
}
const TEXT_TAGS = ['typography', 'text', 'text-effect', 'text-effects']
const TRANS_TAGS = ['transition', 'transition-primitive']
const OVERLAY_TAGS = ['overlay', 'texture', 'vignette', 'effect', 'effects']
const categoryOf = (tags) => (tags.some((t) => TEXT_TAGS.includes(t)) && !tags.includes('captions') ? 'text'
  : tags.some((t) => TRANS_TAGS.includes(t)) && !tags.includes('transitions-dev-port') ? 'transition'
  : tags.some((t) => OVERLAY_TAGS.includes(t)) ? 'overlay' : null)
const BATCHES = { 1: ['text', 'transition', 'overlay'] }

class Reject extends Error {}
const rej = (m) => { throw new Reject(m) }

// ---- colours: hex becomes a theme token (the kit never ships colour literals) -------------------------------------
// COLOR_MODE: 'invert' for snippets authored for a light page (ink is dark, paper is light), 'preserve' for items authored on a
// dark frame (light stays the theme text colour, dark the background, mid greys the dim text or surface).
const COLOR = { mode: 'invert' }
function hexToToken(hex, prop) {
  let h = hex.slice(1)
  if (h.length === 3 || h.length === 4) h = [...h].map((c) => c + c).join('')
  const r = parseInt(h.slice(0, 2), 16) / 255, g = parseInt(h.slice(2, 4), 16) / 255, b = parseInt(h.slice(4, 6), 16) / 255
  const mx = Math.max(r, g, b), mn = Math.min(r, g, b), lum = 0.2126 * r + 0.7152 * g + 0.0722 * b
  if (mx - mn > 0.25) return r >= b ? 'var(--accent)' : 'var(--main)'
  if (COLOR.mode === 'preserve') return lum < 0.12 ? 'var(--bg)' : lum < 0.4 ? 'var(--surface)' : lum < 0.85 ? 'var(--text-dim)' : 'var(--text)'
  const textual = /^(color|-webkit-text-fill-color|text-shadow|caret-color)$/.test(prop || 'color')
  // ink (dark) is the foreground colour of the theme and paper (light) its background; surfaces go the other way round
  return textual ? (lum < 0.5 ? 'var(--text)' : 'var(--bg)') : (lum < 0.5 ? 'var(--bg)' : 'var(--text)')
}
const HEX = /#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{4}|[0-9a-fA-F]{3})(?![\w-])/g
const rename = (s) => s.replace(/--hf-/g, '--mpc-').replace(/HYPERFRAMES/g, 'DECODE')
const PX = /(?<![\w.#-])(-?\d*\.?\d+)px/g
const scalePx = (s) => s.replace(PX, (m, n) => (Number(n) === 0 ? '0px' : `calc(${n} * var(--mpc-u))`))

function transformDecls(body, px = true) {
  return body.split(';').map((d) => {
    const i = d.indexOf(':')
    if (i < 0) return d
    const prop = d.slice(0, i).trim().toLowerCase()
    let val = d.slice(i + 1)
    if (prop.startsWith('--') && /^--(hf|mpc)-/.test(prop) === false) { /* foreign custom property: leave the name */ }
    val = val.replace(HEX, (h) => hexToToken(h, prop))
    if (px && !/^@/.test(prop)) val = scalePx(val)
    return d.slice(0, i) + ':' + val
  }).join(';')
}

function transformCss(css, rootSel, newRoot) {
  css = css.replace(/\/\*[\s\S]*?\*\//g, '')
  if (/@keyframes|@media|@font-face|@import|@supports/.test(css)) rej('CSS uses at-rules (keyframes/media/font-face)')
  if (/\banimation(-[a-z]+)?\s*:|\btransition(-[a-z]+)?\s*:/.test(css)) rej('CSS animates by itself (animation/transition), not on the frame clock')
  const out = []
  let i = 0
  while (i < css.length) {
    const open = css.indexOf('{', i)
    if (open < 0) break
    let depth = 1, j = open + 1
    while (j < css.length && depth) { if (css[j] === '{') depth++; else if (css[j] === '}') depth--; j++ }
    const sels = css.slice(i, open).split(',').map((s) => s.trim()).filter(Boolean)
    const body = css.slice(open + 1, j - 1)
    if (/\{/.test(body)) rej('nested CSS rule')
    const mapped = sels.map((s) => {
      if (!s.startsWith(rootSel) || /^[\w-]/.test(s.slice(rootSel.length))) rej(`CSS rule "${s}" is outside the item root`)
      return newRoot + s.slice(rootSel.length)
    })
    out.push(`${mapped.join(',\n')} {${rename(transformDecls(body))}}`)
    i = j
  }
  return out.join('\n')
}

// ---- parsing one item -------------------------------------------------------------------------------------------
function between(s, a, b) { const i = s.indexOf(a); if (i < 0) return null; const j = s.indexOf(b, i + a.length); return j < 0 ? null : s.slice(i + a.length, j) }
function parseItem(dir, id) {
  const meta = JSON.parse(read(path.join(dir, 'registry-item.json')))
  const file = meta.files.find((f) => f.path.endsWith('.html'))
  if (!file) rej('no HTML snippet')
  const src = read(path.join(dir, file.path))
  const afterHeader = src.slice(src.indexOf('-->') + 3)
  const mk = afterHeader.search(/<style|<script|<!--\s*\n?\s*Timeline/)
  const markup = (mk < 0 ? afterHeader : afterHeader.slice(0, mk)).trim()
  const styles = [...src.matchAll(/<style>([\s\S]*?)<\/style>/g)].map((m) => m[1])
  const scripts = [...src.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => m[1])
  const tiIdx = src.lastIndexOf('Timeline integration')
  if (tiIdx < 0) rej('no timeline recipe in the source (nothing to drive)')
  const ti = src.slice(src.indexOf('\n', tiIdx) + 1, src.lastIndexOf('-->'))
  return { meta, src, markup, styles, scripts, ti }
}

function parseRoot(markup) {
  const m = markup.match(/^<(\w+)([^>]*)>([\s\S]*)<\/\1>$/)
  if (!m) rej('class-based item without root markup (the effect is applied to the author\'s own elements)')
  const attrs = {}
  for (const a of m[2].matchAll(/([\w-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g)) attrs[a[1]] = a[2] ?? a[3]
  const cls = (attrs.class || '').split(/\s+/).filter(Boolean)[0]
  const sel = attrs.id && !cls ? `#${attrs.id}` : cls ? `.${cls}` : null
  if (!sel) rej('root element has no class or id')
  return { tag: m[1], attrs, inner: m[3].trim(), rootSel: sel }
}

function recordTimeline(ti, rootSel) {
  const calls = []
  const rec = (m) => (...a) => { calls.push([m, ...a]); return stub }
  const stub = { to: rec('to'), from: rec('from'), fromTo: rec('fromTo'), set: rec('set') }
  const code = ti.replace(/^\s*\/\/.*$/gm, '')
  if (/Math\.random|Date|requestAnimationFrame|setTimeout|setInterval|performance|random\(|"random"|'random'|repeat\s*:\s*-1|infinite/.test(code)) rej('timeline recipe uses randomness, wall clock or an endless repeat')
  if (/ease\s*:\s*["'](none|linear)/.test(code)) rej('timeline recipe uses a linear ease (house rule: no linear ease)')
  try { vm.runInNewContext(code, { tl: stub, startTime: 0, gsap: {}, window: {}, document: {} }, { timeout: 500 }) } catch (e) { rej(`timeline recipe does not evaluate alone: ${e.message}`) }
  const out = []
  let skipped = 0
  for (const [m, ...a] of calls) {
    const sel = a[0]
    if (typeof sel !== 'string') continue // padding such as tl.set({}, {}, 5)
    const vars = m === 'fromTo' ? [a[1], a[2], a[3]] : [null, a[1], a[2]]
    const pos = vars[2]
    if (m === 'set' || m === 'to' || m === 'from' || m === 'fromTo') { /* ok */ }
    if (typeof pos !== 'number') rej('timeline position is not a plain number')
    let sub
    if (sel === rootSel) sub = ''
    else if (sel.startsWith(rootSel + ' ')) sub = sel.slice(rootSel.length + 1)
    else { skipped++; continue }
    for (const v of [vars[0], vars[1]]) if (v && JSON.stringify(v, (k, x) => (typeof x === 'function' ? '__fn' : x)).includes('__fn')) rej('function-valued tween vars')
    if (vars[1].repeat != null && !(Number.isInteger(vars[1].repeat) && vars[1].repeat >= 0 && vars[1].repeat <= 20)) rej('tween repeat is not a small finite count')
    out.push({ m, sub, from: vars[0], to: vars[1], pos })
  }
  if (!out.length) rej(skipped ? 'timeline only targets elements outside the item root' : 'timeline recipe has no tween on the item')
  const base = Math.min(...out.map((c) => c.pos))
  for (const c of out) c.pos = Math.round((c.pos - base) * 1000) / 1000
  return out
}

function convertVars(meta) {
  const vars = {}, map = {}, enums = {}, nums = {}
  let content = null
  for (const v of meta.variables || []) {
    if (v.type === 'image') rej('image variable')
    if (v.role === 'content' && v.type === 'string') { content = v.id; continue }
    let name = snake(v.id)
    if (['at', 'duration', 'motion', 'exit'].includes(name)) name = 'item_' + name
    map[v.id] = name
    const d = { description: (v.description || v.label || v.id).replace(/\s+/g, ' ') }
    if (v.type === 'enum') {
      const opts = v.options.map((o) => (typeof o === 'object' ? o.value : o))
      Object.assign(d, { type: 'string', default: v.default, enum: opts }); enums[name] = opts
    } else if (v.type === 'number') {
      Object.assign(d, { type: 'number', default: v.default }); if (v.min != null) d.min = v.min; if (v.max != null) d.max = v.max
      nums[name] = [v.min ?? -1e6, v.max ?? 1e6]
    } else if (v.type === 'boolean') Object.assign(d, { type: 'boolean', default: v.default })
    else if (v.type === 'color' || v.type === 'string') {
      const def = typeof v.default === 'string' ? v.default.replace(HEX, (h) => hexToToken(h, 'color')) : v.default
      Object.assign(d, { type: 'string', default: def })
    } else rej(`variable type ${v.type}`)
    vars[name] = d
  }
  return { vars, map, enums, nums, content }
}

function adaptScript(scripts, rootSel, rootId) {
  const out = []
  for (let s of scripts) {
    if (!/__hyperframes|querySelector|getElementById/.test(s) && !/Math|document/.test(s)) continue
    const m = s.match(/^\s*\(function\s*\(\)\s*\{([\s\S]*)\}\)\(\);?\s*$/)
    if (!m) rej('item script is not a single function wrapper')
    s = m[1]
    s = s.replace(/(\b[\w.]+)\s*\+\s*"px"/g, '$1 * __u + "px"').replace(/"(-?\d*\.?\d+)px"/g, '__px("$1")')
    s = s.replace(/window\.__hyperframes\s*&&\s*window\.__hyperframes\.getVariables\s*\?\s*window\.__hyperframes\.getVariables\(\)\s*:\s*\{\}/g, '__vars')
    const esc = rootSel.replace(/[.#]/g, '\\$&')
    s = s.replace(new RegExp(`document\\.querySelectorAll\\(\\s*["']${esc}["']\\s*\\)`, 'g'), '[root]')
    s = s.replace(new RegExp(`document\\.querySelector\\(\\s*["']${esc}["']\\s*\\)`, 'g'), 'root')
    if (rootId) s = s.replace(new RegExp(`document\\.getElementById\\(\\s*["']${rootId}["']\\s*\\)`, 'g'), 'root')
    if (/__hyperframes|document\.(querySelector|getElementById|body|head|documentElement)|window\./.test(s)) rej('item script reaches outside the item root or the host')
    if (/Math\.random|Date|requestAnimationFrame|setTimeout|setInterval|performance|addEventListener|fetch\(/.test(s)) rej('item script uses randomness, wall clock or events')
    out.push(s)
  }
  return out.join('\n')
}

const jstr = (o) => JSON.stringify(o)
function genJs(id, cfg) {
  const defaults = { at: 0, duration: null, motion: null, exit: false }
  for (const [k, v] of Object.entries(cfg.vars)) defaults[k] = v.default
  const inverse = Object.entries(cfg.map).map(([o, n]) => `${jstr(o)}: v.${n}`).join(', ')
  const checks = [
    ...Object.entries(cfg.enums).map(([n, o]) => `P.oneOf(${jstr(id)}, ${jstr(n)}, v.${n}, ${jstr(o)});`),
    ...Object.entries(cfg.nums).map(([n, [lo, hi]]) => `P.num(${jstr(id)}, ${jstr(n)}, v.${n}, ${lo}, ${hi});`),
  ].join('\n    ')
  return `(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The target is the item root:
  // an empty element gets the default markup, an element with text keeps that text. Timeline calls are scaled by the
  // elastic plan: a longer slot becomes hold, a shorter one shrinks motion and stagger together.
  const ROOT = ${jstr('mp-c-' + id)};
  const MARKUP = ${jstr(cfg.markup)};
  const CALLS = ${jstr(cfg.calls)};
  const SPLIT = ${jstr(cfg.split)};
  const PX = /(-?\\d*\\.?\\d+)px/g;
  function scale(o, u, k) {
    const r = {};
    for (const key of Object.keys(o)) {
      const x = o[key];
      if (typeof x === "string") r[key] = x.replace(PX, (m, n) => +n * u + "px");
      else if (typeof x === "number" && (key === "x" || key === "y")) r[key] = x * u;
      else r[key] = x;
    }
    return r;
  }
  function setup(root, __vars, __u) {
    const __px = (n) => +n * __u + "px";
${cfg.script.split('\n').map((l) => '    ' + l).join('\n')}
  }
  P.define(${jstr(id)}, ${jstr(defaults)}, (tl, target, v) => {
    const root = P.one(target, ${jstr(id)});
    ${checks}
    const u = P.tokenPx(root, "w") / 1920 || 1;
    if (!root.dataset.mpCat) {
      root.dataset.mpCat = ${jstr(id)};
      root.classList.add(ROOT);
      const literal = root.textContent.trim();
      if (!root.firstElementChild && !literal && MARKUP) root.innerHTML = MARKUP;
      const vars = { ${inverse} };
${cfg.content ? `      if (literal) vars[${jstr(cfg.content)}] = literal;` : ''}
      setup(root, vars, u);
      if (SPLIT && literal && !root.querySelector("span")) {
        root.textContent = "";
        const units = SPLIT === "chars" ? Array.from(literal) : SPLIT === "lines" ? literal.split("\\n").map((x) => x.trim()).filter(Boolean) : literal.split(/\\s+/);
        for (const x of units) { const sp = document.createElement("span"); sp.textContent = x === " " ? "\\u00a0" : x; root.appendChild(sp); }
      }
    }
    const jobs = CALLS.map((c) => {
      const els = c.sub ? Array.from(root.querySelectorAll(c.sub)) : [root];
      if (!els.length) throw new Error("E_PRIM_PART ${id}: nothing matches " + c.sub + " inside the root element");
      const to = c.to, st = to.stagger;
      const stag = typeof st === "number" ? st * (els.length - 1) : st && typeof st === "object" ? (st.amount != null ? st.amount : (st.each || 0) * (els.length - 1)) : 0;
      return { c, els, end: c.pos + (to.delay || 0) + (to.duration != null ? to.duration : c.m === "set" ? 0 : 0.5) * ((to.repeat || 0) + 1) + (to.repeatDelay || 0) * (to.repeat || 0) + stag };
    });
    const p = P.plan(v, Math.max(0.1, ...jobs.map((j) => j.end)));
    const k = p.k, fr = P.frames(1);
    for (const j of jobs) {
      const { c, els } = j, at = P.q(p.at + c.pos * k);
      const to = scale(c.to, u, k);
      delete to.delay;
      if (c.to.delay) to.delay = P.q(c.to.delay * k);
      if (c.to.repeatDelay) to.repeatDelay = P.q(c.to.repeatDelay * k);
      if (c.to.duration != null) to.duration = Math.max(fr, P.q(c.to.duration * k));
      const st = c.to.stagger;
      if (typeof st === "number") to.stagger = st * k;
      else if (st && typeof st === "object") to.stagger = Object.assign({}, st, st.amount != null ? { amount: st.amount * k } : { each: (st.each || 0) * k });
      if (c.m === "set") P.setAt(tl, els, to, at);
      else if (c.m === "fromTo") tl.fromTo(els, scale(c.from, u, k), to, at);
      else tl[c.m](els, to, at);
    }
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
`
}

function sceneHtml(id, cfg) {
  const root = cfg.demo
  const back = cfg.category === 'text' ? '' : '<div class="mp-center is-centered"><p class="mp-display" style="font-size:calc(var(--fs-display)*0.6)" data-mosio-id="' + id + '/backdrop">Sample frame</p></div>'
  const stage = cfg.category === 'text' ? `<div class="mp-center is-centered"><div data-mosio-id="${id}/root">${root}</div></div>` : `${back}<div data-mosio-id="${id}/root"${cfg.rootStyle}></div>`
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <link rel="stylesheet" href="/shared/tokens.css">
  <link rel="stylesheet" href="/shared/prim.css">
  <script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
  <script src="/shared/mosio-prims.js"></script>
</head>
<body>
  <div class="mp-scene" data-mosio-id="${id}/scene">
    ${stage}
  </div>
  <script>
    const tl = gsap.timeline({ paused: true });
    MosioPrims.${camel(id)}(tl, '[data-mosio-id="${id}/root"]', { at: 0.2, duration: 2.6 });
    __mosio.timeline(tl);
  </script>
</body>
</html>
`
}

const BRAND = /hyperframes|heygen|remocn|transitions\.dev|\bhf-/i
const clean = (s, fallback) => (BRAND.test(s || '') ? fallback : (s || fallback).trim())

function convertOne(id, srcDir, src) {
  COLOR.mode = 'invert'
  const it = parseItem(srcDir, id)
  const root = parseRoot(it.markup)
  const cat = categoryOf(it.meta.tags || []) || 'overlay'
  const calls = recordTimeline(it.ti, root.rootSel)
  const cv = convertVars(it.meta)
  const newRoot = '.mp-c-' + id
  let css = it.styles.map((s) => transformCss(s, root.rootSel, newRoot)).join('\n')
  if (!it.styles.length) rej('no CSS')
  const rootStyle = root.attrs.style ? transformDecls(root.attrs.style.replace(/\s+/g, ' ')) : ''
  css = `${newRoot} { --mpc-u: calc(var(--w) / 1920); ${rootStyle.replace(/^\s*;?/, '')} }\n${css}`
  const script = adaptScript(it.scripts, root.rootSel, root.attrs.id)
  const norm = (s) => rename(s).replace(/hf-catalog-/g, 'mp-c-')
  const markup = norm(root.inner).replace(/\s*\n\s*/g, '')
  const scriptN = norm(script).replace(new RegExp(root.rootSel.replace(/[.#]/g, '\\$&').replace(/hf-catalog-/, 'mp-c-'), 'g'), newRoot)
  const callsN = JSON.parse(norm(jstr(calls)).replace(HEX, (h) => hexToToken(h, 'color')))
  const rs = ''
  const spans = [...markup.matchAll(/<span[^>]*>([^<]*)<\/span>/g)].map((m) => m[1].replace(/&nbsp;/g, ' '))
  const split = !spans.length ? null : spans.every((t) => t.length <= 1) ? 'chars' : spans.some((t) => /\s/.test(t.trim())) ? 'lines' : 'words'
  const cfg = { ...cv, calls: callsN, markup, script: scriptN.replace(HEX, (h) => hexToToken(h, 'color')), category: cat, demo: markup, rootStyle: rs, split }
  const js = genJs(id, cfg)
  if (/#[0-9a-fA-F]{3,8}\b/.test(js)) rej('colour literal left in the script')
  try { new vm.Script(js) } catch (e) { rej(`generated script does not parse: ${e.message}`) }
  if (BRAND.test(js + css + markup)) rej('source branding left in generated files')
  const n = Math.max(1, (markup.match(/<span/g) || []).length)
  const natural = Math.max(0.1, ...calls.map((c) => c.pos + (c.to.delay || 0) + (c.to.duration ?? 0.5) * ((c.to.repeat || 0) + 1) + (typeof c.to.stagger === 'number' ? c.to.stagger * (c.sub ? n - 1 : 0) : c.to.stagger?.amount || 0)))
  const kind = cat === 'transition' ? 'transition' : cat === 'text' ? 'text' : 'motion'
  const title = it.meta.title
  const summary = clean(it.meta.description, `${title}.`).replace(/\.?$/, '.')
  const ex = { text: ['per-word-rise', 'letter-cascade', 'fade'], transition: ['iris', 'shape-wipe', 'whip-pan'], overlay: ['fade', 'ken-burns', 'pop'] }[cat]
  const vars = { at: { type: 'number', default: 0, min: 0, description: 'Start time on the timeline, seconds (snapped to a frame).' },
    duration: { type: 'number|null', default: null, min: 0.1, description: 'Slot length in seconds: entrance + hold + exit. Longer than the natural motion means a longer hold, never slower motion. null = natural motion + default hold.' },
    motion: { type: 'number|null', default: null, min: 0.1, description: 'Override the natural motion length in seconds (rarely needed).' },
    exit: { type: 'boolean', default: false, description: 'Fade the root out at the end of the slot, lasting 0.6 x the entrance.' }, ...cv.vars }
  const tokens = ['bg', 'text', 'accent', 'main', 'surface'].filter((t) => new RegExp(`var\\(--${t}\\b`).test(css + js))
  const man = {
    schema: 'mosio.primitive/1', id, title, kind, version: '0.1.0', summary,
    api: `MosioPrims.${camel(id)}(tl, target, vars)`,
    target: cat === 'text' ? 'One element holding the text (literal in the HTML), or an empty element for the default sample.' : 'One element: empty (it gets the default markup) or holding the item\'s own markup.',
    parts: [], vars,
    timing: { natural_s: Math.round(natural * 100) / 100, elastic: true, rule: 'The motion keeps its natural length; a longer `duration` becomes hold. A slot shorter than the motion shrinks motion and stagger by one factor. Exit = fade over 0.6 x entrance.' },
    eases: 'as authored for the item (GSAP eases, no linear)', tokens,
    use_when: { text: ['headlines and short lines that need a styled entrance', 'a distinct look for a hook or a section title'], transition: ['moving between two scenes with a visible treatment', 'a beat that needs a stronger cut than a fade'], overlay: ['a treatment over the whole frame', 'ambient depth or a finishing layer on top of a scene'] }[cat],
    avoid_when: { text: ['long paragraphs', 'text that must be readable from the first frame'], transition: ['scenes that already change by another transition', 'more than once every few seconds'], overlay: ['frames full of small text that must stay crisp', 'when a plain fade does the job'] }[cat],
    pairs_with: ex,
    usage: `MosioPrims.${camel(id)}(tl, '[data-mosio-id="shop/item"]', { at: 0.3, duration: 3 })`,
    example: 'scene.html',
    golden: { scene_frames: 90, frames: [12, 45, 73], size: [640, 360], tolerance: { mean_abs: 2.0, outlier_share: 0.005 } },
    licence: `${src.licence}; converted from the source item with changes (see THIRD_PARTY_NOTICES.md).`,
    source: { origin: src.origin, path: `${src.upstreamDir}/${id}`, licence: src.licence, commit: src.commit, changes: 'Converted to the engine primitive format: frame-clock plan, theme tokens, namespaced CSS, seeded/determinism rules.' },
  }
  return { man, js, css, scene: sceneHtml(id, { ...cfg, demo: markup || title, category: cat, rootStyle: '' }) }
}

// ---- mount mode: self-contained sub-compositions (own markup, CSS and a script that registers a paused timeline) ------
// The item is mounted unchanged inside a stage with the short side at 1080 px (scaled to the target), its script runs against a
// scoped document (ids resolve inside the item) with the item's variables, and the timeline it registers is nested into the
// caller's timeline, time-scaled when the slot is shorter than the item.
const ALLOW_GL = { on: false }
const ALLOWED_LICENCES = /^(MIT|Apache-2\.0|ISC|BSD-[23]-Clause)$/
const BLOCK_KIND = { typography: 'text', captions: 'text', transitions: 'transition', data: 'data', 'data-viz': 'data', ui: 'structure', 'ui-blocks': 'structure', layout: 'structure', social: 'structure', ai: 'structure', compositions: 'structure', templates: 'structure' }
const NEUTRAL = (s) => s.replace(/__hyperframes/g, '__mpHost').replace(/--hf-/g, '--mpc-').replace(/\bhf-/g, 'mpc-').replace(/hyperframes|heygen|remocn|remotion|usemosio/gi, 'source')
const FONT_STACK = /(["'])(?:[^"'\n]*,\s*)?(?:system-ui|sans-serif|serif|monospace|ui-monospace|ui-sans-serif)(?:[^"'\n]*)\1/g
const GENERIC_FONT_LITERAL = /^[A-Z"'][\w "'-]*,\s*(system-ui|sans-serif|serif|monospace|ui-monospace|Georgia|Menlo|'Courier)/

function parseBlock(dir, id) {
  const meta = JSON.parse(read(path.join(dir, 'registry-item.json')))
  const file = (meta.files || []).find((f) => f.path.endsWith('.html'))?.path || `${id}.html`
  if (!fs.existsSync(path.join(dir, file))) rej('no HTML file')
  const src = read(path.join(dir, file))
  const nc = src.replace(/<!--[\s\S]*?-->/g, '')
  const tpl = nc.match(/<template>([\s\S]*)<\/template>/)
  let body = tpl ? tpl[1] : (nc.match(/<body[^>]*>([\s\S]*)<\/body>/) || [])[1]
  if (!body) rej('no template or body')
  const styles = [...body.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1])
  const scripts = [...body.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)].map((m) => ({ attrs: m[1], text: m[2] }))
  for (const s of scripts) {
    const sm = s.attrs.match(/src="([^"]+)"/)
    if (sm && !/\/gsap@[\d.]+\/dist\/(gsap|CustomEase)\.min\.js$/.test(sm[1])) rej(`loads an external script (${sm[1].split('/').slice(-1)[0]})`)
  }
  const inline = scripts.filter((s) => !/src=/.test(s.attrs)).map((s) => s.text).join('\n')
  let markup = body.replace(/<style[^>]*>[\s\S]*?<\/style>/g, '').replace(/<script[\s\S]*?<\/script>/g, '').replace(/<link[^>]*>/g, '').trim()
  const rm = markup.match(/^<(div|section|main)\b([^>]*)>([\s\S]*)<\/\1>$/)
  if (!rm) rej('no single outer element holding the item')
  const attrs = {}
  for (const a of rm[2].matchAll(/([\w:-]+)\s*=\s*"([^"]*)"/g)) attrs[a[1]] = a[2]
  return { meta, styles, script: inline, inner: rm[3].trim(), attrs, rootId: attrs.id || 'root' }
}

function checkBlock(b) {
  const all = b.script + '\n' + b.styles.join('\n') + '\n' + b.inner
  if (/webgl|OffscreenCanvas/i.test(all) && !ALLOW_GL.on) { const e = new Reject('WebGL (handled in the GL batch)'); e.defer = true; throw e }
  if (/Math\.random|Date\.now|new Date|performance\.now|requestAnimationFrame|setTimeout|setInterval|crypto\./.test(b.script)) rej('script uses randomness, wall clock or timers')
  if (/repeat\s*:\s*-1|\binfinite\b/.test(b.script + b.styles.join(''))) rej('endless repeat or infinite CSS animation')
  if (/<(img|video|audio|iframe|source)\b|url\(\s*["']?(https?:|data:|\/|\.)/i.test(b.inner + b.styles.join('') + b.script) || /["'(][^"'()\s]*\.(png|jpe?g|webp|gif|svg|mp4|webm|mp3|wav|woff2?|ttf|otf)["')]/i.test(b.inner + b.styles.join('') + b.script)) rej('needs an external asset (image, media or font file)')
  if (/\bfetch\(|XMLHttpRequest|import\(|localStorage|addEventListener|MutationObserver|ResizeObserver|IntersectionObserver/.test(b.script)) rej('script uses the network, storage or browser events')
  for (const x of b.script.matchAll(/ease\s*:\s*["'](none|linear)["']/g)) if (!/onUpdate/.test(b.script.slice(Math.max(0, x.index - 220), x.index + 220))) rej('a linear ease outside a frame clock (house rule: no linear ease)')
  if (!/__timelines/.test(b.script)) rej('the item registers no timeline')
  if (/parseInt\([^;]*?,\s*16\)|hexToRgb|hex2rgb|\+\s*["'][0-9a-fA-F]{2}["']|\.slice\(1\)|\{3\}\|\[0-9a-f\]\{6\}/i.test(b.script)) rej('script does math on hex colour strings (colours are theme tokens here)')
  if (/(^|[\s:(,])-?[\d.]+(vw|vh|vmin|vmax)\b/.test(b.styles.join(''))) rej('CSS uses viewport units')
  if (/@keyframes|@font-face|@media|@supports|@import/.test(b.styles.join(''))) rej('CSS uses at-rules (keyframes, font-face, media)')
  if (/\banimation(-[a-z]+)?\s*:(?!\s*none)|\btransition(-[a-z]+)?\s*:(?!\s*none)/.test(b.styles.join(''))) rej('CSS animates by itself, not on the frame clock')
}

function scopeCss(css, id, rootId) {
  css = css.replace(/\/\*[\s\S]*?\*\//g, '')
  const pre = `.mp-c-${id}`
  const out = []
  let i = 0
  while (i < css.length) {
    const open = css.indexOf('{', i)
    if (open < 0) break
    let depth = 1, j = open + 1
    while (j < css.length && depth) { if (css[j] === '{') depth++; else if (css[j] === '}') depth--; j++ }
    const body = css.slice(open + 1, j - 1)
    if (/\{/.test(body)) rej('nested CSS rule')
    const sels = css.slice(i, open).split(',').map((s) => s.trim()).filter(Boolean).map((s) => {
      const rr = '#' + rootId
      if (s === rr || (s.startsWith(rr) && !/^[\w-]/.test(s.slice(rr.length)))) return pre + ' .mp-cr' + s.slice(rr.length)
      if (/^(html|body|:root)(?![\w-])/.test(s)) return pre + ' .mp-cr' + s.replace(/^(html|body|:root)/, '')
      return `${pre} ${s}`
    })
    out.push(`${sels.join(',\n')} {${rename(transformDecls(body, false))}}`)
    i = j
  }
  return out.join('\n')
}

function adaptBlockScript(s) {
  s = s.replace(/gsap\.registerPlugin\(\s*CustomEase\s*\);?/g, '')
  if (/registerPlugin/.test(s)) rej('script registers a GSAP plugin that the engine does not ship')
  s = s.replace(HEX, (h) => hexToToken(h, 'color'))
  s = s.replace(FONT_STACK, (m) => (GENERIC_FONT_LITERAL.test(m.slice(1, -1)) || /,/.test(m) ? '"var(--font-body)"' : m))
  return NEUTRAL(s)
}

function genBlockJs(id, cfg) {
  const defaults = { at: 0, duration: null, motion: null, exit: false }
  for (const [k, v] of Object.entries(cfg.vars)) defaults[k] = v.default
  const inverse = Object.entries(cfg.map).map(([o, n]) => `${jstr(o)}: v.${n}`).join(', ')
  const checks = [
    ...Object.entries(cfg.enums).map(([n, o]) => `P.oneOf(${jstr(id)}, ${jstr(n)}, v.${n}, ${jstr(o)});`),
    ...Object.entries(cfg.nums).map(([n, [lo, hi]]) => `if (v.${n} != null) P.num(${jstr(id)}, ${jstr(n)}, v.${n}, ${lo}, ${hi});`),
  ].join('\n    ')
  return `(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = ${jstr('mp-c-' + id)};
  const NATURAL = ${cfg.natural};
  const MARKUP = ${jstr(cfg.markup)};
  const ATTRS = ${jstr(cfg.attrs)};
  const ROOT_ID = ${jstr(cfg.rootId)};
  function item(document, window, CustomEase) {
${cfg.script.split('\n').map((l) => '    ' + l).join('\n')}
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\\d/gi, ""))) throw new Error("E_PRIM_ITEM ${id}: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\\d*\\.?\\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM ${id}: custom ease has no curve");
      const bz = (a, b, c, d, t) => { const u = 1 - t; return u * u * u * a + 3 * u * u * t * b + 3 * u * t * t * c + t * t * t * d; };
      const fn = (p) => {
        if (p <= 0) return 0;
        if (p >= 1) return 1;
        let s = segs[segs.length - 1];
        for (const g of segs) if (p <= g[6]) { s = g; break; }
        let lo = 0, hi = 1;
        for (let k = 0; k < 32; k++) { const mid = (lo + hi) / 2; if (bz(s[0], s[2], s[4], s[6], mid) < p) lo = mid; else hi = mid; }
        return bz(s[1], s[3], s[5], s[7], (lo + hi) / 2);
      };
      if (name) gsap.registerEase(name, fn);
      return fn;
    },
  };
  function scoped(stage, real) {
    const find = (sel) => stage.querySelector(sel);
    return {
      getElementById: (x) => (x === ROOT_ID ? stage : stage.querySelector("#" + x.replace(/([^\\w-])/g, "\\\\$1"))),
      querySelector: (s) => (stage.matches(s) ? stage : find(s)),
      querySelectorAll: (s) => (stage.matches(s) ? [stage].concat(Array.from(stage.querySelectorAll(s))) : stage.querySelectorAll(s)),
      createElement: (t) => real.createElement(t), createElementNS: (n, t) => real.createElementNS(n, t), createTextNode: (t) => real.createTextNode(t),
      createDocumentFragment: () => real.createDocumentFragment(), createTreeWalker: (...a) => real.createTreeWalker(...a), createRange: () => real.createRange(), createComment: (t) => real.createComment(t),
      body: stage, documentElement: stage, fonts: real.fonts, head: stage,
    };
  }
  P.define(${jstr(id)}, ${jstr(defaults)}, (tl, target, v) => {
    const root = P.one(target, ${jstr(id)});
    ${checks}
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET ${id}: the target is already mounted");
    root.dataset.mpCat = ${jstr(id)};
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { ${inverse} };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM ${id}: " + e.message + " @" + String(e.stack).split("\\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART ${id}: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT ${id}: " + e.message + " @" + String(e.stack).split("\\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
`
}

function convertBlockItem(id, dir, ctx) {
  COLOR.mode = 'preserve'
  const b = parseBlock(dir, id)
  checkBlock(b)
  const m = b.meta
  const lic = m.license || ctx.licence
  if (!ALLOWED_LICENCES.test(lic || '')) rej(`licence ${lic || 'unknown'} is not Apache-2.0, MIT, ISC or BSD`)
  const cv = convertVars(m)
  // the item reads its content variables itself, so they are plain string vars here
  for (const v of m.variables || []) if (v.role === 'content' && v.type === 'string' && !cv.vars[snake(v.id)]) {
    const n = snake(v.id); cv.map[v.id] = n; cv.vars[n] = { description: (v.description || v.label || v.id).replace(/\s+/g, ' ').slice(0, 300), type: 'string', default: typeof v.default === 'string' ? v.default.replace(HEX, (h) => hexToToken(h, 'color')) : v.default ?? '' }
  }
  cv.content = null
  const css = NEUTRAL(b.styles.map((s) => scopeCss(s, id, b.rootId)).join('\n'))
  const pre = `.mp-c-${id}`
  const head = `${pre} { position: absolute; inset: 0; overflow: hidden; pointer-events: none; }\n${pre} .mp-cw { position: absolute; left: 0; top: 0; transform-origin: 0 0; }\n${pre} .mp-cr { position: absolute; inset: 0; font-family: var(--font-body); }\n`
  const markup = NEUTRAL(b.inner.replace(HEX, (h) => hexToToken(h, 'color')).replace(/\s*\n\s*/g, ' '))
  const natural = Number(b.attrs['data-duration'] || m.duration || 3)
  const attrs = {}
  for (const k of ['data-composition-id', 'data-duration', 'data-fps', 'data-width', 'data-height']) if (b.attrs[k]) attrs[k] = b.attrs[k]
  const script = adaptBlockScript(b.script)
  const cfg = { ...cv, natural, markup, attrs, script, rootId: b.rootId }
  const js = genBlockJs(id, cfg)
  if (/#[0-9a-fA-F]{3,8}\b/.test(js)) rej('colour literal left in the script')
  try { new vm.Script(js) } catch (e) { rej(`generated script does not parse: ${e.message}`) }
  const gen = js + css + markup
  if (/hyperframes|heygen|remocn|remotion|\bhf-/i.test(gen)) rej('source branding left in generated files')
  const cat = m.category || 'motion-graphics'
  const kind = BLOCK_KIND[cat] || 'motion'
  const title = m.title || id
  const summary = clean(m.description, `${title}.`).replace(/\.?$/, '.')
  const frames = Math.min(450, Math.ceil(natural * 30) + 15)
  const vars = { at: { type: 'number', default: 0, min: 0, description: 'Start time on the timeline, seconds (snapped to a frame).' },
    duration: { type: 'number|null', default: null, min: 0.1, description: 'Slot length in seconds. null = the natural length. Shorter than the natural length plays the item faster; longer holds its last frame.' },
    motion: { type: 'number|null', default: null, min: 0.1, description: 'Override the natural motion length in seconds (rarely needed).' },
    exit: { type: 'boolean', default: false, description: 'Fade the whole item out at the end of the slot.' }, ...cv.vars }
  const tokens = ['bg', 'text', 'accent', 'main', 'surface', 'text-dim'].filter((t) => new RegExp(`var\\(--${t}\\b`).test(css + js + markup))
  const pairs = { text: ['per-word-rise', 'letter-cascade', 'fade'], transition: ['iris', 'shape-wipe', 'whip-pan'], data: ['count-up', 'bar-chart-reveal', 'fade'], structure: ['rise', 'pop', 'fade'], motion: ['fade', 'ken-burns', 'pop'] }[kind]
  const lim = (a) => (Array.isArray(a) && a.length ? a.map((x) => NEUTRAL(String(x))) : null)
  const man = {
    schema: 'mosio.primitive/1', id, title, kind, version: '0.1.0', summary, api: `MosioPrims.${camel(id)}(tl, target, vars)`,
    target: 'One full-frame element (position: absolute; inset: 0 in the scene), left empty: the item builds its own markup inside it.',
    parts: [], vars,
    timing: { natural_s: natural, elastic: true, rule: 'The item plays at its natural length; a longer `duration` holds the last frame, a shorter one plays it faster by one factor. Exit = fade over 0.6 x the natural length.' },
    eases: 'as authored for the item', tokens,
    use_when: lim(m.useWhen) || ['a ready-made look for this effect inside a scene'],
    avoid_when: lim(m.avoidWhen) || ['when a plain fade or rise does the job'],
    pairs_with: pairs,
    usage: `MosioPrims.${camel(id)}(tl, '[data-mosio-id="shop/item"]', { at: 0.3 })`,
    example: 'scene.html',
    golden: { scene_frames: frames, frames: [Math.round(frames * 0.15), Math.round(frames * 0.5), Math.round(frames * 0.85)], size: [640, 360], tolerance: { mean_abs: 2.0, outlier_share: 0.005 } },
    licence: `${lic}; converted from the source item with changes (see THIRD_PARTY_NOTICES.md).`,
    source: { origin: m.source?.repo || ctx.origin, path: m.source?.path || `${ctx.upstreamDir}/${id}`, licence: lic, commit: m.source?.commit || ctx.commit, ...(m.author ? { author: m.author } : {}), catalogue_item: `${ctx.catalogue}/${id}`, changes: 'Converted to the engine primitive format: mounted in a scaled stage, theme tokens for colours and fonts, namespaced CSS, nested timeline.' },
  }
  const scene = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <link rel="stylesheet" href="/shared/tokens.css">
  <link rel="stylesheet" href="/shared/prim.css">
  <script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
  <script src="/shared/mosio-prims.js"></script>
</head>
<body>
  <div class="mp-scene" data-mosio-id="${id}/scene">
    <div data-mosio-id="${id}/root"></div>
  </div>
  <script>
    const tl = gsap.timeline({ paused: true });
    MosioPrims.${camel(id)}(tl, '[data-mosio-id="${id}/root"]', { at: 0.1 });
    __mosio.timeline(tl);
  </script>
</body>
</html>
`
  return { man, js, css: head + css, scene }
}


const HF = { origin: 'https://github.com/heygen-com/hyperframes', commit: '1071ff35a7ba803decfc1a6f8fcf810009e83018', licence: 'Apache-2.0', upstreamDir: 'registry', catalogue: 'registry' }
const T3 = ['typography', 'ui', 'ui-blocks', 'ai', 'layout', 'data', 'data-viz']
const SMALL = ['remotion-scenes-port', 'remotion-ui-port', 'magicui-port', 'animata-port', 'fancy-port', 'kokonutui-port', 'eldoraui-port', 'motion-primitives-port', 'cult-ui-port', 'onda-port']
const portOf = (m) => (m.tags || []).find((t) => t.endsWith('-port')) || 'own'
const BATCH_NAMES = { 2: 'HyperFrames, remaining items', 3: 'remocn typography, UI and data', 4: 'remocn transitions, captions, filters and other looks', 5: 'smaller MIT libraries', 6: 'WebGL items and shaders', 7: 'animated icons' }

/** candidates of a block batch: [{id, dir, ctx, src}] */
function candidates(src, batch) {
  const out = [], seen = new Set()
  const add = (rel, ctx, pick) => {
    const root = path.join(src, rel)
    if (!fs.existsSync(root)) return
    for (const id of fs.readdirSync(root).sort()) {
      const dir = path.join(root, id)
      if (!fs.existsSync(path.join(dir, 'registry-item.json'))) continue
      const m = JSON.parse(read(path.join(dir, 'registry-item.json')))
      const verdict = pick(id, m)
      if (verdict === false) continue
      out.push({ id, dir, meta: m, ctx: { ...ctx, catalogue: rel }, verdict })
    }
  }
  const gl = batch === 6
  const isIcon = (id) => id.startsWith('icon-')
  const notIcon = (id, m, f) => !isIcon(id) && f(m)
  const own = (m) => portOf(m) === 'own'
  if (batch === 2) {
    add('registry/components', HF, () => true)
    add('registry/blocks', HF, () => true)
    add('blocks/components', { origin: HF.origin, licence: 'Apache-2.0', commit: HF.commit, upstreamDir: 'registry/blocks' }, (id, m) => portOf(m) === 'hyperframes-port' && !isIcon(id))
  } else if (batch === 3 || batch === 4) add('blocks/components', {}, (id, m) => notIcon(id, m, (m) => (portOf(m) === 'remocn-port' && m.category !== 'shaders') || SMALL.includes(portOf(m))))
  else if (batch === 5) add('blocks/components', {}, (id, m) => notIcon(id, m, (m) => SMALL.includes(portOf(m)) || portOf(m) === 'codepen-port'))
  else if (batch === 6) add('blocks/components', {}, (id, m) => !isIcon(id) && !own(m) && portOf(m) !== 'codepen-port')
  else if (batch === 7) add('blocks/components', {}, (id) => isIcon(id))
  return { out, gl }
}

function convertSet({ src, batch, only, report }) {
  const have = new Set(existingIds())
  const prior = new Set()
  for (let b = 1; b < batch; b++) {
    const f = path.join(REPO, 'scripts', 'catalogue', `batch${b}-report.json`)
    if (fs.existsSync(f)) { const r = JSON.parse(read(f)); for (const k of ['converted', 'skipped_duplicate', 'rejected', 'excluded']) for (const x of r[k] || []) prior.add(typeof x === 'string' ? x : x.id) }
  }
  const overlap = JSON.parse(read(path.join(REPO, 'scripts', 'catalogue', 'overlap.json')))
  const { out, gl } = candidates(src, batch)
  ALLOW_GL.on = gl
  const rep = { batch, name: BATCH_NAMES[batch], converted: [], skipped_duplicate: [], rejected: [], excluded: [], deferred: [], sources: {} }
  const primCss = read(path.join(PRIMS, 'shared', 'prim.css'))
  const ids = new Set()
  for (const c of out) {
    const { id, dir, meta, ctx } = c
    if (only && !only.includes(id)) continue
    if (ids.has(id) || prior.has(id)) continue
    ids.add(id)
    if (EXCLUDED(id)) { rep.excluded.push({ id, reason: 'brand or trademark imitation' }); continue }
    if (portOf(meta) === 'codepen-port') { rep.rejected.push({ id, reason: "licence rests on CodePen's blanket terms; the pen author's own licence is not verifiable from the source" }); continue }
    const ov = overlap[id]
    if (ov && !/^(new|partial|recipe)/.test(ov)) { rep.skipped_duplicate.push({ id, same_as: ov, reason: 'behaves like an existing primitive' }); continue }
    if (have.has(id) || DUPES[id]) { rep.skipped_duplicate.push({ id, same_as: DUPES[id]?.[0] || id, reason: 'id already exists' }); continue }
    try {
      let r
      try { r = convertBlockItem(id, dir, { ...ctx, licence: meta.license || ctx.licence }) } catch (e) {
        if (!(e instanceof Reject) || !/no template or body/.test(e.message) || !ctx.catalogue.startsWith('registry/components')) throw e
        r = convertOne(id, dir, { origin: HF.origin, commit: HF.commit, licence: HF.licence, upstreamDir: 'registry/components' })
      }
      if (primCss.includes(`.mp-c-${id}`)) rej('class collision with prim.css')
      const o = path.join(PRIMS, id)
      fs.mkdirSync(o, { recursive: true })
      fs.writeFileSync(path.join(o, 'primitive.json'), JSON.stringify(r.man, null, 2) + '\n')
      fs.writeFileSync(path.join(o, `${id}.js`), r.js)
      fs.writeFileSync(path.join(o, 'prim.css'), `/* ${id}: converted, see primitive.json source */\n${r.css}\n`)
      fs.writeFileSync(path.join(o, 'scene.html'), r.scene)
      rep.converted.push(id)
      const k = r.man.source.origin
      rep.sources[k] = (rep.sources[k] || 0) + 1
    } catch (e) {
      if (!(e instanceof Reject)) throw new Error(`${id}: ${e.stack}`)
      if (e.defer) rep.deferred.push(id); else rep.rejected.push({ id, reason: e.message })
    }
  }
  if (report) fs.writeFileSync(report, JSON.stringify(rep, null, 2) + '\n')
  return rep
}

function existingIds() { return fs.readdirSync(PRIMS, { withFileTypes: true }).filter((d) => d.isDirectory() && fs.existsSync(path.join(PRIMS, d.name, 'primitive.json'))).map((d) => d.name) }

function convert({ src, batch, only, report }) {
  const cats = BATCHES[batch]
  if (!cats) throw new Error(`unknown batch ${batch}`)
  const S = SOURCES.registry
  const licence = read(path.join(src, 'registry', 'LICENSE'))
  if (!/Apache License\s+Version 2\.0/.test(licence)) throw new Error('source licence is not Apache-2.0')
  const root = path.join(src, S.dir)
  const have = new Set(existingIds())
  const rep = { batch, source: S, converted: [], skipped_duplicate: [], rejected: [], excluded: [], deferred: [] }
  const primCss = read(path.join(PRIMS, 'shared', 'prim.css'))
  for (const id of fs.readdirSync(root).sort()) {
    if (only && !only.includes(id)) continue
    const dir = path.join(root, id)
    if (!fs.existsSync(path.join(dir, 'registry-item.json'))) continue
    const meta = JSON.parse(read(path.join(dir, 'registry-item.json')))
    const cat = categoryOf(meta.tags || [])
    if (EXCLUDED(id)) { rep.excluded.push({ id, reason: 'brand or trademark imitation' }); continue }
    if (!cat || !cats.includes(cat)) { rep.deferred.push(id); continue }
    if (DUPES[id]) { rep.skipped_duplicate.push({ id, same_as: DUPES[id][0], reason: DUPES[id][1] }); continue }
    if (have.has(id)) { rep.skipped_duplicate.push({ id, same_as: id, reason: 'id already exists' }); continue }
    try {
      const r = convertOne(id, dir, S)
      if (primCss.includes(`.mp-c-${id}`)) rej('class collision with prim.css')
      const out = path.join(PRIMS, id)
      fs.mkdirSync(out, { recursive: true })
      fs.writeFileSync(path.join(out, 'primitive.json'), JSON.stringify(r.man, null, 2) + '\n')
      fs.writeFileSync(path.join(out, `${id}.js`), r.js)
      fs.writeFileSync(path.join(out, 'prim.css'), `/* ${id}: converted, see primitive.json source */\n${r.css}\n`)
      fs.writeFileSync(path.join(out, 'scene.html'), r.scene)
      rep.converted.push(id)
    } catch (e) {
      if (!(e instanceof Reject)) throw new Error(`${id}: ${e.stack}`)
      rep.rejected.push({ id, reason: e.message })
    }
  }
  if (report) fs.writeFileSync(report, JSON.stringify(rep, null, 2) + '\n')
  return rep
}

function prune(ids, reason, report) {
  const rep = JSON.parse(read(report))
  for (const id of ids) {
    fs.rmSync(path.join(PRIMS, id), { recursive: true, force: true })
    rep.converted = rep.converted.filter((x) => x !== id)
    rep.rejected.push({ id, reason })
  }
  fs.writeFileSync(report, JSON.stringify(rep, null, 2) + '\n')
  return rep
}

function main(argv) {
  const [cmd, ...rest] = argv
  const pos = [], f = {}
  for (let i = 0; i < rest.length; i++) { if (rest[i].startsWith('--')) f[rest[i].slice(2)] = rest[++i]; else pos.push(rest[i]) }
  const sum = (r) => ({ converted: r.converted.length, skipped_duplicate: r.skipped_duplicate?.length, rejected: r.rejected.length, excluded: r.excluded?.length, deferred: r.deferred?.length })
  if (cmd === 'convert') {
    const r = Number(f.batch) >= 2 ? convertSet({ src: f.src, batch: Number(f.batch), only: f.only?.split(','), report: f.report }) : convert({ src: f.src, batch: Number(f.batch), only: f.only?.split(','), report: f.report })
    console.log(JSON.stringify({ ...sum(r), rejects: r.rejected }, null, 1))
  } else if (cmd === 'prune') console.log(JSON.stringify(sum(prune(pos[0].split(','), f.reason || 'failed validation', f.report))))
  else { console.error('usage: convert-catalogue.mjs convert --src DIR --batch N [--only a,b] [--report FILE] | prune IDS --report FILE'); process.exitCode = 2 }
}
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try { main(process.argv.slice(2)) } catch (e) { console.error(e.message); process.exitCode = 1 }
}
