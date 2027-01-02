// node tests/quick/pages.mjs <directory>
// Writes the pages of tests/quick.sh: for every kind of finding of src/check.rs, pages where what causes it comes at
// frame 12 and goes again at frame 24 of 36, in each way a page can bring it about (WAYS); pages where it comes from
// another element than the one it is found on; and pages that change a tree of such elements at random in every frame.
// One directory each: s.html, and `finding`, the text that has to be in what the page is refused for. Prints the names.
import { mkdirSync, writeFileSync } from 'node:fs';
const out = process.argv[2];
const PNG = 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';
const svg = (inside, attrs = '') => `<svg width="120" height="80" viewBox="0 0 120 80" ${attrs}>${inside}</svg>`;
const rect = '<rect id="t" x="10" y="10" width="60" height="40" fill="#0af"/>';
const filter = '<filter id="f"><feGaussianBlur stdDeviation="2"/></filter>';
const light = (units) => `<filter id="t"${units}><feDiffuseLighting lighting-color="#fff"><fePointLight x="20" y="20" z="30"/></feDiffuseLighting></filter>`;

// What a declaration on #t causes: [name, the page with #t, the declarations, the finding]. Some ask for what is round
// #t or in it: there the finding is another element's.
const BOX = '<div id="t">some words in a box</div>';
const CSS = [
  ['columns', BOX, 'column-count:2', 'css: columns'],
  ['contain', BOX, 'contain:size', 'css: contain'],
  ['text-overflow', BOX, 'text-overflow:"x"', 'css: text-overflow'],
  ['list-style-image', '<ul><li id="t">one</li></ul>', `list-style-image:url(${PNG})`, 'css: list-style-image'],
  ['list-style-type', '<ul><li id="t">one</li></ul>', 'list-style-type:hebrew', 'css: list-style-type'],
  ['empty-cells', '<table><tr><td id="t">a</td></tr></table>', 'empty-cells:hide', 'css: empty-cells'],
  ['border-image', BOX, `border:4px solid red;border-image-source:url(${PNG})`, null],
  ['border-image-repeat', BOX, 'border-image-repeat:round', null],
  ['border-image-outset', BOX, 'border-image-outset:5px', null],
  ['border-image-width', BOX, 'border-image-width:3', null],
  ['-webkit-box-reflect', BOX, '-webkit-box-reflect:below 4px linear-gradient(transparent,#000)', null],
  ['offset-path', BOX, 'offset-path:path("M0 0 L50 50") content-box', 'css: offset-path'],
  ['offset-path-round-parent', '<div id="t"><p style="offset-path:border-box">p</p></div>', 'border-radius:9px', 'css: offset-path'],
  ['svg-3d', svg(rect), 'transform:rotateX(30deg)', 'css: transform set by CSS on an element inside <svg>'],
  ['svg-rotate', svg(rect), 'rotate:x 30deg', 'css: rotate set by CSS on an element inside <svg>'],
  ['svg-filter', svg(rect), 'filter:blur(2px) brightness(2)', 'css: filter set by CSS on an element inside <svg>'],
  ['svg-filter-turned', `<div id="t">${svg(`${filter}<rect filter="url(#f)" width="50" height="50" fill="red"/>`)}</div>`, 'transform:rotateX(30deg)', 'svg: a filter in a drawing turned in 3D'],
  ['non-scaling', svg('<g transform="scale(2 1)"><path id="t" d="M5 5L50 50" stroke="red"/></g>'), 'vector-effect:non-scaling-stroke', 'svg: non-scaling-stroke'],
  ['filter-inline', `${svg(filter)}<p><span id="t">words</span></p>`, 'filter:url(#f)', 'css: filter: url()'],
  ['backdrop-url', `${svg(filter)}${BOX}`, 'backdrop-filter:url(#f)', 'css: filter: url()'],
  ['marker-inside', '<ol class="red"><li id="t">one</li></ol>', 'list-style-position:inside', null],
  ['legend', '<fieldset id="t" style="display:none"><legend>l</legend></fieldset>', 'display:block !important', "css: a fieldset's <legend>"],
  ['subgrid-names', '<div style="display:grid;grid-template-columns:1fr 1fr"><div id="t" style="display:grid;grid-column:span 2"><p>a</p></div></div>', 'grid-template-columns:subgrid [a] [b]', 'css: a subgrid'],
  ['subgrid-baseline-parent', '<div id="t" style="display:grid;grid-template-columns:1fr 1fr"><div style="display:grid;grid-column:span 2;grid-template-columns:subgrid"><p>a</p></div></div>', 'align-items:baseline', 'css: a subgrid'],
  ['subgrid-child', '<div style="display:grid;grid-template-columns:1fr 1fr"><div style="display:grid;grid-column:span 2;grid-template-columns:subgrid"><p id="t">a</p></div></div>', 'grid-column-start:name', 'css: a subgrid'],
  ['content-image', BOX, `content:url(${PNG})`, 'css: an image in `content`'],
  ['clamp-right', '<div id="t" class="clamp">some words that are longer than the two lines of this box, by far, and then more</div>', 'text-align:right', null],
  ['clamp-box-in-line', '<div class="clamp">some <b id="t">words</b> that are longer than two lines</div>', 'display:inline-block', 'css: line-clamp around a box'],
  ['placed-in-inline', '<p><span id="t">a <i style="position:absolute;left:5px;top:5px">b</i></span></p>', 'position:relative', null],
  ['placed-in-inline-above', '<p><span id="t">a <em><u><i style="position:absolute;left:5px;top:5px">b</i></u></em></span></p>', 'position:relative', null],
  ['placed-itself', '<p><span style="position:relative">a <i id="t" style="position:absolute">b</i></span></p>', 'left:5px', null],
  ['writing-mode', BOX, 'writing-mode:vertical-rl', null],
  ['writing-mode-sizes', '<div id="t">some <b style="font-size:30px">large</b> words</div>', 'writing-mode:vertical-rl', 'css: writing-mode'],
  ['hyphens', '<div id="t" lang="hu">some words in a box</div>', 'hyphens:auto', 'css: hyphens'],
  ['z-inline', '<p><span id="t">words</span></p>', 'position:relative;z-index:2', null],
  ['z-inline-cut', '<p><span id="t">words <b style="display:block">in a block</b></span></p>', 'position:relative;z-index:2', 'css: z-index on a positioned inline element with a block'],
  ['blend-inline-cut', '<p><span id="t">words <b style="display:block">in a block</b></span></p>', 'mix-blend-mode:multiply', 'css: mix-blend-mode on an inline element'],
  ['clone-justified', '<p style="text-align:justify"><span id="t">words</span></p>', 'box-decoration-break:clone', 'css: box-decoration-break'],
  ['caption', '<table><tbody><tr><td>a</td></tr></tbody></table><div id="t">c</div>', 'display:table-caption', null],
  ['collapsed', '<table style="border-collapse:collapse"><tr><td>a</td></tr></table><table id="t" style="border-collapse:collapse"><tr><td>a</td></tr></table>', 'border:3px dashed red', null],
  ['row-turned', '<table><tr id="t"><td>a</td></tr></table>', 'rotate:10deg', 'css: rotate, scale or filter on a table row'],
  ['clamp-alone', BOX, 'line-clamp:2', null],
  ['rtl-ellipsis', '<div id="t" style="direction:rtl;overflow:hidden">some words</div>', 'text-overflow:ellipsis', 'css: text-overflow: ellipsis in right-to-left'],
  ['no-font', BOX, 'font-family:Nowhere', 'font: no font file'],
  ['tab', '<pre id="t" style="white-space:normal">a\tb</pre>', 'white-space:pre !important', 'text: a tab after other text'],
  ['hidden', BOX, 'content-visibility:hidden', 'css: content-visibility: hidden'],
  ['use-var', `<div id="t">${svg('<defs><g id="g" style="--c:red"><rect width="40" height="40" style="fill:var(--c)"/></g></defs><use href="#g" style="--c:blue"/>')}</div>`, '--c:lime', null],
  ['hinted-3d', '<div style="will-change:transform" class="grow"><p id="t">a</p></div>', 'transform:rotateY(20deg)', 'css: will-change: transform with'],
  ['hinted', '<div class="grow" id="t"><p style="transform:rotateY(20deg)">a</p></div>', 'will-change:transform', 'css: will-change: transform with'],
  // nothing is found in these; they are here for what a scan has to remember
  ['shown', '<div id="t"><ul><li>a</li></ul></div>', 'display:none', null],
  ['plain', BOX, 'color:red', null],
];
// What an attribute of #t causes: [name, page, attribute, value, finding].
const ATTRIBUTES = [
  ['grading', `<img id="t" src="${PNG}" width="40" height="40">`, 'data-color-grading', '{"a":1}', 'data-color-grading'],
  ['svg-var', svg('<linearGradient id="t"><stop offset="0"/></linearGradient>'), 'x1', 'var(--a)', 'svg: var()'],
  ['marker-arc', svg('<marker id="m" markerWidth="4" markerHeight="4"><rect width="4" height="4"/></marker><path id="t" marker-mid="url(#m)" d="M5 5L9 9L40 40"/>'), 'd', 'M5 5A9 9 0 0 1 40 40L50 50', 'svg: markers on a path'],
  ['marker-pieces', svg('<marker id="m" markerWidth="4" markerHeight="4"><rect width="4" height="4"/></marker><path id="t" d="M5 5L9 9M20 20L40 40"/>'), 'marker-end', 'url(#m)', 'svg: markers on a path'],
  ['light', svg(`${light('')}<rect filter="url(#t)" width="60" height="60" fill="red"/>`), 'primitiveUnits', 'objectBoundingBox', 'svg: a light in a filter'],
  ['filter-turned', `<div style="transform:rotateX(30deg)">${svg(filter + rect)}</div>`, 'filter', 'url(#f)', 'svg: a filter in a drawing turned in 3D'],
  ['clip-path', `${svg('<clipPath id="c"><text id="u">a</text><path id="t" d="M0 0H50V50Z"/></clipPath>')}<div style="clip-path:url(#c)">some words</div>`, 'clip-path', 'url(#c)', null],
  ['style', BOX, 'style', 'column-count:2', 'css: columns'],
  ['style-hidden', BOX, 'style', 'color:red;content-visibility : hidden', 'css: content-visibility: hidden'],
  ['first-letter', '<div id="t"><b>some</b> words</div>', 'class', 'letter', 'css: ::first-letter'],
  ['lang', '<div id="t" style="hyphens:auto" lang="zz">some words</div>', 'lang', 'hu', 'css: hyphens'],
  ['id', `${svg('<clipPath id="t"><path d="M0 0H50V50Z"/></clipPath>')}<div style="clip-path:url(#c)">some words</div>`, 'id', 'c', null],
];
// What is found as soon as it is there: [name, page, finding]. #t is what comes and goes.
const THERE = [
  ['iframe', '<iframe id="t"></iframe>', 'element: iframe'], ['object', '<object id="t"></object>', 'element: object'], ['embed', '<embed id="t">', 'element: embed'],
  ['input', '<input id="t">', 'element: form control (input)'], ['select', '<select id="t"><option>a</option></select>', 'element: form control (select)'],
  ['textarea', '<textarea id="t"></textarea>', 'element: form control (textarea)'], ['marquee', '<marquee id="t">a</marquee>', 'element: marquee'],
  ['input-twice', '<input><input id="t">', 'element: form control (input)'],
  ['ruby', '<ruby>a<rt id="t">b</rt></ruby>', "css: a fieldset's <legend> or ruby"],
  ['foreign', svg('<foreignObject width="50" height="50"><p id="t">a</p></foreignObject>'), 'svg: <foreignObject>'],
  ['clamp-picture', `<div class="clamp">some words <img id="t" src="${PNG}" width="9" height="9"> in two lines</div>`, 'css: line-clamp around a box'],
  ['marker-content', '<ul class="signs"><li id="t">one</li></ul>', 'css: a picture as the content of ::marker'],
  ['before-image', '<p class="before" id="t">a</p>', 'css: an image in `content`'],
  ['beside-hint', '<p class="hint" id="t">a</p>', null],
];
// Other text in #t: [name, page, text, finding].
const TEXTS = [
  ['glyph', BOX, 'a \u{10fffd} b', 'font: no glyph'],
  ['tab', '<pre id="t">ab</pre>', 'a\tb', 'text: a tab after other text'],
  ['vertical', '<div id="t" style="writing-mode:vertical-rl;text-orientation:upright">AB</div>', 'some \u4e2d words', 'css: writing-mode'],
  ['foreign', svg('<foreignObject width="50" height="50" id="t"> </foreignObject>'), 'a', 'svg: <foreignObject>'],
];
// Sheets that say something by themselves: [name, text, finding].
const SHEETS = [
  ['style-query', '@container style(--a: 1){p{color:red}}', 'css: @container style(..)'],
  ['hidden', '#t{content-visibility:hidden}', 'css: content-visibility: hidden (#t)'],
  ['hidden-later', '.late{content-visibility:hidden}', 'css: content-visibility: hidden (.late)'],
];

const important = (css) => css.replace(/;(?!base64)/g, ' !important;').replace(/$/, css.endsWith('!important') ? '' : ' !important');
// The ways a declaration comes to #t, as the script that turns it on and off.
const WAYS = {
  inline: (css) => `const was = t.getAttribute('style') || ''; to = (on) => t.setAttribute('style', on ? was + ';' + ${JSON.stringify(css)} : was);`,
  class: (css) => [`.it{${important(css)}}`, `to = (on) => t.classList.toggle('it', on);`],
  above: (css) => [`.up #t{${important(css)}}`, `to = (on) => root.classList.toggle('up', on);`],
  beside: (css) => [`[data-up] ~ #root #t{${important(css)}}`, `to = (on) => on ? lead.setAttribute('data-up', '') : lead.removeAttribute('data-up');`],
  sheet: (css) => `const s = document.createElement('style'); s.textContent = ${JSON.stringify(`#t{${important(css)}}`)}; to = (on) => on ? document.head.appendChild(s) : s.remove();`,
  text: (css) => `to = (on) => { late.textContent = on ? ${JSON.stringify(`#t{${important(css)}}`)} : '#t{}'; };`,
  data: (css) => `to = (on) => { late.firstChild.data = on ? ${JSON.stringify(`#t{${important(css)}}`)} : '#t{}'; };`,
  node: (css) => `const n = document.createTextNode(${JSON.stringify(`#t{${important(css)}}`)}); to = (on) => on ? late.appendChild(n) : n.remove();`,
};
// The ways #t itself comes.
const COMES = {
  insert: `const p = t.parentNode, next = t.nextSibling; t.remove(); to = (on) => on ? p.insertBefore(t, next) : t.remove();`,
  html: `const p = t.parentNode, all = p.innerHTML; t.remove(); const less = p.innerHTML; to = (on) => { p.innerHTML = on ? all : less; };`,
  show: `to = (on) => { root.style.display = on ? 'block' : 'none'; };`,
  move: `const away = document.createElement('div'); away.style.display = 'none'; root.parentNode.appendChild(away); const p = t.parentNode, next = t.nextSibling; away.appendChild(t); to = (on) => on ? p.insertBefore(t, next) : away.appendChild(t);`,
};

const names = [];
function page(name, finding, body, script, css = '') {
  const dir = `${out}/${name}`;
  mkdirSync(dir, { recursive: true });
  writeFileSync(`${dir}/finding`, finding || '');
  writeFileSync(`${dir}/s.html`, `<!doctype html><html><head><meta charset="utf-8"><style>
*{margin:0;padding:0;box-sizing:border-box}html,body{width:320px;height:180px;overflow:hidden;background:#101018}
#root{width:320px;height:180px;overflow:hidden;font-family:"Inter";font-weight:700;color:#fff;font-size:16px}
.clamp{width:150px;display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden}
.red li::marker{color:red}.signs li::marker{content:url(${PNG})}.before::before{content:url(${PNG})}.hint::after{content:"a";will-change:transform}.letter::first-letter{color:red}
${css}</style><style id="late">#t{}</style></head><body><div id="lead"></div><div id="root">${body}<p id="other">and more</p></div>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script>
const $ = (i) => document.getElementById(i), t = $('t'), root = $('root'), lead = $('lead'), late = $('late');
let to, every = () => {}, on = false;
${script}
const tl = gsap.timeline({ paused: true });
// something moves in every frame, so that every frame is looked at
tl.to('#other', { x: 90, duration: 1.2, ease: 'none', onUpdate() {
  const f = Math.round(tl.time() * 30), now = f >= 12 && f < 24;
  if (now !== on && to) { on = now; to(on); }
  every(f);
} }, 0);
if (document.querySelector('.grow')) tl.fromTo('.grow', { scale: 1 }, { scale: 37, duration: 1.2, ease: 'none' }, 0);
window.__timelines = { main: tl }; if (window.__mosio) __mosio.timeline(tl);</script></body></html>`);
  names.push(name);
}

for (const [name, body, css, finding] of CSS) {
  for (const [way, make] of Object.entries(WAYS)) {
    // (a filter in an element's own style is drawn)
    const found = name === 'svg-filter' && way === 'inline' ? null : finding;
    const made = make(css), [rule, script] = Array.isArray(made) ? made : ['', made];
    page(`css-${name}-${way}`, found, body, script, rule);
  }
  // it is there from the start, and the element comes
  // (the timeline does not scale a #t that is not there when it is made)
  for (const [way, script] of Object.entries(COMES)) page(`css-${name}-${way}`, name === 'hinted' && /insert|html/.test(way) ? null : finding, body, script, `#t{${important(css)}}`);
}
for (const [name, body, attribute, value, finding] of ATTRIBUTES) {
  const set = `const had = t.getAttribute(${JSON.stringify(attribute)}); to = (on) => on ? t.setAttribute(${JSON.stringify(attribute)}, ${JSON.stringify(value)}) : had === null ? t.removeAttribute(${JSON.stringify(attribute)}) : t.setAttribute(${JSON.stringify(attribute)}, had);`;
  page(`attribute-${name}`, finding, body, set);
  page(`attribute-${name}-insert`, finding, body, `t.setAttribute(${JSON.stringify(attribute)}, ${JSON.stringify(value)}); ${COMES.insert}`);
}
for (const [name, body, finding] of THERE) for (const [way, script] of Object.entries(COMES)) page(`there-${name}-${way}`, finding, body, script);
for (const [name, body, text, finding] of TEXTS) {
  page(`text-${name}-all`, finding, body, `const was = t.textContent; to = (on) => { t.textContent = on ? ${JSON.stringify(text)} : was; };`);
  page(`text-${name}-data`, finding, body, `const was = t.firstChild.data; to = (on) => { t.firstChild.data = on ? ${JSON.stringify(text)} : was; };`);
  page(`text-${name}-node`, finding, body, `const n = document.createTextNode(${JSON.stringify(text)}); to = (on) => on ? t.appendChild(n) : n.remove();`);
}
for (const [name, text, finding] of SHEETS) {
  const also = name === 'hidden-later' ? `late.textContent = ${JSON.stringify(text)}; to = (on) => t.classList.toggle('late', on);` : null;
  page(`sheet-${name}-all`, finding, BOX, also || `to = (on) => { late.textContent = on ? ${JSON.stringify(text)} : ''; };`);
  if (also) continue;
  page(`sheet-${name}-data`, finding, BOX, `to = (on) => { late.firstChild.data = on ? ${JSON.stringify(text)} : '#t{}'; };`);
  page(`sheet-${name}-node`, finding, BOX, `const n = document.createTextNode(${JSON.stringify(text)}); to = (on) => on ? late.appendChild(n) : n.remove();`);
  page(`sheet-${name}-move`, finding, BOX, `const n = document.createTextNode(${JSON.stringify(text)}); t.appendChild(n); to = (on) => (on ? late : t).appendChild(n);`);
  page(`sheet-${name}-sheet`, finding, BOX, `const s = document.createElement('style'); s.textContent = ${JSON.stringify(text)}; to = (on) => on ? document.head.appendChild(s) : s.remove();`);
}

// At random, from a seed: in every frame a few elements get or lose a declaration, a class or an attribute, move, go or
// come back, or get other text. Nothing is expected of these but that the scans agree.
const pieces = [...CSS.map((c) => c[1]), ...ATTRIBUTES.map((a) => a[1]), ...THERE.map((a) => a[1])].map((h) => h.replace(/ id="t"/g, ''));
const styles = CSS.map((c) => c[2].replace(/ !important/g, ''));
for (let seed = 1; seed <= 28; seed++) {
  // (with these the engine itself stops, in blitz-dom's resolve, which asks for an element that is gone)
  if ([3, 11, 20, 22].includes(seed)) continue;
  page(`random-${seed}`, null, '<div id="t"></div>', `
let s = ${seed * 7919}; const rnd = (n) => { s = (s * 1103515245 + 12345) % 2147483648; return Math.floor(s / 65536) % n; };
const pieces = ${JSON.stringify(pieces)}, styles = ${JSON.stringify(styles)}, gone = [];
for (let i = 0; i < 12; i++) { const d = document.createElement('div'); d.innerHTML = pieces[rnd(pieces.length)]; t.appendChild(d); }
const all = () => [...t.querySelectorAll('*')], any = () => { const a = all(); return a[rnd(a.length)] || t; };
every = (f) => { if (f % 7 === 6) return; for (let i = 0; i < 4; i++) { const e = any(); switch (rnd(9)) {
  case 0: case 1: e.setAttribute('style', styles[rnd(styles.length)]); break;
  case 2: e.removeAttribute('style'); break;
  case 3: e.setAttribute('class', ['clamp', 'red', 'signs', 'before', 'hint', 'letter', ''][rnd(7)]); break;
  case 4: e.style.display = e.style.display === 'none' ? '' : 'none'; break;
  case 5: { const to = any(); if (!e.contains(to)) to.appendChild(e); break; }
  case 6: gone.push(e); e.remove(); break;
  case 7: if (gone.length) { const g = gone.splice(rnd(gone.length), 1)[0], to = any(); if (!g.contains(to)) to.appendChild(g); } break;
  case 8: late.textContent = '#t ' + e.tagName.toLowerCase() + '{' + styles[rnd(styles.length)] + '}'; break;
} } };`);
}
console.log(names.join('\n'));
