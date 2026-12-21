(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // `from` zooms toward the viewer and fades (launch), `to` arrives from slightly small (land). `fade: false` keeps the
  // layer opaque in modes out and in (between always fades): across a hard cut (out, then in) the frame goes zoomed -> arriving with no dip to the background.
  P.define("zoom-through", Object.assign({}, T, { from: null, to: null, mode: "between", zoom: 2.2, fade: true }), (tl, target, v) => {
    const p = P.plan(v, 0.8, { noExit: true, hold: 0 });
    const A = v.from ? P.one(v.from, "zoom-through from") : null, B = v.to ? P.one(v.to, "zoom-through to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR zoom-through: mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR zoom-through: mode " + v.mode + " needs 'to'");
    const half = P.q(p.dur * 0.6), late = P.q(p.dur * 0.4), keep = v.fade === false && v.mode !== "between" ? 1 : 0;
    if (A && v.mode !== "in") { A.style.zIndex = 2; tl.fromTo(A, { scale: 1, opacity: 1 }, { scale: v.zoom, opacity: keep, duration: half, ease: E.launch }, p.at); }
    if (B && v.mode !== "out") { B.style.zIndex = 1; tl.fromTo(B, { scale: 0.6, opacity: keep }, { scale: 1, opacity: 1, duration: P.q(p.dur - late), ease: E.land }, v.mode === "in" ? p.at : P.q(p.at + late)); }
    return p.result;
  });
})(window.MosioPrims);
