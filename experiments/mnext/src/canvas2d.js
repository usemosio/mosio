// CanvasRenderingContext2D for mnext: every call is written as numbers into a buffer that the host plays on Skia when
// the frame ends (or sooner, when the page reads something back).
(function (g) {
  const host = g.__c2d; delete g.__c2d;
  const contexts = []; let nextId = 1, nextGrad = 1;
  const CAP = { butt: 0, round: 1, square: 2 }, JOIN = { miter: 0, round: 1, bevel: 2 };
  const ALIGN = { left: 0, center: 1, right: 2, start: 3, end: 4 }, BASE = { alphabetic: 0, top: 1, middle: 2, bottom: 3, hanging: 4, ideographic: 5 };
  class ImageData { constructor(a, b, c) { if (typeof a === 'number') { this.width = a; this.height = b; this.data = new Uint8ClampedArray(a * b * 4); } else { this.data = a; this.width = b; this.height = c || a.length / 4 / b; } this.colorSpace = 'srgb'; } }
  g.ImageData = ImageData;
  class CanvasGradient { constructor(cx, id) { this.__cx = cx; this.__id = id; } addColorStop(o, c) { if (!(o >= 0 && o <= 1)) throw new DOMException("Failed to execute 'addColorStop' on 'CanvasGradient': the offset is outside the range (0.0, 1.0)", 'IndexSizeError'); this.__cx.__p(63, this.__id, o, this.__cx.__s(String(c))); } }
  class CanvasPattern { constructor(cx, id) { this.__cx = cx; this.__id = id; }
    setTransform(m) { const t = new DOMMatrix(); if (m) for (const k of 'abcdef') if (m[k] !== undefined) t[k] = m[k]; this.__cx.__p(65, this.__id, t.a, t.b, t.c, t.d, t.e, t.f); } }

  // DOMMatrix and DOMPoint (Geometry Interfaces). `__m` is the sixteen numbers m11, m12, ... m44: column by column.
  class DOMPoint { constructor(x = 0, y = 0, z = 0, w = 1) { this.x = x; this.y = y; this.z = z; this.w = w; }
    static fromPoint(p = {}) { return new DOMPoint(p.x, p.y, p.z, p.w); } matrixTransform(m) { return DOMMatrix.fromMatrix(m).transformPoint(this); }
    toJSON() { return { x: this.x, y: this.y, z: this.z, w: this.w }; } }
  const RAD = Math.PI / 180;
  const ONE = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
  const NAMES = [1, 2, 3, 4].flatMap((c) => [1, 2, 3, 4].map((r) => `m${c}${r}`));
  const FLAT = { a: 0, b: 1, c: 4, d: 5, e: 12, f: 13 };
  const mul = (x, y) => ONE.map((_, i) => { const c = i >> 2, r = i & 3; return x[r] * y[c * 4] + x[4 + r] * y[c * 4 + 1] + x[8 + r] * y[c * 4 + 2] + x[12 + r] * y[c * 4 + 3]; });
  const six = ([a, b, c, d, e, f]) => [a, b, 0, 0, c, d, 0, 0, 0, 0, 1, 0, e, f, 0, 1];
  const move = (x, y, z) => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1];
  const grow = (x, y, z) => [x, 0, 0, 0, 0, y, 0, 0, 0, 0, z, 0, 0, 0, 0, 1];
  const turn = (x, y, z, deg) => {
    const n = Math.hypot(x, y, z); if (!n) return ONE.slice(); x /= n; y /= n; z /= n;
    // exact at the right angles, as Chromium is
    const t = ((deg % 360) + 360) % 360, q = [[0, 1], [1, 0], [0, -1], [-1, 0]][t / 90];
    const [s, c] = q || [Math.sin(deg * RAD), Math.cos(deg * RAD)], k = 1 - c;
    return [c + x * x * k, y * x * k + z * s, z * x * k - y * s, 0, x * y * k - z * s, c + y * y * k, z * y * k + x * s, 0, x * z * k + y * s, y * z * k - x * s, c + z * z * k, 0, 0, 0, 0, 1];
  };
  const skew = (x, y) => six([1, Math.tan(y * RAD), Math.tan(x * RAD), 1, 0, 0]);
  const persp = (d) => { const m = ONE.slice(); if (d > 0 && Number.isFinite(d)) m[11] = -1 / Math.max(d, 1); return m; };
  // a CSS transform list with absolute units, as `new DOMMatrix(string)` takes it
  const parse = (text) => {
    const bad = () => { throw new DOMException(`Failed to construct 'DOMMatrix': Failed to parse '${text}'.`, 'SyntaxError'); };
    const src = String(text).trim().toLowerCase(); if (src === '' || src === 'none') return { m: ONE.slice(), flat: true };
    let m = ONE.slice(), flat = true;
    const rest = src.replace(/([a-z0-9]+)\(([^()]*)\)/g, (_, name, args) => {
      const v = args.split(',').map((a) => {
        const u = /^\s*([-+]?(?:\d*\.)?\d+(?:e[-+]?\d+)?)(px|cm|mm|q|in|pt|pc|deg|rad|grad|turn)?\s*$/.exec(a); if (!u) return /^\s*none\s*$/.test(a) ? Infinity : bad();
        return +u[1] * ({ cm: 96 / 2.54, mm: 96 / 25.4, q: 96 / 101.6, in: 96, pt: 4 / 3, pc: 16, rad: 1 / RAD, grad: 0.9, turn: 360 }[u[2]] || 1);
      });
      let f;
      switch (name) {
        case 'matrix': if (v.length !== 6) bad(); f = six(v); break;
        case 'matrix3d': if (v.length !== 16) bad(); f = v; flat = false; break;
        case 'translate': f = move(v[0], v[1] || 0, 0); break; case 'translatex': f = move(v[0], 0, 0); break; case 'translatey': f = move(0, v[0], 0); break;
        case 'translatez': f = move(0, 0, v[0]); flat = false; break; case 'translate3d': f = move(v[0], v[1], v[2]); flat = false; break;
        case 'scale': f = grow(v[0], v.length > 1 ? v[1] : v[0], 1); break; case 'scalex': f = grow(v[0], 1, 1); break; case 'scaley': f = grow(1, v[0], 1); break;
        case 'scalez': f = grow(1, 1, v[0]); flat = false; break; case 'scale3d': f = grow(v[0], v[1], v[2]); flat = false; break;
        case 'rotate': case 'rotatez': f = turn(0, 0, 1, v[0]); flat = flat && name === 'rotate'; break;
        case 'rotatex': f = turn(1, 0, 0, v[0]); flat = false; break; case 'rotatey': f = turn(0, 1, 0, v[0]); flat = false; break;
        case 'rotate3d': f = turn(v[0], v[1], v[2], v[3]); flat = false; break;
        case 'skew': f = skew(v[0], v[1] || 0); break; case 'skewx': f = skew(v[0], 0); break; case 'skewy': f = skew(0, v[0]); break;
        case 'perspective': f = persp(v[0]); flat = false; break;
        default: bad();
      }
      m = mul(m, f); return '';
    });
    if (rest.trim()) bad();
    return { m, flat };
  };
  class DOMMatrix {
    constructor(v) {
      let m = ONE, flat = true;
      if (typeof v === 'string') ({ m, flat } = parse(v));
      else if (v !== undefined) {
        const l = Array.from(v, Number);
        if (l.length === 6) m = six(l); else if (l.length === 16) { m = l; flat = false; }
        else throw new TypeError("Failed to construct 'DOMMatrix': The sequence must contain 6 elements for a 2D matrix or 16 elements for a 3D matrix.");
      }
      Object.defineProperty(this, '__m', { value: m.slice(), writable: true });
      Object.defineProperty(this, '__flat', { value: flat, writable: true });
    }
    static fromMatrix(o = {}) {
      const r = new DOMMatrix();
      if (o instanceof DOMMatrix) { r.__m = o.__m.slice(); r.__flat = o.__flat; return r; }
      for (const [k, i] of Object.entries(FLAT)) { const v = o[k] !== undefined ? o[k] : o[NAMES[i]]; if (v !== undefined) r.__m[i] = +v; }
      NAMES.forEach((k, i) => { if (!Object.values(FLAT).includes(i) && o[k] !== undefined) { r.__m[i] = +o[k]; if (+o[k] !== ONE[i]) r.__flat = false; } });
      if (o.is2D === false) r.__flat = false;
      return r;
    }
    static fromFloat32Array(a) { return new DOMMatrix(a); } static fromFloat64Array(a) { return new DOMMatrix(a); }
    get is2D() { return this.__flat; } get isIdentity() { return this.__m.every((v, i) => v === ONE[i]); }
    __set(m, solid) { this.__m = m; if (solid) this.__flat = false; return this; }
    multiplySelf(o) { const y = DOMMatrix.fromMatrix(o); return this.__set(mul(this.__m, y.__m), !y.__flat); }
    preMultiplySelf(o) { const x = DOMMatrix.fromMatrix(o); return this.__set(mul(x.__m, this.__m), !x.__flat); }
    translateSelf(x = 0, y = 0, z = 0) { return this.__set(mul(this.__m, move(x, y, z)), z !== 0); }
    scaleSelf(x = 1, y = x, z = 1, ox = 0, oy = 0, oz = 0) { this.translateSelf(ox, oy, oz); this.__set(mul(this.__m, grow(x, y, z)), z !== 1); return this.translateSelf(-ox, -oy, -oz); }
    scale3dSelf(s = 1, ox = 0, oy = 0, oz = 0) { return this.scaleSelf(s, s, s, ox, oy, oz); }
    rotateSelf(x = 0, y, z) {
      if (y === undefined && z === undefined) { z = x; x = 0; }
      y = y || 0; z = z || 0; this.__set(mul(this.__m, turn(0, 0, 1, z)));
      if (y) this.__set(mul(this.__m, turn(0, 1, 0, y)), true);
      if (x) this.__set(mul(this.__m, turn(1, 0, 0, x)), true);
      return this;
    }
    rotateAxisAngleSelf(x = 0, y = 0, z = 0, a = 0) { return this.__set(mul(this.__m, turn(x, y, z, a)), x !== 0 || y !== 0); }
    rotateFromVectorSelf(x = 0, y = 0) { return this.rotateSelf(x || y ? Math.atan2(y, x) / RAD : 0); }
    skewXSelf(x = 0) { return this.__set(mul(this.__m, skew(x, 0))); } skewYSelf(y = 0) { return this.__set(mul(this.__m, skew(0, y))); }
    invertSelf() {
      // Gauss-Jordan on the columns beside the identity
      const a = [0, 1, 2, 3].map((r) => [0, 1, 2, 3].map((c) => this.__m[c * 4 + r]).concat([0, 1, 2, 3].map((c) => +(c === r))));
      for (let c = 0; c < 4; c++) {
        let p = c; for (let r = c + 1; r < 4; r++) if (Math.abs(a[r][c]) > Math.abs(a[p][c])) p = r;
        if (!a[p][c]) return this.__set(ONE.map(() => NaN), true);
        [a[c], a[p]] = [a[p], a[c]];
        const d = a[c][c]; a[c] = a[c].map((v) => v / d);
        for (let r = 0; r < 4; r++) if (r !== c && a[r][c]) { const k = a[r][c]; a[r] = a[r].map((v, i) => v - k * a[c][i]); }
      }
      return this.__set(ONE.map((_, i) => a[i & 3][4 + (i >> 2)] + 0));
    }
    setMatrixValue(s) { const { m, flat } = parse(s); this.__m = m; this.__flat = flat; return this; }
    flipX() { return DOMMatrix.fromMatrix(this).__set(mul(this.__m, grow(-1, 1, 1))); } flipY() { return DOMMatrix.fromMatrix(this).__set(mul(this.__m, grow(1, -1, 1))); }
    scaleNonUniform(x = 1, y = 1) { return this.scale(x, y); }
    transformPoint(p = {}) {
      const v = [p.x || 0, p.y || 0, p.z || 0, p.w === undefined ? 1 : p.w], m = this.__m;
      return new DOMPoint(...[0, 1, 2, 3].map((r) => m[r] * v[0] + m[4 + r] * v[1] + m[8 + r] * v[2] + m[12 + r] * v[3]));
    }
    toFloat32Array() { return Float32Array.from(this.__m); } toFloat64Array() { return Float64Array.from(this.__m); }
    toJSON() { const o = {}; for (const k of [...Object.keys(FLAT), ...NAMES, 'is2D', 'isIdentity']) o[k] = this[k]; return o; }
    toString() {
      const l = this.__flat ? Object.values(FLAT).map((i) => this.__m[i]) : this.__m;
      if (!l.every(Number.isFinite)) throw new DOMException('DOMMatrix cannot be serialized with NaN or Infinity values.', 'InvalidStateError');
      return `${this.__flat ? 'matrix' : 'matrix3d'}(${l.join(', ')})`;
    }
  }
  NAMES.forEach((k, i) => Object.defineProperty(DOMMatrix.prototype, k, { get() { return this.__m[i]; }, set(v) { this.__m[i] = v; if (!Object.values(FLAT).includes(i) && v !== ONE[i]) this.__flat = false; } }));
  for (const [k, i] of Object.entries(FLAT)) Object.defineProperty(DOMMatrix.prototype, k, { get() { return this.__m[i]; }, set(v) { this.__m[i] = v; } });
  for (const n of ['multiply', 'translate', 'scale', 'scale3d', 'rotate', 'rotateAxisAngle', 'rotateFromVector', 'skewX', 'skewY']) DOMMatrix.prototype[n] = function (...a) { return DOMMatrix.fromMatrix(this)[n + 'Self'](...a); };
  DOMMatrix.prototype.inverse = function () { return DOMMatrix.fromMatrix(this).invertSelf(); };
  g.DOMMatrix = DOMMatrix; g.DOMMatrixReadOnly = DOMMatrix; g.DOMPoint = DOMPoint; g.DOMPointReadOnly = DOMPoint; g.WebKitCSSMatrix = DOMMatrix;

  // a Path2D is the calls that made it: they are played again where it is filled, stroked or clipped
  const PATH = ['moveTo', 'lineTo', 'closePath', 'bezierCurveTo', 'quadraticCurveTo', 'arc', 'ellipse', 'arcTo', 'rect', 'roundRect'];
  class Path2D {
    constructor(from) { this.__c = from instanceof Path2D ? from.__c.slice() : from === undefined ? [] : [['__svg', [String(from)]]]; }
    addPath(p, m) { this.__c.push(['__add', [p.__c.slice(), m && DOMMatrix.fromMatrix(m)]]); }
  }
  for (const n of PATH) Path2D.prototype[n] = function (...a) { this.__c.push([n, a]); };
  g.Path2D = Path2D;
  const corners = (r) => {
    const l = Array.isArray(r) ? r : [r === undefined ? 0 : r];
    const c = l.map((v) => typeof v === 'object' && v ? [+v.x || 0, +v.y || 0] : [+v || 0, +v || 0]);
    if (c.some((v) => v[0] < 0 || v[1] < 0) || l.length < 1 || l.length > 4) throw new RangeError("Failed to execute 'roundRect': radius is negative or there are not 1 to 4 radii");
    const [a, b = a, d = a, e = b] = c; return [a, b, d, e];
  };
  // Chromium asks for the file of an @font-face rule when text first uses it, and never waits for it: until the file is
  // there the text is drawn and measured in the next family of the list. What comes in when, in the pinned Chromium
  // under Mosio's runtime: nothing while the scripts of the page run (nor in the microtasks after them); a data: URL
  // before DOMContentLoaded, a file after it; both before `load`, if they were asked for by then; every face the page
  // has once `load` is over. `document.fonts.load()` resolves when the faces it names are in, `document.fonts.ready`
  // when those asked for are (at once when none was).
  let faces = null, over = false; const waits = [], late = [];
  const known = () => { if (faces) return faces; faces = [];
    for (const s of document.querySelectorAll('style')) for (const [, rule] of s.textContent.matchAll(/@font-face\s*\{([^}]*)\}/g)) {
      const get = (n) => { const m = rule.match(new RegExp('(?:^|[;\\s])' + n + '\\s*:\\s*((?:"[^"]*"|\'[^\']*\'|\\([^)]*\\)|[^;"\'(])+)', 'i')); return m ? m[1].trim() : ''; };
      const w = (get('font-weight') || '400').replace(/normal/g, '400').replace(/bold/g, '700').split(/\s+/).map(Number);
      faces.push({ family: bare(get('font-family')), low: w[0], high: w[1] ?? w[0], italic: /italic|oblique/i.test(get('font-style')), data: /^[^,]*url\(\s*["']?data:/i.test(get('src')), asked: false, there: false }); }
    return faces; };
  const bare = (f) => f.trim().replace(/^["']|["']$/g, '').toLowerCase();
  const FONT = /^(.*?)(\d*\.?\d+(?:px|pt|em|rem|%|vw|vh)\S*)\s+(.+)$/i;
  // the face of a family that text of this weight and style takes
  const faceOf = (family, weight, italic) => {
    const far = (f) => (weight >= f.low && weight <= f.high ? 0 : weight < 400 ? (f.high < weight ? weight - f.high : 1e4 + f.low) : weight > 500 ? (f.low > weight ? f.low - weight : 1e4 - f.high)
      : f.low > weight && f.low <= 500 ? f.low - weight : f.high < weight ? 1e3 + weight - f.high : 1e4 + f.low);
    return known().filter((f) => f.family === family).sort((a, b) => (a.italic !== italic) - (b.italic !== italic) || far(a) - far(b))[0]; };
  const shorthand = (font) => { const m = FONT.exec(font.trim()); if (!m) return null;
    const w = /(?:^|\s)(\d+|bold)(?=\s|$)/i.exec(m[1]); return { head: m[1] + m[2], weight: w ? (/bold/i.test(w[1]) ? 700 : +w[1]) : 400, italic: /italic|oblique/i.test(m[1]), list: m[3].match(/"[^"]*"|'[^']*'|[^,]+/g) || [] }; };
  // the font this text is drawn in now: `font` without the families that are not there yet, which are asked for
  const nowFont = (font) => { if (over || !known().length) return font;
    const p = shorthand(font); if (!p) return font;
    const left = p.list.filter((f) => { const face = f.trim() && faceOf(bare(f), p.weight, p.italic); if (!face) return !!f.trim(); face.asked = true; return face.there; });
    return left.length === p.list.filter((f) => f.trim()).length ? font : p.head + ' ' + [...left, 'serif'].join(', '); };
  // the faces the text of the document is in, which its layout asks for
  const laidOut = () => { const seen = new Set(), all = known(); if (!all.length) return;
    for (const e of document.querySelectorAll('body, body *')) { if (![...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim())) continue;
      const c = getComputedStyle(e), key = c.fontFamily + '|' + c.fontWeight + '|' + c.fontStyle; if (seen.has(key)) continue; seen.add(key);
      for (const f of c.fontFamily.split(',')) { const face = faceOf(bare(f), +c.fontWeight || 400, c.fontStyle !== 'normal'); if (face) { face.asked = true; break; } } } };
  g.__faces = {
    // `fonts.load(font)`, or `fonts.ready` without one: the promise is kept once those faces are in, which is after
    // DOMContentLoaded, and `ready` after `load` (see `come`)
    wait(font) { if (over) return Promise.resolve(); let mine;
      if (font === undefined) { laidOut(); mine = known().filter((f) => f.asked && !f.there); }
      else { const p = shorthand(String(font)); mine = p ? p.list.map((f) => faceOf(bare(f), p.weight, p.italic)).filter((f) => f && !f.there) : []; for (const f of mine) f.asked = true; }
      return mine.length ? new Promise((done) => (font === undefined ? late : waits).push(() => { for (const f of mine) f.there = true; done(); })) : Promise.resolve(); },
    // `fonts.check(font)`: whether every @font-face it names is in (it asks for none)
    check(font) { if (over) return true; const p = shorthand(String(font)); return !p || p.list.every((f) => { const face = faceOf(bare(f), p.weight, p.italic); return !face || face.there; }); },
    status() { if (over) return 'loaded'; laidOut(); return known().some((f) => f.asked && !f.there) ? 'loading' : 'loaded'; },
    come() { for (const f of [...waits.splice(0), ...(over ? late.splice(0) : [])]) f(); },
    data() { for (const f of known()) if (f.asked && f.data) f.there = true; },
    asked() { laidOut(); for (const f of known()) if (f.asked) f.there = true; },
    all() { over = true; } };
  class CanvasRenderingContext2D {
    constructor(canvas) {
      this.canvas = canvas; this.__cid = nextId++; this.__buf = new Float64Array(16384); this.__n = 0; this.__strs = []; this.__smap = new Map(); this.__stack = [];
      this.__v = { fillStyle: '#000000', strokeStyle: '#000000', lineWidth: 1, lineCap: 'butt', lineJoin: 'miter', miterLimit: 10, lineDashOffset: 0, globalAlpha: 1, globalCompositeOperation: 'source-over',
        shadowColor: 'rgba(0, 0, 0, 0)', shadowBlur: 0, shadowOffsetX: 0, shadowOffsetY: 0, font: '10px sans-serif', textAlign: 'start', textBaseline: 'alphabetic', dash: [], imageSmoothingEnabled: true, imageSmoothingQuality: 'low', filter: 'none',
        direction: 'ltr', letterSpacing: '0px', wordSpacing: '0px', fontVariantCaps: 'normal', fontKerning: 'auto', fontStretch: 'normal', textRendering: 'auto' };
      this.__first = { ...this.__v };
      contexts.push(this);
      // not to be seen by `for in`: a library (p5) copies what it finds on a context and writes it back after a resize
      this.__node = undefined; this.__opaque = false;
      for (const k of Object.keys(this)) if (k.startsWith('__')) Object.defineProperty(this, k, { enumerable: false });
    }
    // ctx.reset(), and what setting the canvas's width or height does
    // whether the box, in the context's coordinates, takes in the whole canvas
    __covers(x, y, w, h) {
      const i = this.getTransform().inverse(), W = this.canvas.width, H = this.canvas.height;
      return [[0, 0], [W, 0], [0, H], [W, H]].every(([px, py]) => { const p = i.transformPoint({ x: px, y: py }); return p.x >= Math.min(x, x + w) - 0.5 && p.x <= Math.max(x, x + w) + 0.5 && p.y >= Math.min(y, y + h) - 0.5 && p.y <= Math.max(y, y + h) + 0.5; });
    }
    reset() { this.__v = { ...this.__first, dash: [] }; this.__stack = []; this.__p(8); if (this.__opaque) this.__p(9); }
    isContextLost() { return false; }
    __p(...a) { if (this.__n + a.length > this.__buf.length) this.__flush(); for (let i = 0; i < a.length; i++) this.__buf[this.__n++] = a[i]; }
    // (a string's number is good until the next flush: flush first where the call it goes into would not fit)
    __s(s) { if (this.__n > this.__buf.length - 16) this.__flush(); let i = this.__smap.get(s); if (i === undefined) { i = this.__strs.length; this.__strs.push(s); this.__smap.set(s, i); } return i; }
    __flush() {
      const c = this.canvas;
      host('run', this.__cid, (this.__node = c.__id), c.width, c.height, this.__buf, this.__n, JSON.stringify(this.__strs));
      this.__n = 0; this.__strs = []; this.__smap.clear();
    }
    save() { this.__stack.push({ ...this.__v, dash: this.__v.dash.slice() }); this.__p(1); } restore() { const v = this.__stack.pop(); if (v) { this.__v = v; this.__p(2); } }
    translate(x, y) { this.__p(3, x, y); } rotate(a) { this.__p(4, a); } scale(x, y) { this.__p(5, x, y); }
    transform(a, b, c, d, e, f) { this.__p(6, a, b, c, d, e, f); } resetTransform() { this.__p(7, 1, 0, 0, 1, 0, 0); }
    setTransform(a, b, c, d, e, f) { if (a && typeof a === 'object') ({ a, b, c, d, e, f } = a); else if (a === undefined) return this.resetTransform(); this.__p(7, a, b, c, d, e, f); }
    beginPath() { this.__p(10); } moveTo(x, y) { this.__p(11, x, y); } lineTo(x, y) { this.__p(12, x, y); } closePath() { this.__p(17); }
    bezierCurveTo(a, b, c, d, e, f) { this.__p(13, a, b, c, d, e, f); } quadraticCurveTo(a, b, c, d) { this.__p(14, a, b, c, d); }
    __radius(...r) { if (r.some((v) => v < 0)) throw new DOMException('The radius provided is negative.', 'IndexSizeError'); }
    arc(x, y, r, s, e, ccw) { this.__radius(r); this.__p(15, x, y, r, s, e, ccw ? 1 : 0); } ellipse(x, y, rx, ry, rot, s, e, ccw) { this.__radius(rx, ry); this.__p(18, x, y, rx, ry, rot, s, e, ccw ? 1 : 0); }
    arcTo(a, b, c, d, r) { this.__radius(r); this.__p(19, a, b, c, d, r); } rect(x, y, w, h) { this.__p(16, x, y, w, h); }
    roundRect(x, y, w, h, r) {
      let [a, b, c, d] = corners(r);
      if (![x, y, w, h].every(Number.isFinite)) return;
      if (w < 0) { x += w; w = -w; [a, b, c, d] = [b, a, d, c]; }
      if (h < 0) { y += h; h = -h; [a, b, c, d] = [d, c, b, a]; }
      this.__p(21, x, y, w, h, ...a, ...b, ...c, ...d);
    }
    __svg(d) { this.__p(22, this.__s(d)); }
    __add(cmds, m) { if (m) { this.__p(1); this.__p(6, m.a, m.b, m.c, m.d, m.e, m.f); } this.__play(cmds); if (m) this.__p(2); }
    __play(cmds) { for (const [n, a] of cmds) this[n](...a); }
    // does `use` on the path given, or else on the context's own, which is left as it was
    __with(path, use) { if (!(path instanceof Path2D)) return use(); this.__p(23); this.__play(path.__c); const r = use(); this.__p(24); return r; }
    fill(a, b) { placed(); const p = a instanceof Path2D; this.__with(a, () => this.__p(30, (p ? b : a) === 'evenodd' ? 1 : 0)); } stroke(a) { placed(); this.__with(a, () => this.__p(31)); }
    clip(a, b) { const p = a instanceof Path2D; this.__with(a, () => this.__p(32, (p ? b : a) === 'evenodd' ? 1 : 0)); }
    isPointInPath(...a) { return this.__hit(a, false); } isPointInStroke(...a) { return this.__hit(a, true); }
    __hit(a, stroke) { const path = a[0] instanceof Path2D ? a.shift() : null; return this.__with(path, () => { this.__flush(); return host('inpath', this.__cid, +a[0], +a[1], a[2] === 'evenodd', stroke) === '1'; }); }
    getTransform() { this.__flush(); return new DOMMatrix(host('matrix', this.__cid).split(',').map(Number)); }
    fillRect(x, y, w, h) { this.__p(33, x, y, w, h); } strokeRect(x, y, w, h) { this.__p(34, x, y, w, h); } clearRect(x, y, w, h) { this.__p(35, x, y, w, h); }
    // the font is settled when text is first drawn after it was set, and stays that until it is set again
    __early() { const v = this.__v; if (v.__in === undefined) { v.__in = nowFont(v.font); if (v.__in !== v.font) this.__p(55, this.__s(v.__in)); } }
    fillText(t, x, y, m) { this.__early(); this.__p(70, this.__s(String(t)), x, y, m === undefined ? -1 : m); } strokeText(t, x, y, m) { this.__early(); this.__p(71, this.__s(String(t)), x, y, m === undefined ? -1 : m); }
    measureText(t) {
      const v = this.__v, was = v.__in ?? v.font, now = nowFont(v.font);
      if (now !== was) this.__p(55, this.__s(now));
      this.__flush(); const m = host('measure', this.__cid, String(t)).split(',').map(Number);
      if (now !== was) this.__p(55, this.__s(was));
      return { width: m[0], actualBoundingBoxLeft: m[1], actualBoundingBoxRight: m[2], actualBoundingBoxAscent: m[3], actualBoundingBoxDescent: m[4], fontBoundingBoxAscent: m[5], fontBoundingBoxDescent: m[6], hangingBaseline: m[7], alphabeticBaseline: m[8], ideographicBaseline: m[9] }; }
    createLinearGradient(a, b, c, d) { const id = nextGrad++; this.__p(60, id, a, b, c, d); return new CanvasGradient(this, id); }
    createRadialGradient(a, b, c, d, e, f) { const id = nextGrad++; this.__p(61, id, a, b, c, d, e, f); return new CanvasGradient(this, id); }
    createConicGradient(a, x, y) { const id = nextGrad++; this.__p(62, id, a, x, y); return new CanvasGradient(this, id); }
    // the picture as it is now: what is drawn on the source later does not change the pattern
    createPattern(img, rep) {
      const r = rep === null || rep === '' ? 'repeat' : String(rep);
      if (!['repeat', 'repeat-x', 'repeat-y', 'no-repeat'].includes(r)) throw new DOMException("Failed to execute 'createPattern': the repetition is not one of the four", 'SyntaxError');
      const src = this.__source(img);
      if (!src) { unsup('createPattern of something other than a canvas, an image or a video'); return null; }
      const id = nextGrad++; this.__p(64, id, src.canvas ? 1 : 0, src.id, r === 'repeat' || r === 'repeat-x' ? 1 : 0, r === 'repeat' || r === 'repeat-y' ? 1 : 0); this.__flush();
      return new CanvasPattern(this, id);
    }
    // what drawImage and createPattern draw from: another 2D canvas, or an image or the frame a video is at
    __source(img) {
      const cx = img && img.__ctx2d;
      if (cx) { cx.__flush(); return { canvas: true, id: cx.__cid, w: img.width, h: img.height }; }
      // a canvas nothing was drawn on is empty
      if (img && img.localName === 'canvas' && !img.__ctxKind) { img.getContext('2d'); return this.__source(img); }
      const m = g.__mediaSource ? g.__mediaSource(img) : null;
      return m && { canvas: false, id: m[0], w: m[1], h: m[2] };
    }
    setLineDash(d) { this.__v.dash = Array.from(d); this.__p(48, d.length, ...d); } getLineDash() { return this.__v.dash.slice(); }
    drawImage(img, ...a) {
      const src = this.__source(img);
      if (!src) return g.__mediaSource && g.__mediaSource.empty(img) ? undefined : unsup('drawImage of something other than a canvas, an image or a video');
      // 80: another 2D canvas (or this one); 81: an image or the frame a video is at
      const op = src.canvas ? 80 : 81, { id, w, h } = src;
      if (a.length === 2) this.__p(op, id, 0, 0, w, h, a[0], a[1], w, h); else if (a.length === 4) this.__p(op, id, 0, 0, w, h, ...a); else this.__p(op, id, ...a);
      // drawn now: the source may change before the frame ends
      if (src.canvas) this.__flush();
    }
    getImageData(x, y, w, h) { this.__flush(); const d = new Uint8ClampedArray(w * h * 4); host('get', this.__cid, x, y, w, h, d); const im = new ImageData(d, w, h); if (w * h >= 65536) readBack = { im, paths: 0 }; return im; }
    putImageData(im, x, y, dx, dy, dw, dh) {
      if (readBack && im === readBack.im) readBack = null;
      this.__flush();
      let { width: w, height: h, data } = im;
      // only the part of the data in the dirty rectangle is written
      if (dx !== undefined) {
        dx = Math.trunc(dx); dy = Math.trunc(dy); dw = Math.trunc(dw); dh = Math.trunc(dh);
        if (dw < 0) { dx += dw; dw = -dw; } if (dh < 0) { dy += dh; dh = -dh; }
        if (dx < 0) { dw += dx; dx = 0; } if (dy < 0) { dh += dy; dy = 0; }
        dw = Math.min(dw, w - dx); dh = Math.min(dh, h - dy);
        if (dw <= 0 || dh <= 0) return;
        const part = new Uint8ClampedArray(dw * dh * 4);
        for (let r = 0; r < dh; r++) part.set(data.subarray(((dy + r) * w + dx) * 4, ((dy + r) * w + dx + dw) * 4), r * dw * 4);
        x = Math.trunc(x) + dx; y = Math.trunc(y) + dy; w = dw; h = dh; data = part;
      }
      
      host('put', this.__cid, x, y, w, h, data);
    }
    createImageData(w, h) { return typeof w === 'object' ? new ImageData(w.width, w.height) : new ImageData(w, h); }
    getContextAttributes() { return { alpha: !this.__opaque, colorSpace: 'srgb', desynchronized: false, willReadFrequently: false }; }
  }
  const prop = (name, put) => Object.defineProperty(CanvasRenderingContext2D.prototype, name, { get() { return this.__v[name]; }, set(v) { if (put(this, v) !== false) this.__v[name] = v; } });
  // a colour as Chromium gives it back, or nothing for a string it does not take (and the old value stays)
  const colors = new Map();
  const canon = (v) => { let c = colors.get(v); if (c === undefined) { if (colors.size > 4096) colors.clear(); colors.set(v, c = host('color', v)); } return c; };
  const color = (name, op, grad, pattern) => prop(name, (cx, v) => {
    if (grad && v instanceof CanvasGradient) cx.__p(grad, v.__id); else if (pattern && v instanceof CanvasPattern) cx.__p(pattern, v.__id);
    else { if (typeof v !== 'string') return false; const c = canon(v); if (!c) return false; cx.__p(op, cx.__s(c)); cx.__v[name] = c; return false; } });
  color('fillStyle', 40, 41, 66); color('strokeStyle', 42, 43, 67); color('shadowColor', 52);
  // Chromium keeps the old value when the new one is out of the property's range
  const num = (name, op, ok = () => true) => prop(name, (cx, v) => { v = +v; if (!isFinite(v) || !ok(v)) return false; cx.__p(op, v); });
  num('lineWidth', 44, (v) => v > 0); num('miterLimit', 47, (v) => v > 0); num('lineDashOffset', 49); num('globalAlpha', 50, (v) => v >= 0 && v <= 1); num('shadowBlur', 53, (v) => v >= 0);
  prop('lineCap', (cx, v) => (v in CAP ? cx.__p(45, CAP[v]) : false)); prop('lineJoin', (cx, v) => (v in JOIN ? cx.__p(46, JOIN[v]) : false));
  const OPS = ['source-over', 'source-in', 'source-out', 'source-atop', 'destination-over', 'destination-in', 'destination-out', 'destination-atop', 'lighter', 'copy', 'xor', 'multiply', 'screen', 'overlay', 'darken', 'lighten', 'color-dodge', 'color-burn', 'hard-light', 'soft-light', 'difference', 'exclusion', 'hue', 'saturation', 'color', 'luminosity'];
  prop('globalCompositeOperation', (cx, v) => (OPS.includes(v) ? cx.__p(51, cx.__s(v)) : false));
  prop('shadowOffsetX', (cx, v) => cx.__p(54, +v, cx.__v.shadowOffsetY)); prop('shadowOffsetY', (cx, v) => cx.__p(54, cx.__v.shadowOffsetX, +v));
  prop('font', (cx, v) => { cx.__v.__in = undefined; return cx.__p(55, cx.__s(String(v))); }); prop('textAlign', (cx, v) => (v in ALIGN ? cx.__p(56, ALIGN[v]) : false)); prop('textBaseline', (cx, v) => (v in BASE ? cx.__p(57, BASE[v]) : false));
  const QUALITY = { low: 0, medium: 1, high: 2 };
  prop('imageSmoothingEnabled', (cx, v) => { cx.__p(68, v ? 1 : 0, QUALITY[cx.__v.imageSmoothingQuality]); cx.__v.imageSmoothingEnabled = !!v; return false; });
  prop('imageSmoothingQuality', (cx, v) => (v in QUALITY ? cx.__p(68, cx.__v.imageSmoothingEnabled ? 1 : 0, QUALITY[v]) : false));
  prop('filter', (cx, v) => cx.__p(59, cx.__s(String(v))));
  prop('direction', (cx, v) => (v === 'ltr' || v === 'rtl' || v === 'inherit' ? cx.__p(74, v === 'rtl' ? 1 : 0) : false));
  // lengths are taken in px; another unit is refused
  const spacing = (name, op) => prop(name, (cx, v) => { const m = /^\s*(-?[\d.]+(?:e-?\d+)?)(px)?\s*$/i.exec(String(v)); if (!m || !(m[2] || +m[1] === 0)) { if (/[\d.]\s*[a-z%]+\s*$/i.test(v)) unsup('canvas ' + name + ' in a unit other than px'); return false; } cx.__p(op, +m[1]); });
  spacing('letterSpacing', 58); spacing('wordSpacing', 72);
  const CAPS = { normal: 0, 'small-caps': 1, 'all-small-caps': 2 };
  prop('fontVariantCaps', (cx, v) => { if (v in CAPS) return cx.__p(73, CAPS[v]); if (['petite-caps', 'all-petite-caps', 'unicase', 'titling-caps'].includes(v)) unsup('canvas fontVariantCaps ' + v); return false; });
  prop('fontKerning', (cx, v) => (['auto', 'normal', 'none'].includes(v) ? cx.__p(75, v === 'none' ? 1 : 0) : false));
  prop('textRendering', (cx, v) => { if (!['auto', 'optimizeSpeed', 'optimizeLegibility', 'geometricPrecision'].includes(v)) return false; if (v !== 'auto') unsup('canvas textRendering ' + v); });
  CanvasRenderingContext2D.prototype.drawFocusIfNeeded = function () {}; // (nothing has the focus in a page no one uses)
  prop('fontStretch', (cx, v) => { if (v !== 'normal') unsup('canvas fontStretch'); });
  const unsup = (w) => host('unsup', w);
  // A large picture read back and not written again, then thousands of paths: they are placed by its pixels. Those are
  // not the same to the last bit as Chromium's (edges are smoothed differently), and one pixel on the other side of a
  // threshold moves every stroke placed after it.
  let readBack = null;
  const placed = () => { if (readBack && ++readBack.paths === 2000) unsup('canvas: thousands of paths placed by the pixels read back from a canvas (the pixels differ slightly from Chromium\'s, and the paths with them)'); };

  const E = g.Element.prototype;
  E.getContext = function (type) {
    if (this.localName !== 'canvas') return null;
    if (type === '2d') {
      if (this.__ctxKind && this.__ctxKind !== '2d') return null; this.__ctxKind = '2d';
      if (!this.__ctx2d) { this.__ctx2d = new CanvasRenderingContext2D(this); const o = arguments[1]; if (o && o.alpha === false) { this.__ctx2d.__opaque = true; this.__ctx2d.__p(9); } }
      return this.__ctx2d;
    }
    return g.__webgl ? g.__webgl(this, type, arguments[1]) : (unsup('canvas.getContext(' + type + ')'), null);
  };
  for (const [k, d] of [['width', 300], ['height', 150]]) Object.defineProperty(E, k, { configurable: true,
    get() { if (this.localName !== 'canvas') return undefined; const v = parseInt(this.getAttribute(k)); return v >= 0 ? v : d; },
    // setting either one, to the same value too, clears the canvas and its state
    set(v) { if (this.localName === 'canvas') { const cx = this.__ctx2d; if (cx) cx.__flush(); this.setAttribute(k, String(v | 0)); if (cx) cx.reset(); if (this.__onresize) this.__onresize(); } } });
  E.captureStream = function () { unsup('canvas.captureStream'); throw new DOMException('captureStream', 'NotSupportedError'); };
  E.toDataURL = function (type, quality) {
    if (this.__ctxKind && this.__ctxKind !== '2d') { unsup('canvas.toDataURL of a ' + this.__ctxKind + ' canvas'); return 'data:,'; }
    if (!this.width || !this.height) return 'data:,';
    const cx = this.getContext('2d'); cx.__flush();
    return host('url', cx.__cid, String(type || 'image/png').toLowerCase(), typeof quality === 'number' ? quality : -1);
  };
  const blob = (el, type, quality) => {
    const url = el.toDataURL(type, quality), i = url.indexOf(','), bin = atob(url.slice(i + 1)), bytes = new Uint8Array(bin.length);
    for (let k = 0; k < bin.length; k++) bytes[k] = bin.charCodeAt(k);
    return new g.Blob([bytes], { type: url.slice(5, url.indexOf(';')), __url: url });
  };
  E.toBlob = function (done, type, quality) { const b = blob(this, type, quality); setTimeout(() => done(b), 0); };
  // An OffscreenCanvas is a canvas that is in no document; an ImageBitmap of a canvas is a copy of it.
  const bitmapOf = (src, w, h) => { const c = document.createElement('canvas'); c.width = w; c.height = h; c.getContext('2d').drawImage(src, 0, 0); c.__bitmap = true; c.close = () => { c.width = 0; c.height = 0; }; return c; };
  g.__bitmapOf = bitmapOf;
  g.OffscreenCanvas = function OffscreenCanvas(w, h) {
    const c = document.createElement('canvas'); c.width = w; c.height = h; c.__offscreen = true;
    c.convertToBlob = (o) => Promise.resolve(blob(c, o && o.type, o && o.quality));
    c.transferToImageBitmap = () => { const b = bitmapOf(c, c.width, c.height); c.getContext('2d').reset(); return b; };
    // in Chromium it is no element, and shows nothing of its own to `Object.keys`
    c.__ctx2d = c.__ctx2d || null; c.__ctxKind = c.__ctxKind || '';
    for (const k of Object.keys(c)) Object.defineProperty(c, k, { enumerable: false });
    Object.defineProperty(c, 'constructor', { value: g.OffscreenCanvas, configurable: true });
    return c;
  };
  const is = (K, key) => Object.defineProperty(K, Symbol.hasInstance, { value: (o) => !!o && o[key] === true });
  is(g.OffscreenCanvas, '__offscreen');
  g.ImageBitmap = function ImageBitmap() { throw new TypeError('Illegal constructor'); }; is(g.ImageBitmap, '__bitmap');
  g.CanvasRenderingContext2D = CanvasRenderingContext2D; g.OffscreenCanvasRenderingContext2D = CanvasRenderingContext2D; g.CanvasGradient = CanvasGradient; g.CanvasPattern = CanvasPattern; 
  g.__hooks.push(() => { for (const c of contexts) if (c.__n || c.canvas.__id !== c.__node) c.__flush(); });
})(globalThis);
