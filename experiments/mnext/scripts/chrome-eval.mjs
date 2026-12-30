// chrome-eval.mjs <project dir> <scene.html> <lib dir> <js>: what Chromium answers for an expression on the scene.
// The scene is served as /scenes/s.html, /_lib/ from the lib dir, everything else from the project, as mnext does.
import { createRequire } from 'module'; import fs from 'fs'; import path from 'path';
const { chromium } = createRequire(import.meta.url)('playwright');
const [proj, scene, lib, js] = process.argv.slice(2);
const b = await chromium.launch(); const p = await b.newPage({ viewport: { width: 1280, height: 720 } });
await p.route('**/*', (r) => {
  const u = new URL(r.request().url());
  const f = u.pathname === '/scenes/s.html' ? scene : u.pathname.startsWith('/_lib/') ? path.join(lib, u.pathname.slice(6)) : path.join(proj, u.pathname);
  fs.existsSync(f) ? r.fulfill({ body: fs.readFileSync(f), contentType: f.endsWith('.html') ? 'text/html' : f.endsWith('.js') ? 'text/javascript' : undefined }) : r.fulfill({ status: 404, body: '' });
});
await p.goto('http://mosio.local/scenes/s.html'); await p.evaluate(() => document.fonts.ready);
console.log(await p.evaluate(js)); await b.close();
