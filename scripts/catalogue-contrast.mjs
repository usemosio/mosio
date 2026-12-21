#!/usr/bin/env node
// Frame contrast check for converted primitives, from their golden stills (run in a sandbox, no browser needed).
//   node scripts/catalogue-contrast.mjs ID,ID,...      prints "ID<TAB>reason" for every item that fails
// Per still: the background is the most common colour, content is every pixel that differs from it. An item fails when no still shows
// content (blank), or when, in every still that has content, the 99.8th percentile WCAG contrast ratio of the content against the
// background stays below 1.8 (content there but practically invisible: dark text on a dark frame, light on light).
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { decodePng } from './prim-golden.mjs'
const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', 'primitives')
const lin = (c) => { c /= 255; return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4 }
const lum = (r, g, b) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
function still(file) {
  const { w, h, rgb } = decodePng(fs.readFileSync(file))
  const count = new Map()
  for (let i = 0; i < w * h; i++) { const k = ((rgb[i * 3] >> 3) << 10) | ((rgb[i * 3 + 1] >> 3) << 5) | (rgb[i * 3 + 2] >> 3); count.set(k, (count.get(k) || 0) + 1) }
  let bk = 0, bc = 0
  for (const [k, c] of count) if (c > bc) { bk = k; bc = c }
  const br = ((bk >> 10) & 31) << 3, bg = ((bk >> 5) & 31) << 3, bb = (bk & 31) << 3, bl = lum(br, bg, bb)
  const ratios = []
  for (let i = 0; i < w * h; i++) {
    const r = rgb[i * 3], g = rgb[i * 3 + 1], b = rgb[i * 3 + 2]
    if (Math.abs(r - br) + Math.abs(g - bg) + Math.abs(b - bb) <= 24) continue
    const l = lum(r, g, b)
    ratios.push((Math.max(l, bl) + 0.05) / (Math.min(l, bl) + 0.05))
  }
  ratios.sort((a, b) => a - b)
  return { share: ratios.length / (w * h), p95: ratios.length ? ratios[Math.floor(ratios.length * 0.998)] : 1 }
}
for (const id of (process.argv[2] || '').split(',').filter(Boolean)) {
  const dir = path.join(ROOT, id, 'golden')
  const files = fs.existsSync(dir) ? fs.readdirSync(dir).filter((f) => f.endsWith('.png')) : []
  if (!files.length) { console.log(`${id}\tcontrast: no golden stills`); continue }
  const s = files.map((f) => still(path.join(dir, f))).filter((x) => x.share >= 0.001)
  if (!s.length) console.log(`${id}\tcontrast: blank in every still`)
  else if (s.every((x) => x.p95 < 1.8)) console.log(`${id}\tcontrast: content is practically invisible (99.8th percentile contrast ratio ${Math.max(...s.map((x) => x.p95)).toFixed(2)})`)
}
