(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // A marker stripe grows behind the words of each target (use an inline element: <span>, <mark>), one after another.
  P.define("highlight-sweep", Object.assign({}, C, { tone: "accent", from: "left", height_pct: 58, stagger: 0.25 }), (tl, target, v) => {
    P.oneOf("highlight-sweep", "tone", v.tone, Object.keys(TONE));
    P.oneOf("highlight-sweep", "from", v.from, ["left", "right"]);
    const els = P.all(target);
    const p = P.plan(v, 0.6, { n: els.length, stagger: v.stagger, hold: P.readTime(P.countWords(els)) });
    const here = v.from === "left" ? 0 : 100, away = 100 - here, h = v.height_pct + "%";
    els.forEach((el) => { el.classList.add("mp-hl"); el.style.setProperty("--mp-tone", TONE[v.tone]); el.style.backgroundPosition = here + "% 88%"; });
    tl.fromTo(els, { backgroundSize: "0% " + h }, { backgroundSize: "100% " + h, duration: p.dur, ease: E.move, stagger: p.stag }, p.at);
    if (p.exitOn) {
      // the stripe leaves the way it came: it keeps travelling and shrinks to the far side
      P.setAt(tl, els, { backgroundPosition: away + "% 88%" }, p.exitAt);
      tl.fromTo(els, { backgroundSize: "100% " + h }, { backgroundSize: "0% " + h, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    }
    return p.result;
  });
})(window.MosioPrims);
