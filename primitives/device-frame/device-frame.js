(function (P) {
  "use strict";
  const C = P.COMMON_DEFAULTS, E = P.EASE;
  // Outer width / height of each device (the screen keeps a common ratio: phone 9:19.5, laptop and browser 16:10).
  const ASPECT = { phone: 0.48, laptop: 1.64, browser: 1.46 };
  // root = .mp-device holding [data-mp=screen] (put the screenshot or footage inside: an <img>/<video class="mp-media">,
  // or any markup). The primitive sizes the device to the frame: the largest box of the device's shape that fits `fill`
  // of the safe area (the frame inside --margin), centred on `place` ([x, y] percent of the frame) and pushed back inside
  // the safe area if needed. The chrome (bezel, notch, title bar, hinge) is CSS (prim.css), scaled by the device width.
  // Then the device rises into place.
  P.define("device-frame", Object.assign({}, C, { device: "browser", fill: 0.9, place: [50, 50] }), (tl, target, v) => {
    const id = "device-frame";
    P.oneOf(id, "device", v.device, Object.keys(ASPECT));
    P.num(id, "fill", v.fill, 0.2, 1); P.pair(id, "place", v.place);
    const root = P.one(target, id);
    P.part(root, "screen", true);
    const frame = root.offsetParent || root.parentElement;
    if (!frame) throw new Error("E_PRIM_TARGET device-frame: the device needs a positioned parent (the frame)");
    const FW = frame.offsetWidth, FH = frame.offsetHeight, m = P.tokenPx(root, "margin");
    const aw = Math.max(1, FW - 2 * m) * v.fill, ah = Math.max(1, FH - 2 * m) * v.fill, ar = ASPECT[v.device];
    const w = Math.round(Math.min(aw, ah * ar)), h = Math.round(w / ar);
    const cx = Math.min(FW - m - w / 2, Math.max(m + w / 2, (v.place[0] / 100) * FW)), cy = Math.min(FH - m - h / 2, Math.max(m + h / 2, (v.place[1] / 100) * FH));
    for (const d of Object.keys(ASPECT)) root.classList.toggle("mp-device--" + d, d === v.device);
    root.style.setProperty("--mp-dw", w + "px");
    gsap.set(root, { position: "absolute", width: w, height: h, left: Math.round(cx - w / 2), top: Math.round(cy - h / 2) });
    const p = P.plan(v, 0.7, { hold: 1.6 });
    tl.fromTo(root, { opacity: 0, yPercent: 8, scale: 0.96 }, { opacity: 1, yPercent: 0, scale: 1, duration: p.dur, ease: E.land }, p.at);
    if (p.exitOn) tl.fromTo(root, { opacity: 1, yPercent: 0 }, { opacity: 0, yPercent: 6, duration: p.exitDur, ease: E.launch, immediateRender: false }, p.exitAt);
    return Object.assign({}, p.result, { box_px: [Math.round(cx - w / 2), Math.round(cy - h / 2), w, h] });
  });
})(window.MosioPrims);
