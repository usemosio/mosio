(function (P) {
  "use strict";
  const E = P.EASE;
  // A keyword in a sentence is replaced by the next one, in turn. Markup: <span data-mp="word"> children (two or more)
  // inside the target; they share one cell, so the slot is as wide as the widest word. The first word is visible at `at`.
  // `duration` is split evenly over the words; `hold_each` is the time a word stays when no duration is given.
  P.define("word-swap", { at: 0, duration: null, motion: null, hold_each: 1.2, direction: "up", distance_pct: 30 }, (tl, target, v) => {
    P.oneOf("word-swap", "direction", v.direction, ["up", "down"]);
    const slot = P.one(target, "word-swap");
    const words = Array.from(slot.querySelectorAll('[data-mp="word"]'));
    if (words.length < 2) throw new Error('E_PRIM_PART word-swap needs two or more [data-mp="word"] elements inside the target');
    slot.classList.add("mp-slot");
    const n = words.length, at = P.q(v.at || 0);
    const nat = v.motion != null ? v.motion : 0.45;
    const interval = v.duration != null ? v.duration / n : v.hold_each + nat;
    const m = Math.max(P.frames(1), P.q(Math.min(nat, interval * 0.5)));
    const sign = v.direction === "up" ? 1 : -1, d = v.distance_pct;
    for (let i = 1; i < n; i++) {
      const done = P.q(at + i * interval), start = P.q(done - m);
      const a = words[i - 1], b = words[i];
      tl.fromTo(b, { opacity: 0, yPercent: sign * d }, { opacity: 1, yPercent: 0, duration: done - start, ease: E.land }, start);
      tl.fromTo(a, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: -sign * d, duration: done - start, ease: E.launch, immediateRender: false }, start);
    }
    const end = P.q(at + n * interval);
    return { at, end, entrance_end: at, exit_at: null, hold_s: P.q(Math.max(0, end - at - (n - 1) * m)) };
  });
})(window.MosioPrims);
