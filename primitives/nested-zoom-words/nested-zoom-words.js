(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). 2 to 6 nested frames, one word each; the camera zooms through them: each step shrinks the next frame to
  // full size (every frame is `ratio` times the size of the one before it). The last word is the accent one and carries `lockup`.
  // Position of every frame is a closed form of one progress number, so any frame renders on its own.
  P.define("nested-zoom-words", Object.assign({}, C, { words: ["Dari", "biji", "ke", "gelasmu"], lockup: "Kopi Senja · Jl. Melati 12", ratio: 0.36 }), (tl, target, v) => {
    const id = "nested-zoom-words";
    const words = P.strings(id, "words", v.words, 2, 6, 14); P.str(id, "lockup", v.lockup, 40); P.num(id, "ratio", v.ratio, 0.25, 0.6);
    const N = words.length, r = v.ratio, root = P.one(target, id), world = P.tagId(P.el("div", "mp-nzw", root), root, "zoom"), frames = [];
    const cy = [0]; for (let k = 0; k < N - 1; k++) cy.push(cy[k] + Math.pow(r, k) * 0.14);
    words.forEach((w, i) => {
      const f = P.el("div", "mp-nzw-frame" + (i % 2 ? " is-tint" : ""), world), last = i === N - 1, wd = P.el("div", "mp-nzw-word" + (last ? " is-last" : ""), f, w);
      const fs = Math.min(last ? 5.2 : 3.4, (52 * 0.84) / Math.max(2, w.length * 0.56)); wd.style.fontSize = fs + "em";
      wd.style.top = (last ? 13 - fs * 0.62 : 26 * 0.17 - fs * 0.5) + "em";
      if (last && v.lockup) { const lk = P.el("div", "mp-nzw-lock", f, v.lockup); lk.style.top = 13 + fs * 0.62 + 0.8 + "em"; }
      frames.push(f);
    });
    const st = { p: 0 };
    const draw = () => {
      const i0 = Math.min(N - 2, Math.floor(st.p)), fr = st.p - i0, c = cy[i0] + (cy[i0 + 1] - cy[i0]) * fr, S = Math.pow(r, -st.p);
      frames.forEach((f, i) => {
        const sc = Math.pow(r, i - st.p);
        if (sc > 3.6) { f.style.display = "none"; return; }
        f.style.display = ""; f.style.transform = "translate(0%," + ((cy[i] - c) * S * 100).toFixed(3) + "%) scale(" + sc.toFixed(5) + ")";
      });
    };
    draw();
    const t0 = 0.9, stepT = 1.1, zt = 0.8, p = P.plan(v, t0 + (N - 1) * stepT + 0.4, { hold: 1.2 }), s = P.sched(p);
    tl.fromTo(world, { opacity: 0, scale: 0.9 }, { opacity: 1, scale: 1, duration: s.d(0.7), ease: E.land }, s.t(0.05));
    for (let k = 0; k < N - 1; k++) tl.fromTo(st, { p: k }, { p: k + 1, duration: s.d(zt), ease: E.move, immediateRender: false, onUpdate: draw }, s.t(t0 + k * stepT + (stepT - zt)));
    P.exitFade(tl, p, world);
    return p.result;
  });
})(window.MosioPrims);
