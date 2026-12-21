(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). An abstract street grid (seeded, slightly rotated, one diagonal avenue and a park block) draws
  // line by line on a map panel, a pin drops at `drop_at` with a squash and two small bounces, a ripple spreads, and a card with
  // the shop name, street and opening hours rises. The map is drawn shapes only: it is not a real place or a real map.
  P.define("store-location-pin", Object.assign({}, C, { shop: "Kopi Senja", street: "Jl. Melati No. 12, Bandung", hours: "Buka 08.00–21.00", seed: 5, drop_at: 1.5 }), (tl, target, v) => {
    const id = "store-location-pin";
    P.str(id, "shop", v.shop, 28); P.str(id, "street", v.street, 48); P.str(id, "hours", v.hours, 32);
    P.int(id, "seed", v.seed, 1, 999); P.num(id, "drop_at", v.drop_at, 0.8, 3);
    const rnd = P.rng(v.seed * 4099 + 3), root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-slp", root), root, "map");
    const map = P.svg("svg", { viewBox: "0 0 160 90", preserveAspectRatio: "xMidYMid slice", class: "mp-slp-map" }, wrap);
    const g = P.svg("g", { transform: "rotate(-14 80 45)" }, map), lines = [];
    P.svg("rect", { x: 20, y: 46, width: 28, height: 20, rx: 3, class: "mp-slp-park" }, g);
    const road = (x1, y1, x2, y2, w) => { const l = P.svg("line", { x1, y1, x2, y2, "stroke-width": w, pathLength: "1", class: "mp-slp-road" }, g); l.style.strokeDasharray = "1"; l.style.strokeDashoffset = "1"; lines.push(l); };
    for (let y = -40 + rnd() * 10, i = 0; y < 130; i++) { road(-60, y, 220, y + (rnd() - 0.5) * 3, i % 4 === 1 ? 2.4 : 1); y += 14 + rnd() * 10; }
    for (let x = -40 + rnd() * 10, j = 0; x < 200; j++) { road(x, -60, x + (rnd() - 0.5) * 3, 150, j % 4 === 2 ? 2.4 : 1); x += 14 + rnd() * 10; }
    road(-60, 95, 220, 10, 2);
    const shadow = P.el("div", "mp-slp-shadow", wrap), ripple = P.el("div", "mp-slp-ripple", wrap), pin = P.tagId(P.el("div", "mp-slp-pin", wrap), root, "pin");
    const psv = P.svg("svg", { viewBox: "0 0 132 176" }, pin);
    P.svg("path", { d: "M66 172 C66 172 8 106 8 64 C8 30 33 6 66 6 C99 6 124 30 124 64 C124 106 66 172 66 172 Z", class: "mp-slp-pinbody" }, psv); P.svg("circle", { cx: 66, cy: 64, r: 22, class: "mp-slp-pinhole" }, psv);
    const card = P.tagId(P.el("div", "mp-slp-card", wrap), root, "card"), shop = P.el("div", "mp-slp-shop", card, v.shop), street = P.el("div", "mp-slp-street", card, v.street);
    const hrs = v.hours ? P.el("div", "mp-slp-hrs", card, v.hours) : null;
    const hit = v.drop_at + 0.42, p = P.plan(v, hit + 0.7 + 0.55 + 0.45, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(g, { scale: 1.1, transformOrigin: "50% 50%" }, { scale: 1, duration: s.d(3), ease: E.land }, s.t(0));
    tl.fromTo(lines, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.9), ease: E.land, stagger: s.d(0.55 / lines.length) }, s.t(0.1));
    tl.fromTo(pin, { yPercent: -260, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.42), ease: E.launch }, s.t(v.drop_at));
    tl.fromTo(shadow, { scale: 0.2, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.42), ease: E.launch }, s.t(v.drop_at));
    tl.fromTo(pin, { scaleY: 1, scaleX: 1 }, { scaleY: 0.86, scaleX: 1.1, duration: s.d(0.07), ease: E.land, immediateRender: false }, s.t(hit));
    tl.to(pin, { scaleY: 1, scaleX: 1, yPercent: -22, duration: s.d(0.2), ease: E.land, immediateRender: false }, s.t(hit + 0.07));
    tl.to(pin, { yPercent: 0, duration: s.d(0.2), ease: E.launch, immediateRender: false }, s.t(hit + 0.27));
    tl.to(pin, { yPercent: -7, duration: s.d(0.1), ease: E.land, immediateRender: false }, s.t(hit + 0.47));
    tl.to(pin, { yPercent: 0, duration: s.d(0.1), ease: E.launch, immediateRender: false }, s.t(hit + 0.57));
    tl.fromTo(ripple, { scale: 0.2, opacity: 0.55 }, { scale: 1.8, opacity: 0, duration: s.d(0.8), ease: E.land, immediateRender: false }, s.t(hit));
    tl.fromTo(card, { yPercent: 160, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.75), ease: E.land }, s.t(hit + 0.55));
    tl.fromTo([shop, street, hrs].filter(Boolean), { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.45), ease: E.land, stagger: s.d(0.1) }, s.t(hit + 0.7));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
