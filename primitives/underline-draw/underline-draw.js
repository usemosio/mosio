(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const TONE = { accent: "var(--accent)", main: "var(--main)" };
  // A line draws itself under the words of each target (use an inline element). Wraps across lines with the text.
  P.define("underline-draw", Object.assign({}, C, { tone: "main", from: "left", thickness_em: 0.09, stagger: 0.2 }), (tl, target, v) => {
    P.oneOf("underline-draw", "tone", v.tone, Object.keys(TONE));
    P.oneOf("underline-draw", "from", v.from, ["left", "right"]);
    const els = P.all(target);
    const p = P.plan(v, 0.55, { n: els.length, stagger: v.stagger, hold: P.readTime(P.countWords(els)) });
    const here = v.from === "left" ? 0 : 100, away = 100 - here, th = v.thickness_em + "em";
    els.forEach((el) => { el.classList.add("mp-ul"); el.style.setProperty("--mp-tone", TONE[v.tone]); el.style.backgroundPosition = here + "% 100%"; });
    tl.fromTo(els, { backgroundSize: "0% " + th }, { backgroundSize: "100% " + th, duration: p.dur, ease: E.land, stagger: p.stag }, p.at);
    if (p.exitOn) {
      // the stripe leaves the way it came: it keeps travelling and shrinks to the far side
      P.setAt(tl, els, { backgroundPosition: away + "% 100%" }, p.exitAt);
      tl.fromTo(els, { backgroundSize: "100% " + th }, { backgroundSize: "0% " + th, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    }
    return p.result;
  });
})(window.MosioPrims);
