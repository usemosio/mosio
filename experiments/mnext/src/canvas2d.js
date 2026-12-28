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

  // DOMMatrix and DOMPoint, the flat (2D) ones: what a canvas takes and gives. A 3D matrix is refused.
  class DOMPoint { constructor(x = 0, y = 0, z = 0, w = 1) { this.x = x; this.y = y; this.z = z; this.w = w; }
    static fromPoint(p = {}) { return new DOMPoint(p.x, p.y, p.z, p.w); } matrixTransform(m) { return DOMMatrix.fromMatrix(m).transformPoint(this); } }
  const RAD = Math.PI / 180;
  class DOMMatrix {
    constructor(v) {
      this.a = 1; this.b = 0; this.c = 0; this.d = 1; this.e = 0; this.f = 0;
      if (v === undefined || v === 'none') return;
      if (typeof v !== 'string' && v.length === 6) [this.a, this.b, this.c, this.d, this.e, this.f] = Array.from(v, Number);
      else unsup('DOMMatrix from a CSS string or with 3D values');
    }
    static fromMatrix(m = {}) { const r = new DOMMatrix(); for (const [k, l] of [['a', 'm11'], ['b', 'm12'], ['c', 'm21'], ['d', 'm22'], ['e', 'm41'], ['f', 'm42']]) { const v = m[k] !== undefined ? m[k] : m[l]; if (v !== undefined) r[k] = +v; } return r; }
    get m11() { return this.a; } get m12() { return this.b; } get m21() { return this.c; } get m22() { return this.d; } get m41() { return this.e; } get m42() { return this.f; }
    set m11(v) { this.a = v; } set m12(v) { this.b = v; } set m21(v) { this.c = v; } set m22(v) { this.d = v; } set m41(v) { this.e = v; } set m42(v) { this.f = v; }
    get is2D() { return true; } get isIdentity() { return this.a === 1 && !this.b && !this.c && this.d === 1 && !this.e && !this.f; }
    __mul(x, y) { const a = x.a * y.a + x.c * y.b, b = x.b * y.a + x.d * y.b, c = x.a * y.c + x.c * y.d, d = x.b * y.c + x.d * y.d, e = x.a * y.e + x.c * y.f + x.e, f = x.b * y.e + x.d * y.f + x.f;
      this.a = a; this.b = b; this.c = c; this.d = d; this.e = e; this.f = f; return this; }
    multiplySelf(m) { return this.__mul(this, DOMMatrix.fromMatrix(m)); } preMultiplySelf(m) { return this.__mul(DOMMatrix.fromMatrix(m), this); }
    translateSelf(x = 0, y = 0, z = 0) { if (z) unsup('DOMMatrix in 3D'); return this.__mul(this, { a: 1, b: 0, c: 0, d: 1, e: x, f: y }); }
    scaleSelf(x = 1, y = x, z = 1, ox = 0, oy = 0) { if (z !== 1) unsup('DOMMatrix in 3D'); this.translateSelf(ox, oy); this.__mul(this, { a: x, b: 0, c: 0, d: y, e: 0, f: 0 }); return this.translateSelf(-ox, -oy); }
    rotateSelf(x = 0, y, z) { if (y !== undefined || z !== undefined) { if (x || y) unsup('DOMMatrix in 3D'); x = z || 0; } const c = Math.cos(x * RAD), s = Math.sin(x * RAD); return this.__mul(this, { a: c, b: s, c: -s, d: c, e: 0, f: 0 }); }
    skewXSelf(x = 0) { return this.__mul(this, { a: 1, b: 0, c: Math.tan(x * RAD), d: 1, e: 0, f: 0 }); } skewYSelf(y = 0) { return this.__mul(this, { a: 1, b: Math.tan(y * RAD), c: 0, d: 1, e: 0, f: 0 }); }
    invertSelf() { const k = this.a * this.d - this.b * this.c; if (!k) { this.a = this.b = this.c = this.d = this.e = this.f = NaN; return this; }
      const { a, b, c, d, e, f } = this; this.a = d / k; this.b = -b / k; this.c = -c / k; this.d = a / k; this.e = (c * f - d * e) / k; this.f = (b * e - a * f) / k; return this; }
    transformPoint(p = {}) { const x = p.x || 0, y = p.y || 0; return new DOMPoint(this.a * x + this.c * y + this.e, this.b * x + this.d * y + this.f, p.z || 0, p.w === undefined ? 1 : p.w); }
    toString() { return `matrix(${this.a}, ${this.b}, ${this.c}, ${this.d}, ${this.e}, ${this.f})`; }
  }
  for (const n of ['multiply', 'translate', 'scale', 'rotate', 'skewX', 'skewY']) DOMMatrix.prototype[n] = function (...a) { return DOMMatrix.fromMatrix(this)[n + 'Self'](...a); };
  DOMMatrix.prototype.inverse = function () { return DOMMatrix.fromMatrix(this).invertSelf(); };
  g.DOMMatrix = DOMMatrix; g.DOMMatrixReadOnly = DOMMatrix; g.DOMPoint = DOMPoint; g.DOMPointReadOnly = DOMPoint;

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
  const early = new Set();
  g.__hooks.push(() => { if (g.__loading) return; for (const cx of early) if (cx.__earlyText && cx.canvas.__id >= 0) unsup('canvas: text drawn while the page loads, before it waited for its fonts (document.fonts.ready), and not drawn again: Chromium shows it in a font of the machine'); early.clear(); });
  class CanvasRenderingContext2D {
    constructor(canvas) {
      this.canvas = canvas; this.__cid = nextId++; this.__buf = new Float64Array(16384); this.__n = 0; this.__strs = []; this.__smap = new Map(); this.__stack = [];
      this.__v = { fillStyle: '#000000', strokeStyle: '#000000', lineWidth: 1, lineCap: 'butt', lineJoin: 'miter', miterLimit: 10, lineDashOffset: 0, globalAlpha: 1, globalCompositeOperation: 'source-over',
        shadowColor: 'rgba(0, 0, 0, 0)', shadowBlur: 0, shadowOffsetX: 0, shadowOffsetY: 0, font: '10px sans-serif', textAlign: 'start', textBaseline: 'alphabetic', dash: [], imageSmoothingEnabled: true, imageSmoothingQuality: 'low', filter: 'none',
        direction: 'ltr', letterSpacing: '0px', wordSpacing: '0px', fontVariantCaps: 'normal', fontKerning: 'auto', fontStretch: 'normal', textRendering: 'auto' };
      this.__first = { ...this.__v };
      contexts.push(this);
      // not to be seen by `for in`: a library (p5) copies what it finds on a context and writes it back after a resize
      this.__node = undefined; this.__earlyText = false; this.__opaque = false;
      for (const k of Object.keys(this)) if (k.startsWith('__')) Object.defineProperty(this, k, { enumerable: false });
    }
    // ctx.reset(), and what setting the canvas's width or height does
    reset() { this.__v = { ...this.__first, dash: [] }; this.__stack = []; this.__p(8); if (this.__opaque) this.__p(9); }
    isContextLost() { return false; }
    __p(...a) { if (this.__earlyText && !g.__loading) this.__earlyText = false; if (this.__n + a.length > this.__buf.length) this.__flush(); for (let i = 0; i < a.length; i++) this.__buf[this.__n++] = a[i]; }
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
    fill(a, b) { const p = a instanceof Path2D; this.__with(a, () => this.__p(30, (p ? b : a) === 'evenodd' ? 1 : 0)); } stroke(a) { this.__with(a, () => this.__p(31)); }
    clip(a, b) { const p = a instanceof Path2D; this.__with(a, () => this.__p(32, (p ? b : a) === 'evenodd' ? 1 : 0)); }
    isPointInPath(...a) { return this.__hit(a, false); } isPointInStroke(...a) { return this.__hit(a, true); }
    __hit(a, stroke) { const path = a[0] instanceof Path2D ? a.shift() : null; return this.__with(path, () => { this.__flush(); return host('inpath', this.__cid, +a[0], +a[1], a[2] === 'evenodd', stroke) === '1'; }); }
    getTransform() { this.__flush(); return new DOMMatrix(host('matrix', this.__cid).split(',').map(Number)); }
    fillRect(x, y, w, h) { this.__p(33, x, y, w, h); } strokeRect(x, y, w, h) { this.__p(34, x, y, w, h); } clearRect(x, y, w, h) { this.__p(35, x, y, w, h); }
    // Chromium fetches a web font when it is first used: text drawn while the page loads, by a page that has not waited
    // for its fonts, is in a fallback font there and in the page's font here. It matters when that drawing is what a
    // frame shows: the canvas is in the page and nothing was drawn on it again by the end of the first frame.
    __early() { if (g.__loading && !g.__fontsAsked) { this.__earlyText = true; early.add(this); } }
    fillText(t, x, y, m) { this.__early(); this.__p(70, this.__s(String(t)), x, y, m === undefined ? -1 : m); } strokeText(t, x, y, m) { this.__early(); this.__p(71, this.__s(String(t)), x, y, m === undefined ? -1 : m); }
    measureText(t) { this.__flush(); const m = host('measure', this.__cid, String(t)).split(',').map(Number);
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
    getImageData(x, y, w, h) { this.__flush(); const d = new Uint8ClampedArray(w * h * 4); host('get', this.__cid, x, y, w, h, d); return new ImageData(d, w, h); }
    putImageData(im, x, y, dx, dy, dw, dh) {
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
  const num = (name, op) => prop(name, (cx, v) => { v = +v; if (!isFinite(v)) return false; cx.__p(op, v); });
  num('lineWidth', 44); num('miterLimit', 47); num('lineDashOffset', 49); num('globalAlpha', 50); num('shadowBlur', 53);
  prop('lineCap', (cx, v) => (v in CAP ? cx.__p(45, CAP[v]) : false)); prop('lineJoin', (cx, v) => (v in JOIN ? cx.__p(46, JOIN[v]) : false));
  const OPS = ['source-over', 'source-in', 'source-out', 'source-atop', 'destination-over', 'destination-in', 'destination-out', 'destination-atop', 'lighter', 'copy', 'xor', 'multiply', 'screen', 'overlay', 'darken', 'lighten', 'color-dodge', 'color-burn', 'hard-light', 'soft-light', 'difference', 'exclusion', 'hue', 'saturation', 'color', 'luminosity'];
  prop('globalCompositeOperation', (cx, v) => (OPS.includes(v) ? cx.__p(51, cx.__s(v)) : false));
  prop('shadowOffsetX', (cx, v) => cx.__p(54, +v, cx.__v.shadowOffsetY)); prop('shadowOffsetY', (cx, v) => cx.__p(54, cx.__v.shadowOffsetX, +v));
  prop('font', (cx, v) => cx.__p(55, cx.__s(String(v)))); prop('textAlign', (cx, v) => (v in ALIGN ? cx.__p(56, ALIGN[v]) : false)); prop('textBaseline', (cx, v) => (v in BASE ? cx.__p(57, BASE[v]) : false));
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
  prop('fontStretch', (cx, v) => { if (v !== 'normal') unsup('canvas fontStretch'); });
  const unsup = (w) => host('unsup', w);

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
    return c;
  };
  const is = (K, key) => Object.defineProperty(K, Symbol.hasInstance, { value: (o) => !!o && o[key] === true });
  is(g.OffscreenCanvas, '__offscreen');
  g.ImageBitmap = function ImageBitmap() { throw new TypeError('Illegal constructor'); }; is(g.ImageBitmap, '__bitmap');
  g.CanvasRenderingContext2D = CanvasRenderingContext2D; g.OffscreenCanvasRenderingContext2D = CanvasRenderingContext2D; g.CanvasGradient = CanvasGradient; g.CanvasPattern = CanvasPattern; 
  g.__hooks.push(() => { for (const c of contexts) if (c.__n || c.canvas.__id !== c.__node) c.__flush(); });
})(globalThis);
