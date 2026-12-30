// Browser APIs a page's scripts and libraries ask for, over what shim.js and media.js give; runs after both.
(function (g) {
  const host = g.__host2; delete g.__host2;
  const seen = new Set(), unsup = (w) => { if (!seen.has(w)) { seen.add(w); host('unsup', w); } };
  const E = g.Element.prototype;
  // querySelectorAll gives arrays here; libraries (anime.js) keep a result only when it is `instanceof NodeList`
  if (!g.NodeList) g.NodeList = class NodeList {};
  if (!g.HTMLCollection) g.HTMLCollection = class HTMLCollection {};
  Object.defineProperty(g.NodeList, Symbol.hasInstance, { value: (o) => Array.isArray(o) && o.__list === true });
  for (const o of [E, document]) { const q = o.querySelectorAll; o.querySelectorAll = function (s) { const r = q.call(this, s); Object.defineProperty(r, '__list', { value: true }); r.item = (i) => r[i] || null; return r; }; }
  Object.defineProperty(g.SVGElement, Symbol.hasInstance, { value: (o) => !!o && !!o.__svg });
  // the page of a video is the focused one, as in the headless Chromium that records it
  if (!document.hasFocus) document.hasFocus = () => true;

  // DOMParser: a document of its own, never drawn and with no part in the page, made of the shim's nodes, none of which
  // the engine knows. What is taken out of it and put in the page is a node like any other.
  const SVG = 'http://www.w3.org/2000/svg', XHTML = 'http://www.w3.org/1999/xhtml', markup = g.__markup, leaf = g.__leaf; delete g.__markup; delete g.__leaf;
  const added = (k, get) => Object.defineProperty(E, k, { configurable: true, get });
  const byId = function (id) { return this.querySelector('[id="' + String(id).replace(/[\\"]/g, '\\$&') + '"]'); };
  class Doc extends g.Element {
    constructor(type) { super(-1, { tag: '#document', attrs: {}, kids: [] }); this.nodeType = 9; this.contentType = type; this.__xml = type !== 'text/html'; this.readyState = 'complete'; this.defaultView = null; this.characterSet = 'UTF-8'; this.URL = this.baseURI = g.location.href; this.compatMode = 'CSS1Compat'; }
    get nodeName() { return '#document'; } get tagName() { return undefined; } get namespaceURI() { return undefined; } get ownerDocument() { return null; } get textContent() { return null; } set textContent(v) {}
    get documentElement() { return this.children[0] || null; } get doctype() { return this.childNodes.find((n) => n.nodeType === 10) || null; } get implementation() { return document.implementation; }
    __part(t) { const r = this.documentElement; return (r && r.children.find((e) => e.__tag === t)) || null; } get head() { return this.__part('head'); } get body() { return this.__part('body'); }
    get title() { const t = this.querySelector('title'); return t ? t.textContent.trim().replace(/\s+/g, ' ') : ''; } set title(v) { let t = this.querySelector('title'); if (!t) { t = this.createElement('title'); if (this.head) this.head.append(t); } t.textContent = v; }
    createElement(t) { return this.__xml ? document.createElementNS(null, t) : document.createElement(t); } createElementNS(ns, t) { return document.createElementNS(ns, t); } createTextNode(t) { return document.createTextNode(t); } createDocumentFragment() { return document.createDocumentFragment(); }
    createComment(t) { return leaf(8, '#comment', String(t)); } createCDATASection(t) { return leaf(4, '#cdata-section', String(t)); }
    importNode(n, deep) { return n.cloneNode(deep); } adoptNode(n) { return document.adoptNode(n); }
    cloneNode(deep) { const d = new Doc(this.contentType); if (deep) for (const n of this.childNodes) d.appendChild(n.cloneNode(true)); return d; }
  }
  g.Document = class Document {}; Object.defineProperty(g.Document, Symbol.hasInstance, { value: (o) => !!o && o.nodeType === 9 }); g.Document.prototype = Doc.prototype;
  const parse = (text, type) => {
    let nodes = JSON.parse(markup(type === 'text/html' ? 'html' : 'xml', text));
    // the document a browser gives for XML it cannot read
    if (typeof nodes === 'string') nodes = [[9], [1, 0, 'html', XHTML, []], [1, 1, 'body', XHTML, []], [1, 2, 'parsererror', XHTML, [['style', 'display: block; white-space: pre; border: 2px solid #c77; padding: 0 1em 0 1em; margin: 1em; background-color: #fdd; color: black']]],
      [1, 3, 'h3', XHTML, []], [3, 4, '', null, 'This page contains the following errors:'], [1, 3, 'div', XHTML, [['style', 'font-family:monospace;font-size:12px']]], [3, 6, '', null, 'error: ' + nodes + '\n'], [1, 3, 'h3', XHTML, []], [3, 8, '', null, 'Below is a rendering of the page up to the first error.']];
    const doc = new Doc(type), made = [doc];
    for (const [t, parent, name, ns, x] of nodes.slice(1)) {
      let n;
      if (t === 1) {
        const at = type === 'text/html' ? -1 : name.indexOf(':');
        n = new g.Element(-1, { tag: name.slice(at + 1), prefix: at > 0 ? name.slice(0, at) : '', svg: ns === SVG, ns: ns === SVG || ns === XHTML ? undefined : ns, attrs: Object.fromEntries(x), kids: [] });
        n.__xl = true;
      } else n = t === 3 ? document.createTextNode(x) : leaf(t, t === 8 ? '#comment' : t === 4 ? '#cdata-section' : name, x);
      n.__pobj = made[parent]; made[parent].__kids.push(n); made.push(n);
    }
    return doc;
  };
  const TYPES = ['text/html', 'text/xml', 'application/xml', 'application/xhtml+xml', 'image/svg+xml'];
  g.DOMParser = class DOMParser {
    parseFromString(text, type) {
      if (!TYPES.includes(type)) throw new TypeError(`Failed to execute 'parseFromString' on 'DOMParser': The provided value '${type}' is not a valid enum value of type SupportedType.`);
      return parse(text, type);
    }
  };
  // what the readers of such documents ask of an element besides (an SVG loader: the <svg> round it, and its style sheet)
  added('getElementById', function () { return this.nodeType === 9 || this.__tag === 'svg' || this.__tag[0] === '#' ? byId : undefined; });
  added('viewportElement', function () { if (!this.__svg) return undefined; let p = this.parentNode; while (p && !(p.__svg && p.__tag === 'svg')) p = p.parentNode; return p || null; });
  E.getElementsByTagNameNS = function (ns, t) { return [...this.querySelectorAll('*')].filter((e) => (t === '*' || e.localName === t) && (ns === '*' || (e.namespaceURI || null) === (ns || null))); };
  added('attributes', function () {
    const el = this, one = (k) => ({ nodeType: 2, name: k, nodeName: k, localName: k.slice(k.indexOf(':') + 1), prefix: k.includes(':') ? k.slice(0, k.indexOf(':')) : null, specified: true, ownerElement: el,
      get namespaceURI() { return k === 'xmlns' || k.startsWith('xmlns:') ? 'http://www.w3.org/2000/xmlns/' : k.startsWith('xlink:') ? 'http://www.w3.org/1999/xlink' : k.includes(':') ? el.lookupNamespaceURI(k.slice(0, k.indexOf(':'))) : null; },
      get value() { return el.getAttribute(k) ?? ''; }, set value(v) { el.setAttribute(k, v); }, get nodeValue() { return this.value; }, set nodeValue(v) { this.value = v; }, get textContent() { return this.value; } });
    const list = Object.keys(el.__attrs).map(one);
    list.item = (i) => list[i] || null; list.getNamedItem = (k) => list.find((a) => a.name === k) || null; list.getNamedItemNS = (ns, k) => list.find((a) => a.localName === k && a.namespaceURI === (ns || null)) || null;
    return list;
  });
  // the rules of a <style> of a parsed document; one of the page has none here
  const KINDS = { charset: 2, import: 3, media: 4, 'font-face': 5, page: 6, keyframes: 7, '-webkit-keyframes': 7, namespace: 10, 'counter-style': 11, supports: 12 };
  added('sheet', function () {
    if (this.nodeType !== 1 || this.__tag !== 'style' || this.ownerDocument === document) return undefined;
    const css = this.textContent.replace(/\/\*[^]*?\*\/|<!--|-->/g, ''), cssRules = [];
    for (let at = 0, open; (open = css.indexOf('{', at)) >= 0;) {
      let end = open + 1, depth = 1; while (end < css.length && depth) { if (css[end] === '{') depth++; else if (css[end] === '}') depth--; end++; }
      const head = css.slice(css.lastIndexOf(';', open) >= at ? css.lastIndexOf(';', open) + 1 : at, open).trim(), body = css.slice(open + 1, depth ? end : end - 1);
      if (head[0] === '@') cssRules.push({ type: KINDS[/^@([\w-]*)/.exec(head)[1].toLowerCase()] || 0, cssText: head + ' {' + body + '}' });
      else { const style = new g.Element(-1, { tag: 'style', attrs: { style: body }, kids: [] }).style, selectorText = head.replace(/\s*,\s*/g, ', '); cssRules.push({ type: 1, selectorText, style, get cssText() { return selectorText + ' { ' + style.cssText.trim() + ' }'; } }); }
      at = end;
    }
    cssRules.item = (i) => cssRules[i] || null; return { cssRules, rules: cssRules, type: 'text/css', disabled: false, ownerNode: this };
  });

  // XMLSerializer: a node as XML, with the namespaces it needs declared where they are not yet
  const esc = (t) => String(t).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;'), quoted = (t) => esc(t).replace(/"/g, '&quot;').replace(/\t/g, '&#9;').replace(/\n/g, '&#10;').replace(/\r/g, '&#13;');
  const EMPTY = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr']);
  const toXML = (n, known) => {
    const inside = (names) => n.childNodes.map((c) => toXML(c, names)).join('');
    switch (n.nodeType) {
      case 1: break; case 4: return '<![CDATA[' + n.data + ']]>'; case 7: return '<?' + n.target + ' ' + n.data + '?>'; case 8: return '<!--' + n.data + '-->'; case 9: return inside(known); case 10: return '<!DOCTYPE ' + n.name + '>';
      default: return esc(n.data);
    }
    if (n.__tag[0] === '#') return inside(known);
    const ns = n.namespaceURI || '', p = n.__prefix || '', name = (p && p + ':') + n.__tag, a = n.__attrs, here = { ...known };
    for (const k in a) if (k.startsWith('xmlns:')) here[k.slice(6)] = a[k];
    let out = '<' + name; const own = 'xmlns' in a && (p || a.xmlns === ns);
    if (own) here[''] = a.xmlns;
    if ((here[p] || '') !== ns) { here[p] = ns; out += ' xmlns' + (p && ':' + p) + '="' + quoted(ns) + '"'; }
    for (const k in a) { if (k === 'xmlns' && !own) continue; if (k.startsWith('xlink:') && !here.xlink) { here.xlink = 'http://www.w3.org/1999/xlink'; out += ' xmlns:xlink="' + here.xlink + '"'; } out += ' ' + k + '="' + quoted(a[k]) + '"'; }
    const html = ns === XHTML; if (html && EMPTY.has(n.__tag)) return out + ' />';
    return n.childNodes.length || html ? out + '>' + inside(here) + '</' + name + '>' : out + '/>';
  };
  g.XMLSerializer = class XMLSerializer { serializeToString(n) { if (!n || !n.nodeType) throw new TypeError("Failed to execute 'serializeToString' on 'XMLSerializer': parameter 1 is not of type 'Node'."); return toXML(n, { xml: 'http://www.w3.org/XML/1998/namespace' }); } };
  // the markup of a node of an XML document is XML
  for (const [k, write] of [['outerHTML', (e) => toXML(e, {})], ['innerHTML', (e) => e.childNodes.map((n) => toXML(n, {})).join('')]]) {
    const old = Object.getOwnPropertyDescriptor(E, k);
    Object.defineProperty(E, k, { configurable: true, get() { return this.__id < 0 && (this.ownerDocument || this).__xml ? write(this) : old.get.call(this); },
      set: old.set && function (v) { if (this.__ns !== undefined) unsup('innerHTML of an element that is neither HTML nor SVG'); old.set.call(this, v); } });
  }
  document.implementation = {
    createHTMLDocument(title) { const d = parse('<!DOCTYPE html><html><head></head><body></body></html>', 'text/html'); if (title !== undefined) d.title = String(title); return d; },
    createDocument(ns, name) { const d = new Doc(ns === SVG ? 'image/svg+xml' : ns === XHTML ? 'application/xhtml+xml' : 'application/xml'); if (name) d.appendChild(d.createElementNS(ns, name)); return d; },
    hasFeature: () => true,
  };
  // A range is there to turn markup into nodes; what else one can do (where text is, moving parts of it) is not.
  g.Range = class Range {
    constructor() { this.startContainer = this.endContainer = this.commonAncestorContainer = document; this.collapsed = true; this.startOffset = this.endOffset = 0; }
    selectNode(n) { this.__in(n.parentNode || document); } selectNodeContents(n) { this.__in(n); } setStart(n) { this.__in(n); } setEnd() {} setStartBefore(n) { this.selectNode(n); } setStartAfter(n) { this.selectNode(n); } setEndBefore() {} setEndAfter() {} collapse() {} detach() {}
    __in(n) { this.startContainer = this.endContainer = this.commonAncestorContainer = n; }
    createContextualFragment(text) {
      const at = this.startContainer, el = at.nodeType === 3 ? at.parentNode : at, box = el && el.__svg && el.__tag !== 'foreignObject' ? document.createElementNS(SVG, 'g') : document.createElement('div'), f = document.createDocumentFragment();
      box.innerHTML = text; if (box.querySelector('script')) unsup('Range.createContextualFragment with a script'); f.append(...box.childNodes); return f;
    }
  };
  for (const k of ['getBoundingClientRect', 'getClientRects', 'cloneContents', 'cloneRange', 'extractContents', 'deleteContents', 'insertNode', 'surroundContents', 'compareBoundaryPoints', 'toString']) g.Range.prototype[k] = () => { unsup('Range.' + k); throw new DOMException('Range.' + k + ' is not supported', 'NotSupportedError'); };
  document.createRange = () => new g.Range();

  // V8 alone has no TextDecoder, TextEncoder, atob or btoa; fetch(...).json() and many libraries need them.
  if (!g.TextDecoder) g.TextDecoder = class TextDecoder {
    constructor(label = 'utf-8', o = {}) {
      const l = String(label).trim().toLowerCase();
      this.encoding = ['utf-8', 'utf8', 'unicode-1-1-utf-8'].includes(l) ? 'utf-8' : ['utf-16le', 'utf-16'].includes(l) ? 'utf-16le' : null;
      if (!this.encoding) { unsup('TextDecoder: ' + l); this.encoding = 'utf-8'; }
      this.fatal = !!o.fatal; this.ignoreBOM = !!o.ignoreBOM; this.__rest = null; this.__bom = false;
    }
    decode(input, o = {}) {
      let b = input === undefined ? new Uint8Array(0) : ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : new Uint8Array(input);
      if (this.__rest) { const all = new Uint8Array(this.__rest.length + b.length); all.set(this.__rest); all.set(b, this.__rest.length); b = all; this.__rest = null; }
      let out = '', u = [];
      const put = (c) => { if (c > 0xffff) { c -= 0x10000; u.push(0xd800 + (c >> 10), 0xdc00 + (c & 1023)); } else u.push(c); if (u.length > 8000) { out += String.fromCharCode.apply(null, u); u = []; } };
      const bad = () => { if (this.fatal) throw new TypeError('The encoded data was not valid.'); put(0xfffd); };
      let i = 0;
      if (this.encoding === 'utf-16le') {
        for (; i + 1 < b.length; i += 2) u.push(b[i] | (b[i + 1] << 8)), u.length > 8000 && (out += String.fromCharCode.apply(null, u), u = []);
        if (i < b.length) { if (o.stream) this.__rest = b.slice(i); else bad(); }
      } else {
        while (i < b.length) {
          const c = b[i];
          if (c < 0x80) { put(c); i++; continue; }
          const need = c >= 0xc2 && c <= 0xdf ? 1 : c >= 0xe0 && c <= 0xef ? 2 : c >= 0xf0 && c <= 0xf4 ? 3 : 0;
          if (!need) { bad(); i++; continue; }
          let cp = c & (0x3f >> need), k = 1;
          for (; k <= need && i + k < b.length; k++) {
            const d = b[i + k], lo = k === 1 ? (c === 0xe0 ? 0xa0 : c === 0xf0 ? 0x90 : 0x80) : 0x80, hi = k === 1 ? (c === 0xed ? 0x9f : c === 0xf4 ? 0x8f : 0xbf) : 0xbf;
            if (d < lo || d > hi) break;
            cp = (cp << 6) | (d & 0x3f);
          }
          if (k > need) put(cp);
          else if (i + k >= b.length && o.stream) { this.__rest = b.slice(i); break; }
          else bad();
          i += k;
        }
      }
      out += String.fromCharCode.apply(null, u);
      if (!this.__bom && out.length) { this.__bom = true; if (!this.ignoreBOM && out.charCodeAt(0) === 0xfeff) out = out.slice(1); }
      if (!o.stream) this.__bom = false;
      return out;
    }
  };
  if (!g.TextEncoder) g.TextEncoder = class TextEncoder {
    get encoding() { return 'utf-8'; }
    encodeInto(text, dest) {
      const s = String(text); let read = 0, written = 0;
      for (const ch of s) {
        let c = ch.codePointAt(0); if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
        const n = c < 0x80 ? 1 : c < 0x800 ? 2 : c < 0x10000 ? 3 : 4;
        if (written + n > dest.length) break;
        if (n === 1) dest[written] = c;
        else { dest[written] = ((0xf00 >> n) & 0xff) | (c >> (6 * (n - 1))); for (let k = 1; k < n; k++) dest[written + k] = 0x80 | ((c >> (6 * (n - 1 - k))) & 0x3f); }
        written += n; read += ch.length;
      }
      return { read, written };
    }
    encode(text = '') { const out = new Uint8Array(String(text).length * 3); return out.slice(0, this.encodeInto(text, out).written); }
  };
  const B64 = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  const invalid = () => { throw new DOMException('The string is not correctly encoded.', 'InvalidCharacterError'); };
  if (!g.atob) g.atob = (s) => {
    s = String(s).replace(/[\t\n\f\r ]/g, ''); if (s.length % 4 === 0) s = s.replace(/={1,2}$/, '');
    if (s.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(s)) invalid();
    let out = '', acc = 0, bits = 0;
    for (const ch of s) { acc = ((acc << 6) | B64.indexOf(ch)) & 0xffffff; bits += 6; if (bits >= 8) { bits -= 8; out += String.fromCharCode((acc >> bits) & 255); } }
    return out;
  };
  if (!g.btoa) g.btoa = (s) => {
    s = String(s); let out = '';
    for (let i = 0; i < s.length; i += 3) {
      const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2);
      if (a > 255 || b > 255 || c > 255) invalid();
      const n = (a << 16) | ((b || 0) << 8) | (c || 0);
      out += B64[n >> 18] + B64[(n >> 12) & 63] + (i + 1 < s.length ? B64[(n >> 6) & 63] : '=') + (i + 2 < s.length ? B64[n & 63] : '=');
    }
    return out;
  };
  if (!g.DOMException) g.DOMException = class DOMException extends Error { constructor(message = '', name = 'Error') { super(message); this.name = name; } };

  // URL: http addresses and relative ones, and the blob: addresses of the page's own data
  const blobs = new Map(); let nextBlob = 1;
  if (!g.URL) g.URL = class URL {
    constructor(spec, base) {
      let s = String(spec);
      if (!/^[a-z][a-z0-9+.-]*:/i.test(s)) {
        if (base === undefined) throw new TypeError('Failed to construct \'URL\': Invalid URL');
        const b = new URL(base);
        if (s.startsWith('//')) s = b.protocol + s;
        else if (s.startsWith('/')) s = b.origin + s;
        else if (s.startsWith('?')) s = b.origin + b.pathname + s;
        else if (s === '' || s.startsWith('#')) s = b.origin + b.pathname + b.search + s;
        else s = b.origin + b.pathname.replace(/[^/]*$/, '') + s;
      }
      const m = /^([a-z][a-z0-9+.-]*:)(?:\/\/([^/?#]*))?([^?#]*)(\?[^#]*)?(#.*)?$/i.exec(s);
      if (!m) throw new TypeError('Failed to construct \'URL\': Invalid URL');
      this.protocol = m[1].toLowerCase(); this.host = m[2] || ''; [this.hostname, this.port = ''] = this.host.split(':');
      let path = m[3];
      if (m[2] !== undefined) { const out = []; const parts = path.split('/').slice(1);
        parts.forEach((p, i) => { if (p === '..') out.pop(); else if (p !== '.') { out.push(p); return; } if (i === parts.length - 1) out.push(''); });
        path = '/' + out.join('/'); }
      this.pathname = path; this.search = m[4] === '?' ? '' : m[4] || ''; this.hash = m[5] === '#' ? '' : m[5] || '';
      this.origin = /^https?:$/.test(this.protocol) ? this.protocol + '//' + this.host : 'null';
      this.__head = this.protocol + (m[2] !== undefined ? '//' + this.host : '');
    }
    get href() { return this.__head + this.pathname + this.search + this.hash; }
    toString() { return this.href; } toJSON() { return this.href; }
    get searchParams() { if (!this.__sp) { this.__sp = new g.URLSearchParams(this.search); this.__sp.__url = this; } return this.__sp; }
  };
  // a query string; changes to a URL's own show in its `search`
  if (!g.URLSearchParams) g.URLSearchParams = class URLSearchParams {
    constructor(init = '') {
      const dec = (t) => { t = t.replace(/\+/g, ' '); try { return decodeURIComponent(t); } catch (e) { return t; } };
      this.__p = typeof init === 'string' ? init.replace(/^\?/, '').split('&').filter(Boolean).map((x) => { const i = x.indexOf('='); return i < 0 ? [dec(x), ''] : [dec(x.slice(0, i)), dec(x.slice(i + 1))]; })
        : (Array.isArray(init) ? init : Object.entries(init || {})).map(([a, b]) => [String(a), String(b)]);
    }
    get(k) { const x = this.__p.find((p) => p[0] === String(k)); return x ? x[1] : null; }
    getAll(k) { return this.__p.filter((p) => p[0] === String(k)).map((p) => p[1]); }
    has(k) { return this.__p.some((p) => p[0] === String(k)); }
    forEach(f, self) { for (const [k, v] of this.__p) f.call(self, v, k, this); }
    *entries() { for (const p of this.__p) yield [p[0], p[1]]; } *keys() { for (const p of this.__p) yield p[0]; } *values() { for (const p of this.__p) yield p[1]; }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this.__p.map((p) => p.map((t) => encodeURIComponent(t).replace(/%20/g, '+')).join('=')).join('&'); }
    __put() { if (this.__url) this.__url.search = this.__p.length ? '?' + this.toString() : ''; }
    append(k, v) { this.__p.push([String(k), String(v)]); this.__put(); }
    delete(k) { this.__p = this.__p.filter((p) => p[0] !== String(k)); this.__put(); }
    set(k, v) { const i = this.__p.findIndex((p) => p[0] === String(k)); if (i < 0) return this.append(k, v); this.__p = this.__p.filter((p, j) => j <= i || p[0] !== String(k)); this.__p[i] = [String(k), String(v)]; this.__put(); }
    sort() { this.__p.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); this.__put(); }
  };
  g.URL.createObjectURL = (b) => { const u = 'blob:http://mosio.local/' + nextBlob++; blobs.set(u, b); return u; };
  g.URL.revokeObjectURL = (u) => { blobs.delete(String(u)); };
  const fetch0 = g.fetch;
  g.fetch = (input, o) => {
    const url = String(input && input.url ? input.url : input);
    if (!url.startsWith('blob:')) return fetch0(input, o);
    const b = blobs.get(url);
    if (!b) return Promise.reject(new TypeError('Failed to fetch'));
    return b.arrayBuffer().then((buf) => { const r = new g.Response(buf, url, true), h = r.headers.get; r.headers.get = (k) => (String(k).toLowerCase() === 'content-type' ? b.type || null : h(k)); r.__type = b.type; return r; });
  };

  // XMLHttpRequest: a GET of a file of the project or of a blob. The file is there at once; the events come after the
  // script that sent it, as in a browser.
  g.XMLHttpRequest = class XMLHttpRequest {
    constructor() { this.readyState = 0; this.status = 0; this.statusText = ''; this.responseType = ''; this.response = null; this.responseURL = ''; this.timeout = 0; this.withCredentials = false; this.__on = {}; this.__type = null; this.upload = { addEventListener() {} }; }
    open(method, url, async = true) { if (String(method).toUpperCase() !== 'GET') unsup('network: XMLHttpRequest with ' + method); if (async === false) unsup('XMLHttpRequest: a synchronous request'); this.__url = String(url); this.__state(1); }
    setRequestHeader() {} overrideMimeType(t) { this.__type = t; }
    getResponseHeader(k) { return this.__res ? this.__res.headers.get(k) : null; }
    getAllResponseHeaders() { return this.__res ? ['content-length', 'content-type'].map((k) => k + ': ' + this.__res.headers.get(k) + '\r\n').join('') : ''; }
    addEventListener(t, f) { (this.__on[t] || (this.__on[t] = [])).push(f); }
    removeEventListener(t, f) { const l = this.__on[t]; if (l) this.__on[t] = l.filter((x) => x !== f); }
    __emit(type, extra) { const e = { type, target: this, currentTarget: this, ...extra }; const on = this['on' + type]; if (typeof on === 'function') on.call(this, e); for (const f of this.__on[type] || []) (typeof f === 'function' ? f : f.handleEvent).call(this, e); }
    __state(n) { this.readyState = n; this.__emit('readystatechange'); }
    abort() { this.__url = null; this.readyState = 0; }
    get responseText() { if (this.responseType !== '' && this.responseType !== 'text') throw new DOMException('responseText is only there for text', 'InvalidStateError'); return this.__text || ''; }
    get responseXML() { unsup('XMLHttpRequest.responseXML'); return null; }
    send() {
      const url = this.__url;
      g.fetch(url).then(async (res) => {
        if (this.__url !== url) return;
        const buf = await res.arrayBuffer();
        this.__res = res; this.status = res.status; this.statusText = res.statusText; this.responseURL = new g.URL(url, g.location.href).href;
        const t = this.responseType;
        if (t === 'arraybuffer') this.response = buf;
        else if (t === 'blob') this.response = new g.Blob([buf], { type: this.__type || res.headers.get('content-type') });
        else { const text = new TextDecoder().decode(buf); if (t === 'json') { try { this.response = JSON.parse(text); } catch (e) { this.response = null; } } else { if (t === 'document') unsup('XMLHttpRequest: a document'); this.__text = text; this.response = text; } }
        this.__state(2); this.__state(3); this.__state(4);
        const p = { lengthComputable: true, loaded: buf.byteLength, total: buf.byteLength };
        this.__emit('progress', p); this.__emit('load', p); this.__emit('loadend', p);
      }, () => { this.__state(4); this.__emit('error'); this.__emit('loadend'); }).catch((e) => { g.console.error(e); unsup('script error: in an XMLHttpRequest handler: ' + (e && e.message)); });
    }
  };
  for (const [i, n] of ['UNSENT', 'OPENED', 'HEADERS_RECEIVED', 'LOADING', 'DONE'].entries()) g.XMLHttpRequest[n] = g.XMLHttpRequest.prototype[n] = i;

  // SVG's own animation (SMIL) is not run. The calls that steer it are there so the script goes on; a page that has
  // an animation element is refused.
  for (const n of ['pauseAnimations', 'unpauseAnimations', 'setCurrentTime', 'beginElement', 'beginElementAt', 'endElement', 'endElementAt']) if (!E[n]) E[n] = function () {};
  if (!E.getCurrentTime) E.getCurrentTime = () => 0;

  // Custom elements and shadow trees are not drawn. A library may define an element the page never uses, so the
  // definition alone is not refused.
  const defined = new Map();
  g.customElements = {
    define(name, cls) { defined.set(String(name), cls); }, get: (n) => defined.get(n), upgrade() {},
    whenDefined: (n) => (defined.has(n) ? Promise.resolve(defined.get(n)) : new Promise(() => {})),
  };
  E.attachShadow = function () { unsup('shadow DOM'); return (this.shadowRoot = document.createElement('div')); };

  // document.getAnimations: element.animate's (shim.js) and the page's CSS animations. Mosio's runtime pauses every animation and sets it to the
  // frame's time on each frame, so what a script does to their time or play state never shows: nothing to do here.
  const animated = document.getAnimations;
  document.getAnimations = () => {
    const out = animated();
    for (const el of document.querySelectorAll('*')) {
      const names = g.getComputedStyle(el).animationName;
      if (!names || names === 'none') continue;
      for (const name of names.split(',').map((s) => s.trim())) {
        if (name.startsWith('__wa')) continue;
        const a = { animationName: name, id: '', effect: { target: el }, playState: 'running', currentTime: 0, pause() {}, play() {}, finish() {}, persist() {} };
        for (const n of ['cancel', 'reverse', 'commitStyles', 'updatePlaybackRate']) a[n] = () => unsup('document.getAnimations: ' + n + '()');
        for (const n of ['finished', 'ready', 'startTime', 'playbackRate']) Object.defineProperty(a, n, { get() { unsup('document.getAnimations: .' + n); return undefined; } });
        out.push(a);
      }
    }
    return out;
  };

  // What is drawn of <progress>, <meter>, <details> and <q> is Chromium's own look; a page that changes it in a way
  // that is not drawn is refused.
  const controls = () => {
    for (const el of document.querySelectorAll('progress, meter')) {
      if (el.localName === 'progress' && !el.hasAttribute('value')) unsup('element: progress without a value (it moves)');
      const s = g.getComputedStyle(el);
      if (s.backgroundColor !== 'rgba(0, 0, 0, 0)' || s.borderTopStyle !== 'none' || s.borderLeftStyle !== 'none' || (s.backgroundImage && s.backgroundImage !== 'none')) unsup('element: ' + el.localName + ' with a background or border of the page\'s own');
    }
    if (document.querySelector('progress, meter'))
      for (const sheet of document.querySelectorAll('style')) if (/-(webkit|moz)-(progress|meter|appearance)|(^|[^-\w])appearance\s*:/.test(sheet.textContent)) unsup('element: progress or meter restyled (appearance, ::-webkit-progress-bar)');
    for (const el of document.querySelectorAll('details')) if (!el.hasAttribute('open') && !el.querySelector('summary')) unsup('element: details without a summary');
    for (const el of document.querySelectorAll('[lang]')) if (el.getAttribute('lang') && !/^(en|id)\b/i.test(el.getAttribute('lang')) && (el.localName === 'q' || el.querySelector('q'))) unsup('element: q in a language with other quote marks');
  };
  // HyperFrames' producer seeks what a page hands it through these; Chrome then draws the sought frame, and nothing
  // here calls them
  const hook = (name) => unsup('HyperFrames seek hook (' + name + '): it is not called');
  const add = g.addEventListener;
  g.addEventListener = function (t, ...r) { if (t === 'hf-seek') hook(t); return add.call(this, t, ...r); };
  for (const name of ['__hfAnime', '__hfLottie']) {
    let value;
    Object.defineProperty(g, name, { configurable: true, enumerable: true, get: () => value, set: (v) => { value = v; hook('window.' + name); } });
  }

  // looked for in the document after every frame's scripts
  g.__hooks.push(() => {
    controls();
    if (document.querySelector('animate, animateTransform, animateMotion, set')) unsup('svg: SMIL animation (<animate>, <animateTransform>, <animateMotion>, <set>)');
    if (document.querySelector('template[shadowrootmode]')) unsup('shadow DOM');
    for (const n of defined.keys()) if (document.querySelector(n)) unsup('custom elements (<' + n + '>)');
  });
})(globalThis);
