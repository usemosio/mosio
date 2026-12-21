(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const POOL = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
  // root = an empty box (.mp-com). The primitive builds a ticket from a main part (shop, headline, note) and a stub that
  // holds the code. The ticket slides in, the stub tears off (a small pull back, then it drops and tilts) and the code
  // scrambles through seeded characters and settles on `code`. The scramble is a function of the tween progress and `seed`:
  // the same frame is always the same text. layout: auto picks a row for a wide box and a column for a tall one.
  P.define("voucher-ticket", Object.assign({}, C, {
    shop: "Kopi Senja", headline: "DISKON 20%", note: "Min. belanja Rp50.000", code_label: "Kode voucher", code: "SENJA20", seed: 7, layout: "auto",
  }), (tl, target, v) => {
    const id = "voucher-ticket";
    P.str(id, "shop", v.shop, 40); P.str(id, "headline", v.headline, 24); P.str(id, "note", v.note, 60); P.str(id, "code_label", v.code_label, 24);
    if (typeof v.code !== "string" || !/^[A-Z0-9]{3,12}$/.test(v.code)) throw new Error("E_PRIM_VAR voucher-ticket: code must be 3 to 12 capital letters or digits");
    P.int(id, "seed", v.seed, 0, 99999); P.oneOf(id, "layout", v.layout, ["auto", "row", "column"]);
    const root = P.one(target, id);
    const col = v.layout === "column" || (v.layout === "auto" && root.offsetHeight > root.offsetWidth);
    const tk = P.tagId(P.el("div", "mp-vt" + (col ? " is-col" : ""), root), root, "ticket");
    const main = P.tagId(P.el("div", "mp-vt-main", tk), root, "main"), stub = P.tagId(P.el("div", "mp-vt-stub", tk), root, "stub");
    const shop = P.el("div", "mp-vt-shop", main, v.shop), head = P.el("div", "mp-vt-head", main, v.headline), note = P.el("div", "mp-vt-note", main, v.note);
    const lab = P.el("div", "mp-vt-label", stub, v.code_label), code = P.tagId(P.el("div", "mp-vt-code", stub, v.code), root, "code");
    const scramble = (pr) => {
      const step = Math.floor(pr * 26);
      let out = "";
      for (let i = 0; i < v.code.length; i++) out += pr >= 1 || pr > 0.18 + (0.82 * (i + 1)) / v.code.length ? v.code[i] : POOL[Math.floor(P.rng(v.seed * 7919 + i * 977 + step * 131)() * POOL.length)];
      return out;
    };
    code.textContent = scramble(0);
    const p = P.plan(v, 3.6, { hold: 1.0 }), s = P.sched(p);
    tl.fromTo(tk, col ? { yPercent: 60, opacity: 0, rotation: 3 } : { xPercent: 60, opacity: 0, rotation: 3 }, { xPercent: 0, yPercent: 0, opacity: 1, rotation: 0, duration: s.d(0.85), ease: E.land }, s.t(0.1));
    tl.fromTo(head, { scale: 1.3, opacity: 0, yPercent: 10 }, { scale: 1, opacity: 1, yPercent: 0, duration: s.d(0.55), ease: E.overshoot }, s.t(0.75));
    tl.fromTo([shop, note], { opacity: 0, yPercent: 40 }, { opacity: 1, yPercent: 0, duration: s.d(0.45), ease: E.land, stagger: s.d(0.12) }, s.t(0.85));
    const tt = 1.9, nx = col ? 0 : -6, ny = col ? -6 : 0, dx = col ? 0 : 14, dy = col ? 16 : 18;
    stub.style.transformOrigin = "0% 0%";
    tl.fromTo(stub, { x: 0, y: 0, rotation: 0 }, { x: nx, y: ny, duration: s.d(0.14), ease: E.land, immediateRender: false }, s.t(tt - 0.14));
    tl.to(stub, { x: dx, y: dy, rotation: col ? -3 : 6, duration: s.d(0.5), ease: E.overshoot }, s.t(tt));
    gsap.set([lab, code], { opacity: 0 });
    P.setAt(tl, [lab, code], { opacity: 1 }, s.t(tt + 0.15));
    const st = { p: 0 };
    tl.fromTo(st, { p: 0 }, { p: 1, duration: s.d(0.85), ease: E.move, immediateRender: false, onUpdate: () => { code.textContent = scramble(st.p); } }, s.t(tt + 0.15));
    tl.fromTo(code, { scale: 1 }, { scale: 1.06, duration: s.d(0.12), ease: E.land, immediateRender: false }, s.t(tt + 1.0));
    tl.to(code, { scale: 1, duration: s.d(0.25), ease: E.land }, s.t(tt + 1.12));
    P.exitFade(tl, p, tk);
    return p.result;
  });
})(window.MosioPrims);
