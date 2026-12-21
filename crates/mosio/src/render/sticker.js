// Sticker probe for the fast hybrid path (render/sticker.rs). Installed once per page; the page is already at the frame
// (the runtime's _seek has run). `scan()` walks the painted DOM and returns a signature of everything that can change a
// pixel, the bounding boxes of what paints, and the effects that need the video underneath. `prep()` / `restore()`
// isolate one layer (the plain overlay, the shape of a glass panel, one blended element) for a clipped screenshot.
(function () {
  if (window.__stk) return;
  const SIG = ['opacity', 'transform', 'color', 'backgroundColor', 'backgroundImage', 'backgroundPosition', 'backgroundSize',
    'filter', 'borderTopColor', 'borderRightColor', 'borderBottomColor', 'borderLeftColor', 'borderTopWidth', 'borderRadius',
    'boxShadow', 'textShadow', 'clipPath', 'visibility', 'fontSize', 'letterSpacing', 'webkitTextStrokeColor',
    'webkitTextFillColor', 'fill', 'stroke', 'strokeWidth', 'strokeDashoffset', 'strokeDasharray', 'outlineColor'];
  const NUM = /-?\d*\.?\d+(?=px)/g;
  const clear = (c) => !c || c === 'transparent' || /^rgba\(\s*[\d.]+,\s*[\d.]+,\s*[\d.]+,\s*0\s*\)$/.test(c) || /\/\s*0\s*\)$/.test(c);
  const sum = (s) => (s.match(NUM) || []).reduce((a, v) => a + Math.abs(parseFloat(v)), 0);
  const shadowPad = (s) => (s === 'none' ? 0 : Math.max(0, ...s.split(/,\s*(?![^(]*\))/).map(sum)));
  let saved = [];
  const setS = (el, p, v) => {
    saved.push([el, p, el.style.getPropertyValue(p), el.style.getPropertyPriority(p)]);
    el.style.setProperty(p, v, 'important');
  };

  function scan() {
    let h1 = 0x811c9dc5, h2 = 0x9747b28c;
    const feed = (s) => {
      for (let i = 0; i < s.length; i++) {
        const c = s.charCodeAt(i);
        h1 = Math.imul(h1 ^ c, 16777619);
        h2 = Math.imul(h2 + c, 40503) ^ (h2 >>> 13);
      }
    };
    const W = innerWidth, H = innerHeight;
    const unsup = new Set();
    const blends = [], glass = [];
    let a = null;
    const grow = (box, r, pad) => {
      const x0 = Math.max(0, r.left - pad), y0 = Math.max(0, r.top - pad), x1 = Math.min(W, r.right + pad), y1 = Math.min(H, r.bottom + pad);
      if (x1 <= x0 || y1 <= y0) return box;
      return box ? [Math.min(box[0], x0), Math.min(box[1], y0), Math.max(box[2], x1), Math.max(box[3], y1)] : [x0, y0, x1, y1];
    };
    function walk(el, grp) {
      const cs = getComputedStyle(el);
      if (cs.display === 'none') return;
      const op = parseFloat(cs.opacity);
      if (op === 0) return;
      const tag = el.tagName;
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'LINK' || tag === 'META') return;
      const r = el.getBoundingClientRect();
      feed(tag); feed(r.left.toFixed(2) + ',' + r.top.toFixed(2) + ',' + r.width.toFixed(2) + ',' + r.height.toFixed(2));
      feed(el.getAttribute('style') || '');
      feed(el.getAttribute('class') || '');
      for (const p of SIG) feed(cs[p]);
      if (el instanceof SVGElement) for (const at of el.attributes) feed(at.name + at.value);
      if (tag === 'CANVAS' || tag === 'VIDEO' || tag === 'IFRAME' || tag === 'EMBED' || tag === 'OBJECT') unsup.add('<' + tag.toLowerCase() + '>');
      if (cs.maskImage !== 'none' || cs.webkitMaskImage !== 'none') unsup.add('mask-image');
      let g = grp;
      const bm = cs.mixBlendMode;
      if (bm !== 'normal') {
        if (bm === 'screen' || bm === 'multiply') {
          g = { el, mode: bm, box: null };
          blends.push(g);
        } else unsup.add('mix-blend-mode: ' + bm);
      }
      const bf = cs.backdropFilter && cs.backdropFilter !== 'none' ? cs.backdropFilter : cs.webkitBackdropFilter;
      if (bf && bf !== 'none') {
        const m = /^blur\(\s*([\d.]+)px\s*\)$/.exec(bf);
        if (m) glass.push({ el, sigma: parseFloat(m[1]), rect: [r.left, r.top, r.right, r.bottom] });
        else unsup.add('backdrop-filter: ' + bf);
      }
      // does this element paint anything of its own?
      let paints = false, pad = 2;
      if (cs.visibility !== 'hidden') {
        if (!clear(cs.backgroundColor) || cs.backgroundImage !== 'none') paints = true;
        for (const s of ['Top', 'Right', 'Bottom', 'Left'])
          if (parseFloat(cs['border' + s + 'Width']) > 0 && cs['border' + s + 'Style'] !== 'none' && !clear(cs['border' + s + 'Color'])) paints = true;
        if (cs.boxShadow !== 'none') { paints = true; pad = Math.max(pad, shadowPad(cs.boxShadow)); }
        if (cs.outlineStyle !== 'none' && parseFloat(cs.outlineWidth) > 0) { paints = true; pad = Math.max(pad, parseFloat(cs.outlineWidth) + parseFloat(cs.outlineOffset || 0)); }
        for (const n of el.childNodes) if (n.nodeType === 3 && /\S/.test(n.nodeValue)) {
          paints = true;
          pad = Math.max(pad, 4 + 0.1 * parseFloat(cs.fontSize) + (parseFloat(cs.webkitTextStrokeWidth) || 0));
          if (cs.textShadow !== 'none') pad = Math.max(pad, shadowPad(cs.textShadow));
          break;
        }
        if (tag === 'IMG' || tag === 'svg' || tag === 'CANVAS' || tag === 'VIDEO' || tag === 'PICTURE' || (el instanceof SVGElement && tag !== 'g')) paints = true;
        if (cs.filter !== 'none') {
          const f = cs.filter;
          pad = Math.max(pad, 3 * sum(f.replace(/drop-shadow/g, '')) + (f.includes('drop-shadow') ? sum(f) : 0));
        }
      }
      if (paints) {
        if (g !== grp) g.box = grow(g.box, r, pad);
        else a = grow(a, r, pad);
      }
      for (const c of el.children) walk(c, g);
    }
    walk(document.body, null);
    const gl = glass.map((x) => ({ rect: x.rect, sigma: x.sigma }));
    __stk.items = { blends, glass };
    return {
      sig: (h1 >>> 0).toString(16) + (h2 >>> 0).toString(16),
      a,
      glass: gl,
      blends: blends.map((b) => ({ mode: b.mode, box: b.box })),
      unsup: [...unsup],
    };
  }

  function prep(kind, i) {
    const { blends, glass } = __stk.items;
    if (kind === 'A') {
      for (const b of blends) setS(b.el, 'visibility', 'hidden');
      for (const g of glass) { setS(g.el, 'backdrop-filter', 'none'); setS(g.el, '-webkit-backdrop-filter', 'none'); }
    } else if (kind === 'M') {
      setS(document.body, 'visibility', 'hidden');
      for (const g of glass) {
        for (const d of g.el.querySelectorAll('*')) setS(d, 'visibility', 'hidden');
        setS(g.el, 'visibility', 'visible');
        setS(g.el, 'background-color', '#000');
        setS(g.el, 'background-image', 'none');
        setS(g.el, 'border-color', 'transparent');
        setS(g.el, 'box-shadow', 'none');
        setS(g.el, 'outline', 'none');
        setS(g.el, 'backdrop-filter', 'none');
        setS(g.el, '-webkit-backdrop-filter', 'none');
      }
    } else if (kind === 'B') {
      const b = blends[i];
      setS(document.body, 'visibility', 'hidden');
      setS(b.el, 'visibility', 'visible');
      setS(b.el, 'mix-blend-mode', 'normal');
    }
    document.body.getBoundingClientRect();
    return true;
  }

  function restore() {
    for (let i = saved.length - 1; i >= 0; i--) {
      const [el, p, v, pr] = saved[i];
      if (v === '') el.style.removeProperty(p); else el.style.setProperty(p, v, pr);
    }
    saved = [];
    return true;
  }
  window.__stk = { scan, prep, restore, items: null };
})();
