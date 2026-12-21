#!/usr/bin/env node
// Motion check from frame hashes: where does a scene stand still?
//   mosio frames P --scene S --frames all -o hashes.json
//   node $SK/scripts/spans.mjs hashes.json [--fps 30] [--min 15]
// Prints JSON: spans of identical consecutive frames of at least --min frames, the first and last frame that
// changed, and the share of frames that differ from the one before. A static span is normal during a hold of
// text; it is a defect when nothing else in the scene moves for long, or when it ends the film.
import fs from 'node:fs'
const a = process.argv.slice(2)
const file = a.find((x) => !x.startsWith('--'))
const opt = (k, d) => { const i = a.indexOf(k); return i >= 0 ? Number(a[i + 1]) : d }
if (!file) { console.error('usage: spans.mjs hashes.json [--fps N] [--min N]'); process.exit(2) }
const fps = opt('--fps', 30), min = opt('--min', 15)
const h = JSON.parse(fs.readFileSync(file, 'utf8')).frames
const spans = []
let start = 0, first = -1, last = -1, changed = 0
for (let i = 1; i <= h.length; i++) {
  if (i < h.length && h[i] === h[i - 1]) continue
  if (i - start >= min) spans.push({ from: start, to: i - 1, frames: i - start, seconds: +((i - start) / fps).toFixed(2) })
  if (i < h.length) { changed++; if (first < 0) first = i; last = i }
  start = i
}
const r = (n) => +(n / fps).toFixed(2)
console.log(JSON.stringify({
  frames: h.length, seconds: r(h.length),
  first_change_frame: first, first_change_s: first < 0 ? null : r(first),
  last_change_frame: last, static_tail_s: last < 0 ? r(h.length) : r(h.length - 1 - last),
  changing_share: +(changed / Math.max(1, h.length - 1)).toFixed(3),
  static_spans: spans,
}, null, 1))
