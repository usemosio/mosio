// Render the ORIGINAL items the way apps/web/public/blocks/gallery.js does (template mounted in a stage, scripts run in
// order, timeline seeked to whole frames at 30 fps). Usage: node orig.mjs SAMPLE_DIR OUT_DIR CHROME
import { chromium } from 'playwright-core'
import fs from 'node:fs'
const [, , SAMPLE, OUT, CHROME] = process.argv
const S = JSON.parse(fs.readFileSync(`${SAMPLE}/sample.json`, 'utf8'))
const FR = [0.1, 0.3, 0.5, 0.7, 0.9]
const gal = fs.readFileSync(`${SAMPLE}/gallery.js`, 'utf8')
const m = gal.match(/var PLAYER = (function \(\) \{[\s\S]*?\n  \});\n  var PLAYER_SRC/)
const PLAYER_SRC = '(' + m[1] + ')();'
const json = (o) => JSON.stringify(o).replace(/</g, '\\u003c')
const browser = await chromium.launch({ executablePath: CHROME, args: ['--no-sandbox', '--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--hide-scrollbars'] })
const results = {}
for (const it of S.items) {
  const t0 = Date.now()
  const dir = `${OUT}/${it.id}`; fs.mkdirSync(dir, { recursive: true })
  try {
    const html = fs.readFileSync(`${SAMPLE}/items/${it.id}/${it.id}.html`, 'utf8')
    const tpl = html.slice(html.search(/<template[^>]*>/) + html.match(/<template[^>]*>/)[0].length, html.lastIndexOf('</template>'))
    let defs = []; try { defs = JSON.parse((html.match(/data-composition-variables='([^']*)'/) || html.match(/data-composition-variables="([^"]*)"/) || [0, '[]'])[1].replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&')) } catch {}
    const vars = Object.assign({}, Object.fromEntries(defs.map((d) => [d.id, d.default])), it.vars)
    const frames = Math.max(1, Math.round(it.du * 30))
    const cfg = { id: 'p', name: it.id, W: it.W, H: it.H, duration: it.du, start: 0, autoplay: false, report: false }
    const doc = '<!doctype html><html><head><meta charset="utf-8"><style>html,body{margin:0;height:100%;overflow:hidden;background:transparent}#hf-stage{position:absolute;left:0;top:0;width:' + it.W + 'px;height:' + it.H + 'px;overflow:hidden;background:' + it.bg + ';transform-origin:0 0}#hf-mount{position:absolute;inset:0}</style><script>window.__CFG=' + json(cfg) + ';window.__timelines={};window.__hyperframes={getVariables:function(){return ' + json(vars) + '}};window.addEventListener("message",function(e){var m=e.data||{};if(m.hf==="ready")window.__ready=1;if(m.hf==="error")(window.__errs=window.__errs||[]).push(m.message)});</script></head><body><div id="hf-stage"><div id="hf-mount"></div>' + it.x + '</div><template id="hf-tpl">' + tpl + '</template><script>' + PLAYER_SRC + '</script></body></html>'
    const page = await browser.newPage({ viewport: { width: it.W, height: it.H }, deviceScaleFactor: 1 })
    await page.setContent(doc, { waitUntil: 'load' })
    await page.waitForFunction('window.__ready===1 || (window.__errs&&window.__errs.length)', null, { timeout: 40000 })
    const errs = await page.evaluate('window.__errs||[]')
    const fonts = await page.evaluate(() => { const o = []; document.fonts.forEach((f) => o.push(f.family + ' ' + f.status)); return o })
    const seek = async (f) => { await page.evaluate((f) => { postMessage({ hf: 'seek', f }, '*') }, f); await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))) }
    const marks = FR.map((x) => Math.min(frames - 1, Math.round(x * frames)))
    const have = new Set(marks)
    for (let f = 0; f < frames; f++) {
      const want5 = have.has(f), want10 = f % 3 === 0
      if (!want5 && !want10) continue
      await seek(f)
      if (want5) await page.screenshot({ path: `${dir}/t${f}.png` })
      if (want10) await page.screenshot({ path: `${dir}/f${String(f / 3).padStart(5, '0')}.jpg`, type: 'jpeg', quality: 88 })
    }
    results[it.id] = { ok: true, frames, marks, errs, fonts, ms: Date.now() - t0 }
    await page.close()
  } catch (e) { results[it.id] = { ok: false, err: String(e).slice(0, 300), ms: Date.now() - t0 } }
  console.log(it.id, JSON.stringify(results[it.id]).slice(0, 200))
  fs.writeFileSync(`${OUT}/orig.json`, JSON.stringify(results, null, 1))
}
await browser.close()
