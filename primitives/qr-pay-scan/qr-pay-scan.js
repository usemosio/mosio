(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const N = 25;
  // A QR-like pattern (not a real code): finder squares in three corners, an alignment square, timing lines and seeded noise.
  function pattern(seed) {
    const r = P.rng(seed * 7919 + 13), grid = [];
    for (let y = 0; y < N; y++) { grid.push([]); for (let x = 0; x < N; x++) grid[y].push(r() < 0.5 ? 1 : 0); }
    const finder = (ox, oy) => {
      for (let y = -1; y <= 7; y++) for (let x = -1; x <= 7; x++) {
        const gx = ox + x, gy = oy + y;
        if (gx < 0 || gy < 0 || gx >= N || gy >= N) continue;
        const edge = x === -1 || y === -1 || x === 7 || y === 7, ring = x === 0 || y === 0 || x === 6 || y === 6, core = x >= 2 && x <= 4 && y >= 2 && y <= 4;
        grid[gy][gx] = edge ? 0 : ring || core ? 1 : 0;
      }
    };
    finder(0, 0); finder(N - 7, 0); finder(0, N - 7);
    for (let a = -2; a <= 2; a++) for (let b = -2; b <= 2; b++) grid[N - 7 + b][N - 7 + a] = Math.max(Math.abs(a), Math.abs(b)) !== 1 ? 1 : 0;
    for (let t = 8; t < N - 8; t++) { grid[6][t] = t % 2 === 0 ? 1 : 0; grid[t][6] = t % 2 === 0 ? 1 : 0; }
    let d = "";
    for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) if (grid[y][x]) d += "M" + x + " " + y + "h1v1h-1z";
    return d;
  }
  // root = an empty box (.mp-com). The primitive builds a card with a drawn QR pattern and a text block beside it (column in a
  // tall box). A scan line sweeps down and back, the pattern dims, a check badge draws, and the amount (whole rupiah, Rp45.000)
  // counts up in place of the hint, with the success line below it.
  P.define("qr-pay-scan", Object.assign({}, C, { shop: "Kopi Senja", hint: "Pembayaran QR", amount: 45000, success: "Pembayaran berhasil", seed: 7 }), (tl, target, v) => {
    const id = "qr-pay-scan";
    P.str(id, "shop", v.shop, 40); P.str(id, "hint", v.hint, 40); P.str(id, "success", v.success, 40);
    P.int(id, "amount", v.amount, 1, 1e12); P.int(id, "seed", v.seed, 1, 999);
    const root = P.one(target, id), col = root.offsetHeight > root.offsetWidth;
    const wrap = P.tagId(P.el("div", "mp-qp" + (col ? " is-col" : ""), root), root, "pay");
    const card = P.tagId(P.el("div", "mp-qp-card", wrap), root, "card"), qr = P.el("div", "mp-qp-qr", card);
    const sv = P.svg("svg", { viewBox: "0 0 " + N + " " + N, "shape-rendering": "crispEdges" }, qr), g = P.svg("g", {}, sv);
    P.svg("path", { d: pattern(v.seed), class: "mp-qp-cells" }, g);
    const scan = P.el("div", "mp-qp-scan", qr), ok = P.tagId(P.el("div", "mp-qp-ok", card), root, "check");
    const osv = P.svg("svg", { viewBox: "0 0 100 100" }, ok), chk = P.svg("path", { d: "M29 52 L44 67 L72 35", pathLength: "1", class: "mp-qp-tick" }, osv);
    chk.style.strokeDasharray = "1"; chk.style.strokeDashoffset = "1";
    const info = P.el("div", "mp-qp-info", wrap), shop = P.el("div", "mp-qp-shop", info, v.shop);
    const swap = P.el("div", "mp-qp-swap", info), hint = P.el("div", "mp-qp-hint", swap, v.hint);
    const res = P.el("div", "mp-qp-res", swap), amt = P.tagId(P.el("div", "mp-qp-amt", res, P.rp(v.amount)), root, "amount"), done = P.el("div", "mp-qp-done", res, v.success);
    const p = P.plan(v, 4.3, { hold: 1.2 }), s = P.sched(p), sa = 1.0, ts = sa + 1.75;
    tl.fromTo(card, { yPercent: 8, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.6), ease: E.land }, s.t(0.1));
    tl.fromTo([shop, hint], { yPercent: 40, opacity: 0 }, { yPercent: 0, opacity: 1, duration: s.d(0.5), ease: E.land, stagger: s.d(0.1) }, s.t(0.3));
    gsap.set(scan, { opacity: 0 }); gsap.set(res, { opacity: 0 });
    tl.fromTo(scan, { top: "0%", opacity: 0 }, { opacity: 1, duration: s.d(0.15), ease: E.land, immediateRender: false }, s.t(sa - 0.1));
    tl.fromTo(scan, { top: "0%" }, { top: "100%", duration: s.d(0.9), ease: E.move, immediateRender: false }, s.t(sa));
    tl.to(scan, { top: "0%", duration: s.d(0.7), ease: E.move }, s.t(sa + 0.9));
    tl.to(scan, { opacity: 0, duration: s.d(0.15), ease: E.launch }, s.t(sa + 1.6));
    tl.to(g, { opacity: 0.12, duration: s.d(0.35), ease: E.land }, s.t(ts));
    tl.fromTo(ok, { scale: 0.3, opacity: 0 }, { scale: 1, opacity: 1, duration: s.d(0.45), ease: E.overshoot, immediateRender: false }, s.t(ts + 0.05));
    tl.fromTo(chk, { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: s.d(0.35), ease: E.land, immediateRender: false }, s.t(ts + 0.3));
    tl.to(hint, { opacity: 0, yPercent: -30, duration: s.d(0.25), ease: E.launch }, s.t(ts));
    tl.fromTo(res, { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: s.d(0.5), ease: E.land, immediateRender: false }, s.t(ts + 0.25));
    tl.fromTo(done, { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land, immediateRender: false }, s.t(ts + 0.7));
    const st = { x: 0 };
    amt.textContent = P.rp(0);
    tl.fromTo(st, { x: 0 }, { x: v.amount, duration: s.d(0.8), ease: E.land, immediateRender: false, onUpdate: () => { amt.textContent = P.rp(st.x); } }, s.t(ts + 0.3));
    ok.style.opacity = "0";
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
