(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // root = an empty box (.mp-com). Two drawn panels (a plain jar, dull before and bright after) labelled `before_label` and
  // `after_label`. A divider handle sweeps from the before side across to the after side and settles at `settle` percent
  // from the left, while the two labels trade emphasis as it passes. The wipe is a clip-path set from one number, so any frame is exact.
  const JAR = '<rect x="35" y="14" width="30" height="9" rx="3" class="mp-baw-lid"/><rect x="28" y="22" width="44" height="58" rx="12" class="mp-baw-body"/><rect x="36" y="42" width="28" height="16" rx="4" class="mp-baw-tag"/>';
  P.define("before-after-wipe", Object.assign({}, C, { before_label: "Sebelum", after_label: "Sesudah", settle: 52 }), (tl, target, v) => {
    const id = "before-after-wipe";
    P.str(id, "before_label", v.before_label, 16); P.str(id, "after_label", v.after_label, 16); P.int(id, "settle", v.settle, 20, 80);
    const root = P.one(target, id), wrap = P.tagId(P.el("div", "mp-baw", root), root, "compare");
    const B = P.el("div", "mp-baw-b", wrap), A = P.el("div", "mp-baw-a", wrap);
    for (const e of [B, A]) P.svg("svg", { viewBox: "0 0 100 100", class: "mp-baw-art" }, e).innerHTML = JAR;
    const h = P.el("div", "mp-baw-h", wrap); P.el("i", "", h);
    const pb = P.el("div", "mp-baw-pb", wrap, v.before_label), pa = P.el("div", "mp-baw-pa", wrap, v.after_label);
    const p = P.plan(v, 3.6, { hold: 1.2 }), s = P.sched(p), st = { x: 97 };
    const draw = () => {
      A.style.clipPath = "inset(0 0 0 " + st.x + "%)"; h.style.left = st.x + "%";
      const k = Math.min(1, Math.max(0, st.x / 100));
      pb.style.opacity = (0.35 + 0.65 * k).toFixed(3); pb.style.transform = "scale(" + (0.92 + 0.08 * k).toFixed(3) + ")";
      pa.style.opacity = (0.35 + 0.65 * (1 - k)).toFixed(3); pa.style.transform = "scale(" + (0.92 + 0.08 * (1 - k)).toFixed(3) + ")";
    };
    draw();
    tl.fromTo(h, { opacity: 0 }, { opacity: 1, duration: s.d(0.4), ease: E.land }, s.t(0.1));
    tl.fromTo(st, { x: 97 }, { x: 4, duration: s.d(1.5), ease: E.move, immediateRender: false, onUpdate: draw }, s.t(0.7));
    tl.to(st, { x: v.settle, duration: s.d(1.1), ease: E.land, immediateRender: false, onUpdate: draw }, s.t(2.5));
    P.exitFade(tl, p, wrap);
    return p.result;
  });
})(window.MosioPrims);
