#!/usr/bin/env node
// Geometry check on top of `mosio preview`: the inspector cannot see a label that sits in the margin, two
// texts that touch, or text that overflows its own box on a still. This reads the boxes of every still.
//   mosio preview P --scene S --frames 0,30,60 > preview.json
//   node $SK/scripts/boxes.mjs preview.json --size 1920x1080 [--margin 96]
// Reports, per still: visible text boxes closer than --margin to an edge, text that overflows its box, and
// pairs of visible text boxes whose rectangles overlap. Judge each one by eye; a deliberate overlap is fine.
import fs from 'node:fs'
const a = process.argv.slice(2)
const file = a.find((x) => !x.startsWith('--'))
const get = (k) => { const i = a.indexOf(k); return i >= 0 ? a[i + 1] : undefined }
const size = get('--size'), margin = Number(get('--margin') ?? 96)
if (!file || !size) { console.error('usage: boxes.mjs preview.json --size WxH [--margin PX]'); process.exit(2) }
const [W, H] = size.split('x').map(Number)
const doc = JSON.parse(fs.readFileSync(file, 'utf8'))
const out = []
for (const s of doc.stills || []) {
  const t = (s.boxes || []).filter((b) => b.visible && b.text)
  for (const b of t) {
    const { x, y, width: w, height: h } = b.rect
    const side = []
    if (x < margin) side.push('left'); if (y < margin) side.push('top')
    if (x + w > W - margin) side.push('right'); if (y + h > H - margin) side.push('bottom')
    if (side.length) out.push({ scene: s.scene, frame: s.frame, id: b.id, issue: 'inside-margin', sides: side, rect: [x, y, w, h].map(Math.round) })
    if (b.text_overflow) out.push({ scene: s.scene, frame: s.frame, id: b.id, issue: 'text-overflow' })
  }
  for (let i = 0; i < t.length; i++) for (let j = i + 1; j < t.length; j++) {
    const p = t[i].rect, q = t[j].rect
    const ix = Math.min(p.x + p.width, q.x + q.width) - Math.max(p.x, q.x)
    const iy = Math.min(p.y + p.height, q.y + q.height) - Math.max(p.y, q.y)
    if (ix > 8 && iy > 8) out.push({ scene: s.scene, frame: s.frame, id: t[i].id, other: t[j].id, issue: 'text-boxes-overlap', overlap_px: [Math.round(ix), Math.round(iy)] })
  }
}
console.log(JSON.stringify({ ok: out.length === 0, size: [W, H], margin, findings: out }, null, 1))
