(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  const circ = (r, cx, cy) => "circle(" + r + "% at " + cx + "% " + cy + "%)";
  // mode "between": `from` shrinks to a point and uncovers `to` (stack: from above to).
  // mode "out": `from` shrinks away; mode "in": `to` opens from a point. Out + in make a transition across a hard scene cut.
  P.define("iris", Object.assign({}, T, { from: null, to: null, mode: "between", cx: 50, cy: 50 }), (tl, target, v) => {
    const p = P.plan(v, 0.7, { noExit: true, hold: 0 });
    const R = 150;
    const A = v.from ? P.one(v.from, "iris from") : null, B = v.to ? P.one(v.to, "iris to") : null;
    if (v.mode !== "in" && !A) throw new Error("E_PRIM_VAR iris: mode " + v.mode + " needs 'from'");
    if (v.mode !== "out" && !B) throw new Error("E_PRIM_VAR iris: mode " + v.mode + " needs 'to'");
    if (A) A.style.zIndex = 2;
    if (B) B.style.zIndex = v.mode === "in" ? 2 : 1;
    if (v.mode !== "in") tl.fromTo(A, { clipPath: circ(R, v.cx, v.cy) }, { clipPath: circ(0, v.cx, v.cy), duration: p.dur, ease: E.move }, p.at);
    else tl.fromTo(B, { clipPath: circ(0, v.cx, v.cy) }, { clipPath: circ(R, v.cx, v.cy), duration: p.dur, ease: E.move }, p.at);
    return p.result;
  });
})(window.MosioPrims);
