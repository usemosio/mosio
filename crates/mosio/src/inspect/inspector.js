(() => {
  const W = innerWidth, H = innerHeight, out = [];
  const parse = (s) => { const m = /rgba?\(([^)]+)\)/.exec(s || ""); if (!m) return null; const p = m[1].split(/[\s,\/]+/).filter(Boolean).map(Number); return { r: p[0], g: p[1], b: p[2], a: p.length > 3 ? p[3] : 1 }; };
  const lum = (c) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }; return 0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b); };
  const effOpacity = (el) => { let o = 1; for (let e = el; e && e.nodeType === 1; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.display === "none" || cs.visibility === "hidden") return 0; o *= +cs.opacity; } return o; };
  const bgOf = (el) => { for (let e = el; e; e = e.parentElement) { const cs = getComputedStyle(e); if (cs.backgroundImage && cs.backgroundImage !== "none") return null; if (e.tagName === "IMG" || e.tagName === "VIDEO" || e.tagName === "CANVAS") return null; const c = parse(cs.backgroundColor); if (c && c.a > 0.99) return c; } return parse(getComputedStyle(document.documentElement).backgroundColor) || { r: 255, g: 255, b: 255, a: 1 }; };
  const hex = (c) => "#" + [c.r, c.g, c.b].map((v) => Math.max(0, Math.min(255, Math.round(v))).toString(16).padStart(2, "0")).join("");
  const ratioOf = (a, b) => { const [l1, l2] = [lum(a), lum(b)].sort((x, y) => y - x); return (l1 + 0.05) / (l2 + 0.05); };
  // the nearest colour to `fg` (blended towards white or black) that reaches `need`:1 on `bg`
  const fixColor = (fg, bg, need) => {
    const goal = need + 0.05, towards = (t, k) => ({ r: fg.r + (t - fg.r) * k, g: fg.g + (t - fg.g) * k, b: fg.b + (t - fg.b) * k });
    const order = lum(bg) < 0.5 ? [255, 0] : [0, 255];
    for (const t of order) { if (ratioOf(towards(t, 1), bg) < goal) continue; let lo = 0, hi = 1; for (let i = 0; i < 24; i++) { const m = (lo + hi) / 2; if (ratioOf(towards(t, m), bg) >= goal) hi = m; else lo = m; } return hex(towards(t, hi)); }
    return order[0] === 255 ? "#ffffff" : "#000000";
  };
  const px = (v) => Math.round(v * 10) / 10;
  const idOf = (e) => { const x = e && e.closest && e.closest("[data-mosio-id]"); return x ? x.getAttribute("data-mosio-id") : (e ? e.tagName.toLowerCase() : null); };
  // ---- the card that holds a thing: shared by the text check (E_TEXT_OUTSIDE_CARD) and the mark check (W_MARK_OUTSIDE_CARD) ----
  const alpha = (c) => { const m = parse(c); return m ? m.a : 0; };
  const hasFill = (c) => alpha(c.backgroundColor) > 0.02 || (c.backgroundImage && c.backgroundImage !== "none");
  const hasBorder = (c) => ["Top", "Right", "Bottom", "Left"].some((k) => parseFloat(c["border" + k + "Width"]) > 0 && c["border" + k + "Style"] !== "none" && alpha(c["border" + k + "Color"]) > 0.02);
  const isBox = (c) => hasFill(c) || hasBorder(c) || (c.boxShadow && c.boxShadow !== "none") || (c.backdropFilter && c.backdropFilter !== "none") || (c.webkitBackdropFilter && c.webkitBackdropFilter !== "none");
  const cropsByShape = (c) => (c.clipPath && c.clipPath !== "none") || (c.maskImage && c.maskImage !== "none") || (c.webkitMaskImage && c.webkitMaskImage !== "none");
  // the nearest ancestor that is visually a box and does not clip (overflow visible; with `shapeClips` also no clip-path or mask). null when
  // a clipping ancestor, a box that clips, or the scene itself (a box that fills the canvas) comes first.
  const findCard = (el, shapeClips) => {
    for (let a = el.parentElement; a && a !== document.body && a !== document.documentElement; a = a.parentElement) {
      const acs = getComputedStyle(a), ar = a.getBoundingClientRect();
      if (ar.width * ar.height >= 0.95 * W * H) break;
      if (shapeClips && cropsByShape(acs)) break;
      if (isBox(acs)) { if (acs.overflow === "visible") return { card: a, cr: ar }; break; }
      if (acs.overflow !== "visible") break;
    }
    return null;
  };
  const cardTol = () => Math.max(2, Math.min(W, H) / 360);
  // a rotated or skewed element (or ancestor): its bounding box is not the shape the eye sees, so box-against-box comparisons are meaningless
  const turned = (el) => { for (let e = el; e && e.nodeType === 1; e = e.parentElement) { const t = getComputedStyle(e).transform; if (t && t !== "none") { const q = /matrix\(([^)]+)\)/.exec(t); if (!q) return true; const v = q[1].split(",").map(Number); if (Math.abs(v[1]) > 0.001 || Math.abs(v[2]) > 0.001) return true; } } return false; };
  const onCanvas = (r) => r.right > 0 && r.left < W && r.bottom > 0 && r.top < H;
  const cardLabel = (card) => { const owner = card.closest("[data-mosio-id]"), who = owner === card ? card.getAttribute("data-mosio-id") : null; return { who, label: who || `${card.tagName.toLowerCase()} (no data-mosio-id)` }; };
  const byEl = new Map();
  for (const el of document.querySelectorAll("[data-mosio-id]")) {
    const id = el.getAttribute("data-mosio-id"), r = el.getBoundingClientRect(), cs = getComputedStyle(el);
    const op = effOpacity(el);
    const hasText = Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.textContent.trim());
    const it = { id, rect: [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 10) / 10), visible: op > 0.01 && r.width > 0 && r.height > 0, opacity: Math.round(op * 1000) / 1000, z: cs.zIndex, findings: [] };
    byEl.set(el, it);
    if (hasText) { it.text = el.textContent.trim().slice(0, 80); it.font = cs.fontFamily; it.fontSize = parseFloat(cs.fontSize); }
    if (hasText && it.visible && op > 0.5) {
      const range = document.createRange(); range.selectNodeContents(el); const t = range.getBoundingClientRect();
      // glyph ink (ascent/descent) legitimately extends past a tight line-height: vertical checks get a font-relative tolerance
      const vtol = 0.35 * it.fontSize;
      const over = Math.max(t.right - r.right, r.left - t.left, t.bottom - r.bottom - vtol, r.top - t.top - vtol);
      const U = (rect) => { const x0 = Math.min(rect.left, t.left), y0 = Math.min(rect.top, t.top); return [x0, y0, Math.max(rect.right, t.right) - x0, Math.max(rect.bottom, t.bottom) - y0].map(px); };
      const fs = it.fontSize, hOver = Math.max(t.right - r.right, r.left - t.left), vOver = Math.max(t.bottom - r.bottom - vtol, r.top - t.top - vtol);
      const MINFS = 10, centred = cs.textAlign === "center";
      // a font-size that scales `have` down to `room`; null when it would be a no-op, degenerate or unreadably small
      const shrink = (room, have) => { if (!(room > 0 && have > 0)) return null; const n = Math.floor(fs * room / have); return n < fs && n >= MINFS ? n : null; };
      const padX = (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0), padY = (parseFloat(cs.paddingTop) || 0) + (parseFloat(cs.paddingBottom) || 0);
      if (over > 2 && cs.display !== "inline") {
        const horizontal = hOver >= vOver, opts = [], parts = [];
        const nf = horizontal ? shrink(r.width - padX - 2, t.width) : shrink(r.height - padY, t.height);
        if (nf) { opts.push({ action: "set", property: "font-size", from: px(fs), to: nf, unit: "px" }); parts.push(`reduce font-size to ${nf}px (from ${px(fs)}px)`); }
        if (horizontal) { const w = Math.ceil(r.width + hOver * (centred ? 2 : 1)); opts.push({ action: "set", property: "width", from: px(r.width), to: w, unit: "px" }); parts.push(`widen the box to ${w}px (from ${px(r.width)}px)`); }
        else { const h = Math.ceil(r.height + vOver); opts.push({ action: "set", property: "height", from: px(r.height), to: h, unit: "px" }); parts.push(`make the box ${h}px tall (from ${px(r.height)}px)`); }
        if (!nf) parts.push("shorten the text");
        it.findings.push({ code: "E_TEXT_OVERFLOW", detail: `text extends ${Math.round(over)}px beyond its box`, rect: U(r), fix_options: opts, fix: parts.join(" or ") });
      }
      for (let a = el.parentElement; a; a = a.parentElement) {
        const acs = getComputedStyle(a);
        if (acs.overflow !== "visible") { const ar = a.getBoundingClientRect(); const hCut = Math.max(t.right - ar.right, ar.left - t.left), vCut = Math.max(t.bottom - ar.bottom - vtol, ar.top - t.top - vtol), cut = Math.max(hCut, vCut);
          if (cut > 2) {
            const horizontal = hCut >= vCut, owner = a.closest("[data-mosio-id]"), who = owner && owner === a ? owner.getAttribute("data-mosio-id") : null, label = who || `${a.tagName.toLowerCase()} (no data-mosio-id)`;
            const grow = Math.ceil(horizontal ? ar.width + hCut : ar.height + vCut), have = horizontal ? ar.width : ar.height;
            const nf = horizontal ? shrink(t.width - hCut, t.width) : shrink(t.height - vCut, t.height);
            const opts = [{ action: "set", ...(who ? { target: who } : {}), property: horizontal ? "width" : "height", from: px(have), to: grow, unit: "px" }], parts = [`enlarge ${label} to ${grow}px ${horizontal ? "wide" : "tall"} (from ${px(have)}px)`];
            if (nf) { opts.push({ action: "set", property: "font-size", from: px(fs), to: nf, unit: "px" }); parts.push(`reduce font-size to ${nf}px (from ${px(fs)}px)`); }
            it.findings.push({ code: "E_TEXT_CLIPPED", detail: `text is clipped by ${label} by ${Math.round(cut)}px`, rect: U(ar), clipped_by: label, fix: parts.join(", or "), fix_options: opts });
          } break; }
      }
      // text hanging out of the visual box (card) that holds it, when that box does not clip: every rendered line is checked
      {
        const found = findCard(el, false), card = found && found.card, cr = found && found.cr;
        if (card) {
          const tol = cardTol(), lines = [];
          for (const n of el.childNodes) if (n.nodeType === 3 && n.textContent.trim()) { const g = document.createRange(); g.selectNodeContents(n); for (const q of g.getClientRects()) if (q.width > 0 && q.height > 0) lines.push(q); }
          const touches = lines.some((q) => q.right > cr.left && q.left < cr.right && q.bottom > cr.top && q.top < cr.bottom);
          let hO = 0, vO = 0;
          for (const q of lines) { hO = Math.max(hO, q.right - cr.right, cr.left - q.left); vO = Math.max(vO, q.bottom - cr.bottom - 0.15 * fs, cr.top - q.top - 0.15 * fs); }
          if (touches && (hO > tol || vO > tol)) {
            const horizontal = hO >= vO, over = horizontal ? hO : vO, { who, label } = cardLabel(card);
            const have = horizontal ? cr.width : cr.height, grow = Math.ceil(have + over * (horizontal && centred ? 2 : 1));
            const nf = horizontal ? shrink(t.width - hO, t.width) : shrink(t.height - vO, t.height);
            const opts = [{ action: "set", ...(who ? { target: who } : {}), property: horizontal ? "width" : "height", from: px(have), to: grow, unit: "px" }], parts = [`grow ${label} to ${grow}px ${horizontal ? "wide" : "tall"} (from ${px(have)}px)`];
            if (nf) { opts.push({ action: "set", property: "font-size", from: px(fs), to: nf, unit: "px" }); parts.push(`reduce font-size to ${nf}px (from ${px(fs)}px)`); }
            parts.push("or shorten or wrap the text");
            it.findings.push({ code: "E_TEXT_OUTSIDE_CARD", detail: `text extends ${Math.round(over)}px beyond ${label}, the card that holds it (${horizontal ? "sideways" : "below or above"})`, card: label, overflow_px: Math.round(over), rect: [Math.min(cr.left, t.left), Math.min(cr.top, t.top), Math.max(cr.right, t.right) - Math.min(cr.left, t.left), Math.max(cr.bottom, t.bottom) - Math.min(cr.top, t.top)].map(px), fix: parts.join(", or "), fix_options: opts });
          }
        }
      }
      const off = Math.max(-t.left, -t.top - vtol, t.right - W, t.bottom - H - vtol);
      if (off > 2) {
        const dx = t.left < -2 ? Math.ceil(-t.left) : t.right - W > 2 ? -Math.ceil(t.right - W) : 0, dy = t.top < -2 ? Math.ceil(-t.top) : t.bottom - H > 2 ? -Math.ceil(t.bottom - H) : 0;
        const moves = [dx ? `${dx > 0 ? "right" : "left"} ${Math.abs(dx)}px` : "", dy ? `${dy > 0 ? "down" : "up"} ${Math.abs(dy)}px` : ""].filter(Boolean).join(" and ");
        const nf = t.width > W ? shrink(W - 2, t.width) : null;
        it.findings.push({ code: "E_OFF_CANVAS", detail: `text extends ${Math.round(off)}px outside the ${W}x${H} canvas`, rect: U(r),
          fix: `move the element ${moves || "inside the frame"}${nf ? `, and reduce font-size to ${nf}px (the text is wider than the ${W}px canvas)` : ""}`,
          fix_options: [{ action: "move", dx, dy, unit: "px" }].concat(nf ? [{ action: "set", property: "font-size", from: px(fs), to: nf, unit: "px" }] : []) });
      }
      const cx = Math.min(Math.max(t.left + t.width / 2, 0), W - 1), cy = Math.min(Math.max(t.top + t.height / 2, 0), H - 1);
      const hit = document.elementFromPoint(cx, cy);
      if (hit && hit !== el && !el.contains(hit) && !hit.contains(el) && effOpacity(hit) > 0.5) {
        const hcs = getComputedStyle(hit); const hb = parse(hcs.backgroundColor);
        if ((hb && hb.a > 0.5) || hcs.backgroundImage !== "none" || ["IMG", "VIDEO", "CANVAS"].includes(hit.tagName))
        {
          const by = idOf(hit), hz = parseInt(getComputedStyle(hit.closest("[data-mosio-id]") || hit).zIndex, 10), z = (Number.isFinite(hz) ? hz : 0) + 1, hr = hit.getBoundingClientRect();
          const lift = Math.ceil(Math.min(t.bottom - hr.top, hr.bottom - t.top) + 4);
          it.findings.push({ code: "E_COVERED_TEXT", detail: `text centre is covered by ${by}`, covered_by: by, rect: U(hr),
            fix: `set ${getComputedStyle(el).position === "static" ? "position: relative; " : ""}z-index: ${z} on this element (it is below ${by}; both must be in the same stacking context), or move ${by} away by ${lift}px`,
            fix_options: (getComputedStyle(el).position === "static" ? [{ action: "set", property: "position", from: "static", to: "relative" }] : []).concat([{ action: "set", property: "z-index", to: z }, { action: "move", target: by, dy: lift, unit: "px" }]) });
        }
      }
      const fg = parse(cs.color), bg = bgOf(el);
      if (fg && bg && fg.a > 0.1) {
        const a = fg.a, mix = { r: fg.r * a + bg.r * (1 - a), g: fg.g * a + bg.g * (1 - a), b: fg.b * a + bg.b * (1 - a) };
        const [l1, l2] = [lum(mix), lum(bg)].sort((x, y) => y - x); const ratio = (l1 + 0.05) / (l2 + 0.05);
        const large = it.fontSize >= 24 || (+cs.fontWeight >= 700 && it.fontSize >= 18.66);
        const need = large ? 3 : 4.5;
        if (ratio < need) { const to = fixColor(mix, bg, need), from = hex(mix);
          it.findings.push({ code: "W_LOW_CONTRAST", detail: `contrast ${ratio.toFixed(2)}:1 (needs ${need}:1)`, ratio: Math.round(ratio * 100) / 100, needed: need, rect: [r.x, r.y, r.width, r.height].map(px),
            fix: `raise contrast to ${need}:1 (text ${from} -> ${to} on ${hex(bg)}; solid colours, the text colour blended over the background), or change the background`, fix_options: [{ action: "set", property: "color", from, to, note: "opaque colour (the current colour blended over the background)" }] }); }
      }
    }
    out.push(it);
  }
  // ---- marks (bars, rules, chips, svg, img, canvas) hanging out of the card that holds them, when that card does not clip ----
  // Same card, tolerance and sample frames as E_TEXT_OUTSIDE_CARD. A mark is a leaf element with its own fill or border and no text, or an outer svg, img or canvas.
  // Not judged: anything under an overflow, clip-path or mask ancestor (cropped on purpose), marks as big as their card or covering it (backdrops), fixed or
  // behind-the-card layers, faint or hidden marks, a card that is the scene, and shadows or glows (never a mark).
  try {
    const tol = cardTol(), groups = new Map();
    let seen = 0;
    for (const m of document.body.querySelectorAll("*")) {
      if (++seen > 4000) break;
      const tag = m.tagName;
      let kind = null;
      if (tag === "svg") { if (m.ownerSVGElement) continue; kind = "svg"; }
      else if (m instanceof SVGElement) continue;
      else if (tag === "IMG") kind = "image";
      else if (tag === "CANVAS") kind = "canvas";
      else if (m.children.length === 0) kind = "box";
      if (!kind) continue;
      const mr = m.getBoundingClientRect();
      if (!(mr.width > 0 && mr.height > 0)) continue;
      const mcs = getComputedStyle(m);
      if (kind === "box" && !(hasFill(mcs) || hasBorder(mcs))) continue;
      if (kind === "box" && Array.from(m.childNodes).some((n) => n.nodeType === 3 && n.textContent.trim())) continue; // a card for its text: the text check covers it
      if (mcs.position === "fixed" || (mcs.position === "absolute" && parseInt(mcs.zIndex, 10) < 0) || cropsByShape(mcs)) continue;
      if (effOpacity(m) <= 0.5) continue;
      const owner = m.parentElement || m; // marks are grouped by the element that holds them: the bars of one barcode are one finding
      const found = findCard(m, true);
      if (!found) continue;
      const { card, cr } = found;
      if (!onCanvas(mr) || !onCanvas(cr) || turned(m)) continue; // off the canvas (not seen), or turned (its box is not its shape)
      if (mr.width * mr.height >= cr.width * cr.height || (mr.left <= cr.left && mr.right >= cr.right && mr.top <= cr.top && mr.bottom >= cr.bottom)) continue; // bigger than the card, or a backdrop to it
      const touches = mr.right > cr.left && mr.left < cr.right && mr.bottom > cr.top && mr.top < cr.bottom;
      const hO = Math.max(mr.right - cr.right, cr.left - mr.left), vO = Math.max(mr.bottom - cr.bottom, cr.top - mr.top);
      // a small positioned mark (a handle, pin, badge or dot) may sit across the card's edge on purpose: it counts only once its centre is outside
      const pinned = mcs.position === "absolute" && mr.width * mr.height <= 0.02 * cr.width * cr.height && hO <= mr.width / 2 + tol && vO <= mr.height / 2 + tol;
      const g = groups.get(owner) || { owner, kind, list: [], anchored: new Set() };
      groups.set(owner, g);
      if (touches) g.anchored.add(card);
      if (pinned || !(hO > tol || vO > tol)) continue;
      g.list.push({ mr, card, cr, hO, vO, over: Math.max(hO, vO) });
    }
    for (const g of groups.values()) {
      // a mark wholly outside its card counts only when something of the same element (a bar of the same barcode) sits in that card
      const live = g.list.filter((x) => g.anchored.has(x.card)); if (!live.length) continue;
      const worst = live.reduce((a, b) => (b.over > a.over ? b : a)), card = worst.card, cr = worst.cr;
      const same = live.filter((x) => x.card === card), horizontal = worst.hO >= worst.vO;
      const ux0 = Math.min(...same.map((x) => x.mr.left)), uy0 = Math.min(...same.map((x) => x.mr.top)), ux1 = Math.max(...same.map((x) => x.mr.right)), uy1 = Math.max(...same.map((x) => x.mr.bottom));
      const over = horizontal ? worst.hO : worst.vO, { who, label } = cardLabel(card);
      const have = horizontal ? cr.width : cr.height, grow = Math.ceil(have + over);
      const many = same.length > 1 && g.kind === "box", what = g.kind === "box" ? (many ? `${same.length} shapes` : "a shape") : `the ${g.kind}`;
      const opts = [{ action: "set", ...(who ? { target: who } : {}), property: horizontal ? "width" : "height", from: px(have), to: grow, unit: "px" }], parts = [`grow ${label} to ${grow}px ${horizontal ? "wide" : "tall"} (from ${px(have)}px)`];
      // the finding belongs to the nearest element with a data-mosio-id; without one it gets a described, unnumbered id (card labels do the same)
      const idEl = g.owner.closest("[data-mosio-id]"), idv = idEl ? idEl.getAttribute("data-mosio-id") : null;
      const it = (idEl && byEl.get(idEl)) || (() => { const o = g.owner, d = { id: `${o.tagName.toLowerCase()}${o.classList.length ? "." + o.classList[0] : ""} (no data-mosio-id)`, rect: [cr.x, cr.y, cr.width, cr.height].map(px), visible: true, opacity: 1, z: "auto", findings: [] }; out.push(d); return d; })();
      const ownsCard = !idEl || idEl.contains(card), fitW = ux1 - ux0 <= cr.width - 2 * tol, fitH = uy1 - uy0 <= cr.height - 2 * tol;
      if (!ownsCard && (horizontal ? fitW : fitH)) {
        const dx = horizontal ? (ux1 > cr.right ? -Math.ceil(ux1 - cr.right) : Math.ceil(cr.left - ux0)) : 0, dy = horizontal ? 0 : (uy1 > cr.bottom ? -Math.ceil(uy1 - cr.bottom) : Math.ceil(cr.top - uy0));
        opts.push({ action: "move", target: idv, dx, dy, unit: "px" });
        parts.push(`move ${idv} ${dx ? `${dx > 0 ? "right" : "left"} ${Math.abs(dx)}px` : `${dy > 0 ? "down" : "up"} ${Math.abs(dy)}px`}`);
      } else parts.push(`make the ${g.kind === "box" ? "shapes" : g.kind} ${horizontal ? "narrower" : "shorter"} than ${label}`);
      it.findings.push({ code: "W_MARK_OUTSIDE_CARD", detail: `${what} ${many ? "extend" : "extends"} ${Math.round(over)}px beyond ${label}, the card that holds ${many ? "them" : "it"} (${horizontal ? "sideways" : "below or above"})`, card: label, overflow_px: Math.round(over),
        rect: [Math.min(cr.left, ux0), Math.min(cr.top, uy0), Math.max(cr.right, ux1) - Math.min(cr.left, ux0), Math.max(cr.bottom, uy1) - Math.min(cr.top, uy0)].map(px), fix: parts.join(", or "), fix_options: opts });
    }
  } catch (e) { /* a probe failure must never take the text checks down with it */ }
  return { width: W, height: H, elements: out };
})()