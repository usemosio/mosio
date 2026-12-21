(function (P) {
  "use strict";
  const E = P.EASE;
  const PAN = { left: [1, 0], right: [-1, 0], up: [0, 1], down: [0, -1], none: [0, 0] };
  // Fixed speed (scale_per_s) up to max_scale; a longer slot holds at the end instead of crawling.
  P.define("ken-burns", { at: 0, duration: 4, scale_per_s: 0.03, max_scale: 1.2, pan: "right", pan_pct: 4 }, (tl, target, v) => {
    const pan = PAN[v.pan];
    if (!pan) throw new Error("E_PRIM_VAR ken-burns: pan must be left, right, up, down or none");
    const els = P.all(target);
    const at = P.q(v.at), slot = v.duration;
    const move = Math.min(slot, (v.max_scale - 1) / v.scale_per_s);
    const frac = move / ((v.max_scale - 1) / v.scale_per_s);   // share of the full zoom reached
    for (const el of els) if (el.parentElement) el.parentElement.style.overflow = "hidden";
    tl.fromTo(els, { scale: 1, xPercent: 0, yPercent: 0 },
      { scale: 1 + (v.max_scale - 1) * frac, xPercent: pan[0] * v.pan_pct * frac, yPercent: pan[1] * v.pan_pct * frac, duration: P.q(move), ease: E.drift }, at);
    const end = P.q(at + slot);
    return { at, end, entrance_end: P.q(at + move), exit_at: null, hold_s: P.q(Math.max(0, end - at - move)) };
  });
})(window.MosioPrims);
