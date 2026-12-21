(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONES = ["--main", "--accent", "--text", "--text-dim", "--surface"];
  const TEE = "M70 22 L38 36 L8 74 L38 96 L52 82 L52 178 L148 178 L148 82 L162 96 L192 74 L162 36 L130 22 C124 38 112 46 100 46 C88 46 76 38 70 22 Z";
  const CURSOR = "M3 2 L3 18.5 L7.6 14.4 L10.6 21 L13.4 19.8 L10.5 13.3 L16.6 13 Z";
  // Centre of `e` in the pixel space of `wrap`, from layout offsets (transforms and fonts do not move it: the rows have fixed sizes).
  function centre(e, wrap) { let x = e.offsetWidth / 2, y = e.offsetHeight / 2; for (let n = e; n && n !== wrap; n = n.offsetParent) { x += n.offsetLeft; y += n.offsetTop; } return { x, y }; }
  // root = an empty box (.mp-com). A product card (a drawn tee that is tinted per colour) with a colour row and a size row. A cursor
  // moves to the swatch number `color_pick` and presses (the ring moves, the tee changes tone, the colour name swaps), then to the
  // size chip `size_pick` and presses (the chip fills, the size swaps). Colours are theme token names, never hex values.
  P.define("variant-picker", Object.assign({}, C, {
    product: "Kaos Polos", price: 89000, colors: [{ name: "Biru", tone: "--main" }, { name: "Oranye", tone: "--accent" }, { name: "Putih", tone: "--text" }],
    color_pick: 3, sizes: ["S", "M", "L", "XL"], size_pick: 3, color_label: "Warna", size_label: "Ukuran",
  }), (tl, target, v) => {
    const id = "variant-picker";
    P.str(id, "product", v.product, 28); P.int(id, "price", v.price, 0, 1e9); P.str(id, "color_label", v.color_label, 16); P.str(id, "size_label", v.size_label, 16);
    const cols = P.objs(id, "colors", v.colors, 2, 5), sizes = P.strings(id, "sizes", v.sizes, 2, 5, 6);
    cols.forEach((c, i) => { P.str(id, "colors[" + i + "].name", c.name, 16); P.oneOf(id, "colors[" + i + "].tone", c.tone, TONES); });
    const cp = P.int(id, "color_pick", v.color_pick, 1, cols.length) - 1, sp = P.int(id, "size_pick", v.size_pick, 1, sizes.length) - 1;
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-vpk", root), root, "picker"), card = P.el("div", "mp-vpk-card", wrap);
    const panel = P.el("div", "mp-vpk-panel", card), tsv = P.svg("svg", { viewBox: "0 0 200 200" }, panel), tees = cols.map((c, i) => {
      const e = P.svg("path", { d: TEE, class: "mp-vpk-tee" }, tsv); e.style.fill = "var(" + c.tone + ")"; if (i) e.style.opacity = "0"; return e;
    });
    P.svg("path", { d: "M70 22 C76 38 88 46 100 46 C112 46 124 38 130 22 C124 50 76 50 70 22 Z", class: "mp-vpk-shade" }, tsv);
    const det = P.el("div", "mp-vpk-det", card), nr = P.el("div", "mp-vpk-nr", det);
    P.el("span", "mp-vpk-name", nr, v.product); P.el("span", "mp-vpk-price", nr, P.rp(v.price));
    const row = (label, a, b) => {
      const blk = P.el("div", "mp-vpk-blk", det), lr = P.el("div", "mp-vpk-lr", blk); P.el("span", "", lr, label);
      const val = P.el("span", "mp-vpk-v", lr); return { blk, a: P.el("span", "mp-vpk-a", val, a), b: P.el("span", "mp-vpk-b", val, b) };
    };
    const rc = row(v.color_label, cols[0].name, cols[cp].name), sw = P.el("div", "mp-vpk-sw", rc.blk);
    const dots = cols.map((c) => { const d = P.el("i", "", sw); d.style.background = "var(" + c.tone + ")"; return d; }), ring = P.el("b", "mp-vpk-ring", sw);
    const rs = row(v.size_label, "Pilih", sizes[sp]), sz = P.el("div", "mp-vpk-sz", rs.blk);
    const chips = sizes.map((t) => { const c = P.el("div", "mp-vpk-chip", sz); P.el("b", "", c); P.el("span", "", c, t); return c; });
    const cur = P.el("div", "mp-vpk-cur", wrap), csv = P.svg("svg", { viewBox: "0 0 24 24" }, cur); P.svg("path", { d: CURSOR }, csv);
    const tap = P.el("div", "mp-vpk-tap", wrap);
    const W = wrap.offsetWidth, H = wrap.offsetHeight, pSw = centre(dots[cp], wrap), pChip = centre(chips[sp], wrap);
    ring.style.left = dots[0].offsetLeft + "px"; const ringDx = dots[cp].offsetLeft - dots[0].offsetLeft;
    const p = P.plan(v, 5.0, { hold: 1.2 }), s = P.sched(p), sx = W - 20, sy = H - 10;
    gsap.set(cur, { x: sx, y: sy, opacity: 0 }); gsap.set(rc.b, { opacity: 0 }); gsap.set(rs.b, { opacity: 0 });
    const press = (t, pt) => {
      tl.fromTo(cur, { scale: 1 }, { scale: 0.82, duration: s.d(0.09), ease: E.land, immediateRender: false }, s.t(t));
      tl.to(cur, { scale: 1, duration: s.d(0.18), ease: E.overshoot, immediateRender: false }, s.t(t + 0.09));
      tl.fromTo(tap, { x: pt.x, y: pt.y, scale: 0.4, opacity: 0.45 }, { x: pt.x, y: pt.y, scale: 1.3, opacity: 0, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(t + 0.04));
    };
    tl.fromTo(card, { opacity: 0, yPercent: 8 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    tl.fromTo(tsv, { scale: 0.85, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.6), ease: E.land }, s.t(0.35));
    tl.fromTo(det.children, { opacity: 0, yPercent: 20 }, { opacity: 1, yPercent: 0, duration: s.d(0.45), ease: E.land, stagger: s.d(0.1) }, s.t(0.5));
    tl.fromTo(ring, { scale: 0.6, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.4), ease: E.overshoot }, s.t(1.0));
    tl.to(cur, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(1.3));
    tl.to(cur, { x: pSw.x - 2, y: pSw.y - 2, duration: s.d(0.8), ease: E.move, immediateRender: false }, s.t(1.4));
    press(2.2, pSw);
    if (cp !== 0) {
      tl.to(ring, { x: ringDx, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(2.26));
      tl.to(tees[cp], { opacity: 1, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(2.26));
      tl.fromTo(tsv, { scale: 1 }, { scale: 1.05, duration: s.d(0.18), ease: E.land, immediateRender: false }, s.t(2.28));
      tl.to(tsv, { scale: 1, duration: s.d(0.3), ease: E.land, immediateRender: false }, s.t(2.46));
      tl.to(rc.a, { opacity: 0, duration: s.d(0.2), immediateRender: false }, s.t(2.26)); tl.to(rc.b, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(2.3));
    } else { tl.to(rc.a, { opacity: 0, duration: s.d(0.1), immediateRender: false }, s.t(2.26)); tl.to(rc.b, { opacity: 1, duration: s.d(0.1), immediateRender: false }, s.t(2.26)); }
    tl.to(cur, { x: pChip.x - 2, y: pChip.y - 2, duration: s.d(0.75), ease: E.move, immediateRender: false }, s.t(2.75));
    press(3.5, pChip);
    tl.to(chips[sp].firstChild, { opacity: 1, duration: s.d(0.2), ease: E.land, immediateRender: false }, s.t(3.56));
    tl.fromTo(chips[sp], { scale: 1 }, { scale: 1.08, duration: s.d(0.12), ease: E.land, immediateRender: false }, s.t(3.58));
    tl.to(chips[sp], { scale: 1, duration: s.d(0.3), ease: E.overshoot, immediateRender: false }, s.t(3.7));
    tl.to(rs.a, { opacity: 0, duration: s.d(0.2), immediateRender: false }, s.t(3.56)); tl.to(rs.b, { opacity: 1, duration: s.d(0.2), immediateRender: false }, s.t(3.6));
    tl.to(cur, { x: pChip.x + 40, y: pChip.y + 30, opacity: 0, duration: s.d(0.6), ease: E.launch, immediateRender: false }, s.t(4.4));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
