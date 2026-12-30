#!/usr/bin/env node
// Builds both projects from the one design in src/.
//   node tools/build.mjs                                  projects/mosio and projects/hyperframes
//   node tools/build.mjs --out DIR [--numbers FILE] [--scene ID] [--no-audio] [--word NEW]
//     --scene ID    a project with that scene alone and no transitions (per-scene timing)
//   node tools/build.mjs --hard [--out DIR]               projects/hard/mosio and projects/hard/hyperframes (the blur case)
//     --word NEW    the edit of result 2: one word in scene "edit" (its last line says "rendered"; it becomes NEW)
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const HERE = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const args = process.argv.slice(2)
const opt = (n) => { const i = args.indexOf(`--${n}`); return i < 0 ? null : args[i + 1] }
const has = (n) => args.includes(`--${n}`)
const read = (p) => fs.readFileSync(path.join(HERE, p), 'utf8')
const json = (p) => JSON.parse(read(p))

const OUT = path.resolve(opt('out') || path.join(HERE, 'projects'))
const film = json('src/film.json')
const num = JSON.parse(fs.readFileSync(opt('numbers') || path.join(HERE, 'src/numbers.json'), 'utf8'))
const only = opt('scene')
const scenes = film.scenes.filter((s) => !only || s.id === only).map((s) => ({ ...s }))
if (!scenes.length) throw new Error(`no scene '${only}'`)
const T = film.transition_frames, FPS = film.fps
let at = 0
scenes.forEach((s, i) => { if (i) at -= T; s.start = at; at += s.frames })
const TOTAL = at
// a cue with `race` sounds when the first of the two counters stops: its share of the race is added to its frame
const pair = { full: [num.a, num.b], edit: [num.edit.a, num.edit.b] }
const cues = has('no-audio') || only ? [] : json('src/audio.json').map(({ race, ...c }) => race ? { ...c, frame: c.frame + Math.round(race[1] * Math.min(...pair[race[0]].map(Number)) / Math.max(...pair[race[0]].map(Number))) } : c)
const WEIGHTS = [['Gabarito', 500], ['Gabarito', 700], ['Gabarito', 900], ['JetBrains Mono', 500], ['Inter', 500, 'otf'], ['Inter', 600, 'otf'], ['Fraunces', 500]]
const fontFile = ([f, w, ext]) => `${f.replace(/ /g, '')}-${w}.${ext || 'ttf'}`
const faces = (base, list = WEIGHTS) => list.map((w) => `@font-face { font-family: "${w[0]}"; font-weight: ${w[1]}; font-style: normal; font-display: block; src: url("${base}${fontFile(w)}") format("${w[2] ? 'opentype' : 'truetype'}"); }`).join('\n')

// ---------- the parts of the markup that are data ----------
const wm = [...fs.readFileSync(path.join(HERE, 'assets/logo.svg'), 'utf8').split('<g fill="#ffffff"')[1].matchAll(/<path d="([^"]+)"(?: transform="([^"]+)")?\/>/g)]
const letters = wm.map((m, i) => `      <div class="lg lt" data-mosio-id="outro/letter-${i + 1}"><svg viewBox="0 0 1050 315"><g fill="#ffffff" transform="translate(322 262) scale(0.105469 -0.105469)"><path d="${m[1]}"${m[2] ? ` transform="${m[2]}"` : ''}/></g></svg></div>`).join('\n')

const BAR = 500, big = Math.max(...num.scenes.flatMap((s) => [Number(s.a), Number(s.b)]))
const bars = num.scenes.map((s, i) => {
  const y = 172 + i * 100, w = (v) => Math.max(4, Math.round((Number(v) / big) * BAR))
  const row = (cls, v, dy, k) => `    <div class="bar ${cls}" style="top:${y + dy}px;width:${w(v)}px" data-mosio-id="speed/bar-${k}${i + 1}"></div>\n    <div class="val" style="top:${y + dy}px;left:${193 + w(v) + 14}px" data-mosio-id="speed/val-${k}${i + 1}">${v}</div>`
  return `    <div class="cat" style="top:${y}px" data-mosio-id="speed/cat-${i + 1}">${s.cat}</div>\n${row('is-a', s.a, 0, 'a')}\n${row('is-b', s.b, 40, 'b')}`
}).join('\n')

const box = (tag, x, y, w, h, c, more = '') => `<${tag} style="left:${x}px;top:${y}px;width:${w}px;height:${h}px;background:${c}${more}"></${tag}>`
const ART = [
  ['Title', '#4a70f0', box('i', 20, 28, 110, 28, '#fff') + box('i', 20, 66, 82, 28, '#fff') + box('b', 20, 106, 82, 7, '#ffd76e')],
  ['Speed', '#f6f8ff', box('i', 20, 24, 90, 14, '#111a3d') + box('i', 20, 56, 62, 34, '#4a70f0') + box('i', 20, 98, 62, 22, '#de7246') + box('b', 128, 32, 58, 10, '#4a70f0') + box('b', 128, 46, 92, 10, '#de7246') + box('b', 128, 68, 40, 10, '#4a70f0') + box('b', 128, 82, 78, 10, '#de7246') + box('b', 128, 104, 66, 10, '#4a70f0')],
  ['Edit', '#1e2a5a', box('i', 20, 34, 118, 26, '#fff') + box('b', 146, 34, 70, 26, '#ffd76e') + box('u', 20, 84, 28, 18, '#6f83cf') + box('u', 54, 84, 28, 18, '#6f83cf') + box('u', 88, 84, 28, 18, '#ffd76e') + box('u', 122, 84, 28, 18, '#6f83cf') + box('u', 156, 84, 28, 18, '#6f83cf')],
  ['Agents', '#e6edff', box('i', 18, 14, 150, 102, '#101116', ';border-radius:8px') + box('i', 23, 25, 140, 79, '#4a70f0', ';border-radius:4px') + box('i', 178, 14, 76, 62, '#101116', ';border-radius:8px') + box('b', 40, 56, 70, 14, '#fff') + box('u', 62, 124, 130, 8, '#111a3d')],
  ['Engine', '#1a2656', box('i', 128, 30, 52, 66, '#6cc4ff', ';border-radius:12px;transform:skewY(-20deg)') + box('b', 158, 48, 52, 66, '#4a70f0', ';border-radius:12px;transform:skewY(-20deg)') + box('u', 20, 52, 76, 16, '#fff') + box('u', 20, 76, 62, 16, '#fff')],
  ['Outro', '#4a70f0', box('i', 40, 44, 30, 42, '#a9d4ff', ';border-radius:8px;transform:skewY(-20deg)') + box('b', 58, 56, 30, 42, '#fff', ';border-radius:8px;transform:skewY(-20deg)') + box('u', 104, 60, 104, 26, '#fff')],
]
const check = '<svg viewBox="0 0 26 26"><path d="M4 14L10 20L22 7" fill="none" stroke="#a9b9ea" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></svg>'
const turn = '<svg viewBox="0 0 26 26"><path d="M22 13A9 9 0 1 1 18 5.6M18 1V7H12" fill="none" stroke="#ffd76e" stroke-width="3.6" stroke-linecap="round" stroke-linejoin="round"/></svg>'
const EDITED = 2
// the scene lane: every clip as wide as its share of the film
const total = film.scenes.reduce((n, s) => n + s.frames, 0) - T * (film.scenes.length - 1), PX = 1600 / total, X0 = 36
let f0 = 0
const spans = film.scenes.map((s, i) => { const from = f0; f0 += s.frames - (i < film.scenes.length - 1 ? T : 0); return [X0 + from * PX, (f0 - from) * PX - 10] })
// where the Agents thumbnail sits on the screen: the zoom at the end of the scene starts from exactly there
const zx = 122 + Math.round(spans[3][0]), zy = 657, zoom = { bg: [zx, zy, Math.round(spans[3][1]), 141, 14], stage: [zx + 18, zy + 14, 150, 102, 8], notes: [zx + 178, zy + 14, 76, 62, 8], frame: [zx + 23, zy + 25, 140, 79, 4] }
const mmss = (s) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
const clips = Array.from({ length: Math.ceil(f0 / 150) }, (_, i) => `    <div class="rul mono" style="left:${Math.round(X0 + i * 150 * PX)}px">${mmss(i * 5)}</div>`).join('\n') + '\n'
  + ART.map(([name, bg, art], i) => `    <div class="clip" style="left:${Math.round(spans[i][0])}px;width:${Math.round(spans[i][1])}px" data-mosio-id="edit/clip-${i + 1}"><div class="inn"><div class="name" data-mosio-id="edit/name-${i + 1}">${name}</div><div class="art" style="background:${bg}">${art}</div>${i === EDITED ? '<div class="sweep"></div>' : ''}</div>${i === EDITED ? '<div class="ring"></div>' : ''}${i === EDITED
    ? `<div class="st again">${turn}<span data-mosio-id="edit/st-${i + 1}">rendered</span></div>`
    : `<div class="st reused">${check}<span data-mosio-id="edit/st-${i + 1}">reused</span></div>`}</div>`).join('\n')
  + '\n' + spans.slice(1).map(([x], i) => `    <div class="joint" style="left:${Math.round(x - 16)}px" data-mosio-id="edit/joint-${i + 1}"><u></u>${i === EDITED - 1 || i === EDITED ? '<div><b></b></div>' : ''}</div>`).join('\n')
const logo = `<svg viewBox="0 0 1050 315"><g transform="translate(8 9) scale(3.72)"><path d="M4 27C4 23 6 20 10 18L39 5C44 3 49 6 49 12V44C49 48 46 51 42 53L13 65C8 67 4 64 4 59V27Z" fill="#81d4ff"/><path d="M27 35C27 31 29 28 33 26L62 13C67 11 72 14 72 20V52C72 56 69 59 65 61L36 73C31 75 27 72 27 67V35Z" fill="#2251ff"/></g><g fill="#ffffff" transform="translate(322 262) scale(0.105469 -0.105469)">${wm.map((m) => `<path d="${m[1]}"${m[2] ? ` transform="${m[2]}"` : ''}/>`).join('')}</g></svg>`

const vars = { 'speed.sub': num.sub, 'speed.foot': num.foot, 'speed.verA': num.verA, 'speed.verB': num.verB, 'speed.a': num.a, 'speed.b': num.b, 'speed.bars': bars, 'edit.a': num.edit.a, 'edit.b': num.edit.b, 'edit.clips': clips, ...Object.fromEntries(Object.entries(zoom).map(([k, v]) => [`edit.z-${k}`, v.join(',')])), logo, 'outro.letters': letters }
const body = (id) => {
  let h = read(`src/scenes/${id}.html`).trimEnd().replace(/\{\{([\w.-]+)\}\}/g, (_, k) => { if (!(k in vars)) throw new Error(`unknown field ${k}`); return vars[k] })
  if (id === 'edit' && opt('word')) {
    const line = 'Only what changed is rendered again.'
    if (h.split(line).length !== 2) throw new Error('the line to edit was not found exactly once')
    h = h.replace(line, line.replace('rendered', opt('word')))
  }
  return h
}

// ---------- files ----------
const put = (p, s) => { fs.mkdirSync(path.dirname(p), { recursive: true }); fs.writeFileSync(p, s) }
const copy = (from, to) => { fs.mkdirSync(path.dirname(to), { recursive: true }); fs.copyFileSync(path.join(HERE, from), to) }
const fresh = (dir) => { fs.rmSync(dir, { recursive: true, force: true }); fs.mkdirSync(dir, { recursive: true }) }
const fx = scenes.some((s) => s.id === 'engine')
const nn = (i) => String(i + 1).padStart(2, '0')

function mosio(dir) {
  fresh(dir)
  put(path.join(dir, 'shared/fonts.css'), `${faces('/assets/fonts/')}\n`)
  copy('src/film.css', path.join(dir, 'shared/film.css'))
  copy('src/film.js', path.join(dir, 'shared/film.js'))
  if (fx) copy('assets/js/mosio-prims.js', path.join(dir, 'shared/mosio-prims.js'))
  WEIGHTS.forEach((w) => copy(`assets/fonts/${fontFile(w)}`, path.join(dir, 'assets/fonts', fontFile(w))))
  cues.forEach((c) => copy(`assets/audio/${c.src}`, path.join(dir, 'assets/audio', c.src)))
  scenes.forEach((s, i) => put(path.join(dir, `scenes/${nn(i)}-${s.id}.html`), `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <link rel="stylesheet" href="/shared/fonts.css">
  <link rel="stylesheet" href="/shared/film.css">
  <script src="/_lib/gsap@3.15.1/gsap.min.js"></script>${s.id === 'engine' ? '\n  <script src="/shared/mosio-prims.js"></script>' : ''}
  <script src="/shared/film.js"></script>
</head>
<body>
${body(s.id)}
  <script>
    const tl = gsap.timeline({ paused: true });
    Film.build("${s.id}", document.querySelector(".film"), tl, { onFrame: (fn) => __mosio.onSeek((t) => fn(t)) });
    __mosio.timeline(tl);
  </script>
</body>
</html>
`))
  put(path.join(dir, 'mosio.json'), JSON.stringify({
    mosio: 1, name: only ? `${film.name}-${only}` : film.name, width: film.width, height: film.height, fps: FPS, seed: 1, background: scenes[0].background,
    libraries: ['gsap@3.15.1'],
    shared: ['shared/fonts.css', 'shared/film.css', 'shared/film.js', ...(fx ? ['shared/mosio-prims.js'] : [])],
    assets: [...WEIGHTS.map((w) => `assets/fonts/${fontFile(w)}`), ...new Set(cues.map((c) => `assets/audio/${c.src}`))],
    scenes: scenes.map((s, i) => ({ id: s.id, src: `scenes/${nn(i)}-${s.id}.html`, frames: s.frames })),
    transitions: scenes.slice(1).map((s, i) => ({ from: scenes[i].id, to: s.id, kind: s.in, frames: T })),
    audio: cues.map((c) => ({ id: c.id, src: `assets/audio/${c.src}`, start_frame: c.frame, gain_db: c.gain_db })),
    output: { default: { codec: 'h264', crf: 18, preset: 'fast', pix_fmt: 'yuv420p', gop_frames: 60 } },
  }, null, 2) + '\n')
}

function hyperframes(dir) {
  fresh(dir)
  const sec = (f) => String(Number((f / FPS).toFixed(6)))
  for (const f of ['gsap.min.js', ...(fx ? ['mosio-prims.js'] : [])]) copy(`assets/js/${f}`, path.join(dir, 'assets/js', f))
  copy('src/film.js', path.join(dir, 'assets/js/film.js'))
  copy('src/hf-host.js', path.join(dir, 'assets/js/hf-host.js'))
  copy('src/film.css', path.join(dir, 'assets/film.css'))
  WEIGHTS.forEach((w) => copy(`assets/fonts/${fontFile(w)}`, path.join(dir, 'assets/fonts', fontFile(w))))
  cues.forEach((c) => copy(`assets/audio/${c.src}`, path.join(dir, 'assets/audio', c.src)))
  const lens = new Map(cues.map((c) => [c.id, c.seconds]))
  scenes.forEach((s) => put(path.join(dir, `compositions/${s.id}.html`), `<template id="${s.id}-template">
  <div data-composition-id="${s.id}" data-width="${film.width}" data-height="${film.height}" data-duration="${sec(s.frames)}">
${body(s.id).replace(/ data-mosio-id="[^"]*"/g, '')}
  <script>
    FilmHost.mount("${s.id}", ${sec(s.start)}, ${s.frames});
  </script>
  </div>
</template>
`))
  // the same transition frames as Mosio: frame k of 15 is (k + 1) / 16 of the way, with no easing
  const trans = scenes.slice(1).map((s, i) => {
    const from = `${sec(s.start)} - 1 / ${FPS}`, dur = `${T + 1} / ${FPS}`
    return s.in === 'push-left'
      ? `      tl.fromTo("#${scenes[i].id}", { x: 0 }, { x: -${film.width}, duration: ${dur}, ease: "none", immediateRender: false }, ${from});\n      tl.fromTo("#${s.id}", { x: ${film.width} }, { x: 0, duration: ${dur}, ease: "none", immediateRender: false }, ${from});`
      : `      tl.fromTo("#${s.id}", { opacity: 0 }, { opacity: 1, duration: ${dur}, ease: "none", immediateRender: false }, ${from});`
  }).join('\n')
  put(path.join(dir, 'index.html'), `<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=${film.width}, height=${film.height}" />
    <title>${film.name}</title>
    <script src="assets/js/gsap.min.js"></script>${fx ? '\n    <script src="assets/js/mosio-prims.js"></script>' : ''}
    <script src="assets/js/film.js"></script>
    <script src="assets/js/hf-host.js"></script>
    <link rel="stylesheet" href="assets/film.css" />
    <style>
${faces('assets/fonts/')}
      html, body { margin: 0; width: ${film.width}px; height: ${film.height}px; overflow: hidden; background: ${scenes[0].background}; }
      #root { position: relative; width: ${film.width}px; height: ${film.height}px; overflow: hidden; }
      .host { position: absolute; left: 0; top: 0; width: ${film.width}px; height: ${film.height}px; }
    </style>
  </head>
  <body>
    <div id="root" data-composition-id="main" data-start="0" data-duration="${sec(TOTAL)}" data-width="${film.width}" data-height="${film.height}">
${scenes.map((s, i) => `      <div id="${s.id}" class="host" data-composition-id="${s.id}" data-composition-src="compositions/${s.id}.html" data-start="${sec(s.start)}" data-duration="${sec(s.frames)}" data-track-index="${1 + (i % 2)}" data-width="${film.width}" data-height="${film.height}"></div>`).join('\n')}
${cues.map((c, i) => `      <audio id="${c.id}" class="clip" data-start="${sec(c.frame)}" data-duration="${lens.get(c.id)}" data-track-index="${10 + i}" data-volume="${Math.pow(10, c.gain_db / 20).toFixed(4)}" src="assets/audio/${c.src}"></audio>`).join('\n')}
    </div>
    <script>
      window.__timelines = window.__timelines || {};
      const tl = gsap.timeline({ paused: true });
${trans}
      tl.to({}, { duration: ${sec(TOTAL)} }, 0);
      window.__timelines["main"] = tl;
    </script>
  </body>
</html>
`)
}

// ---------- the hard case: one page, no shared film code ----------
function hard(out) {
  const FR = 150, h = read('src/hard/hard.html').trimEnd(), W = [['Gabarito', 500], ['Gabarito', 900]]
  const face = (base) => faces(base, W)
  const m = path.join(out, 'mosio'), x = path.join(out, 'hyperframes')
  fresh(m); fresh(x)
  for (const w of W) { copy(`assets/fonts/${fontFile(w)}`, path.join(m, 'assets/fonts', fontFile(w))); copy(`assets/fonts/${fontFile(w)}`, path.join(x, 'assets/fonts', fontFile(w))) }
  copy('src/hard/hard.css', path.join(m, 'shared/hard.css')); copy('src/hard/hard.js', path.join(m, 'shared/hard.js'))
  put(path.join(m, 'shared/fonts.css'), `${face('/assets/fonts/')}\n`)
  put(path.join(m, 'scenes/01-hard.html'), `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <link rel="stylesheet" href="/shared/fonts.css">
  <link rel="stylesheet" href="/shared/hard.css">
  <script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
  <script src="/shared/hard.js"></script>
</head>
<body>
${h}
  <script>
    const tl = gsap.timeline({ paused: true });
    buildHard(document.querySelector(".hard"), tl);
    __mosio.timeline(tl);
  </script>
</body>
</html>
`)
  put(path.join(m, 'mosio.json'), JSON.stringify({ mosio: 1, name: 'hard-case', width: 1920, height: 1080, fps: 30, seed: 1, background: '#0b1026', libraries: ['gsap@3.15.1'], shared: ['shared/fonts.css', 'shared/hard.css', 'shared/hard.js'], assets: W.map((w) => `assets/fonts/${fontFile(w)}`), scenes: [{ id: 'hard', src: 'scenes/01-hard.html', frames: FR }], transitions: [], audio: [], output: { default: { codec: 'h264', crf: 18, preset: 'fast', pix_fmt: 'yuv420p', gop_frames: 60 } } }, null, 2) + '\n')
  copy('assets/js/gsap.min.js', path.join(x, 'assets/js/gsap.min.js')); copy('src/hard/hard.js', path.join(x, 'assets/js/hard.js')); copy('src/hard/hard.css', path.join(x, 'assets/hard.css'))
  put(path.join(x, 'index.html'), `<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=1920, height=1080" />
    <title>hard-case</title>
    <script src="assets/js/gsap.min.js"></script>
    <script src="assets/js/hard.js"></script>
    <link rel="stylesheet" href="assets/hard.css" />
    <style>
${face('assets/fonts/')}
      * { box-sizing: border-box; }
      html, body { margin: 0; width: 1920px; height: 1080px; overflow: hidden; background: #0b1026; }
      #root { position: relative; width: 1920px; height: 1080px; overflow: hidden; }
    </style>
  </head>
  <body>
    <div id="root" data-composition-id="main" data-start="0" data-duration="${FR / 30}" data-width="1920" data-height="1080">
${h.replace(/ data-mosio-id="[^"]*"/g, '')}
    </div>
    <script>
      window.__timelines = window.__timelines || {};
      const tl = gsap.timeline({ paused: true });
      buildHard(document.querySelector(".hard"), tl);
      window.__timelines["main"] = tl;
    </script>
  </body>
</html>
`)
  console.log(JSON.stringify({ out, frames: FR }))
}

if (has('hard')) { hard(opt('out') ? OUT : path.join(OUT, 'hard')); process.exit(0) }

mosio(path.join(OUT, 'mosio'))
hyperframes(path.join(OUT, 'hyperframes'))
console.log(JSON.stringify({ out: OUT, frames: TOTAL, seconds: TOTAL / FPS, scenes: scenes.map((s) => ({ id: s.id, start: s.start, frames: s.frames })), audio: cues.length }))
