(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  const MAX_FOLLOW_FRAMES = 3600;
  const TONE = { accent: "var(--accent)", main: "var(--main)", text: "var(--text)" };
  // root = a full-frame layer holding [data-mp=box]. The box wraps the `on` element (plus `pad` x --fs-body), its outline
  // grows into place and everything outside it dims (a box-shadow in --bg at `dim`). Aiming follows cursor-click `press`:
  // the element's box is measured once the fonts have loaded (P.afterFonts). With `follow` the box is re-measured on every frame of
  // the slot (at most 3600 frames) and moves with the element (only the frames where it moved get a step); without it, it is
  // measured once.
  P.define("focus-box", Object.assign({}, C, { on: null, pad: 0.35, dim: 0.6, tone: "accent", follow: true }), (tl, target, v) => {
    const id = "focus-box";
    if (!v.on) throw new Error("E_PRIM_VAR focus-box: give 'on' (a selector for the element to frame)");
    P.oneOf(id, "tone", v.tone, Object.keys(TONE));
    P.num(id, "pad", v.pad, 0, 3); P.num(id, "dim", v.dim, 0, 0.9);
    if (typeof v.follow !== "boolean") throw new Error("E_PRIM_VAR focus-box: follow must be true or false");
    const root = P.one(target, id), box = P.part(root, "box", true), el = P.one(v.on, "focus-box on");
    const p = P.plan(v, 0.5, { hold: 1.6 });
    const k = p.k, f = (x) => Math.max(P.frames(1), P.q(x * k));
    // follow measures every frame of the slot (two timeline seeks each): bound it so a huge slot cannot stall the build
    const span = Math.round((p.end - p.at) * P.fps());
    if (v.follow && !(span <= MAX_FOLLOW_FRAMES)) throw new Error("E_PRIM_VAR focus-box: follow covers at most " + MAX_FOLLOW_FRAMES + " frames, this slot has " + span + " (shorten duration or set follow: false)");
    const pad = v.pad * (P.tokenPx(root, "fs-body") || 48);
    const r1 = (x) => Math.round(x * 10) / 10;
    const rect = (t) => { const b = P.boxAt(tl, el, root, t); return { left: r1(b.x - pad), top: r1(b.y - pad), width: r1(b.w + 2 * pad), height: r1(b.h + 2 * pad) }; };
    const res = Object.assign({}, p.result, { box_px: null });   // filled in once the element is measured
    P.afterFonts(() => {
      const first = rect(p.at);
      gsap.set(box, Object.assign({ opacity: 0, scale: 0.85, transformOrigin: "50% 50%", "--mp-dim": 0, "--mp-tone": TONE[v.tone] }, first));
      if (v.follow) {
        let last = first;
        const step = P.frames(1);
        for (let i = 1; i <= span; i++) {
          const t = P.q(p.at + i * step);
          const r = rect(t);
          if (["left", "top", "width", "height"].some((key) => Math.abs(r[key] - last[key]) > 0.2)) { P.setAt(tl, box, r, t); last = r; }
        }
      }
      tl.fromTo(box, { opacity: 0, scale: 0.85, "--mp-dim": 0 }, { opacity: 1, scale: 1, "--mp-dim": v.dim, duration: f(0.5), ease: E.land, immediateRender: false }, p.at);
      if (p.exitOn) tl.fromTo(box, { opacity: 1, "--mp-dim": v.dim }, { opacity: 0, "--mp-dim": 0, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
      res.box_px = [first.left, first.top, first.width, first.height];
    });
    return res;
  });
})(window.MosioPrims);
