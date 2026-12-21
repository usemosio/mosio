(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Generic line glyphs (bank, QR, wallet, parcel, card, ...): drawn shapes, no brand marks. A method uses glyph (index mod 5).
  const GL = [
    ["M3 10 L12 4 L21 10 Z", "M6 10v8", "M10 10v8", "M14 10v8", "M18 10v8", "M3 20h18"],
    ["M3 3h7v7H3z", "M14 3h7v7h-7z", "M3 14h7v7H3z", "M14 14h3v3h-3z", "M20 14v1", "M14 20h1", "M19 19h2v2"],
    ["M3 9V6.5A2.5 2.5 0 0 1 5.5 4H17", "M3 8h18v12H3z", "M16.5 14h4.5"],
    ["M4 7.5 L12 3.5 L20 7.5 V16.5 L12 20.5 L4 16.5 Z", "M4 7.5 L12 11.5 L20 7.5", "M12 11.5V20.5"],
    ["M2.5 5h19v14h-19z", "M2.5 10h19", "M6 15h4"],
  ];
  // root = an empty box (.mp-com). A heading rises through a mask, then 2 to 6 generic payment chips (text + a line glyph that
  // draws itself) pop in a row, `stagger` seconds apart.
  P.define("payment-methods-row", Object.assign({}, C, { heading: "Bayar pakai apa saja", methods: ["Transfer bank", "Kode QR", "E-wallet", "COD", "Kartu"], stagger: 0.14 }), (tl, target, v) => {
    const id = "payment-methods-row";
    P.str(id, "heading", v.heading, 40); P.strings(id, "methods", v.methods, 2, 6, 16); P.num(id, "stagger", v.stagger, 0.06, 0.4);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-pmr", root), root, "row");
    const hm = v.heading ? P.el("span", "", P.el("span", "mp-pmr-mask", P.el("div", "mp-pmr-head", wrap)), v.heading) : null, row = P.el("div", "mp-pmr-row", wrap), n = v.methods.length;
    const chips = v.methods.map((name, i) => {
      const c = P.tagId(P.el("div", "mp-pmr-chip", row), root, "chip-" + (i + 1)), sv = P.svg("svg", { viewBox: "0 0 24 24" }, c);
      const ps = GL[i % GL.length].map((d) => { const e = P.svg("path", { d, pathLength: "1" }, sv); e.style.strokeDasharray = "1"; e.style.strokeDashoffset = "1"; return e; });
      P.el("span", "", c, name);
      return { c, ps };
    });
    const p = P.plan(v, 0.8 + (n - 1) * v.stagger + 0.8, { hold: 1.2 }), s = P.sched(p);
    if (hm) tl.fromTo(hm, { yPercent: 115 }, { yPercent: 0, duration: s.d(0.7), ease: E.land }, s.t(0.15));
    chips.forEach((o, i) => {
      const t = 0.8 + i * v.stagger;
      tl.fromTo(o.c, { scale: 0.55, opacity: 0, yPercent: 30 }, { scale: 1, opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.overshoot }, s.t(t));
      tl.fromTo(o.ps, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.5), ease: E.land, stagger: s.d(0.06) }, s.t(t + 0.2));
    });
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
