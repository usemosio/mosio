#!/usr/bin/env node
// Golden-frame test for the motion primitives (run where `mosio` works, i.e. in a sandbox).
//   node scripts/prim-golden.mjs --gallery DIR --out DIR [--update] [--only a,b]
// For every primitive: render its 3 manifest frames from the gallery project with `mosio frames`, then compare them
// with primitives/<id>/golden/fNNN.png. --update writes the goldens to OUT/goldens/<id>/fNNN.png instead (copy them to primitives/<id>/golden/). Tolerance (per manifest): mean absolute
// channel difference <= mean_abs (0-255) and share of pixels with any channel off by more than 24 <= outlier_share.
import fs from 'node:fs'
import path from 'node:path'
import zlib from 'node:zlib'
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { manifests, ROOT } from './prim.mjs'

/** Minimal PNG decoder: 8-bit, non-interlaced, gray / gray+alpha / RGB / RGBA. Returns {w, h, rgb: Uint8Array(w*h*3)}. */
export function decodePng(buf) {
  if (buf.readUInt32BE(0) !== 0x89504e47) throw new Error('not a PNG')
  let p = 8, w = 0, h = 0, depth = 0, ctype = 0, interlace = 0
  const idat = []
  while (p < buf.length) {
    const len = buf.readUInt32BE(p), type = buf.toString('latin1', p + 4, p + 8), body = buf.subarray(p + 8, p + 8 + len)
    if (type === 'IHDR') { w = body.readUInt32BE(0); h = body.readUInt32BE(4); depth = body[8]; ctype = body[9]; interlace = body[12] }
    else if (type === 'IDAT') idat.push(body)
    else if (type === 'IEND') break
    p += 12 + len
  }
  const ch = { 0: 1, 2: 3, 4: 2, 6: 4 }[ctype]
  if (!ch || depth !== 8 || interlace) throw new Error(`unsupported PNG (color type ${ctype}, depth ${depth}, interlace ${interlace})`)
  const raw = zlib.inflateSync(Buffer.concat(idat)), stride = w * ch, px = Buffer.alloc(h * stride)
  for (let y = 0; y < h; y++) {
    const f = raw[y * (stride + 1)], src = raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1)), o = y * stride
    for (let x = 0; x < stride; x++) {
      const a = x >= ch ? px[o + x - ch] : 0, b = y ? px[o - stride + x] : 0, c = x >= ch && y ? px[o - stride + x - ch] : 0
      let v = src[x]
      if (f === 1) v += a; else if (f === 2) v += b; else if (f === 3) v += (a + b) >> 1
      else if (f === 4) { const pp = a + b - c, pa = Math.abs(pp - a), pb = Math.abs(pp - b), pc = Math.abs(pp - c); v += pa <= pb && pa <= pc ? a : pb <= pc ? b : c }
      px[o + x] = v & 255
    }
  }
  const rgb = new Uint8Array(w * h * 3)
  for (let i = 0; i < w * h; i++) {
    if (ch >= 3) { rgb[i * 3] = px[i * ch]; rgb[i * 3 + 1] = px[i * ch + 1]; rgb[i * 3 + 2] = px[i * ch + 2] }
    else { const g = px[i * ch]; rgb[i * 3] = rgb[i * 3 + 1] = rgb[i * 3 + 2] = g }
  }
  return { w, h, rgb }
}

export function diffImages(a, b) {
  if (a.w !== b.w || a.h !== b.h) return { ok: false, reason: `size ${a.w}x${a.h} vs ${b.w}x${b.h}`, mean_abs: Infinity, outlier_share: 1 }
  let sum = 0, out = 0
  for (let i = 0; i < a.w * a.h; i++) {
    let m = 0
    for (let c = 0; c < 3; c++) { const d = Math.abs(a.rgb[i * 3 + c] - b.rgb[i * 3 + c]); sum += d; if (d > m) m = d }
    if (m > 24) out++
  }
  return { mean_abs: sum / (a.w * a.h * 3), outlier_share: out / (a.w * a.h) }
}

function main() {
  const a = process.argv.slice(2), get = (k) => { const i = a.indexOf(k); return i < 0 ? null : a[i + 1] }
  const gallery = get('--gallery'), out = get('--out'), update = a.includes('--update'), only = get('--only')?.split(',')
  if (!gallery || !out) { console.error('usage: prim-golden.mjs --gallery DIR --out DIR [--update] [--only a,b]'); process.exit(2) }
  fs.mkdirSync(out, { recursive: true })
  const report = []
  let failed = 0
  for (const m of manifests()) {
    if (only && !only.includes(m.id)) continue
    const dir = path.join(out, 'frames', m.id)
    fs.rmSync(dir, { recursive: true, force: true })
    const r = spawnSync('mosio', ['frames', gallery, '--scene', m.id, '--frames', m.golden.frames.join(','), '--png-dir', dir], { encoding: 'utf8', maxBuffer: 1 << 26 })
    if (r.status !== 0) { failed++; report.push({ id: m.id, ok: false, error: (r.stderr || r.stdout || '').slice(0, 600) }); continue }
    for (const f of m.golden.frames) {
      const name = `f${String(f).padStart(3, '0')}.png`, got = path.join(dir, `${m.id}-${String(f).padStart(5, '0')}.png`)
      const gold = path.join(ROOT, m.id, 'golden', name)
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
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main()
