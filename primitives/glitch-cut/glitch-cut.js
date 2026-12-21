(function (P) {
  "use strict";
  const T = { at: 0, duration: null, motion: null };
  // The burst is a fixed table, not noise: one row per step = [dominant layer (0 outgoing, 1 incoming), band top %, band bottom %,
  // shift of the dominant layer %, shift of the band %, hue turn of the band, degrees]. In each step a horizontal band of the
  // other layer shows through the dominant one. The cut happens in the middle of the table; the last step settles on the incoming layer.
  const ROWS = [
    [0, 52, 56, 0.3, -0.9, 0],
    [0, 38, 46, 0.5, -1.6, 18],
    [0, 20, 27, -0.7, 1.9, -20],
    [0, 62, 76, 0.9, -2.4, 22],
    [1, 44, 53, -1.1, 2.0, -16],
    [1, 12, 19, 0.8, -1.5, 14],
    [1, 70, 78, -0.5, 1.1, -10],
    [1, 30, 33, 0.3, -0.6, 0],
  ];
  const without = (a, b) => "polygon(0% 0%, 100% 0%, 100% " + a + "%, 0% " + a + "%, 0% " + b + "%, 100% " + b + "%, 100% 100%, 0% 100%)";
  const only = (a, b) => "inset(" + a + "% 0% " + (100 - b) + "% 0%)";
  // A short, subtle glitch across a cut: bands of the two layers trade places for a few frames, with small sideways shifts and a faint hue turn.
  // No randomness: the same call always draws the same frames. `intensity` scales the shifts and the hue turn.
  P.define("glitch-cut", Object.assign({}, T, { from: null, to: null, mode: "between", intensity: 1 }), (tl, target, v) => {
    const [A, B] = P.layers(v, "glitch-cut");
    const p = P.plan(v, P.frames(ROWS.length), { noExit: true, hold: 0 });
    const step = Math.max(P.frames(1), P.q(p.dur / ROWS.length)), I = v.intensity;
    const at = p.at, end = P.q(at + step * ROWS.length);
    if (B) window.gsap.set(B, { opacity: 0 });
    ROWS.forEach(([dom, y0, y1, dx, bx, hue], i) => {
      const t = P.q(at + i * step);
      const d = dom ? B : A, band = dom ? A : B;
      if (d) P.setAt(tl, d, { opacity: 1, clipPath: without(y0, y1), xPercent: dx * I, filter: "none" }, t);
      if (band) P.setAt(tl, band, { opacity: 1, clipPath: only(y0, y1), xPercent: bx * I, filter: "hue-rotate(" + hue * I + "deg)" }, t);
    });
    if (B) P.setAt(tl, B, { opacity: 1, clipPath: "none", xPercent: 0, filter: "none" }, end);
    if (A) P.setAt(tl, A, { opacity: 0, clipPath: "none", xPercent: 0, filter: "none" }, end);
    return Object.assign({}, p.result, { end, entrance_end: end });
  });
})(window.MosioPrims);
