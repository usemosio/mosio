// CanvasRenderingContext2D for mnext: every call is written as numbers into a buffer that the host plays on Skia when
// the frame ends (or sooner, when the page reads something back).
(function (g) {
  const host = g.__c2d; delete g.__c2d;
  const contexts = []; let nextId = 1, nextGrad = 1;
  const CAP = { butt: 0, round: 1, square: 2 }, JOIN = { miter: 0, round: 1, bevel: 2 };
  const ALIGN = { start: 0, left: 0, center: 1, right: 2, end: 2 }, BASE = { alphabetic: 0, top: 1, middle: 2, bottom: 3, hanging: 4, ideographic: 5 };
  class ImageData { constructor(a, b, c) { if (typeof a === 'number') { this.width = a; this.height = b; this.data = new Uint8ClampedArray(a * b * 4); } else { this.data = a; this.width = b; this.height = c || a.length / 4 / b; } this.colorSpace = 'srgb'; } }
  g.ImageData = ImageData;
  class CanvasGradient { constructor(cx, id) { this.__cx = cx; this.__id = id; } addColorStop(o, c) { this.__cx.__p(63, this.__id, o, this.__cx.__s(String(c))); } }
  const early = new Set();
  g.__hooks.push(() => { if (g.__loading) return; for (const cx of early) if (cx.__earlyText && cx.canvas.__id >= 0) unsup('canvas: text drawn while the page loads, before it waited for its fonts (document.fonts.ready), and not drawn again: Chromium shows it in a font of the machine'); early.clear(); });
  class CanvasRenderingContext2D {
    constructor(canvas) {
      this.canvas = canvas; this.__cid = nextId++; this.__buf = new Float64Array(16384); this.__n = 0; this.__strs = []; this.__smap = new Map(); this.__stack = [];
      this.__v = { fillStyle: '#000000', strokeStyle: '#000000', lineWidth: 1, lineCap: 'butt', lineJoin: 'miter', miterLimit: 10, lineDashOffset: 0, globalAlpha: 1, globalCompositeOperation: 'source-over',
        shadowColor: 'rgba(0, 0, 0, 0)', shadowBlur: 0, shadowOffsetX: 0, shadowOffsetY: 0, font: '10px sans-serif', textAlign: 'start', textBaseline: 'alphabetic', dash: [], imageSmoothingEnabled: true, filter: 'none' };
      contexts.push(this);
    }
    __p(...a) { if (this.__earlyText && !g.__loading) this.__earlyText = false; if (this.__n + a.length > this.__buf.length) this.__flush(); for (let i = 0; i < a.length; i++) this.__buf[this.__n++] = a[i]; }
    __s(s) { let i = this.__smap.get(s); if (i === undefined) { i = this.__strs.length; this.__strs.push(s); this.__smap.set(s, i); } return i; }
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
    arc(x, y, r, s, e, ccw) { this.__p(15, x, y, r, s, e, ccw ? 1 : 0); } ellipse(x, y, rx, ry, rot, s, e, ccw) { this.__p(18, x, y, rx, ry, rot, s, e, ccw ? 1 : 0); }
    arcTo(a, b, c, d, r) { this.__p(19, a, b, c, d, r); } rect(x, y, w, h) { this.__p(16, x, y, w, h); }
    roundRect(x, y, w, h, r) { this.__p(20, x, y, w, h, Array.isArray(r) ? +r[0] || 0 : +r || 0); }
    fill(a) { if (a && typeof a === 'object') return unsup('Path2D'); this.__p(30, a === 'evenodd' ? 1 : 0); } stroke(a) { if (a) return unsup('Path2D'); this.__p(31); }
    clip(a) { if (a && typeof a === 'object') return unsup('Path2D'); this.__p(32, a === 'evenodd' ? 1 : 0); }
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
    createPattern() { unsup('createPattern'); return null; }
    setLineDash(d) { this.__v.dash = Array.from(d); this.__p(48, d.length, ...d); } getLineDash() { return this.__v.dash.slice(); }
    drawImage(img, ...a) {
      const cx = img && img.__ctx2d, m = !cx && g.__mediaSource ? g.__mediaSource(img) : null;
      if (!cx && !m) return unsup('drawImage of something other than a canvas, an image or a video');
      if (cx) cx.__flush();
      // 80: another 2D canvas; 81: an image or the frame a video is at
      const op = cx ? 80 : 81, id = cx ? cx.__cid : m[0], w = cx ? img.width : m[1], h = cx ? img.height : m[2];
      if (a.length === 2) this.__p(op, id, 0, 0, w, h, a[0], a[1], w, h); else if (a.length === 4) this.__p(op, id, 0, 0, w, h, ...a); else this.__p(op, id, ...a);
    }
    getImageData(x, y, w, h) { this.__flush(); const d = new Uint8ClampedArray(w * h * 4); host('get', this.__cid, x, y, w, h, d); return new ImageData(d, w, h); }
    putImageData(im, x, y) { this.__flush(); host('put', this.__cid, x, y, im.width, im.height, im.data); }
    createImageData(w, h) { return typeof w === 'object' ? new ImageData(w.width, w.height) : new ImageData(w, h); }
    getTransform() { unsup('getTransform'); return { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }; } isPointInPath() { unsup('isPointInPath'); return false; }
    getContextAttributes() { return { alpha: true, colorSpace: 'srgb', desynchronized: false, willReadFrequently: false }; }
  }
  const prop = (name, put) => Object.defineProperty(CanvasRenderingContext2D.prototype, name, { get() { return this.__v[name]; }, set(v) { if (put(this, v) !== false) this.__v[name] = v; } });
  const style = (name, col, grad) => prop(name, (cx, v) => { if (v instanceof CanvasGradient) cx.__p(grad, v.__id); else if (typeof v === 'string') cx.__p(col, cx.__s(v)); else return false; });
  style('fillStyle', 40, 41); style('strokeStyle', 42, 43);
  const num = (name, op) => prop(name, (cx, v) => { v = +v; if (!isFinite(v)) return false; cx.__p(op, v); });
  num('lineWidth', 44); num('miterLimit', 47); num('lineDashOffset', 49); num('globalAlpha', 50); num('shadowBlur', 53);
  prop('lineCap', (cx, v) => (v in CAP ? cx.__p(45, CAP[v]) : false)); prop('lineJoin', (cx, v) => (v in JOIN ? cx.__p(46, JOIN[v]) : false));
  prop('globalCompositeOperation', (cx, v) => cx.__p(51, cx.__s(String(v)))); prop('shadowColor', (cx, v) => cx.__p(52, cx.__s(String(v))));
  prop('shadowOffsetX', (cx, v) => cx.__p(54, +v, cx.__v.shadowOffsetY)); prop('shadowOffsetY', (cx, v) => cx.__p(54, cx.__v.shadowOffsetX, +v));
  prop('font', (cx, v) => cx.__p(55, cx.__s(String(v)))); prop('textAlign', (cx, v) => (v in ALIGN ? cx.__p(56, ALIGN[v]) : false)); prop('textBaseline', (cx, v) => (v in BASE ? cx.__p(57, BASE[v]) : false));
  prop('imageSmoothingEnabled', () => {}); prop('filter', (cx, v) => { if (v !== 'none') unsup('context.filter'); }); prop('direction', () => {}); prop('letterSpacing', (cx, v) => { const n = parseFloat(v); if (!isFinite(n)) return false; cx.__p(58, n); });
  const unsup = (w) => host('unsup', w);

  const E = g.Element.prototype;
  E.getContext = function (type) {
    if (this.localName !== 'canvas') return null;
    if (type === '2d') { if (this.__ctxKind && this.__ctxKind !== '2d') return null; this.__ctxKind = '2d'; return this.__ctx2d || (this.__ctx2d = new CanvasRenderingContext2D(this)); }
    return g.__webgl ? g.__webgl(this, type, arguments[1]) : (unsup('canvas.getContext(' + type + ')'), null);
  };
  for (const [k, d] of [['width', 300], ['height', 150]]) Object.defineProperty(E, k, { configurable: true,
    get() { if (this.localName !== 'canvas') return undefined; const v = parseInt(this.getAttribute(k)); return v >= 0 ? v : d; },
    set(v) { if (this.localName === 'canvas') { if (this.__ctx2d) this.__ctx2d.__flush(); this.setAttribute(k, String(v | 0)); if (this.__onresize) this.__onresize(); } } });
  E.toDataURL = function () { unsup('canvas.toDataURL'); return 'data:,'; };
  g.CanvasRenderingContext2D = CanvasRenderingContext2D; g.CanvasGradient = CanvasGradient; 
  g.__hooks.push(() => { for (const c of contexts) if (c.__n || c.canvas.__id !== c.__node) c.__flush(); });
})(globalThis);
