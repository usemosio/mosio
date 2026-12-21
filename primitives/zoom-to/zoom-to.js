(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // target = the layer to move (usually the scene's content layer, full frame). The layer scales and pans so the `on`
  // element fills `fill` of the frame (its larger side, measured against the frame's matching side) with its centre at the
  // frame centre, holds, then returns to the full view (`exit`, on by default). With `clamp` the layer never pulls away
  // from a frame edge, so no empty background shows; the element is then as close to centre as the edges allow. Aiming
  // follows cursor-click `press`: the element's box is measured at `at`, once the fonts have loaded (P.afterFonts).
  // The zoom starts from the layer's identity transform (x 0, y 0, scale 1), so it replaces an earlier transform on the
  // layer (put a ken-burns on an inner element instead); a `fill` small enough to need a scale below 1 zooms out, and
  // clamp then does not apply.
  P.define("zoom-to", Object.assign({}, C, { exit: true, on: null, fill: 0.6, max_scale: 4, clamp: true }), (tl, target, v) => {
    const id = "zoom-to";
    if (!v.on) throw new Error("E_PRIM_VAR zoom-to: give 'on' (a selector for the element to zoom to)");
    P.num(id, "fill", v.fill, 0.1, 1); P.num(id, "max_scale", v.max_scale, 1, 8);
    if (typeof v.clamp !== "boolean") throw new Error("E_PRIM_VAR zoom-to: clamp must be true or false");
    const root = P.one(target, id), el = P.one(v.on, "zoom-to on");
    if (!root.contains(el)) throw new Error("E_PRIM_VAR zoom-to: 'on' must be inside the zoomed layer");
    const p = P.plan(v, 0.9, { hold: 1.2 });
    const res = Object.assign({}, p.result, { scale: null, offset_px: null });   // filled in once the element is measured
    P.afterFonts(() => {
      const W = root.offsetWidth, H = root.offsetHeight, b = P.boxAt(tl, el, root, p.at);
      if (!(b.w > 0 && b.h > 0)) throw new Error("E_PRIM_TARGET zoom-to: the 'on' element has no size at " + p.at + " s");
      const s = Math.min(v.max_scale, v.fill * Math.min(W / b.w, H / b.h));
      let x = W / 2 - s * (b.x + b.w / 2), y = H / 2 - s * (b.y + b.h / 2);
      if (v.clamp && s >= 1) { x = Math.min(0, Math.max(W - s * W, x)); y = Math.min(0, Math.max(H - s * H, y)); }
      const r3 = (n) => Math.round(n * 1000) / 1000;
      gsap.set(root, { transformOrigin: "0 0" });
      tl.fromTo(root, { x: 0, y: 0, scale: 1 }, { x: r3(x), y: r3(y), scale: r3(s), duration: p.entrance, ease: E.move }, p.at);
      if (p.exitOn) tl.fromTo(root, { x: r3(x), y: r3(y), scale: r3(s) }, { x: 0, y: 0, scale: 1, duration: p.exitDur, ease: E.move, immediateRender: false }, p.exitAt);
      res.scale = r3(s); res.offset_px = [r3(x), r3(y)];
    });
    return res;
  });
})(window.MosioPrims);
