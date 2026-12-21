(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). A hanging shop sign swings in on two cords (a damped swing built from six half-swings of
  // shrinking angle), flips from `closed` to `open` at `flip_at`, then the opening days and hours rise through masks under it.
  const SWING = [16, -10, 6, -3.5, 2, 0];
  P.define("open-sign-flip", Object.assign({}, C, { shop: "Kopi Senja", closed: "TUTUP", open: "BUKA", days: "Setiap hari", hours: "08.00 – 21.00", flip_at: 1.9 }), (tl, target, v) => {
    const id = "open-sign-flip";
    P.str(id, "shop", v.shop, 28); P.str(id, "closed", v.closed, 12); P.str(id, "open", v.open, 12); P.str(id, "days", v.days, 24); P.str(id, "hours", v.hours, 24);
    P.num(id, "flip_at", v.flip_at, 1, 3.5);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-osf", root), root, "sign");
    P.el("div", "mp-osf-rail", wrap);
    const swing = P.el("div", "mp-osf-swing", wrap), cords = P.svg("svg", { viewBox: "0 0 100 30", preserveAspectRatio: "none", class: "mp-osf-cords" }, swing);
    P.svg("line", { x1: 50, y1: 0, x2: 12, y2: 30, "vector-effect": "non-scaling-stroke" }, cords); P.svg("line", { x1: 50, y1: 0, x2: 88, y2: 30, "vector-effect": "non-scaling-stroke" }, cords);
    const flip = P.tagId(P.el("div", "mp-osf-flip", P.el("div", "mp-osf-persp", swing)), root, "flip");
    const face = (cls, word) => { const f = P.el("div", "mp-osf-face " + cls, flip); P.el("div", "mp-osf-shop", f, v.shop); P.el("div", "mp-osf-word", f, word).style.fontSize = Math.min(3.4, 18 / Math.max(1, word.length)) + "em"; };
    face("is-front", v.closed); face("is-back", v.open);
    const hb = P.el("div", "mp-osf-hours", wrap), parts = [];
    for (const t of [v.days, v.hours]) if (t) parts.push(P.el("span", "mp-osf-text", P.el("span", "mp-osf-mask", hb), t));
    const p = P.plan(v, Math.max(v.flip_at + 1.6, 0.1 + SWING.length * 0.55), { hold: 1.2 }), s = P.sched(p);
    swing.style.transformOrigin = "50% 0%";
    tl.fromTo(wrap.querySelector(".mp-osf-rail"), { scaleX: 0 }, { scaleX: 1, duration: s.d(0.5), ease: E.land }, s.t(0.05));
    tl.fromTo(swing, { opacity: 0 }, { opacity: 1, duration: s.d(0.25), ease: E.land }, s.t(0.1));
    SWING.forEach((a, i) => tl.fromTo(swing, { rotation: i ? SWING[i - 1] : 22 }, { rotation: a, duration: s.d(0.55), ease: "sine.inOut", immediateRender: !i }, s.t(0.1 + i * 0.55)));
    tl.fromTo(flip, { rotationY: 0 }, { rotationY: 180, duration: s.d(0.8), ease: E.move, immediateRender: false }, s.t(v.flip_at));
    tl.fromTo(flip, { yPercent: 0 }, { yPercent: -4, duration: s.d(0.4), ease: E.land, immediateRender: false }, s.t(v.flip_at));
    tl.to(flip, { yPercent: 0, duration: s.d(0.4), ease: E.launch, immediateRender: false }, s.t(v.flip_at + 0.4));
    tl.fromTo(parts, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.6), ease: E.land, stagger: s.d(0.12) }, s.t(v.flip_at + 0.75));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
