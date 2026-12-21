(function (P) {
  "use strict";
  // A rigged stickman. Joint angles are plain numbers on `rig.state`, so GSAP tweens them like any other value and the
  // figure is redrawn from that state on every seek: the same frame always gives the same pose. Acts (pose, run, jump,
  // strike, hit, roll, fall) are scheduled at build time and carry the animation craft a hand-written rig forgets:
  // anticipation before a strike or a jump, a fast contact on the given time, a hit-stop hold, overlap (arms and head
  // trail the body by a frame or two), squash on landing, stretch on take-off, feet kept on the ground, and a shadow.
  //
  // Angles are degrees from hanging straight down; positive turns toward the way the figure faces. `1` limbs are the
  // near ones (drawn in front, full colour), `2` the far ones (behind, dimmer): a stick figure reads in depth only so.
  const FACES = ["calm", "happy", "grin", "angry", "shock", "hurt", "sad", "determined", "smug", "panic", "dizzy", "blink"];
  const POSES = {
    idle:       { lean: 2,   head: 0,   a1s: 8,   a1e: 12,  a2s: -8,  a2e: 14,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    stand:      { lean: 0,   head: 0,   a1s: 4,   a1e: 6,   a2s: -4,  a2e: 6,   l1h: 3,   l1k: 2,   l2h: -3,  l2k: 2 },
    guard:      { lean: 8,   head: 4,   a1s: 48,  a1e: 96,  a2s: 34,  a2e: 108, l1h: 24,  l1k: 22,  l2h: -20, l2k: 16 },
    punch_wind: { lean: -6,  head: 2,   a1s: 28,  a1e: 135, a2s: 72,  a2e: 100, l1h: 20,  l1k: 26,  l2h: -26, l2k: 20 },
    punch:      { lean: 20,  head: 6,   a1s: 90,  a1e: 0,   a2s: 18,  a2e: 125, l1h: 34,  l1k: 22,  l2h: -32, l2k: 4 },
    uppercut_wind: { lean: 26, head: 6, a1s: -10, a1e: 120, a2s: 60,  a2e: 110, l1h: 44,  l1k: 60,  l2h: -10, l2k: 50 },
    uppercut:   { lean: -8,  head: -10, a1s: 160, a1e: 25,  a2s: 30,  a2e: 110, l1h: 10,  l1k: 6,   l2h: -24, l2k: 8 },
    kick_wind:  { lean: -12, head: 0,   a1s: 40,  a1e: 80,  a2s: -30, a2e: 40,  l1h: 72,  l1k: 115, l2h: -4,  l2k: 12 },
    kick:       { lean: -26, head: -4,  a1s: 62,  a1e: 30,  a2s: -52, a2e: 20,  l1h: 96,  l1k: 0,   l2h: -8,  l2k: 6 },
    block:      { lean: -6,  head: -6,  a1s: 118, a1e: 128, a2s: 98,  a2e: 140, l1h: 18,  l1k: 22,  l2h: -24, l2k: 14 },
    dodge:      { lean: -30, head: -14, a1s: 50,  a1e: 90,  a2s: 20,  a2e: 100, l1h: 10,  l1k: 36,  l2h: -40, l2k: 24 },
    hurt:       { lean: -24, head: -26, a1s: -34, a1e: 34,  a2s: 44,  a2e: 22,  l1h: 16,  l1k: 12,  l2h: -22, l2k: 6 },
    crouch:     { lean: 28,  head: -6,  a1s: 26,  a1e: 40,  a2s: -14, a2e: 50,  l1h: 74,  l1k: 124, l2h: 44,  l2k: 112 },
    stretch:    { lean: 4,   head: -8,  a1s: 168, a1e: 8,   a2s: 158, a2e: 14,  l1h: -6,  l1k: 8,   l2h: -16, l2k: 18 },
    tuck:       { lean: 24,  head: 10,  a1s: 64,  a1e: 92,  a2s: 52,  a2e: 96,  l1h: 104, l1k: 132, l2h: 84,  l2k: 124 },
    land:       { lean: 22,  head: 4,   a1s: 54,  a1e: 18,  a2s: 76,  a2e: 22,  l1h: 58,  l1k: 104, l2h: 26,  l2k: 84 },
    cheer:      { lean: -4,  head: -12, a1s: 166, a1e: 14,  a2s: 156, a2e: 26,  l1h: 6,   l1k: 4,   l2h: -8,  l2k: 4 },
    point:      { lean: 4,   head: 2,   a1s: 86,  a1e: 2,   a2s: -6,  a2e: 14,  l1h: 8,   l1k: 4,   l2h: -8,  l2k: 4 },
    wave:       { lean: 0,   head: -4,  a1s: 150, a1e: 44,  a2s: -6,  a2e: 14,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    think:      { lean: 4,   head: 12,  a1s: 32,  a1e: 150, a2s: 30,  a2e: 96,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    shock:      { lean: -12, head: -8,  a1s: 122, a1e: 60,  a2s: 112, a2e: 70,  l1h: 10,  l1k: 8,   l2h: -12, l2k: 6 },
    sad:        { lean: 14,  head: 26,  a1s: 2,   a1e: 4,   a2s: -2,  a2e: 6,   l1h: 4,   l1k: 6,   l2h: -4,  l2k: 6 },
    stumble:    { lean: 46,  head: -18, a1s: 124, a1e: 20,  a2s: -62, a2e: 30,  l1h: 42,  l1k: 30,  l2h: -52, l2k: 62 },
    carry:      { lean: 6,   head: 0,   a1s: 70,  a1e: 64,  a2s: 64,  a2e: 70,  l1h: 6,   l1k: 4,   l2h: -6,  l2k: 4 },
    give:       { lean: 10,  head: 4,   a1s: 80,  a1e: 14,  a2s: 74,  a2e: 18,  l1h: 10,  l1k: 6,   l2h: -8,  l2k: 4 },
    sit:        { lean: 2,   head: 0,   a1s: 30,  a1e: 50,  a2s: 24,  a2e: 56,  l1h: 90,  l1k: 90,  l2h: 84,  l2k: 90 },
    lie:        { lean: 0,   head: -6,  a1s: 150, a1e: 10,  a2s: 30,  a2e: 20,  l1h: 8,   l1k: 4,   l2h: -14, l2k: 18 },
    bow:        { lean: 50,  head: 10,  a1s: 4,   a1e: 6,   a2s: -4,  a2e: 6,   l1h: 4,   l1k: 2,   l2h: -4,  l2k: 2 },
    sit_floor:  { lean: 8,   head: 6,   a1s: 26,  a1e: 30,  a2s: 14,  a2e: 40,  l1h: 88,  l1k: 6,   l2h: 80,  l2k: 30 },
    slump:      { lean: 38,  head: 34,  a1s: 6,   a1e: 10,  a2s: -4,  a2e: 14,  l1h: 86,  l1k: 10,  l2h: 76,  l2k: 40 },
  };
  const JOINTS = ["hand1", "hand2", "head", "hip", "chest"];
  const KEYS = ["lean", "head", "a1s", "a1e", "a2s", "a2e", "l1h", "l1k", "l2h", "l2k"];
  const BODY = ["lean", "l1h", "l1k", "l2h", "l2k"], LIMBS = ["head", "a1s", "a1e", "a2s", "a2e"];
  const STRIKES = { punch: "punch_wind", kick: "kick_wind", uppercut: "uppercut_wind" };
  const rad = (d) => (d * Math.PI) / 180;

  function poseOf(id, p) {
    if (typeof p === "string") { if (!POSES[p]) throw new Error("E_PRIM_VAR " + id + ": unknown pose '" + p + "' (known: " + Object.keys(POSES).join(", ") + ")"); return POSES[p]; }
    if (p && typeof p === "object") { for (const k of Object.keys(p)) if (KEYS.indexOf(k) < 0) throw new Error("E_PRIM_VAR " + id + ": pose key '" + k + "' (known: " + KEYS.join(", ") + ")"); return p; }
    throw new Error("E_PRIM_VAR " + id + ": a pose is a name or an object of joint angles");
  }
  const pick = (o, ks) => { const r = {}; for (const k of ks) if (k in o) r[k] = o[k]; return r; };

  P.define("stick-figure", Object.assign({}, P.COMMON_DEFAULTS, {
    x: 540, ground: 1500, facing: 1, scale: 1, pose: "idle", face: "calm", color: "--text", far: 0.55, width: 14,
    head_fill: null, shadow: true, shadow_color: null, overlap: 2, acts: [], props: [],
  }), (tl, target, v) => {
    const id = "stick-figure", root = P.one(target, id), F = P.frames;
    P.num(id, "scale", v.scale, 0.2, 4); P.num(id, "width", v.width, 2, 40); P.num(id, "far", v.far, 0, 1);
    P.int(id, "overlap", v.overlap, 0, 6); P.oneOf(id, "facing", v.facing, [1, -1]); P.oneOf(id, "face", v.face, FACES);
    if (!Array.isArray(v.acts)) throw new Error("E_PRIM_VAR " + id + ": acts must be a list");
    const col = (c) => (c && c.startsWith("--") ? "var(" + c + ")" : c);
    const S = v.scale, L = { r: 34 * S, neck: 8 * S, torso: 112 * S, ua: 70 * S, fa: 66 * S, th: 88 * S, sh: 86 * S, foot: 22 * S };

    // ---- drawing ----
    if (getComputedStyle(root).position === "static") root.style.position = "absolute";
    // lengths are 1080p design px: the shorter side of the box is 1080, so the same numbers fit any output size
    const BW = root.offsetWidth || 1080, BH = root.offsetHeight || 1920, K = 1080 / Math.min(BW, BH), W = BW * K, H = BH * K;
    const svg = P.svg("svg", { viewBox: "0 0 " + W.toFixed(2) + " " + H.toFixed(2), width: BW, height: BH, style: "position:absolute;left:0;top:0;overflow:visible" }, root);
    const stroke = { fill: "none", stroke: col(v.color), "stroke-width": v.width * S, "stroke-linecap": "round", "stroke-linejoin": "round" };
    const shadow = v.shadow ? P.svg("ellipse", { rx: 70 * S, ry: 12 * S, fill: v.shadow_color ? col(v.shadow_color) : "color-mix(in srgb, var(--bg), black 75%)", opacity: 0.22 }, svg) : null;
    const body = P.svg("g", {}, svg);
    const farG = P.svg("g", { opacity: v.far }, body);
    const arm2 = P.svg("path", stroke, farG), leg2 = P.svg("path", stroke, farG);
    const leg1 = P.svg("path", stroke, body), torso = P.svg("path", stroke, body);
    const headG = P.svg("g", {}, body);
    P.svg("circle", Object.assign({}, stroke, { r: L.r, fill: v.head_fill ? col(v.head_fill) : "none" }), headG);
    const faceG = P.svg("g", { fill: "none", stroke: col(v.color), "stroke-width": 5 * S, "stroke-linecap": "round" }, headG);
    const brow = P.svg("path", {}, faceG), eyes = P.svg("path", { "stroke-width": 9 * S }, faceG), mouth = P.svg("path", {}, faceG);
    const arm1 = P.svg("path", stroke, body);
    P.tagId(svg, root, "rig");
    const props = (v.props || []).map((p) => {
      const el = P.one(p.el, id + " props");
      // a prop that turns or flips does so about the joint (its top-left corner sits on the joint)
      if (p.rotate || p.mirror) el.style.transformOrigin = "0 0";
      return { el, joint: P.oneOf(id, "props.joint", p.joint || "hand1", JOINTS), dx: p.dx || 0, dy: p.dy || 0, rotate: !!p.rotate, mirror: !!p.mirror };
    });

    // face shapes in head space (r = 34, facing right; mirrored for facing -1)
    const FACE = {
      calm: ["M2 -16 l12 0 M20 -16 l12 0", "M8 -4 l0 1 M26 -4 l0 1", "M10 14 q8 5 16 0"],
      happy: ["M2 -18 q6 -4 12 0 M20 -18 q6 -4 12 0", "M8 -4 l0 1 M26 -4 l0 1", "M6 10 q11 14 24 0"],
      grin: ["M2 -18 q6 -4 12 0 M20 -18 q6 -4 12 0", "M5 -4 q3 -4 6 0 M23 -4 q3 -4 6 0", "M4 9 q13 18 26 0 z"],
      angry: ["M2 -20 l12 6 M32 -20 l-12 6", "M8 -4 l0 1 M26 -4 l0 1", "M8 16 q9 -6 18 0"],
      shock: ["M2 -22 q6 -5 12 0 M20 -22 q6 -5 12 0", "M8 -6 l0 4 M26 -6 l0 4", "M12 12 q5 -6 10 0 q-5 8 -10 0"],
      hurt: ["M2 -14 l12 -5 M32 -14 l-12 -5", "M4 -6 l8 6 M12 -6 l-8 6 M22 -6 l8 6 M30 -6 l-8 6", "M8 16 q4 -4 8 0 q4 4 8 0 q4 -4 8 0"],
      sad: ["M2 -14 l12 -5 M32 -14 l-12 -5", "M8 -3 l0 1 M26 -3 l0 1", "M9 18 q9 -8 18 0"],
      determined: ["M2 -18 l12 4 M32 -18 l-12 4", "M8 -4 l0 1 M26 -4 l0 1", "M9 14 l18 0"],
      smug: ["M2 -16 l12 -2 M20 -20 l12 4", "M6 -4 l6 0 M24 -4 l6 0", "M8 12 q10 6 20 -4"],
      panic: ["M2 -22 l12 -4 M32 -22 l-12 -4", "M8 -7 l0 5 M26 -7 l0 5", "M8 10 q10 12 20 0 q-10 -4 -20 0"],
      dizzy: ["", "M4 -8 l8 8 M12 -8 l-8 8 M22 -8 l8 8 M30 -8 l-8 8", "M8 14 q5 4 10 0 q5 -4 10 0"],
      blink: ["M2 -16 l12 0 M20 -16 l12 0", "M4 -3 l8 0 M22 -3 l8 0", "M10 14 q8 5 16 0"],
    };

    const st = Object.assign({ x: v.x, air: 0, rot: 0, pv: 1, sq: 1, facing: v.facing, loco: 0, phase: 0, gait: 0, face: v.face }, POSES.idle, poseOf(id, v.pose));
    const fmt = (n) => n.toFixed(1);
    const seg = (a, b, c) => "M" + fmt(a[0]) + " " + fmt(a[1]) + " L" + fmt(b[0]) + " " + fmt(b[1]) + " L" + fmt(c[0]) + " " + fmt(c[1]);
    const at = (o, ang, len, f) => [o[0] + f * Math.sin(rad(ang)) * len, o[1] + Math.cos(rad(ang)) * len];
    // locomotion cycle (run when gait = 1, walk when 0) at phase p, blended over the pose by `loco`
    function cycle(p, gait) {
      const th = 2 * Math.PI * p, A = 22 + 18 * gait, K = 10 + 70 * gait, s = Math.sin(th), c = Math.cos(th);
      const kn = (cc) => 6 + K * Math.max(0, cc);
      return { lean: 3 + 13 * gait, head: -2 * gait, l1h: A * s, l1k: kn(c), l2h: -A * s, l2k: kn(-c),
        a1s: -(16 + 30 * gait) * s, a1e: 14 + 76 * gait, a2s: (16 + 30 * gait) * s, a2e: 14 + 76 * gait, bob: (4 + 10 * gait) * Math.abs(Math.cos(th)) };
    }
    let joints = null;
    function draw() {
      const f = st.facing, q = {};
      const cy = st.loco > 0 ? cycle(st.phase, st.gait) : null;
      for (const k of KEYS) q[k] = cy ? st[k] + (cy[k] - st[k]) * st.loco : st[k];
      // the lower foot stands on the ground: hip height comes from the legs, so a crouch lowers the body by itself
      const drop = Math.max(L.th * Math.cos(rad(q.l1h)) + L.sh * Math.cos(rad(q.l1h - q.l1k)), L.th * Math.cos(rad(q.l2h)) + L.sh * Math.cos(rad(q.l2h - q.l2k)));
      const bob = cy ? cy.bob * st.loco : 0;
      const hip = [st.x, v.ground - st.air - drop - bob];
      const up = [f * Math.sin(rad(q.lean)), -Math.cos(rad(q.lean))];
      const chest = [hip[0] + up[0] * L.torso, hip[1] + up[1] * L.torso];
      const sho = [hip[0] + up[0] * (L.torso - 10 * S), hip[1] + up[1] * (L.torso - 10 * S)];
      const hang = 180 + q.lean + q.head * 0.4;
      const headC = [chest[0] + f * Math.sin(rad(q.lean + q.head * 0.4)) * (L.neck + L.r), chest[1] - Math.cos(rad(q.lean + q.head * 0.4)) * (L.neck + L.r)];
      const limb = (o, a1, a2, l1, l2) => { const m = at(o, a1, l1, f), e = at(m, a2, l2, f); return [o, m, e]; };
      const A1 = limb(sho, q.a1s + q.lean, q.a1s + q.lean + q.a1e, L.ua, L.fa), A2 = limb(sho, q.a2s + q.lean, q.a2s + q.lean + q.a2e, L.ua, L.fa);
      const G1 = limb(hip, q.l1h, q.l1h - q.l1k, L.th, L.sh), G2 = limb(hip, q.l2h, q.l2h - q.l2k, L.th, L.sh);
      const foot = (g) => " L" + fmt(g[2][0] + f * L.foot) + " " + fmt(g[2][1] + 2 * S);
      arm1.setAttribute("d", seg(A1[0], A1[1], A1[2])); arm2.setAttribute("d", seg(A2[0], A2[1], A2[2]));
      leg1.setAttribute("d", seg(G1[0], G1[1], G1[2]) + foot(G1)); leg2.setAttribute("d", seg(G2[0], G2[1], G2[2]) + foot(G2));
      torso.setAttribute("d", "M" + fmt(hip[0]) + " " + fmt(hip[1]) + " L" + fmt(chest[0]) + " " + fmt(chest[1]));
      headG.setAttribute("transform", "translate(" + fmt(headC[0]) + " " + fmt(headC[1]) + ") rotate(" + fmt(f * (q.lean * 0.5 + q.head)) + ")");
      const fc = FACE[st.face] || FACE.calm;
      faceG.setAttribute("transform", "scale(" + f * S + " " + S + ") translate(-12 0)");
      brow.setAttribute("d", fc[0] || "M0 0"); eyes.setAttribute("d", fc[1]); mouth.setAttribute("d", fc[2]);
      // squash and stretch about the feet, spin about the belly; volume is kept (x scales by 1 / sqrt(y))
      const sy = st.sq, sx = 1 / Math.sqrt(sy), pivot = [hip[0], v.ground - st.air - (drop * 0.9 + bob) * st.pv];
      body.setAttribute("transform", "rotate(" + fmt(f * st.rot) + " " + fmt(pivot[0]) + " " + fmt(pivot[1]) + ") translate(" + fmt(st.x) + " " + fmt(v.ground) + ") scale(" + sx.toFixed(4) + " " + sy.toFixed(4) + ") translate(" + fmt(-st.x) + " " + fmt(-v.ground) + ")");
      if (shadow) { const k = Math.max(0.35, 1 - st.air / (400 * S)); shadow.setAttribute("cx", fmt(st.x)); shadow.setAttribute("cy", fmt(v.ground + 4 * S)); shadow.setAttribute("rx", fmt(70 * S * k * sx)); shadow.setAttribute("opacity", (0.22 * k).toFixed(3)); }
      // joints where they are drawn: through the body's squash and spin, so a held prop stays in the hand in a roll
      const ca = Math.cos(rad(f * st.rot)), sa = Math.sin(rad(f * st.rot));
      const world = (p) => {
        const x = st.x + (p[0] - st.x) * sx - pivot[0], y = v.ground + (p[1] - v.ground) * sy - pivot[1];
        return [pivot[0] + x * ca - y * sa, pivot[1] + x * sa + y * ca];
      };
      const dir = (a, b) => (Math.atan2(b[1] - a[1], b[0] - a[0]) * 180) / Math.PI;
      // the angle a prop turns by with its joint: the head's tilt, the torso's lean, a hand along its forearm
      const turn = { head: f * (q.lean * 0.5 + q.head), hip: f * q.lean, chest: f * q.lean, hand1: dir(A1[1], A1[2]) - (f > 0 ? 0 : 180), hand2: dir(A2[1], A2[2]) - (f > 0 ? 0 : 180) };
      joints = { hand1: world(A1[2]), hand2: world(A2[2]), head: world(headC), hip: world(hip), chest: world(chest) };
      for (const p of props) {
        const j = joints[p.joint];
        if (!p.rotate && !p.mirror) { p.el.style.transform = "translate(" + fmt((j[0] + f * p.dx) / K) + "px," + fmt((j[1] + p.dy) / K) + "px)"; continue; }
        const a = p.rotate ? turn[p.joint] + f * st.rot : 0, m = p.mirror ? f : 1, ox = p.mirror ? p.dx : f * p.dx;
        p.el.style.transform = "translate(" + fmt(j[0] / K) + "px," + fmt(j[1] / K) + "px) rotate(" + fmt(a) + "deg) scale(" + m + ",1) translate(" + fmt(ox / K) + "px," + fmt(p.dy / K) + "px)";
      }
    }

    // ---- acts ----
    const cur = { x: v.x, facing: v.facing, pose: Object.assign({}, pick(st, KEYS)) };
    const lag = F(v.overlap);
    const set = (t, props) => { if (P.q(t) <= 0) Object.assign(st, props); else tl.set(st, props, P.tick(t)); };
    // pose change with overlap: body first, head and arms trail by `overlap` frames and settle with a little follow-through
    function poseTo(t, pose, dur, ease, follow) {
      const target = Object.assign({}, cur.pose, pose);
      const b = pick(target, BODY), l = pick(target, LIMBS);
      tl.to(st, Object.assign(b, { duration: dur, ease: ease || P.EASE.move }), P.q(t));
      tl.to(st, Object.assign(l, { duration: dur + lag, ease: follow ? "back.out(1.6)" : ease || P.EASE.move }), P.q(t + (follow ? lag : 0)));
      cur.pose = target;
    }
    let end = P.q(v.at), times = [];
    for (const a of v.acts) {
      let t = P.q(a.at != null ? a.at : end);
      // an act that starts within one frame of the previous end (times rounded to frames) starts on that end
      if (t < end && t >= end - F(1) - 1e-6 && !a.face && !a.with) t = end;
      if (t < end - 1e-6 && !a.face && !a.with) throw new Error("E_PRIM_VAR " + id + ": acts must be in time order (act at " + t + " starts before the previous ends at " + end + ")");
      if (a.face) { P.oneOf(id, "face", a.face, FACES); set(t, { face: a.face }); if (Object.keys(a).length === 2) { times.push({ face: a.face, at: t }); continue; } }
      if (a.facing) { P.oneOf(id, "facing", a.facing, [1, -1]); set(t, { facing: a.facing }); cur.facing = a.facing; }
      if (a.pose) {
        const d = a.dur != null ? a.dur : 0.3;
        poseTo(t, poseOf(id, a.pose), d, a.ease, a.follow !== false);
        if (a.x != null) { tl.fromTo(st, { x: cur.x }, { x: a.x, duration: d, ease: a.ease || P.EASE.move, immediateRender: false }, t); cur.x = a.x; }
        end = P.q(t + d); times.push({ pose: a.pose, at: t, end }); continue;
      }
      if (a.run || a.walk) {
        const o = a.run || a.walk, gait = a.run ? 1 : 0, until = P.q(P.num(id, "until", o.until, t + 0.1, 1e4));
        const dx = o.to - cur.x, dir = dx < 0 ? -1 : 1, cyc = (gait ? 430 : 290) * S;
        set(t, { facing: dir, gait }); cur.facing = dir;
        const ph = { d: 0 }, x0 = cur.x;
        tl.to(st, { loco: 1, duration: F(4), ease: "power1.out" }, t);
        tl.fromTo(ph, { d: 0 }, { d: Math.abs(dx), duration: until - t, ease: o.ease || "power1.inOut", immediateRender: false, onUpdate: () => { st.x = x0 + dir * ph.d; st.phase = ph.d / cyc; } }, t);
        tl.to(st, { loco: 0, duration: F(5), ease: "power2.out" }, until - F(3));
        if (o.face) set(t, { face: o.face });
        cur.x = o.to; end = until; times.push({ [gait ? "run" : "walk"]: o.to, at: t, arrive: until }); continue;
      }
      if (a.jump) {
        // anticipation crouch before `at` (take-off), stretch on the way up, tuck at the top, land with a squash at `until`
        const o = a.jump, until = P.q(P.num(id, "until", o.until, t + 0.2, 1e4)), h = (o.height != null ? o.height : 220) * S, to = o.to != null ? o.to : cur.x;
        const pre = F(5), air = until - t, prev = Object.assign({}, cur.pose);
        poseTo(t - pre, POSES.crouch, pre, "power2.out", false); tl.to(st, { sq: 0.86, duration: pre, ease: "power2.out" }, t - pre);
        poseTo(t, POSES.stretch, F(4), "power3.out", false); tl.to(st, { sq: 1.12, duration: F(3), ease: "power2.out" }, t);
        tl.to(st, { sq: 1, duration: F(5), ease: "power2.inOut" }, t + F(3));
        poseTo(t + air * 0.3, a.jump.pose ? poseOf(id, a.jump.pose) : POSES.tuck, air * 0.4, "power2.inOut", true);
        const ar = { u: 0 };
        const jx = cur.x;
        tl.fromTo(ar, { u: 0 }, { u: 1, duration: air, ease: "none", immediateRender: false, onUpdate: () => { st.air = 4 * h * ar.u * (1 - ar.u); st.x = jx + (to - jx) * ar.u; } }, t);
        poseTo(until - F(3), POSES.land, F(3), "power2.in", false);
        tl.to(st, { sq: 0.8, duration: F(2), ease: "power2.out" }, until); tl.to(st, { sq: 1, duration: F(8), ease: "back.out(2)" }, until + F(2));
        poseTo(until + F(4), o.end ? poseOf(id, o.end) : prev, 0.3, "power2.out", true);
        cur.x = to; end = P.q(until + F(4) + 0.3); times.push({ jump: to, takeoff: t, land: until }); continue;
      }
      if (a.strike) {
        // `at` is the contact frame (put the hit sound there): wind-up before it, a 2-frame snap, a hold, recover to guard
        const k = P.oneOf(id, "strike", a.strike, ["punch", "kick", "uppercut"]), wind = F(a.wind != null ? Math.round(a.wind * P.fps()) : 6), hold = F(a.hold != null ? a.hold : 3);
        poseTo(t - wind - F(2), POSES[STRIKES[k]], wind, "power2.out", false);
        poseTo(t - F(2), POSES[k], F(2), "power4.in", false);
        if (a.lunge) { tl.fromTo(st, { x: cur.x }, { x: cur.x + cur.facing * a.lunge, duration: F(4), ease: "power3.out", immediateRender: false }, t - F(2)); cur.x += cur.facing * a.lunge; }
        poseTo(t + hold, POSES.guard, 0.3, "power2.out", true);
        end = P.q(t + hold + 0.3); times.push({ strike: k, contact: t }); continue;
      }
      if (a.hit || a.block) {
        const o = a.hit || a.block, power = o.power != null ? o.power : 1;
        const back = -cur.facing * (a.hit ? 70 : 24) * power * S, rec = a.hit ? 0.45 : 0.25;
        poseTo(t, a.hit ? POSES.hurt : POSES.block, F(2), "power4.out", false);
        tl.fromTo(st, { x: cur.x }, { x: cur.x + back, duration: 0.3, ease: "power3.out", immediateRender: false }, t); cur.x += back;
        if (a.hit) set(t, { face: o.face || "hurt" });
        if (!o.stay) poseTo(t + F(4), POSES.guard, rec, "power2.inOut", true);
        end = P.q(t + (o.stay ? F(2) : F(4) + rec)); times.push({ [a.hit ? "hit" : "block"]: t }); continue;
      }
      if (a.roll) {
        const o = a.roll, until = P.q(P.num(id, "until", o.until, t + 0.2, 1e4)), prev = Object.assign({}, cur.pose);
        poseTo(t, POSES.tuck, F(4), "power2.out", false);
        tl.to(st, { rot: "+=360", duration: until - t, ease: "power1.inOut" }, t);
        tl.fromTo(st, { x: cur.x }, { x: o.to, duration: until - t, ease: "power1.inOut", immediateRender: false }, t);
        poseTo(until - F(2), o.pose ? poseOf(id, o.pose) : POSES.land, F(3), "power2.out", false);
        poseTo(until + F(3), o.end ? poseOf(id, o.end) : prev, 0.3, "power2.out", true);
        cur.x = o.to; end = P.q(until + F(3) + 0.3); times.push({ roll: o.to, at: t, until }); continue;
      }
      if (a.fall) {
        // fall flat: tip over the feet, hit the ground on `until` with a small bounce
        const o = a.fall, until = P.q(P.num(id, "until", o.until, t + 0.15, 1e4));
        P.oneOf(id, "fall.dir", o.dir || "back", ["back", "forward", "down"]);
        if (o.dir === "down") {
          // collapse in place (vertical frames): knees give, the hips reach the floor on `until`, a small settle
          poseTo(t, POSES.crouch, (until - t) * 0.5, "power2.in", false);
          poseTo(t + (until - t) * 0.5, POSES.slump, (until - t) * 0.5, "power2.in", true);
          tl.to(st, { sq: 0.9, duration: F(2), ease: "power2.out" }, until); tl.to(st, { sq: 1, duration: F(6), ease: "power2.out" }, until + F(2));
          if (o.face) set(t, { face: o.face });
          end = P.q(until + F(8)); times.push({ fall: "down", land: until }); continue;
        }
        const dir = o.dir === "forward" ? 1 : -1;
        set(t, { pv: 0 });
        poseTo(t, dir > 0 ? POSES.stumble : POSES.hurt, (until - t) * 0.6, "power2.in", false);
        poseTo(until - F(2), POSES.lie, F(6), "power2.out", true);
        tl.to(st, { rot: dir * 84, duration: until - t, ease: "power2.in" }, t);
        tl.to(st, { rot: dir * 78, duration: F(3), ease: "power2.out" }, until); tl.to(st, { rot: dir * 84, duration: F(4), ease: "power2.in" }, until + F(3));
        if (o.face) set(t, { face: o.face });
        end = P.q(until + F(7)); times.push({ fall: o.dir || "back", land: until }); continue;
      }
      if (a.get_up) {
        const d = a.get_up.dur || 0.6;
        tl.to(st, { rot: 0, duration: d, ease: "power2.inOut" }, t); set(t + d, { pv: 1 });
        poseTo(t, POSES.crouch, d * 0.6, "power2.out", false); poseTo(t + d * 0.6, POSES.guard, d * 0.4, "power2.out", true);
        end = P.q(t + d); times.push({ get_up: t }); continue;
      }
      if (a.blink) { set(t, { face: "blink" }); set(t + F(3), { face: a.blink === true ? st.face : a.blink }); continue; }
      throw new Error("E_PRIM_VAR " + id + ": unknown act " + JSON.stringify(Object.keys(a)) + " (pose, run, walk, jump, strike, hit, block, roll, fall, get_up, face, blink)");
    }

    // redraw from state on every seek (and on GSAP updates outside Mosio, for the gallery)
    if (P.q(end) > tl.duration()) tl.to({}, { duration: 0 }, P.q(end));
    tl.eventCallback("onUpdate", ((prev) => function () { draw(); if (prev) prev.apply(this, arguments); })(tl.eventCallback("onUpdate")));
    if (window.__mosio && typeof window.__mosio.onSeek === "function") window.__mosio.onSeek(() => draw()); else draw();
    draw();
    // where a joint is at time t, in 1080p design px (to throw a prop from the hand, aim a burst at a foot of a kick):
    // seeks the timeline there and back, so call it after every act is scheduled and before playback
    const jointAt = (name, t) => {
      P.oneOf(id, "jointAt", name, JOINTS);
      const was = tl.time();
      // events on: a run moves x in its onUpdate, which a default (silent) seek skips
      tl.seek(t, false); draw();
      const j = joints[name].slice();
      tl.seek(was, false); draw();
      return j;
    };
    const rig = { state: st, poses: POSES, faces: FACES, draw, joints: () => joints, jointAt, poseTo };
    return { at: P.q(v.at), end, entrance_end: P.q(v.at), exit_at: null, hold_s: 0, times, rig };
  });
  P.STICK_POSES = POSES;
})(window.MosioPrims);
