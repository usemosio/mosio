(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // `from` blurs out, `to` focuses in, overlapping slightly in the middle.
  P.define("blur-swap", Object.assign({}, T, { from: null, to: null, mode: "between", blur_px: 24 }), (tl, target, v) => {
    const p = P.plan(v, 0.8, { noExit: true, hold: 0 });
    const A = v.from ? P.one(v.from, "blur-swap from") : null, B = v.to ? P.one(v.to, "blur-swap to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR blur-swap: mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR blur-swap: mode " + v.mode + " needs 'to'");
    const b = (x) => "blur(" + x + "px)";
    const half = P.q(p.dur * 0.55);
    if (A && v.mode !== "in") { A.style.zIndex = 2; tl.fromTo(A, { opacity: 1, filter: b(0) }, { opacity: 0, filter: b(v.blur_px), duration: half, ease: E.launch }, p.at); }
    if (B && v.mode !== "out") { B.style.zIndex = 1; tl.fromTo(B, { opacity: 0, filter: b(v.blur_px) }, { opacity: 1, filter: b(0), duration: half, ease: E.land }, v.mode === "in" ? p.at : P.q(p.at + p.dur - half)); }
    return p.result;
  });
})(window.MosioPrims);
