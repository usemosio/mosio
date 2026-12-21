(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  const TOKENS = ["bg", "main", "accent", "text"];
  // A full-frame overlay in a theme colour fades in over `from`, the layers swap behind it, then it fades out.
  // mode "out": ends fully covered; mode "in": starts covered. Out + in span a hard scene cut.
  P.define("dip-to-color", Object.assign({}, T, { from: null, to: null, mode: "between", color: "bg", id: "dip" }), (tl, target, v) => {
    if (TOKENS.indexOf(v.color) < 0) throw new Error("E_PRIM_VAR dip-to-color: color must be one of " + TOKENS.join(", "));
    const p = P.plan(v, 0.7, { noExit: true, hold: 0 });
    const A = v.from ? P.one(v.from, "dip-to-color from") : null, B = v.to ? P.one(v.to, "dip-to-color to") : null;
    const ov = document.createElement("div");
    ov.className = "mp-dip"; ov.style.background = "var(--" + v.color + ")"; ov.setAttribute("data-mosio-id", v.id);
    document.body.appendChild(ov);
    const h = P.q(p.dur / 2);
    if (v.mode === "in") {
      tl.fromTo(ov, { opacity: 1 }, { opacity: 0, duration: p.dur, ease: E.land }, p.at);
    } else if (v.mode === "out") {
      tl.fromTo(ov, { opacity: 0 }, { opacity: 1, duration: p.dur, ease: E.launch }, p.at);
    } else {
      if (!A || !B) throw new Error("E_PRIM_VAR dip-to-color: mode between needs 'from' and 'to'");
      const mid = P.q(p.at + h);
      tl.fromTo(ov, { opacity: 0 }, { opacity: 1, duration: h, ease: E.launch }, p.at);
      tl.fromTo(A, { autoAlpha: 1 }, { autoAlpha: 0, duration: 0.001, immediateRender: false }, mid);
      tl.fromTo(B, { autoAlpha: 0 }, { autoAlpha: 1, duration: 0.001, immediateRender: false }, mid);
      tl.fromTo(ov, { opacity: 1 }, { opacity: 0, duration: P.q(p.dur - h), ease: E.land, immediateRender: false }, mid);
    }
    return p.result;
  });
})(window.MosioPrims);
