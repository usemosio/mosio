(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = a full-frame layer holding [data-mp=cursor] and optional [data-mp=ripple].
  // The click point is the centre of the `press` element (or press_at, a [fx, fy] fraction of its box), measured once the fonts have
  // loaded (P.afterFonts), at the moment of the click: transforms, percentages and grid on the button are all included. Without `press`, `to` ([x, y],
  // percent of the layer) is the click point. The cursor's tip (`hotspot`, a fraction of the cursor box) lands on that point, and the
  // ripple is centred on it.
  P.define("cursor-click", Object.assign({}, C, { from: [15, 85], to: null, press: null, press_at: [0.5, 0.5], hotspot: [0.125, 0.083], travel_s: 0.9 }), (tl, target, v) => {
    const root = P.one(target, "cursor-click");
    const cur = P.part(root, "cursor", true), rip = P.part(root, "ripple");
    const p = P.plan(v, v.travel_s + 0.45, { hold: 0.8 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    const tm = P.q(p.at + 0.15 * k), tc = P.q(tm + f(v.travel_s));
    if (!v.press && !v.to) throw new Error("E_PRIM_VAR cursor-click: give 'press' (a selector) or 'to' ([x, y] percent)");
    const press = v.press ? P.one(v.press, "cursor-click press") : null;
    const res = Object.assign({}, p.result, { point_px: null });   // point_px is filled in once the click point is measured
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight;
      let pt;
      if (press) {
        const b = P.boxAt(tl, press, root, tc);
        pt = [b.x + b.w * v.press_at[0], b.y + b.h * v.press_at[1]];
      } else pt = [(v.to[0] / 100) * W, (v.to[1] / 100) * H];
      const px = (xy) => ({ left: xy[0] + "px", top: xy[1] + "px" });
      const start = [(v.from[0] / 100) * W, (v.from[1] / 100) * H];
      gsap.set(cur, Object.assign({ transformOrigin: v.hotspot[0] * 100 + "% " + v.hotspot[1] * 100 + "%", xPercent: -v.hotspot[0] * 100, yPercent: -v.hotspot[1] * 100 }, px(start)));
      tl.fromTo(cur, { opacity: 0 }, { opacity: 1, duration: f(0.25), ease: E.land }, p.at);
      tl.fromTo(cur, px(start), Object.assign({ duration: f(v.travel_s), ease: E.move, immediateRender: false }, px(pt)), tm);
      tl.fromTo(cur, { scale: 1 }, { scale: 0.85, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
      if (rip) {
        rip.style.left = pt[0] + "px"; rip.style.top = pt[1] + "px";
        tl.fromTo(rip, { opacity: 0.8, scale: 0.2 }, { opacity: 0, scale: 1.8, duration: f(0.5), ease: E.land }, tc);
      }
      if (press) tl.fromTo(P.all(v.press), { scale: 1 }, { scale: 0.95, duration: P.frames(3), ease: E.launch, immediateRender: false, yoyo: true, repeat: 1 }, tc);
      if (p.exitOn) tl.fromTo(cur, { opacity: 1 }, { opacity: 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
      res.point_px = pt.map((x) => Math.round(x * 10) / 10);
    });
    return res;
  });
})(window.MosioPrims);
