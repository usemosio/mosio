(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // direction of travel -> [gradient angle, axis, hidden position, shown position]
  const DIR = { left: [90, "x", "100% 0%", "0% 0%"], right: [270, "x", "0% 0%", "100% 0%"], down: [180, "y", "0% 100%", "0% 0%"], up: [0, "y", "0% 0%", "0% 100%"] };
  // The text is seen through a soft-edged mask that travels across it. `from` is where the edge starts, `feather_pct` how soft it is.
  P.define("mask-reveal", Object.assign({}, C, { from: "left", feather_pct: 35 }), (tl, target, v) => {
    P.oneOf("mask-reveal", "from", v.from, Object.keys(DIR));
    const [angle, axis, hidden, shown] = DIR[v.from];
    const els = P.all(target);
    const p = P.plan(v, 0.9, { n: els.length, stagger: 0.12, hold: P.readTime(P.countWords(els)) });
    const f = Math.max(0.05, Math.min(1, v.feather_pct / 100));
    const size = (2 + f) * 100, solid = 100 / (2 + f), clear = 100 * (1 + f) / (2 + f);
    const img = "linear-gradient(" + angle + "deg, black 0%, black " + solid.toFixed(3) + "%, transparent " + clear.toFixed(3) + "%, transparent 100%)";
    const sz = axis === "x" ? size.toFixed(3) + "% 100%" : "100% " + size.toFixed(3) + "%";
    for (const el of els) {
      for (const k of ["maskImage", "webkitMaskImage"]) el.style[k] = img;
      for (const k of ["maskSize", "webkitMaskSize"]) el.style[k] = sz;
      for (const k of ["maskRepeat", "webkitMaskRepeat"]) el.style[k] = "no-repeat";
    }
    tl.fromTo(els, { maskPosition: hidden }, { maskPosition: shown, duration: p.dur, ease: E.move, stagger: p.stag }, p.at);
    if (p.exitOn) tl.fromTo(els, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return p.result;
  });
})(window.MosioPrims);
