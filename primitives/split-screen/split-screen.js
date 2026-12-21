(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // style doors: the outgoing layer is cut in two and the halves retract to the frame edges (a = share of the width each half keeps, 50 -> 0).
  // The two halves are one polygon joined by a zero-area strip along one edge.
  function doors(a, vertical) {
    const pts = [[0, 0], [a, 0], [a, 100], [100 - a, 100], [100 - a, 0], [100, 0], [100, 100], [0, 100]];
    return "polygon(" + pts.map(([x, y]) => (vertical ? x + "% " + y : y + "% " + x) + "%").join(", ") + ")";
  }
  // style slit: the incoming layer opens from a line through the middle and widens to the edges.
  const slit = (a, vertical) => (vertical ? "inset(0% " + a + "% 0% " + a + "%)" : "inset(" + a + "% 0% " + a + "% 0%)");
  // Transition that splits the frame along the middle. mode out always uses doors on the outgoing layer, mode in always uses slit on the incoming one.
  P.define("split-screen", Object.assign({}, T, { from: null, to: null, mode: "between", axis: "vertical", style: "doors" }), (tl, target, v) => {
    P.oneOf("split-screen", "axis", v.axis, ["vertical", "horizontal"]);
    P.oneOf("split-screen", "style", v.style, ["doors", "slit"]);
    const [A, B] = P.layers(v, "split-screen");
    const p = P.plan(v, 0.8, { noExit: true, hold: 0 });
    const vert = v.axis === "vertical";
    const useDoors = v.mode === "out" || (v.mode === "between" && v.style === "doors");
    if (useDoors) {
      A.style.zIndex = 2; if (B) B.style.zIndex = 1;
      tl.fromTo(A, { clipPath: doors(50, vert) }, { clipPath: doors(0, vert), duration: p.dur, ease: E.move }, p.at);
    } else {
      B.style.zIndex = 2; if (A) A.style.zIndex = 1;
      tl.fromTo(B, { clipPath: slit(50, vert) }, { clipPath: slit(0, vert), duration: p.dur, ease: E.move }, p.at);
    }
    return p.result;
  });
})(window.MosioPrims);
