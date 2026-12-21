(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  const E = P.EASE;
  // clip shapes at the two ends of the wipe: empty and full
  function shapes(v) {
    if (v.shape === "circle") {
      const c = (r) => "circle(" + r + "% at " + v.cx + "% " + v.cy + "%)";
      return [c(0), c(150)];
    }
    const s = v.slant, p = (a, b, c, d, e, f, g, h) => "polygon(" + a + "% " + b + "%, " + c + "% " + d + "%, " + e + "% " + f + "%, " + g + "% " + h + "%)";
    // the edge leans by `slant` percent of the width and travels across; right = left to right
    return v.dir === "right"
      ? [p(0, 0, 0, 0, -s, 100, 0, 100), p(0, 0, 100 + s, 0, 100, 100, 0, 100)]
      : [p(100, 0, 100, 0, 100 + s, 100, 100, 100), p(100, 0, -s, 0, 0, 100, 100, 100)];
  }
  // The incoming layer is revealed through a growing circle or a travelling diagonal edge (mode between: it sits on top of the outgoing one).
  // out: the outgoing layer is cut away by the same shape run backwards; in: the incoming layer is revealed.
  P.define("shape-wipe", Object.assign({}, T, { from: null, to: null, mode: "between", shape: "circle", cx: 50, cy: 50, slant: 25, dir: "right" }), (tl, target, v) => {
    P.oneOf("shape-wipe", "shape", v.shape, ["circle", "diagonal"]);
    P.oneOf("shape-wipe", "dir", v.dir, ["left", "right"]);
    const [A, B] = P.layers(v, "shape-wipe");
    const p = P.plan(v, 0.75, { noExit: true, hold: 0 });
    const [empty, full] = shapes(v);
    if (A) A.style.zIndex = 1;
    if (B) B.style.zIndex = 2;
    if (v.mode === "out") tl.fromTo(A, { clipPath: full }, { clipPath: empty, duration: p.dur, ease: E.move }, p.at);
    else tl.fromTo(B, { clipPath: empty }, { clipPath: full, duration: p.dur, ease: E.move }, p.at);
    return p.result;
  });
})(window.MosioPrims);
