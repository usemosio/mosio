(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). The primitive builds an eyebrow, a product name, the old price, the new price and a saving
  // label. The name rises through a mask, a strike line crosses the old price, the new price counts up from Rp0 to its value
  // and the label rises. Prices are whole rupiah (Rp28.000). label: null writes "Hemat N%" (N = the saving, rounded to a whole
  // percent); "" hides it.
  P.define("price-drop", Object.assign({}, C, { eyebrow: "Promo hari ini", name: "Kopi Susu Gula Aren", old: 28000, now: 20000, label: null }), (tl, target, v) => {
    const id = "price-drop";
    P.str(id, "eyebrow", v.eyebrow, 40); P.str(id, "name", v.name, 48);
    P.int(id, "old", v.old, 1, 1e12); P.int(id, "now", v.now, 0, 1e12);
    if (v.now >= v.old) throw new Error("E_PRIM_VAR price-drop: now (" + v.now + ") must be lower than old (" + v.old + ")");
    if (v.label !== null) P.str(id, "label", v.label, 32);
    const label = v.label === null ? "Hemat " + Math.round(((v.old - v.now) / v.old) * 100) + "%" : v.label;
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-pd", root), root, "price");
    const eye = v.eyebrow ? P.el("div", "mp-pd-eyebrow", wrap, v.eyebrow) : null, mask = P.el("div", "mp-pd-mask", wrap), name = P.el("div", "mp-pd-name", mask, v.name);
    const old = P.tagId(P.el("div", "mp-pd-old", wrap), root, "old"), oldTxt = P.el("span", "", old, P.rp(v.old)), strike = P.el("i", "mp-pd-strike", old);
    const now = P.tagId(P.el("div", "mp-pd-new", wrap, P.rp(0)), root, "new"), tag = label ? P.el("div", "mp-pd-label", wrap, label) : null;
    const p = P.plan(v, 3.8, { hold: 1.2 }), s = P.sched(p);
    if (eye) tl.fromTo(eye, { opacity: 0, yPercent: -60 }, { opacity: 1, yPercent: 0, duration: s.d(0.6), ease: E.land }, s.t(0.15));
    tl.fromTo(name, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.3));
    tl.fromTo(old, { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(0.9));
    tl.fromTo(strike, { scaleX: 0 }, { scaleX: 1, duration: s.d(0.45), ease: E.move }, s.t(1.5));
    tl.fromTo(now, { opacity: 0, scale: 0.5 }, { opacity: 1, scale: 1, duration: s.d(0.5), ease: E.land }, s.t(1.9));
    const st = { x: 0 };
    tl.fromTo(st, { x: 0 }, { x: v.now, duration: s.d(1.0), ease: E.land, immediateRender: false, onUpdate: () => { now.textContent = P.rp(st.x); } }, s.t(1.9));
    if (tag) tl.fromTo(tag, { opacity: 0, yPercent: 60 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land }, s.t(3.3));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
