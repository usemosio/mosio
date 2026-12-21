(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root holds .mp-bar elements with style="--v:NN" (0-100, share of the tallest bar), each with
  // [data-mp=fill], optional [data-mp=value] and [data-mp=label]. Bars grow from the baseline in sequence, then
  // their values and labels fade in. The value text is written in the HTML (the final number).
  P.define("bar-chart-reveal", Object.assign({}, C, { stagger: 0.1 }), (tl, target, v) => {
    const root = P.one(target, "bar-chart-reveal");
    const bars = Array.from(root.querySelectorAll(".mp-bar"));
    if (!bars.length) throw new Error("E_PRIM_PART bar-chart-reveal: no .mp-bar elements inside the root");
    const fills = bars.map((b) => P.part(b, "fill", true)), vals = bars.map((b) => P.part(b, "value")).filter(Boolean), labs = bars.map((b) => P.part(b, "label")).filter(Boolean);
    const p = P.plan(v, 0.8, { n: bars.length, stagger: v.stagger, hold: 1.5 });
    tl.fromTo(labs, { opacity: 0 }, { opacity: 1, duration: Math.max(P.frames(1), P.q(0.4 * p.k)), ease: E.land, stagger: p.stag }, p.at);
    tl.fromTo(fills, { scaleY: 0.05 }, { scaleY: 1, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    tl.fromTo(vals, { opacity: 0, yPercent: 30 }, { opacity: 1, yPercent: 0, duration: Math.max(P.frames(1), P.q(0.4 * p.k)), ease: E.land, stagger: p.stag }, P.q(p.at + p.dur * 0.6));
    if (p.exitOn) tl.fromTo(root, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
