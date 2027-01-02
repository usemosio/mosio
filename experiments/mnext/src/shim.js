// The browser a page's scripts see: a DOM that lives in the Rust document. An element here is a handle on a node id.
// Reads that need style or layout go to the host (which first applies what the script changed), writes are queued and
// handed over at the end of a frame.
(function (g) {
  const host = g.__host; delete g.__host;
  let ops = []; const dirty = new Set();
  const pend = () => {
    for (const e of dirty) ops.push([e.__id, 'style', e.__attrs.style || '']);
    dirty.clear(); if (!ops.length) return ''; const s = JSON.stringify(ops); ops = []; return s;
  };
  const H = (cmd, a, b) => host(cmd, a == null ? '' : String(a), b == null ? '' : String(b), pend());
  // the web fonts held back while the first scripts run come in (only while loading: a frame has them)
  g.__fontsIn = () => { if (g.__loading) H('fontsin'); };
  g.__markup = (kind, text) => host('markup', kind, String(text), '');
  g.__imgsrc = (el) => (el.__id >= 0 ? H('imgsrc', el.__id) : '');
  const kebab = (s) => (s[0] === '-' ? s : s.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase()).replace(/^(webkit|moz|ms)-/, '-$1-'));
  const propOk = new Map();
  const isProp = (k) => { let v = propOk.get(k); if (v === undefined) { v = host('isprop', k, '', '') === '1'; propOk.set(k, v); } return v; };
  const decls = (text) => {
    const out = []; let depth = 0, start = 0, q = '';
    const push = (s) => { const i = s.indexOf(':'); if (i > 0) out.push([s.slice(0, i).trim().toLowerCase().startsWith('--') ? s.slice(0, i).trim() : s.slice(0, i).trim().toLowerCase(), s.slice(i + 1).trim()]); };
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (q) { if (c === q) q = ''; } else if (c === '"' || c === "'") q = c; else if (c === '(') depth++; else if (c === ')') depth--; else if (c === ';' && depth === 0) { push(text.slice(start, i)); start = i + 1; }
    }
    push(text.slice(start)); return out;
  };
  // a value the engine does not take is not stored, as in a browser; asked once per property and value
  const valOk = new Map();
  const valueOk = (k, v) => {
    if (k.startsWith('--') || !isProp(k) || map_plain.test(v)) return true;
    const key = k + '\u0001' + v; let r = valOk.get(key);
    if (r === undefined) { if (valOk.size > 4000) valOk.clear(); r = host('cssok', k, v, '') === '1'; valOk.set(key, r); }
    return r;
  };
  const map_plain = /^-?[\d.]+(px|%|em|rem|deg|s|ms)?$/;
  function mkStyle(el) {
    const map = new Map(decls(el.__attrs.style || ''));
    // Chromium writes the attribute as `name: value; name: value;`, which a page that prints it shows
    const write = () => { let s = ''; for (const [k, v] of map) s += (s && ' ') + k + ': ' + v + ';'; el.__attrs.style = s; if (el.__id >= 0) dirty.add(el); };
    const api = {
      setProperty(k, v) { k = kebab(k); if (v === '' || v == null) map.delete(k); else { v = String(v).trim(); if (!valueOk(k, v)) return; map.set(k, k === 'transform' ? v.replace(/translate\w*\([^)]*\)/g, (f) => f.replace(/([(,]\s*)0(?=\s*[,)])/g, '$10px')) : v); } write(); },
      getPropertyValue(k) { return map.get(kebab(k)) ?? ''; },
      removeProperty(k) { k = kebab(k); const o = map.get(k) ?? ''; map.delete(k); write(); return o; },
    };
    return new Proxy(api, {
      get(t, k) { if (typeof k !== 'string') return undefined; if (k in t) return t[k]; if (k === 'cssText') return el.__attrs.style || ''; if (k === 'length') return map.size; if (/^\d+$/.test(k)) return [...map.keys()][k] ?? ''; return map.get(kebab(k)) ?? ''; },
      set(t, k, v) { if (k === 'cssText') { map.clear(); for (const [a, b] of decls(String(v))) map.set(a, b); write(); } else t.setProperty(k, v); return true; },
      has(t, k) { return typeof k === 'string' && (k in t || k === 'cssText' || isProp(kebab(k))); },
    });
  }
  const els = new Map();
  const node = (id) => { let e = els.get(id); if (!e) { const i = JSON.parse(host('info', String(id), '', '')); e = i.t === 1 ? new Element(id, i) : new Text(id, i); els.set(id, e); } return e; };
  const wake = (c) => { if (c.__inert) { c.__inert = false; if (c.nodeType === 1) c.childNodes.forEach(wake); } };
  const el_point = () => ({ x: 0, y: 0, matrixTransform(m) { const p = el_point(); p.x = m.a * this.x + m.c * this.y + m.e; p.y = m.b * this.x + m.d * this.y + m.f; return p; } });
  // Selectors over nodes that are not in the page (made by the script and not put in yet, or of a parsed document): the
  // engine only knows the page's. A selector it does not read is named in the result, as one the engine does not take is.
  const SEL_NAME = /(?:\\[0-9a-f]{1,6}\s?|\\[^]|[\w\u0080-\uffff-])+/iy, unescape = (t) => t.replace(/\\([0-9a-f]{1,6})\s?|\\([^])/gi, (m, h, c) => (h ? String.fromCodePoint(parseInt(h, 16)) : c));
  const isEl = (n) => !!n && n.nodeType === 1 && n.__tag[0] !== '#', above = (e) => (isEl(e.parentNode) ? e.parentNode : null), beside = (e) => (e.parentNode ? e.parentNode.children : [e]);
  const isHtml = (e) => !e.__svg && e.__ns === undefined && !e.ownerDocument.__xml;
  const under = (top) => { const out = [], go = (n) => { for (const c of n.childNodes) if (c.nodeType === 1) { out.push(c); go(c); } }; go(top); return out; };
  const selectors = new Map();
  const selector = (text) => {
    let at = 0; const bad = () => { throw new SyntaxError(text); };
    const eat = (re) => { re.lastIndex = at; const m = re.exec(text); if (m) at = re.lastIndex; return m; }, name = () => unescape((eat(SEL_NAME) || bad())[0]);
    const nth = (list, back) => { const m = eat(/\s*(?:(even|odd)|([+-]?\d*)n(?:\s*([+-])\s*(\d+))?|([+-]?\d+))\s*\)/iy) || bad();
      const a = m[1] ? 2 : m[2] !== undefined ? (/\d/.test(m[2]) ? +m[2] : m[2] === '-' ? -1 : 1) : 0, b = m[1] ? +(m[1].toLowerCase() === 'odd') : m[2] !== undefined ? +((m[3] || '') + (m[4] || 0)) : +m[5];
      return (e) => { const l = list(e), i = back ? l.length - l.indexOf(e) : l.indexOf(e) + 1; return a ? (i - b) / a >= 0 && (i - b) % a === 0 : i === b; }; };
    const same = (e) => beside(e).filter((x) => x.__tag === e.__tag && x.namespaceURI === e.namespaceURI);
    const pseudo = (k) => { switch (k) {
      case 'not(': { const l = list(true); return (e, s) => !l.some((c) => hit(e, c, c.length - 1, s)); }
      case 'is(': case 'where(': { const l = list(true); return (e, s) => l.some((c) => hit(e, c, c.length - 1, s)); }
      case 'nth-child(': return nth(beside); case 'nth-last-child(': return nth(beside, true); case 'nth-of-type(': return nth(same); case 'nth-last-of-type(': return nth(same, true);
      case 'first-child': return (e) => beside(e)[0] === e; case 'last-child': return (e) => beside(e).at(-1) === e; case 'only-child': return (e) => beside(e).length === 1;
      case 'first-of-type': return (e) => same(e)[0] === e; case 'last-of-type': return (e) => same(e).at(-1) === e; case 'only-of-type': return (e) => same(e).length === 1;
      case 'empty': return (e) => !e.childNodes.some((n) => n.nodeType === 1 || ((n.nodeType === 3 || n.nodeType === 4) && n.data)); case 'root': return (e) => !!e.parentNode && e.parentNode.nodeType === 9; case 'scope': return (e, s) => e === s || (s.nodeType === 9 && e.parentNode === s);
      default: return bad(); } };
    const attribute = () => { const any = eat(/\s*\*\|/y); eat(/\s*/y); const k = name(); if (k.includes(':')) bad();
      const m = eat(/\s*(?:([~|^$*]?=)\s*(?:"((?:\\[^]|[^"\\])*)"|'((?:\\[^]|[^'\\])*)'|((?:\\[^]|[\w\u0080-\uffff-])+))\s*([is])?\s*)?\]/iy) || bad(), low = /i/i.test(m[5] || ''), fold = (t) => (low ? t.toLowerCase() : t), v = fold(unescape(m[2] ?? m[3] ?? m[4] ?? ''));
      const test = { '=': (x) => x === v, '~=': (x) => !!v && !/\s/.test(v) && x.split(/\s+/).includes(v), '|=': (x) => x === v || x.startsWith(v + '-'), '^=': (x) => !!v && x.startsWith(v), '$=': (x) => !!v && x.endsWith(v), '*=': (x) => !!v && x.includes(v) }[m[1]] || (() => true);
      return (e) => Object.keys(e.__attrs).some((q) => (q === (isHtml(e) ? k.toLowerCase() : k) || (any && q.endsWith(':' + k))) && test(fold(e.__attrs[q]))); };
    const compound = () => { const tests = []; let m;
      if (!eat(/\*(?!\|)/y) && !/[#.[:]/.test(text[at] || '')) { const t = name(), low = t.toLowerCase(); tests.push((e) => e.__tag === (isHtml(e) ? low : t)); } else if (/[*]/.test(text[at - 1] || '')) tests.push(() => true);
      while ((m = eat(/[#.[]|:(?!:)/y))) {
        if (m[0] === '#') { const v = name(); tests.push((e) => e.__attrs.id === v); }
        else if (m[0] === '.') { const v = name(); tests.push((e) => (e.__attrs.class || '').split(/\s+/).includes(v)); }
        else tests.push(m[0] === '[' ? attribute() : pseudo((eat(/[a-z-]+\(?/iy) || bad())[0].toLowerCase())); }
      return tests.length ? tests : bad(); };
    const complex = () => { eat(/\s*/y); const parts = [['', compound()]]; let m; while ((m = eat(/\s*([>+~])\s*|\s+(?=[^\s,)])/y))) parts.push([m[1] || ' ', compound()]); return parts; };
    const list = (inner) => { const out = []; do out.push(complex()); while (eat(/\s*,/y)); eat(/\s*/y); if (inner ? !eat(/\)/y) : at < text.length) bad(); return out; };
    return list(false);
  };
  // whether an element is what the first `n + 1` parts of a selector name
  const hit = (e, parts, n, scope) => {
    if (!parts[n][1].every((t) => t(e, scope))) return false; if (!n) return true;
    switch (parts[n][0]) {
      case '>': { const p = above(e); return !!p && hit(p, parts, n - 1, scope); } case '+': { const p = e.previousElementSibling; return !!p && hit(p, parts, n - 1, scope); }
      case '~': for (let p = e.previousElementSibling; p; p = p.previousElementSibling) if (hit(p, parts, n - 1, scope)) return true; return false;
      default: for (let p = above(e); p; p = above(p)) if (hit(p, parts, n - 1, scope)) return true; return false; } };
  const picks = (e, text, scope) => { text = String(text); let l = selectors.get(text);
    if (!l) { try { l = selector(text); } catch (x) { if (!(x instanceof SyntaxError)) throw x; unsup('selector ' + text + ', on nodes that are not in the page'); l = []; } selectors.set(text, l); }
    return l.some((c) => hit(e, c, c.length - 1, scope)); };
  class Node { addEventListener(t) { g.__unfired(t); } removeEventListener() {} dispatchEvent() { return true; }
    // the page's, or the parsed document (see DOMParser in browser.js) the node is in
    get ownerDocument() { if (this.__id >= 0) return document; let n = this; while (n.__pobj) n = n.__pobj; return n.nodeType === 9 ? n : document; }
    get nextSibling() { const p = this.parentNode; if (!p) return null; const c = p.childNodes; return c[c.indexOf(this) + 1] || null; }
    get previousSibling() { const p = this.parentNode; if (!p) return null; const c = p.childNodes; return c[c.indexOf(this) - 1] || null; }
    get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
    // where `o` is from here, as the DOM's bit mask: 1 apart, 2 before, 4 after, 8 around this, 16 inside this
    compareDocumentPosition(o) {
      if (o === this) return 0;
      const up = (n) => { const c = [n]; while ((n = n.parentNode)) c.unshift(n); return c; }, a = up(this), b = up(o);
      if (a[0] !== b[0]) return 1 | 32 | 2;
      let i = 1; while (i < a.length && i < b.length && a[i] === b[i]) i++;
      if (i === a.length) return 16 | 4; if (i === b.length) return 8 | 2;
      const kids = a[i - 1].childNodes; return kids.indexOf(b[i]) < kids.indexOf(a[i]) ? 2 : 4;
    } }
  // The name the engine takes an attribute by: `xlink:href`, where the script gave it with its namespace or markup did, is
  // the link of a <use> or a gradient, unless there is a plain `href`. (Set by its bare name it is not, as in a browser.)
  const wire = (el, k) => (k === 'xlink:href' && el.__xl && !('href' in el.__attrs) ? 'href' : k);
  const XLINK = 'http://www.w3.org/1999/xlink', XMLNS = 'http://www.w3.org/2000/xmlns/';
  class Text extends Node {
    constructor(id, i) { super(); this.__id = id; this.nodeType = 3; this.nodeName = '#text'; this.__text = i.text || ''; this.__p = i.p; }
    get nodeValue() { return this.__text; } set nodeValue(v) { this.__text = String(v); if (this.__id >= 0) ops.push([this.__id, '#node', this.__text]); }
    get textContent() { return this.__text; } set textContent(v) { this.nodeValue = v; } get data() { return this.__text; } set data(v) { this.nodeValue = v; }
    get parentNode() { return this.__pobj || (this.__p != null ? node(this.__p) : null); }
    get childNodes() { return []; } get firstChild() { return null; } get lastChild() { return null; } hasChildNodes() { return false; } cloneNode() { return new Text(-1, { text: this.__text }); }
    remove() { const p = this.parentNode; if (p) p.removeChild(this); }
    before(...n) { const p = this.parentNode; if (p) for (const c of n) p.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, this); }
    after(...n) { const p = this.parentNode; if (!p) return; const next = this.nextSibling; for (const c of n) p.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, next); }
    replaceWith(...n) { const p = this.parentNode; if (!p) return; for (const c of n) p.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, this); p.removeChild(this); }
  }
  // What a parsed document has beside elements and text: 4 CDATA, 7 a processing instruction, 8 a comment, 10 the doctype.
  // The page has none of them: one that is put in it is left out.
  class Leaf extends Text {
    constructor(type, name, text) { super(-1, { text }); this.nodeType = type; this.nodeName = name; if (type === 10) this.name = name; if (type === 7) this.target = name; }
    cloneNode() { return new Leaf(this.nodeType, this.nodeName, this.__text); }
  }
  g.__leaf = (...a) => new Leaf(...a);
  // not taken into the page: these, and in an <svg> the elements of other namespaces (an editor's own data)
  const leftOut = (parent, c) => c.nodeType > 3 || (c.nodeType === 1 && parent.__svg && parent.__tag !== 'foreignObject' && c.__ns !== undefined);
  class Element extends Node {
    constructor(id, i) { super(); this.__id = id; this.nodeType = 1; this.__tag = i.tag; this.__svg = !!i.svg; this.__attrs = i.attrs || {}; this.__kids = i.kids || []; this.__p = i.p; this.__style = null; this.__content = i.content; this.__prefix = i.prefix || ''; this.__ns = i.ns; }
    // `__ns`: a namespace that is neither SVG's nor HTML's (null: none)
    get tagName() { const t = this.__prefix ? this.__prefix + ':' + this.__tag : this.__tag; return this.__svg || this.__ns !== undefined || this.ownerDocument.__xml ? t : t.toUpperCase(); } get nodeName() { return this.tagName; } get localName() { return this.__tag; } get prefix() { return this.__prefix || null; }
    get namespaceURI() { return this.__ns !== undefined ? this.__ns : this.__svg ? 'http://www.w3.org/2000/svg' : 'http://www.w3.org/1999/xhtml'; }
    get style() { return this.__style || (this.__style = mkStyle(this)); } set style(v) { this.style.cssText = v; }
    getAttribute(k) { return k in this.__attrs ? this.__attrs[k] : null; } hasAttribute(k) { return k in this.__attrs; }
    setAttribute(k, v) { v = String(v); this.__attrs[k] = v; if (k === 'style') { this.__style = null; dirty.delete(this); } if (this.__id >= 0) ops.push([this.__id, wire(this, k), v]); }
    removeAttribute(k) { const at = wire(this, k); delete this.__attrs[k]; if (k === 'style') this.__style = null; if (this.__id >= 0) ops.push([this.__id, at, null]); }
    // the name an attribute of a namespace is kept under: with the prefix it was written with
    __attrNS(n, k) { if (!n) return k; if (n === XMLNS) return k === 'xmlns' ? k : 'xmlns:' + k; if (n === XLINK) return 'xlink:' + k in this.__attrs ? 'xlink:' + k : k;
      const end = ':' + k; for (const q in this.__attrs) if (q.endsWith(end) && this.lookupNamespaceURI(q.slice(0, -end.length)) === n) return q; return null; }
    lookupNamespaceURI(p) { if (p === 'xml') return 'http://www.w3.org/XML/1998/namespace'; const k = p ? 'xmlns:' + p : 'xmlns'; for (let e = this; e && e.nodeType === 1; e = e.parentNode) if (k in e.__attrs) return e.__attrs[k] || null; return null; }
    getAttributeNS(n, k) { const q = this.__attrNS(n, k); return q == null ? null : this.getAttribute(q); } hasAttributeNS(n, k) { return this.getAttributeNS(n, k) != null; } removeAttributeNS(n, k) { const q = this.__attrNS(n, k); if (q != null) this.removeAttribute(q); }
    setAttributeNS(n, k, v) { if (n === XLINK) this.__xl = true; this.setAttribute(k, v); }
    get id() { return this.__attrs.id || ''; } set id(v) { this.setAttribute('id', v); }
    get className() { return this.__attrs.class || ''; } set className(v) { this.setAttribute('class', v); }
    get classList() { const e = this, get = () => [...new Set((e.__attrs.class || '').split(/\s+/).filter(Boolean))], put = (a) => e.setAttribute('class', a.join(' '));
      const list = { contains: (c) => get().includes(c), add: (...c) => put([...new Set([...get(), ...c])]), remove: (...c) => put(get().filter((x) => !c.includes(x))),
        toggle: (c, on) => { const has = get().includes(c); if (on ?? !has) { put([...new Set([...get(), c])]); return true; } put(get().filter((x) => x !== c)); return false; }, get length() { return get().length; },
        // as in Chromium it is also a list of the names: by number, `item`, `forEach`, `for of`
        replace: (a, b) => { const c = get(); if (!c.includes(a)) return false; put([...new Set(c.map((x) => (x === a ? b : x)))]); return true; },
        item: (i) => get()[i] ?? null, forEach: (f, self) => get().forEach((x, i) => f.call(self, x, i, proxy)), [Symbol.iterator]: () => get()[Symbol.iterator](),
        entries: () => get().entries(), keys: () => get().keys(), values: () => get().values(), toString: () => e.className, get value() { return e.className; }, set value(v) { e.className = v; } };
      const proxy = new Proxy(list, { get: (t, k) => (typeof k === 'string' && /^\d+$/.test(k) ? get()[k] : t[k]) });
      return proxy; }
    get dataset() { const e = this; return new Proxy({}, { get: (t, k) => e.__attrs['data-' + kebab(String(k))], set: (t, k, v) => (e.setAttribute('data-' + kebab(String(k)), v), true) }); }
    get parentNode() { return this.__pobj || (this.__p != null ? node(this.__p) : this.__id === 0 ? null : null); }
    get childNodes() { return this.__kids.map((k) => { const n = typeof k === 'number' ? node(k) : k; if (this.__inert) n.__inert = true; return n; }); } get children() { return this.childNodes.filter((n) => n.nodeType === 1); }
    get firstChild() { return this.childNodes[0] || null; } get lastChild() { const c = this.childNodes; return c[c.length - 1] || null; }
    get firstElementChild() { return this.children[0] || null; } get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
    get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n || null; } get previousElementSibling() { let n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n || null; }
    __scrolled() { return (this.__id >= 0 ? H('scrolled', this.__id) : '0,0').split(',').map(Number); }
    get scrollLeft() { return this.__scrolled()[0]; } set scrollLeft(v) { this.scrollTo(+v || 0, this.__scrolled()[1]); } get scrollTop() { return this.__scrolled()[1]; } set scrollTop(v) { this.scrollTo(this.__scrolled()[0], +v || 0); }
    scrollTo(x, y) { const o = typeof x === 'object' && x ? x : { left: x, top: y }, at = this.__scrolled(); if (o.behavior === 'smooth') unsup('scroll: smooth scrolling (it jumps to the place here)');
      // Chromium keeps what is in view in place when a web font comes in and moves the text (scroll anchoring): a place
      // scrolled to while the page loads, by a page that has not waited for its fonts, ends up somewhere else there.
      if (g.__loading && !g.__fontsAsked && (Math.round(o.left ?? at[0]) || Math.round(o.top ?? at[1]))) earlyScroll.add(this); else earlyScroll.delete(this);
      if (this.__id >= 0) H('scroll', this.__id, (o.left ?? at[0]) + ',' + (o.top ?? at[1])); }
    scroll(x, y) { this.scrollTo(x, y); } scrollBy(x, y) { const o = typeof x === 'object' && x ? x : { left: x, top: y }, at = this.__scrolled(); this.scrollTo({ left: at[0] + (o.left || 0), top: at[1] + (o.top || 0), behavior: o.behavior }); }
    scrollIntoView() { unsup('scroll: scrollIntoView'); }
    get isConnected() { return this.__id >= 0 ? !this.__inert : this.ownerDocument !== document; } hasChildNodes() { return this.__kids.length > 0; } getAttributeNames() { return Object.keys(this.__attrs); }
    toggleAttribute(k, on) { const has = k in this.__attrs; if (on ?? !has) { if (!has) this.setAttribute(k, ''); return true; } this.removeAttribute(k); return false; }
    replaceChild(n, old) { this.insertBefore(n, old); this.removeChild(old); return old; } replaceWith(...n) { const p = this.parentNode; if (!p) return; for (const c of n) p.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, this); p.removeChild(this); }
    before(...n) { const p = this.parentNode; if (p) for (const c of n) p.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, this); } after(...n) { const p = this.parentNode, ref = this.nextSibling; if (p) for (const c of n) p.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, ref); }
    replaceChildren(...n) { while (this.firstChild) this.removeChild(this.firstChild); this.append(...n); } get childElementCount() { return this.children.length; }
    get ownerSVGElement() { if (!this.__svg || this.__tag === 'svg') return null; let p = this.parentNode; while (p && p.__tag !== 'svg') p = p.parentNode; return p || null; }
    get textContent() { return this.__id >= 0 ? H('text', this.__id) : this.childNodes.map((n) => (n.nodeType > 4 ? '' : n.textContent)).join(''); }
    set textContent(v) { v = String(v); if (this.__id >= 0) { const r = H('settext', this.__id, v); this.__kids = r ? [Number(r)] : []; for (const k of this.__kids) els.delete(k); } else { const t = new Text(-1, { text: v }); t.__pobj = this; this.__kids = [t]; } }
    get innerText() { return this.textContent; } set innerText(v) { this.textContent = v; }
    // a <template>'s own children are in its `content`, which is never drawn; one made by the script holds them itself.
    // Other elements: the attribute of that name (<meta>)
    get content() { if (this.__tag !== 'template') return this.__attrs.content ?? ''; if (this.__content == null) return this; const f = node(this.__content); f.__inert = true; return f; }
    set content(v) { this.setAttribute('content', v); }
    get innerHTML() { return this.__content != null ? this.content.innerHTML : this.childNodes.map(serialize).join(''); }
    set innerHTML(v) { if (this.__content != null) { this.content.innerHTML = v; return; } v = String(v); if (!/[<&]/.test(v)) { this.textContent = v; return; } while (this.firstChild) this.removeChild(this.firstChild); for (const n of parseHTML(v, this.__svg && this.__tag !== 'foreignObject')) this.appendChild(n); }
    get outerHTML() { return serialize(this); }
    insertAdjacentHTML(where, v) { const p = this.parentNode, nodes = parseHTML(String(v), where[0] === 'a' && where[5] === 'b' || where[0] === 'b' && where[6] === 'e' ? this.__svg : p && p.__svg);
      // (the node the new ones go before is the one that is there now: asked again for each, they would end up reversed)
      const at = where === 'beforebegin' ? this : where === 'afterend' ? this.nextSibling : where === 'afterbegin' ? this.firstChild : null, to = where === 'beforebegin' || where === 'afterend' ? p : this;
      for (const n of nodes) to.insertBefore(n, at); }
    querySelectorAll(s) { if (this.__id < 0) return under(this).filter((e) => picks(e, s, this)); const r = H('qsa', this.__id, s); return r ? r.split(',').map((x) => { const n = node(Number(x)); if (this.__inert) n.__inert = true; return n; }) : []; }
    querySelector(s) { return this.querySelectorAll(s)[0] || null; }
    getElementsByTagName(t) { if (this.__id >= 0) return this.querySelectorAll(t); t = String(t); return under(this).filter((e) => t === '*' || (isHtml(e) ? e.__tag === t.toLowerCase() : e.tagName === t)); }
    getElementsByClassName(c) { return this.querySelectorAll('.' + c.trim().split(/\s+/).join('.')); }
    matches(s) { return this.__id >= 0 ? H('matches', this.__id, s) === '1' : isEl(this) && picks(this, s, this); } closest(s) { let e = this; while (e && e.nodeType === 1) { if (e.matches(s)) return e; e = e.parentNode; } return null; }
    contains(o) { while (o) { if (o === this) return true; o = o.parentNode; } return false; }
    getBoundingClientRect() {
      // a part of an SVG has no box of its own in the layout: its geometry, taken to the screen
      if (this.__svg && /^(rect|circle|ellipse|line|polyline|polygon|path|g|text|use|image)$/.test(this.__tag)) { const b = this.getBBox(), m = this.getScreenCTM(); const at = [[b.x, b.y], [b.x + b.width, b.y], [b.x, b.y + b.height], [b.x + b.width, b.y + b.height]].map(([x, y]) => [m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f]);
        const x = Math.min(...at.map((p) => p[0])), y = Math.min(...at.map((p) => p[1])), w = Math.max(...at.map((p) => p[0])) - x, h = Math.max(...at.map((p) => p[1])) - y; return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h }; }
      const [x, y, w, h] = (this.__id >= 0 ? H('rect', this.__id) : '0,0,0,0').split(',').map(Number); return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h }; }
    getClientRects() { if (this.__svg || this.__id < 0) return [this.getBoundingClientRect()]; const r = this.offsetParent || this.offsetWidth ? H('rects', this.__id) : ''; return r ? r.split(';').map((r) => { const [x, y, w, h] = r.split(',').map(Number); return { x, y, left: x, top: y, width: w, height: h, right: x + w, bottom: y + h }; }) : []; }
    // The box of an SVG shape in its own units, from its attributes: what GSAP asks before it moves a part of an SVG
    // (and what tells it the element is SVG, so that it writes the `transform` attribute, which is what is drawn).
    get getBBox() { return this.__svg ? this.__getBBox : undefined; }
    __getBBox() {
      if (!this.__svg || this.__tag === 'svg') { const r = this.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; }
      const n = (k) => parseFloat(this.getAttribute(k)) || 0, of = (x0, y0, x1, y1) => ({ x: x0, y: y0, width: x1 - x0, height: y1 - y0 });
      switch (this.__tag) {
        case 'rect': case 'image': case 'foreignObject': return of(n('x'), n('y'), n('x') + n('width'), n('y') + n('height'));
        case 'circle': return of(n('cx') - n('r'), n('cy') - n('r'), n('cx') + n('r'), n('cy') + n('r'));
        case 'ellipse': return of(n('cx') - n('rx'), n('cy') - n('ry'), n('cx') + n('rx'), n('cy') + n('ry'));
        case 'line': return of(Math.min(n('x1'), n('x2')), Math.min(n('y1'), n('y2')), Math.max(n('x1'), n('x2')), Math.max(n('y1'), n('y2')));
        case 'polygon': case 'polyline': { const p = (this.getAttribute('points') || '').trim().split(/[\s,]+/).map(Number).filter((v) => !isNaN(v)); if (p.length < 2) return of(0, 0, 0, 0);
          let x0 = 1 / 0, y0 = 1 / 0, x1 = -1 / 0, y1 = -1 / 0; for (let i = 0; i + 1 < p.length; i += 2) { x0 = Math.min(x0, p[i]); x1 = Math.max(x1, p[i]); y0 = Math.min(y0, p[i + 1]); y1 = Math.max(y1, p[i + 1]); } return of(x0, y0, x1, y1); }
        case 'path': { const b = host('pathbox', this.getAttribute('d') || '', '', '').split(',').map(Number); return of(b[0], b[1], b[2], b[3]); }
        case 'g': case 'a': { let x0 = 1 / 0, y0 = 1 / 0, x1 = -1 / 0, y1 = -1 / 0;
          for (const c of this.children) { if (!c.__svg) continue; const b = c.getBBox(), m = c.__svgMatrix(); if (!b.width && !b.height) continue;
            for (const [px, py] of [[b.x, b.y], [b.x + b.width, b.y], [b.x, b.y + b.height], [b.x + b.width, b.y + b.height]]) { const X = m.a * px + m.c * py + m.e, Y = m.b * px + m.d * py + m.f; x0 = Math.min(x0, X); x1 = Math.max(x1, X); y0 = Math.min(y0, Y); y1 = Math.max(y1, Y); } }
          return x0 === 1 / 0 ? of(0, 0, 0, 0) : of(x0, y0, x1, y1); }
        // text and <use> need the fonts and the referenced shape: the renderer that draws them is asked
        case 'text': case 'use': { if (this.__id < 0) return of(0, 0, 0, 0); const [x, y, w, h] = H('svgbbox', this.__id).split(',').map(Number); return of(x, y, x + w, y + h); }
        default: unsup('svg: the box (getBBox) of <' + this.__tag + '>'); return of(0, 0, 0, 0);
      }
    }
    // the advance of the text, which is how wide its box is
    getComputedTextLength() { if (this.__tag !== 'text') { unsup('svg: getComputedTextLength of <' + this.__tag + '>'); return 0; } return this.__id < 0 ? 0 : +H('svglength', this.__id); }
    // an SVG shape as path data, as a browser turns it into a path: where it starts and which way it goes is what a
    // line drawn in with stroke-dashoffset shows
    __svgPath() {
      const n = (k) => parseFloat(this.getAttribute(k)) || 0;
      switch (this.__tag) {
        case 'path': return this.getAttribute('d') || '';
        case 'line': return `M${n('x1')} ${n('y1')}L${n('x2')} ${n('y2')}`;
        case 'polyline': case 'polygon': { const p = (this.getAttribute('points') || '').trim().split(/[\s,]+/).map(Number).filter((v) => !isNaN(v)); if (p.length < 4) return '';
          let d = ''; for (let i = 0; i + 1 < p.length; i += 2) d += (i ? 'L' : 'M') + p[i] + ' ' + p[i + 1]; return d + (this.__tag === 'polygon' ? 'Z' : ''); }
        case 'circle': case 'ellipse': { const cx = n('cx'), cy = n('cy'), rx = this.__tag === 'circle' ? n('r') : n('rx'), ry = this.__tag === 'circle' ? n('r') : n('ry'); if (!(rx > 0 && ry > 0)) return '';
          return `M${cx + rx} ${cy}A${rx} ${ry} 0 0 1 ${cx} ${cy + ry}A${rx} ${ry} 0 0 1 ${cx - rx} ${cy}A${rx} ${ry} 0 0 1 ${cx} ${cy - ry}A${rx} ${ry} 0 0 1 ${cx + rx} ${cy}Z`; }
        case 'rect': { const x = n('x'), y = n('y'), w = n('width'), h = n('height'); if (!(w > 0 && h > 0)) return '';
          let rx = this.hasAttribute('rx') ? n('rx') : this.hasAttribute('ry') ? n('ry') : 0, ry = this.hasAttribute('ry') ? n('ry') : rx; rx = Math.min(rx, w / 2); ry = Math.min(ry, h / 2);
          if (!(rx > 0 && ry > 0)) return `M${x} ${y}H${x + w}V${y + h}H${x}Z`;
          return `M${x + rx} ${y}H${x + w - rx}A${rx} ${ry} 0 0 1 ${x + w} ${y + ry}V${y + h - ry}A${rx} ${ry} 0 0 1 ${x + w - rx} ${y + h}H${x + rx}A${rx} ${ry} 0 0 1 ${x} ${y + h - ry}V${y + ry}A${rx} ${ry} 0 0 1 ${x + rx} ${y}Z`; }
        default: unsup('svg: the length of <' + this.__tag + '>'); return '';
      }
    }
    getTotalLength() { return Number(host('pathlen', this.__svgPath(), '', '')) || 0; }
    getPointAtLength(at) { const p = host('pathpoint', this.__svgPath(), String(Number(at) || 0), '').split(',').map(Number); return { x: p[0] || 0, y: p[1] || 0, matrixTransform(m) { return { x: m.a * this.x + m.c * this.y + m.e, y: m.b * this.x + m.d * this.y + m.f }; } }; }
    // the `transform` attribute as one matrix
    __svgMatrix() {
      let m = { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
      const mul = (p, q) => ({ a: p.a * q.a + p.c * q.b, b: p.b * q.a + p.d * q.b, c: p.a * q.c + p.c * q.d, d: p.b * q.c + p.d * q.d, e: p.a * q.e + p.c * q.f + p.e, f: p.b * q.e + p.d * q.f + p.f });
      for (const t of (this.getAttribute('transform') || '').matchAll(/(\w+)\s*\(([^)]*)\)/g)) {
        const v = t[2].trim().split(/[\s,]+/).map(Number), r = (v[0] || 0) * Math.PI / 180;
        const q = t[1] === 'matrix' ? { a: v[0], b: v[1], c: v[2], d: v[3], e: v[4], f: v[5] } : t[1] === 'translate' ? { a: 1, b: 0, c: 0, d: 1, e: v[0] || 0, f: v[1] || 0 }
          : t[1] === 'scale' ? { a: v[0], b: 0, c: 0, d: v.length > 1 ? v[1] : v[0], e: 0, f: 0 } : t[1] === 'skewX' ? { a: 1, b: 0, c: Math.tan(r), d: 1, e: 0, f: 0 } : t[1] === 'skewY' ? { a: 1, b: Math.tan(r), c: 0, d: 1, e: 0, f: 0 }
          : t[1] === 'rotate' ? (() => { const c = Math.cos(r), s = Math.sin(r), x = v[1] || 0, y = v[2] || 0; return { a: c, b: s, c: -s, d: c, e: x - c * x + s * y, f: y - s * x - c * y }; })() : null;
        if (q) m = mul(m, q);
      }
      return m;
    }
    createSVGPoint() { return el_point(); }
    get transform() { const el = this; return { baseVal: { get numberOfItems() { return el.getAttribute('transform') ? 1 : 0; }, consolidate() { return { matrix: el.__svgMatrix() }; }, clear() { el.removeAttribute('transform'); } } }; }
    // the view box of the outermost <svg> fitted into its box, as Chromium's getCTM starts
    __viewMatrix() { let root = this; while (root.__tag !== 'svg' && root.parentNode) root = root.parentNode;
      const v = (root.getAttribute('viewBox') || '').trim().split(/[\s,]+/).map(Number); if (v.length !== 4 || !(v[2] > 0 && v[3] > 0)) return { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
      const w = root.clientWidth, h = root.clientHeight, par = root.getAttribute('preserveAspectRatio') || 'xMidYMid meet';
      let sx = w / v[2], sy = h / v[3]; if (!/none/.test(par)) sx = sy = (/slice/.test(par) ? Math.max : Math.min)(sx, sy);
      const at = (k) => /none/.test(par) ? 0 : new RegExp(k + 'Min').test(par) ? 0 : new RegExp(k + 'Max').test(par) ? 1 : 0.5;
      return { a: sx, b: 0, c: 0, d: sy, e: (w - v[2] * sx) * at('x') - v[0] * sx, f: (h - v[3] * sy) * at('Y') - v[1] * sy }; }
    // as in Chromium only an SVG element has these (GSAP takes an element with getCTM and no parent for one)
    get getScreenCTM() { return this.__svg ? this.__getScreenCTM : undefined; }
    __getScreenCTM() { const m = this.getCTM(); if (!m) return null; let root = this; while (root.__tag !== 'svg' && root.parentNode) root = root.parentNode; const r = root.getBoundingClientRect(); return { ...m, e: m.e + r.x, f: m.f + r.y }; }
    get getCTM() { return this.__svg ? this.__getCTM : undefined; }
    __getCTM() { if (!this.__svg) return null; let m = this.__viewMatrix(); const chain = []; for (let p = this; p && p.__svg && p.__tag !== 'svg'; p = p.parentNode) chain.unshift(p);
      for (const p of chain) { const q = p.__svgMatrix(); m = { a: m.a * q.a + m.c * q.b, b: m.b * q.a + m.d * q.b, c: m.a * q.c + m.c * q.d, d: m.b * q.c + m.d * q.d, e: m.a * q.e + m.c * q.f + m.e, f: m.b * q.e + m.d * q.f + m.f }; } return m; }
    get offsetLeft() { return this.__box(0); } get offsetTop() { return this.__box(1); } get offsetWidth() { return this.__box(2); } get offsetHeight() { return this.__box(3); }
    get clientLeft() { return this.__box(4); } get clientTop() { return this.__box(5); } get clientWidth() { return this.__box(6); } get clientHeight() { return this.__box(7); }
    get scrollWidth() { return this.__box(8); } get scrollHeight() { return this.__box(9); }
    get offsetParent() { const p = this.__id >= 0 ? H('box', this.__id).split(',')[10] : ''; return p ? node(Number(p)) : null; }
    __box(i) { return this.__id >= 0 ? Math.round(Number(H('box', this.__id).split(',')[i])) || 0 : 0; }
    appendChild(c) { return this.insertBefore(c, null); }
    insertBefore(c, ref) {
      // a fragment gives its children and stays behind, empty
      if (c.__tag === '#fragment' || c.__tag === '#document-fragment') { for (const n of c.childNodes) this.insertBefore(n, ref); return c; }
      if (!this.__inert) wake(c);
      if (this.__id >= 0 && leftOut(this, c)) { if (c.parentNode) c.parentNode.removeChild(c); return c; }
      // a picture of a parsed document is loaded once it is taken out of it
      const pictures = c.nodeType === 1 && c.ownerDocument !== document && this.ownerDocument === document ? [c, ...under(c)].filter((e) => 'src' in e.__attrs) : [];
      if (c.parentNode) c.parentNode.removeChild(c);
      const at = ref ? this.__kids.findIndex((k) => (typeof k === 'number' ? node(k) : k) === ref) : -1;
      if (this.__id >= 0) { attach(c, this.__id, ref && ref.__id >= 0 ? ref.__id : -1); c.__p = this.__id; c.__pobj = null; if (at < 0) this.__kids.push(c.__id); else this.__kids.splice(at, 0, c.__id); }
      else { c.__pobj = this; if (at < 0) this.__kids.push(c); else this.__kids.splice(at, 0, c); }
      for (const e of pictures) e.setAttribute('src', e.__attrs.src);
      return c;
    }
    append(...n) { for (const c of n) this.appendChild(typeof c === 'string' ? document.createTextNode(c) : c); } prepend(...n) { for (const c of n.reverse()) this.insertBefore(typeof c === 'string' ? document.createTextNode(c) : c, this.firstChild); }
    removeChild(c) { const i = this.__kids.findIndex((k) => (typeof k === 'number' ? node(k) : k) === c); if (i >= 0) this.__kids.splice(i, 1); if (c.__id >= 0 && this.__id >= 0) { H('remove', c.__id); els.delete(c.__id); detach(c); } c.__p = null; c.__pobj = null; return c; }
    remove() { const p = this.parentNode; if (p) p.removeChild(this); }
    cloneNode(deep) { if (this.__inert && deep && this.__id >= 0) { const c = node(Number(H('clone', this.__id))); c.__inert = true; return c; }
      const c = new Element(-1, { tag: this.__tag, svg: this.__svg, ns: this.__ns, prefix: this.__prefix, attrs: {}, kids: [] }); for (const k in this.__attrs) c.setAttribute(k, this.__attrs[k]); c.__xl = this.__xl;
      if (deep) for (const n of this.childNodes) c.appendChild(n.cloneNode(true)); return c; }
    focus() {} blur() {} animate(frames, o) { const a = new Animation(new KeyframeEffect(this, frames, o)); if (o && o.id) a.id = o.id; a.play(); return a; }
    getAnimations() { return running.filter((a) => a.effect.target === this); }
  }
  // The Web Animations API. The keyframes become a @keyframes rule and the element's `animation`, so the engine that runs
  // CSS animations runs these. Mosio's Chromium pauses every animation on every frame and sets its time to the frame's,
  // so pause(), reverse(), currentTime and playbackRate show nothing there and `finish` never happens by itself.
  let waapi = 0, waSheet = null; const running = [];
  class KeyframeEffect {
    constructor(target, frames, o) {
      this.target = target; o = this.__o = typeof o === 'number' ? { duration: o } : { ...o };
      if (frames && !Array.isArray(frames)) { const keys = Object.keys(frames).filter((k) => !['offset', 'easing', 'composite'].includes(k)), n = Math.max(0, ...keys.map((k) => [].concat(frames[k]).length)), at = [].concat(frames.offset ?? []), ease = [].concat(frames.easing ?? []);
        frames = Array.from({ length: n }, (_, i) => { const f = {}; for (const k of keys) { const v = [].concat(frames[k]); const j = v.length === 1 ? (i === n - 1 ? 0 : -1) : i; if (j >= 0 && j < v.length) f[k] = v[j]; } if (at[i] != null) f.offset = at[i]; if (ease.length) f.easing = ease[i % ease.length]; return f; }); }
      this.__frames = frames || [];
      if (o.timeline && o.timeline !== document.timeline) unsup('element.animate with a timeline of its own');
      // an animation that begins inside an iteration is one that began that much earlier, but for the time before it
      if (o.iterationStart && o.delay > 0) unsup('element.animate with iterationStart after a delay');
      if (o.pseudoElement) unsup('element.animate on a pseudo-element');
      // the effect's easing is over the whole run, and a CSS animation's is from one keyframe to the next
      if (o.easing && o.easing !== 'linear' && (this.__frames.length > 2 || this.__frames.some((f) => f.easing && f.easing !== 'linear'))) unsup('element.animate with an easing over more than two keyframes');
    }
    getKeyframes() { return this.__frames.map((f) => ({ ...f })); }
    getTiming() { return { delay: 0, endDelay: 0, fill: 'auto', iterationStart: 0, iterations: 1, duration: 'auto', direction: 'normal', easing: 'linear', ...this.__o }; }
    getComputedTiming() { const t = this.getTiming(), d = +t.duration || 0; return { ...t, duration: d, activeDuration: d * t.iterations || 0, endTime: Math.max(0, t.delay + (d * t.iterations || 0) + t.endDelay) }; }
  }
  class Animation {
    constructor(effect) { this.effect = effect || null; this.id = ''; this.playbackRate = 1; this.__name = null; this.__born = null; this.__on = { finish: [], cancel: [] }; this.onfinish = null; this.oncancel = null; this.startTime = 0; }
    play() {
      if (this.__name || !this.effect || !this.effect.target) return;
      const { target: el, __frames: frames, __o: o } = this.effect, name = this.__name = '__wa' + (++waapi), last = frames.length - 1;
      const own = (f) => (f.composite && f.composite !== 'auto' ? f.composite : o.composite), before = (o.iterationStart || 0) * (+o.duration || 0);
      const css = frames.map((f, i) => { const at = f.offset != null ? f.offset : last ? i / last : 1;
        return (at * 100) + '%{' + Object.keys(f).filter((k) => !['offset', 'composite'].includes(k)).map((k) => (k === 'easing' ? 'animation-timing-function' : k === 'cssFloat' ? 'float' : k === 'cssOffset' ? 'offset' : kebab(k)) + ':' + f[k]).join(';') + (own(f) ? ';animation-composition:' + own(f) : '') + '}'; }).join('');
      if (!waSheet) { waSheet = document.createElement('style'); (document.head || document.body).appendChild(waSheet); }
      waSheet.textContent += '@keyframes ' + name + '{' + css + '}';
      // one that is played again after cancel() keeps the time it was first seen at, as Mosio keeps it
      if (this.__born == null) this.__born = now;
      const dur = o.duration == null || o.duration === 'auto' ? 0 : o.duration, it = o.iterations === Infinity ? 'infinite' : (o.iterations ?? 1) + (o.iterationStart || 0);
      const decl = name + ' ' + dur + 'ms ' + (o.easing || 'linear') + ' ' + ((o.delay || 0) - before - (now - this.__born)) + 'ms ' + it + ' ' + (o.direction || 'normal') + ' ' + (o.fill && o.fill !== 'auto' ? o.fill : 'none');
      el.style.animation = [...animationList(el), decl].join(', '); running.push(this);
    }
    cancel() {
      const i = running.indexOf(this); if (i < 0) return; running.splice(i, 1);
      const el = this.effect.target; el.style.animation = animationList(el).filter((x) => !x.startsWith(this.__name + ' ')).join(', '); this.__name = null; this.__fire('cancel');
    }
    finish() { this.__fire('finish'); }
    pause() {} reverse() {} persist() {} updatePlaybackRate() {}
    commitStyles() { unsup('element.animate: commitStyles()'); }
    get playState() { return this.__name ? 'running' : 'idle'; } get pending() { return false; } get replaceState() { return 'active'; }
    get timeline() { return document.timeline; }
    get currentTime() { return this.__born == null ? null : now - this.__born; } set currentTime(v) {}
    get ready() { return Promise.resolve(this); }
    get finished() { return this.__finished || (this.__finished = new Promise((r) => this.__on.finish.push(() => r(this)))); }
    addEventListener(t, f) { if (this.__on[t]) this.__on[t].push(f); } removeEventListener(t, f) { if (this.__on[t]) this.__on[t] = this.__on[t].filter((x) => x !== f); }
    __fire(t) { queueMicrotask(() => { const e = { type: t, target: this, currentTime: this.currentTime, timelineTime: now }; if (typeof this['on' + t] === 'function') this['on' + t](e); for (const f of this.__on[t]) f.call(this, e); }); }
  }
  const animationList = (el) => (el.style.animation || '').split(/,(?![^(]*\))/).map((x) => x.trim()).filter((x) => x && x !== 'none');
  g.Animation = Animation; g.KeyframeEffect = KeyframeEffect;
  // what a worker or a message would copy: plain data, with the same object twice staying the same object
  g.structuredClone = g.structuredClone || ((value) => {
    const seen = new Map(), bad = () => { const e = new Error('structuredClone: a value that cannot be copied'); e.name = 'DataCloneError'; throw e; };
    const copy = (v) => {
      if (v === null || typeof v !== 'object') { if (typeof v === 'function' || typeof v === 'symbol') bad(); return v; }
      if (seen.has(v)) return seen.get(v);
      if (v instanceof Node) bad();
      let c;
      if (v instanceof Date) c = new Date(v.getTime());
      else if (v instanceof RegExp) c = new RegExp(v.source, v.flags);
      else if (v instanceof ArrayBuffer) c = v.slice(0);
      else if (ArrayBuffer.isView(v)) { const b = copy(v.buffer); c = v instanceof DataView ? new DataView(b, v.byteOffset, v.byteLength) : new v.constructor(b, v.byteOffset, v.length); }
      else if (v instanceof Map) { c = new Map(); seen.set(v, c); for (const [k, x] of v) c.set(copy(k), copy(x)); }
      else if (v instanceof Set) { c = new Set(); seen.set(v, c); for (const x of v) c.add(copy(x)); }
      else if (v instanceof Error) { c = new v.constructor(v.message); c.stack = v.stack; }
      else if (v instanceof Boolean || v instanceof Number || v instanceof String) c = new v.constructor(v.valueOf());
      else { if (v instanceof Promise || v instanceof WeakMap || v instanceof WeakSet) bad(); c = Array.isArray(v) ? new Array(v.length) : {}; seen.set(v, c); for (const k of Object.keys(v)) c[k] = copy(v[k]); return c; }
      seen.set(v, c); return c;
    };
    return copy(value);
  });
  // innerHTML: markup to nodes and back. Tags, attributes, text, comments and the common entities; no error recovery beyond closing what is open.
  const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr']);
  const ENT = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: '\u00a0', copy: '\u00a9', reg: '\u00ae', trade: '\u2122', hellip: '\u2026', mdash: '\u2014', ndash: '\u2013', rarr: '\u2192', larr: '\u2190', times: '\u00d7',
    middot: '\u00b7', bull: '\u2022', laquo: '\u00ab', raquo: '\u00bb', lsquo: '\u2018', rsquo: '\u2019', ldquo: '\u201c', rdquo: '\u201d', deg: '\u00b0', euro: '\u20ac', check: '\u2713' };
  const decode = (t) => t.replace(/&(#x[0-9a-f]+|#\d+|\w+);/gi, (m, e) => (e[0] === '#' ? String.fromCodePoint(/^#x/i.test(e) ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10)) : e in ENT ? ENT[e] : (unsup('innerHTML: the entity ' + m), m)));
  const esc = (t) => String(t).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  const serialize = (n) => (n.nodeType === 8 ? '<!--' + n.data + '-->' : n.nodeType > 4 ? '' : n.nodeType !== 1 ? esc(n.textContent) : '<' + n.__tag + Object.keys(n.__attrs).map((k) => ' ' + k + '="' + esc(n.__attrs[k]).replace(/"/g, '&quot;') + '"').join('') + '>' + (VOID.has(n.__tag) ? '' : n.childNodes.map(serialize).join('') + '</' + n.__tag + '>'));
  const parseHTML = (html, svg) => {
    const out = [], open = [];
    const put = (n) => { if (open.length) open[open.length - 1].appendChild(n); else out.push(n); };
    const re = /<!--[\s\S]*?-->|<!\w[^>]*>|<\/([a-zA-Z][^\s>]*)\s*>|<([a-zA-Z][^\s\/>]*)((?:\s+[^\s=>\/]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?)*)\s*(\/?)>|([^<]+)|</g;
    let m;
    while ((m = re.exec(html))) {
      if (m[1]) { const t = m[1].toLowerCase(); const i = open.map((e) => e.__tag.toLowerCase()).lastIndexOf(t); if (i >= 0) open.length = i; }
      else if (m[2]) {
        const inSvg = open.length ? (open[open.length - 1].__svg && open[open.length - 1].__tag !== 'foreignObject') : svg;
        const isSvg = inSvg || m[2].toLowerCase() === 'svg', el = isSvg ? document.createElementNS('http://www.w3.org/2000/svg', m[2]) : document.createElement(m[2]);
        for (const a of m[3].matchAll(/([^\s=>\/]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+)))?/g)) el.setAttribute(isSvg ? a[1] : a[1].toLowerCase(), decode(a[2] ?? a[3] ?? a[4] ?? ''));
        el.__xl = isSvg; put(el);
        const tag = m[2].toLowerCase();
        if (tag === 'style' || tag === 'script') { const end = html.toLowerCase().indexOf('</' + tag, re.lastIndex), stop = end < 0 ? html.length : end; el.appendChild(document.createTextNode(html.slice(re.lastIndex, stop))); re.lastIndex = stop; open.push(el); }
        else if (!(m[4] && isSvg) && !VOID.has(tag)) open.push(el);
      } else if (m[5]) put(document.createTextNode(decode(m[5])));
      else if (m[0] === '<') put(document.createTextNode('<'));
    }
    return out;
  };
  // a subtree made by the script and never in the document gets its nodes when it is put in
  const attach = (c, parent, before) => {
    if (c.__id >= 0) { H('move', c.__id, parent + ',' + before); return; }
    if (c.nodeType !== 1) { c.__id = Number(H('newtext', parent + ',' + before, c.__text)); els.set(c.__id, c); return; }
    c.__id = Number(H('new', parent + ',' + before, JSON.stringify({ tag: c.__tag, svg: c.__svg, attrs: c.__xl ? Object.fromEntries(Object.entries(c.__attrs).map(([k, v]) => [wire(c, k), v])) : c.__attrs }))); els.set(c.__id, c); dirty.delete(c);
    const kids = c.__kids; c.__kids = [];
    for (const k of kids) { if (leftOut(c, k)) { k.__pobj = null; continue; } attach(k, c.__id, -1); k.__p = c.__id; k.__pobj = null; c.__kids.push(k.__id); }
  };
  const detach = (c) => { c.__id = -1; if (c.nodeType === 1) c.__kids = c.childNodes.map((k) => (detach(k), k.__pobj = c, k)); };
  const earlyScroll = new Set(); const unsupSeen = new Set(); const unsup = (w) => { if (!unsupSeen.has(w)) { unsupSeen.add(w); host('unsup', w, '', ''); } };
  // Chromium fires these from a page's CSS animations and transitions, also while a video is rendered: here nothing does
  g.__unfired = (t) => { if (/^(webkit)?(animation(start|end|iteration|cancel)|transition(start|run|end|cancel))$/i.test(t)) unsup(`js: a listener for ${t} (CSS animation and transition events are not fired)`); };

  const root = () => node(Number(host('root', '', '', '')));
  const document = {
    nodeType: 9, readyState: 'complete', hidden: false, visibilityState: 'visible', currentScript: null, defaultView: g,
    get documentElement() { return root(); }, get body() { return root().querySelector('body'); }, get head() { return root().querySelector('head'); },
    get images() { return root().querySelectorAll('img'); },
    createElement(t) { return new Element(-1, { tag: String(t).toLowerCase(), attrs: {}, kids: [] }); },
    createElementNS(ns, t) { const [, prefix, tag] = /^(?:([^:]*):)?([^]*)$/.exec(String(t)), svg = /svg/.test(ns); return new Element(-1, { tag, prefix, svg, ns: svg || /xhtml/.test(ns) ? undefined : ns || null, attrs: {}, kids: [] }); },
    createTextNode(t) { return new Text(-1, { text: String(t) }); }, importNode(n, deep) { return n.cloneNode(deep); }, adoptNode(n) { if (n.parentNode) n.parentNode.removeChild(n); return n; }, createDocumentFragment() { return new Element(-1, { tag: '#fragment', attrs: {}, kids: [] }); },
    getElementById(id) { return root().querySelector('[id="' + String(id).replace(/[\\"]/g, '\\$&') + '"]'); },
    querySelector(s) { return root().querySelector(s); }, querySelectorAll(s) { const r = root(); return (r.matches(s) ? [r] : []).concat(r.querySelectorAll(s)); },
    getElementsByTagName(t) { return root().querySelectorAll(t); }, getElementsByClassName(c) { return root().getElementsByClassName(c); },
    addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; }, getAnimations() { return [...running]; }, timeline: { get currentTime() { return now; } }, fonts: { get ready() { g.__fontsAsked = true; return g.__faces.wait().then(() => this); }, load: (font) => { g.__fontsAsked = true; return g.__faces.wait(font).then(() => []); }, check: (font) => g.__faces.check(font), get status() { return g.__faces.status(); }, addEventListener() {}, forEach() {}, [Symbol.iterator]: function* () {} },
  };
  // a computed transform is a list of functions in Stylo and a matrix in a browser
  const toMatrix = (s) => {
    if (!s || s === 'none') return 'none'; if (/^matrix/.test(s) && !/\)\s*\w/.test(s)) return s;
    // 4x4, in the order of matrix3d (by columns)
    const I = () => [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1];
    const mul = (a, b) => { const o = new Array(16); for (let c = 0; c < 4; c++) for (let r = 0; r < 4; r++) o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3]; return o; };
    const ang = (v) => (/rad$/.test(v) ? parseFloat(v) : /turn$/.test(v) ? parseFloat(v) * 2 * Math.PI : /grad$/.test(v) ? parseFloat(v) * Math.PI / 200 : parseFloat(v) * Math.PI / 180);
    const rot = (x, y, z, r) => { const l = Math.hypot(x, y, z) || 1; x /= l; y /= l; z /= l; const c = Math.cos(r), n = Math.sin(r), t = 1 - c;
      return [t * x * x + c, t * x * y + n * z, t * x * z - n * y, 0, t * x * y - n * z, t * y * y + c, t * y * z + n * x, 0, t * x * z + n * y, t * y * z - n * x, t * z * z + c, 0, 0, 0, 0, 1]; };
    let m = I();
    for (const f of s.matchAll(/([a-zA-Z0-9]+)\(([^)]*)\)/g)) {
      const a = f[2].split(',').map((x) => x.trim()), n = a.map(parseFloat); let t = I();
      switch (f[1]) {
        case 'translate': t[12] = n[0] || 0; t[13] = n[1] || 0; break; case 'translateX': t[12] = n[0]; break; case 'translateY': t[13] = n[0]; break; case 'translateZ': t[14] = n[0]; break;
        case 'translate3d': t[12] = n[0] || 0; t[13] = n[1] || 0; t[14] = n[2] || 0; break;
        case 'scale': t[0] = n[0]; t[5] = n.length > 1 ? n[1] : n[0]; break; case 'scaleX': t[0] = n[0]; break; case 'scaleY': t[5] = n[0]; break; case 'scaleZ': t[10] = n[0]; break;
        case 'scale3d': t[0] = n[0]; t[5] = n[1]; t[10] = n[2]; break;
        case 'rotate': case 'rotateZ': t = rot(0, 0, 1, ang(a[0])); break; case 'rotateX': t = rot(1, 0, 0, ang(a[0])); break; case 'rotateY': t = rot(0, 1, 0, ang(a[0])); break;
        case 'rotate3d': t = rot(n[0], n[1], n[2], ang(a[3])); break;
        case 'skewX': t[4] = Math.tan(ang(a[0])); break; case 'skewY': t[1] = Math.tan(ang(a[0])); break;
        case 'skew': t[4] = Math.tan(ang(a[0])); t[1] = Math.tan(ang(a[1] || '0')); break;
        case 'perspective': if (n[0] > 0) t[11] = -1 / n[0]; break;
        case 'matrix': t[0] = n[0]; t[1] = n[1]; t[4] = n[2]; t[5] = n[3]; t[12] = n[4]; t[13] = n[5]; break;
        case 'matrix3d': t = n.slice(0, 16); break;
        default: unsup('computed transform ' + f[1]);
      }
      m = mul(m, t);
    }
    const r = (v) => +v.toFixed(6), flat = [2, 3, 6, 7, 8, 9, 11, 14].every((i) => Math.abs(m[i]) < 1e-9) && Math.abs(m[10] - 1) < 1e-9 && Math.abs(m[15] - 1) < 1e-9;
    return flat ? 'matrix(' + [m[0], m[1], m[4], m[5], m[12], m[13]].map(r).join(', ') + ')' : 'matrix3d(' + m.map(r).join(', ') + ')';
  };
  g.getComputedStyle = (el) => {
    const val = (k) => { if (!el || el.nodeType !== 1) return ''; if (el.__id < 0) return el.style.getPropertyValue(k); const r = H('cs', el.__id, k); return k === 'transform' ? toMatrix(r) : r; };
    return new Proxy({}, { get: (t, k) => (typeof k !== 'string' ? undefined : k === 'getPropertyValue' ? (p) => val(kebab(p)) : val(kebab(k))), has: (t, k) => typeof k === 'string' && isProp(kebab(k)) });
  };

  // time: the frame is the clock
  let now = 0; const timers = new Map(); let seq = 1, rafs = [];
  g.performance = { now: () => now, timeOrigin: 0, mark() {}, measure() {} };
  // Date follows the frame clock too: with the real clock a library's first tick depends on how busy the machine is
  { const D = Date, t0 = D.now(); g.Date = class extends D { constructor(...a) { if (a.length) super(...a); else super(t0 + now); } static now() { return t0 + now; } }; }
  g.requestAnimationFrame = (f) => { rafs.push([seq, f]); return seq++; }; g.cancelAnimationFrame = (id) => { rafs = rafs.filter((r) => r[0] !== id); };
  g.setTimeout = (f, ms, ...a) => { timers.set(seq, [now + (ms || 0), f, a, 0]); return seq++; }; g.clearTimeout = (id) => timers.delete(id);
  g.setInterval = (f, ms, ...a) => { timers.set(seq, [now + (ms || 0), f, a, Math.max(1, ms || 0)]); return seq++; }; g.clearInterval = g.clearTimeout;
  g.queueMicrotask = g.queueMicrotask || ((f) => Promise.resolve().then(f));
  const [vw, vh] = host('win', '', '', '').split(',').map(Number);
  Object.assign(g, { window: g, self: g, document, innerWidth: vw, innerHeight: vh, outerWidth: vw, outerHeight: vh, devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0,
    navigator: { userAgent: 'mosio-next', platform: 'Linux', maxTouchPoints: 0, hardwareConcurrency: 1, language: 'en-US' }, location: { href: 'http://mosio.local/', protocol: 'http:', search: '', hash: '', origin: 'http://mosio.local' },
    screen: { width: vw, height: vh }, matchMedia: (q) => {
      // the page is a screen of the video's size that never changes
      const px = (v) => { const m = /^(-?[\d.]+)(px|em|rem)?$/.exec(v.trim()); return m ? parseFloat(m[1]) * (m[2] === 'em' || m[2] === 'rem' ? 16 : 1) : NaN; };
      const one = (t) => {
        t = t.trim().toLowerCase(); let not = false;
        if (t.startsWith('not ')) { not = true; t = t.slice(4).trim(); }
        if (t.startsWith('only ')) t = t.slice(5).trim();
        const ok = t.split(/\s+and\s+/).every((p) => {
          p = p.trim();
          if (p === 'all' || p === 'screen' || p === '') return true;
          if (p === 'print') return false;
          const m = /^\(\s*([a-z-]+)\s*(?::\s*([^)]+))?\)$/.exec(p); if (!m) return false;
          const [, k, v = ''] = m;
          switch (k) {
            case 'orientation': return v.trim() === (vw >= vh ? 'landscape' : 'portrait');
            case 'min-width': return vw >= px(v); case 'max-width': return vw <= px(v); case 'width': return vw === px(v);
            case 'min-height': return vh >= px(v); case 'max-height': return vh <= px(v); case 'height': return vh === px(v);
            case 'min-aspect-ratio': case 'max-aspect-ratio': case 'aspect-ratio': { const [a, b = '1'] = v.split('/'); const r = parseFloat(a) / parseFloat(b), have = vw / vh; return k[1] === 'i' ? have >= r : k[1] === 'a' && k[0] === 'm' ? have <= r : Math.abs(have - r) < 1e-6; }
            case 'prefers-reduced-motion': return v.trim() === 'no-preference';
            case 'prefers-color-scheme': return v.trim() === 'light';
            case 'prefers-contrast': return v.trim() === 'no-preference';
            case 'hover': case 'any-hover': return v.trim() === 'hover';
            case 'pointer': case 'any-pointer': return v.trim() === 'fine';
            case 'color': return true;
            default: return false;
          }
        });
        return ok !== not;
      };
      return { media: String(q), matches: String(q).split(',').some(one), onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; } };
    },
    addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; }, scrollTo() {},
    Node, Element, HTMLElement: Element, SVGElement: class SVGElement {}, Text, Image: class Image {},
    MutationObserver: class { observe() {} disconnect() {} takeRecords() { return []; } }, ResizeObserver: class { observe() {} unobserve() {} disconnect() {} }, IntersectionObserver: class { observe() {} unobserve() {} disconnect() {} },
    CSS: { supports: (p, v) => (v === undefined ? false : isProp(kebab(p))), escape: (s) => String(s).replace(/[^a-zA-Z0-9_-]/g, (c) => '\\' + c) } });
  const say = (lvl) => (...a) => host('log', lvl, a.map((x) => { try { return typeof x === 'string' ? x : x instanceof Error ? x.stack || String(x) : JSON.stringify(x); } catch (e) { return String(x); } }).join(' '), '');
  g.console = { log: say('log'), info: say('log'), debug: () => {}, warn: say('warn'), error: (...a) => { for (const x of a) if (x instanceof Error && /^(TypeError|ReferenceError)$/.test(x.name)) unsup('script error the page caught and logged: ' + x.name + ': ' + x.message); say('error')(...a); }, trace() {}, group() {}, groupEnd() {}, table() {}, time() {}, timeEnd() {}, assert() {} };

  // what Mosio and HyperFrames pages register their timelines with
  const tls = [], seekFns = []; g.__hooks = []; g.__before = [];
  g.__hooks.push(() => { if (g.__loading) return; if (earlyScroll.size) unsup('scroll: a place scrolled to while the page loads, before it waited for its fonts (document.fonts.ready), and not scrolled again: Chromium moves it when the fonts come in'); earlyScroll.clear(); });
  // a timeline is played at 0 where it is registered, as Mosio's runtime does
  const first = (tl) => { tl.totalTime(1e-7); if (!(tl.totalDuration() > 0) && typeof tl.render === 'function') tl.render(0, true, true); };
  g.__mosio = { timeline(tl) { if (tl && typeof tl.totalTime === 'function' && !tls.includes(tl)) { tl.pause(); tls.push(tl); if (g.__loading) first(tl); } return tl; }, onSeek(fn) { if (typeof fn === 'function') { seekFns.push(fn); fn(now / 1000, 0); } },
    delayFrame() { return { done() {} }; }, get frame() { return g.__f || 0; }, seed: g.__seed };
  // Math.random as Mosio's runtime seeds it (mulberry32 from the project's seed), so a page draws the same
  // particles here as there, and the same in every run and every worker
  { let s = g.__seed >>> 0;
    Math.random = () => { s = (s + 0x6D2B79F5) >>> 0; let x = s; x = Math.imul(x ^ (x >>> 15), x | 1); x ^= x + Math.imul(x ^ (x >>> 7), x | 61); return ((x ^ (x >>> 14)) >>> 0) / 4294967296; }; }
  { const held = {}, one = (tl) => { g.__mosio.timeline(tl); };
    Object.defineProperty(g, '__timelines', { configurable: true, get() { return new Proxy(held, { set(o, k, v) { o[k] = v; one(v); return true; } }); }, set(v) { if (v && typeof v === 'object') for (const k of Object.keys(v)) { held[k] = v[k]; one(v[k]); } } }); }
  g.__loading = true;
  g.__frame = (f, fps) => { g.__loading = false; g.__faces.all();
    const t = f / fps; now = t * 1000; g.__f = f;
    for (const h of g.__before) h(t, fps);
    for (const k in g.__timelines) g.__mosio.timeline(g.__timelines[k]);
    for (const [id, tm] of [...timers]) if (tm[0] <= now) { if (tm[3]) tm[0] += tm[3]; else timers.delete(id); tm[1](...tm[2]); }
    const r = rafs; rafs = []; for (const [, fn] of r) fn(now);
    for (const tl of tls) tl.totalTime(t > 0 ? t : 1e-7);
    for (const fn of seekFns) fn(t, f);
    for (const h of g.__hooks) h();
    return pend();
  };
  // what libraries expect to find in a browser and use without it mattering to a frame
  if (!g.EventTarget) g.EventTarget = class { constructor() { this.__l = {}; } addEventListener(t, f) { (this.__l[t] || (this.__l[t] = [])).push(f); } removeEventListener(t, f) { const l = this.__l[t]; if (l) this.__l[t] = l.filter((x) => x !== f); }
    dispatchEvent(e) { for (const f of this.__l[e.type] || []) (typeof f === 'function' ? f : f.handleEvent).call(this, e); return true; } };
  if (!g.AbortController) {
    g.AbortSignal = class extends g.EventTarget { constructor() { super(); this.aborted = false; this.reason = undefined; this.onabort = null; } throwIfAborted() { if (this.aborted) throw this.reason; } };
    g.AbortController = class { constructor() { this.signal = new g.AbortSignal(); } abort(reason) { const s = this.signal; if (s.aborted) return; s.aborted = true; s.reason = reason; if (s.onabort) s.onabort({ type: 'abort' }); s.dispatchEvent({ type: 'abort' }); } };
  }
  // asked about with instanceof; nothing here makes one
  for (const n of ['VideoFrame', 'ImageData']) if (!g[n]) g[n] = class {};
  // (the first thing done once `load` is over)
  g.__flush = () => { if (g.__loading) { g.__faces.all(); g.__faces.come(); } for (const h of g.__hooks) h(); return pend(); };
})(globalThis);

// What a page gets from a browser when it has loaded: the DOMContentLoaded and load events (fired once, after the
// scripts of the page have run), and every element with an id as a variable of that name.
(() => {
  const g = globalThis, L = { dcl: [], load: [] };
  const take = (t, f) => { if (typeof f !== 'function' && !(f && typeof f.handleEvent === 'function')) return false; if (t === 'DOMContentLoaded') L.dcl.push(f); else if (t === 'load') L.load.push(f); else return false; return true; };
  const da = document.addEventListener; document.addEventListener = function (t, f, ...r) { if (!take(t, f)) return da.call(this, t, f, ...r); };
  const wa = g.addEventListener; g.addEventListener = function (t, f, ...r) { if (!take(t, f)) return wa && wa.call(this, t, f, ...r); };
  g.__fireLoad = () => {
    const ev = (t, on) => ({ type: t, target: on, currentTarget: on, bubbles: false, preventDefault() {}, stopPropagation() {}, stopImmediatePropagation() {} });
    const call = (f, on, e) => typeof f === 'function' ? f.call(on, e) : f.handleEvent(e);
    g.__faces.data();
    for (const f of L.dcl.splice(0)) call(f, document, ev('DOMContentLoaded', document));
    g.__fontsIn(); g.__faces.asked(); g.__faces.come();
    for (const f of L.load.splice(0)) call(f, g, ev('load', g));
    if (typeof g.onload === 'function') { const f = g.onload; g.onload = null; f.call(g, ev('load', g)); }
  };
  g.__idGlobals = () => {
    for (const el of document.querySelectorAll('[id]')) {
      const id = el.id;
      if (!id || id in g || !/^[A-Za-z_$][\w$]*$/.test(id)) continue;
      Object.defineProperty(g, id, { configurable: true, enumerable: false,
        get() { return document.getElementById(id); },
        set(v) { Object.defineProperty(g, id, { value: v, writable: true, configurable: true, enumerable: true }); } });
    }
  };
})();
