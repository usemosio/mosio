(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS;
  const TONE = { accent: "var(--accent)", main: "var(--main)", text: "var(--text)" };
  const BLINK_FRAMES = 8;   // half a blink period: on 8 frames, off 8 frames
  // Letters appear one by one at a fixed rate, with a caret that follows the last letter. Every step lands on a whole
  // frame, so the result is the same on every render. After the last letter the caret blinks a finite number of times.
  P.define("typewriter", Object.assign({}, C, { cps: 22, lead: 0.3, caret: "blink", tone: "accent" }), (tl, target, v) => {
    P.oneOf("typewriter", "caret", v.caret, ["blink", "solid", "none"]);
    P.oneOf("typewriter", "tone", v.tone, Object.keys(TONE));
    const el = P.one(target, "typewriter");
    const chars = P.split(el, "chars");
    const n = chars.length;
    if (!n) throw new Error("E_PRIM_TARGET typewriter: the target has no text");
    P.openMasks([el]);
    el.style.setProperty("--mp-tone", TONE[v.tone]);
    const natural = v.lead + n / v.cps;
    const p = P.plan(v, natural, { hold: P.readTime(P.countWords([el])) });
    const lead = v.lead * p.k, span = Math.max(P.frames(n), p.dur - lead), f1 = P.frames(1);
    // one letter per frame at the fastest: letter i appears at times[i]
    const times = [];
    for (let i = 0; i < n; i++) times.push(Math.max(i ? times[i - 1] + f1 : 0, P.q(p.at + lead + (i * span) / n)));
    const typedEnd = times[n - 1];
    // carets[j] sits after j letters
    const carets = [];
    if (v.caret !== "none") {
      for (let j = 0; j <= n; j++) {
        const c = document.createElement("span"); c.className = "mp-caret"; c.setAttribute("aria-hidden", "true");
        if (j === 0) chars[0].before(c); else chars[j - 1].after(c);
        carets.push(c);
      }
    }
    window.gsap.set(chars, { opacity: 0 });
    window.gsap.set(carets, { opacity: 0 });
    chars.forEach((c, i) => P.setAt(tl, c, { opacity: 1 }, times[i]));
    if (carets.length) {
      if (times[0] > p.at) { P.setAt(tl, carets[0], { opacity: 1 }, p.at); P.setAt(tl, carets[0], { opacity: 0 }, times[0]); }
      for (let j = 1; j < n; j++) { P.setAt(tl, carets[j], { opacity: 1 }, times[j - 1]); P.setAt(tl, carets[j], { opacity: 0 }, times[j]); }
      P.setAt(tl, carets[n], { opacity: 1 }, typedEnd);
      if (v.caret === "blink") {
        // finite blink after the last letter, ending visible; stops before the exit starts
        const stop = p.exitOn ? p.exitAt : p.end;
        let k = 1;
        for (; typedEnd + (k + 1) * P.frames(BLINK_FRAMES) < stop && k < 12; k++) {}
        if (k % 2) k -= 1;
        for (let j = 1; j <= k; j++) P.setAt(tl, carets[n], { opacity: j % 2 ? 0 : 1 }, typedEnd + j * P.frames(BLINK_FRAMES));
      }
    }
    if (p.exitOn) tl.fromTo(el, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: P.EASE.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { entrance_end: typedEnd });
  });
})(window.MosioPrims);
