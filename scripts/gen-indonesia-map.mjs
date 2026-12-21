#!/usr/bin/env node
// Regenerates the province shapes inside primitives/indonesia-map/indonesia-map.js from Natural Earth admin-1 data.
//   node scripts/gen-indonesia-map.mjs ne_10m_admin_1_states_provinces.geojson [primitives/indonesia-map/indonesia-map.js]
// Source, version and the simplification are recorded in primitives/indonesia-map/README.md. Plain Node, no dependencies.
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const [src, dst = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'primitives', 'indonesia-map', 'indonesia-map.js')] = process.argv.slice(2)
if (!src) { console.error('usage: gen-indonesia-map.mjs GEOJSON [TARGET.js]'); process.exit(2) }

const EPS = 0.04          // Douglas-Peucker tolerance, degrees (about 4 km)
const MIN_AREA = 0.012    // islands below this area (square degrees, about 150 km2) are dropped, except a province's largest ring
const W = 1000            // map width in svg units
const lonL = 94.8, lonR = 141.2, latT = 6.2, latB = -11.2
const S = W / (lonR - lonL), H = Math.round((latT - latB) * S)
const px = ([lon, lat]) => [(lon - lonL) * S, (latT - lat) * S]

function dp(pts, eps) {
  if (pts.length < 3) return pts
  const keep = new Uint8Array(pts.length); keep[0] = keep[pts.length - 1] = 1
  const st = [[0, pts.length - 1]]
  while (st.length) {
    const [a, b] = st.pop(); let md = 0, mi = -1
    const [ax, ay] = pts[a], [bx, by] = pts[b], dx = bx - ax, dy = by - ay, L = dx * dx + dy * dy
    for (let i = a + 1; i < b; i++) {
      const [x, y] = pts[i]
      const t = L ? Math.max(0, Math.min(1, ((x - ax) * dx + (y - ay) * dy) / L)) : 0
      const d = Math.hypot(x - (ax + t * dx), y - (ay + t * dy))
      if (d > md) { md = d; mi = i }
    }
    if (md > eps) { keep[mi] = 1; st.push([a, mi], [mi, b]) }
  }
  return pts.filter((_, i) => keep[i])
}
const area = (r) => { let s = 0; for (let i = 0; i < r.length - 1; i++) s += r[i][0] * r[i + 1][1] - r[i + 1][0] * r[i][1]; return s / 2 }
const centroid = (r) => {
  let a = 0, cx = 0, cy = 0
  for (let i = 0; i < r.length - 1; i++) { const f = r[i][0] * r[i + 1][1] - r[i + 1][0] * r[i][1]; a += f; cx += (r[i][0] + r[i + 1][0]) * f; cy += (r[i][1] + r[i + 1][1]) * f }
  return a ? [cx / (3 * a), cy / (3 * a)] : r[0]
}
const r1 = (x) => Math.round(x * 10) / 10

const gj = JSON.parse(fs.readFileSync(src, 'utf8'))
const feats = gj.features.filter((f) => f.properties.iso_a2 === 'ID')
const provinces = feats.map((f) => {
  const polys = f.geometry.type === 'Polygon' ? [f.geometry.coordinates] : f.geometry.coordinates
  const rings = polys.map((p) => p[0]).map((r) => ({ a: Math.abs(area(r)), r }))
  rings.sort((x, y) => y.a - x.a)
  const kept = rings.filter((x, i) => i === 0 || x.a >= MIN_AREA)
  const out = kept.map(({ r }) => dp(r, EPS).map(px)).filter((r) => r.length >= 4)
  const main = out[0], c = centroid(main)
  const d = out.map((r) => 'M' + r.map((p) => r1(p[0]) + ' ' + r1(p[1])).join('L') + 'Z')
  return { id: f.properties.iso_3166_2, n: f.properties.name, c: [r1(c[0]), r1(c[1])], d, x: c[0] }
}).sort((a, b) => a.x - b.x).map(({ x, ...p }) => p)
if (provinces.length !== 33) { console.error('expected 33 provinces, got ' + provinces.length); process.exit(1) }
const data = JSON.stringify({ w: W, h: H, p: provinces })
let js = fs.readFileSync(dst, 'utf8')
const re = /\/\*DATA\*\/[\s\S]*?\/\*END\*\//
if (!re.test(js)) { console.error('markers /*DATA*/ ... /*END*/ not found in ' + dst); process.exit(1) }
js = js.replace(re, () => '/*DATA*/' + data + '/*END*/')
fs.writeFileSync(dst, js)
console.log(JSON.stringify({ provinces: provinces.length, rings: provinces.reduce((n, p) => n + p.d.length, 0), data_bytes: data.length, w: W, h: H }))
