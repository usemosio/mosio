(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). Two blurred shapes (a disc and bars) drift behind a frosted card; the card rises, a rule
  // draws, the price counts up in whole rupiah from Rp0 and a badge pops. `glass` is how opaque the frosting is.
  P.define("glass-price-card", Object.assign({}, C, { eyebrow: "Paket hemat", product: "Nasi Box Ayam Bakar", detail: "Min. 10 box · gratis antar", price: 28000, unit: "/ box", badge: "Hemat 20%", glass: 0.42 }), (tl, target, v) => {
    const id = "glass-price-card";
    P.str(id, "eyebrow", v.eyebrow, 28); P.str(id, "product", v.product, 32); P.str(id, "detail", v.detail, 44); P.str(id, "unit", v.unit, 12); P.str(id, "badge", v.badge, 20);
    P.int(id, "price", v.price, 0, 1e12); P.num(id, "glass", v.glass, 0.15, 0.9);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-gpc", root), root, "card-wrap");
    P.el("div", "mp-gpc-disc", wrap); P.el("div", "mp-gpc-bars", wrap);
    const card = P.tagId(P.el("div", "mp-gpc-card", wrap), root, "card");
    card.style.background = "color-mix(in srgb, var(--text) " + Math.round(v.glass * 35) + "%, transparent)";
    if (v.eyebrow) P.el("div", "mp-gpc-eyebrow", card, v.eyebrow);
    P.el("div", "mp-gpc-name", card, v.product); if (v.detail) P.el("div", "mp-gpc-detail", card, v.detail);
    const rule = P.el("div", "mp-gpc-rule", card), pr = P.el("div", "mp-gpc-pr", card), price = P.tagId(P.el("span", "mp-gpc-price", pr, P.rp(0)), root, "price");
    if (v.unit) P.el("span", "mp-gpc-unit", pr, v.unit);
    const badge = v.badge ? P.el("div", "mp-gpc-badge", card, v.badge) : null;
    const p = P.plan(v, 3.3, { hold: 1.2 }), s = P.sched(p), st = { x: 0 };
    tl.fromTo(wrap.querySelector(".mp-gpc-disc"), { opacity: 0, scale: 0.85 }, { opacity: 0.9, scale: 1, duration: s.d(0.8), ease: E.land }, s.t(0));
    tl.fromTo(wrap.querySelector(".mp-gpc-bars"), { opacity: 0, xPercent: 8 }, { opacity: 0.6, xPercent: 0, duration: s.d(0.8), ease: E.land }, s.t(0.1));
    tl.fromTo(wrap.querySelector(".mp-gpc-disc"), { yPercent: 0 }, { yPercent: 6, duration: s.d(3.3), ease: E.move, immediateRender: false }, s.t(0));
    tl.fromTo(card, { yPercent: 30, opacity: 0, scale: 0.95 }, { yPercent: 0, opacity: 1, scale: 1, duration: s.d(0.9), ease: E.land }, s.t(0.3));
    tl.fromTo(rule, { scaleX: 0 }, { scaleX: 1, duration: s.d(0.6), ease: E.move }, s.t(1.0));
    tl.fromTo(price, { opacity: 0.3 }, { opacity: 1, duration: s.d(0.3), ease: E.land }, s.t(1.2));
    tl.fromTo(st, { x: 0 }, { x: v.price, duration: s.d(1.1), ease: E.land, immediateRender: false, onUpdate: () => { price.textContent = P.rp(st.x); } }, s.t(1.2));
    if (badge) tl.fromTo(badge, { scale: 0.3, opacity: 0, rotation: -8 }, { scale: 1, opacity: 1, rotation: 0, duration: s.d(0.5), ease: E.overshoot }, s.t(2.6));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
