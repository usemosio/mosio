/* The film's motion, once. Both projects load this file unchanged.
   Film.build(name, root, tl, env) puts one scene's motion on `tl`, a paused GSAP timeline that starts at the scene's own frame 0.
   env.onFrame(fn) calls fn(t) for every drawn frame, with t = seconds since the scene's frame 0.
   Every tween is a fromTo at an absolute time, so any frame can be drawn first, last or alone. 30 fps, 120 bpm: 15 frames a beat. */
(function (g) {
  "use strict";
  const F = (n) => n / 30;
  const cut = (at) => Math.max(0, at - 1 / 120); // a hard cut lands a quarter of a frame early, so rounding never moves it to the next frame
  const one = (root, sel) => root.querySelector(sel);
  const all = (root, sel) => Array.from(root.querySelectorAll(sel));

  /* Easing. `soft` lands without a stop you can see, `glide` starts and ends slowly, `spring` goes past its mark by about 5% and settles. */
  const soft = (t) => (t >= 1 ? 1 : 1 - Math.pow(1 - t, 4.2));
  const glide = (t) => { const p = 2.7, a = Math.pow(t, p), b = Math.pow(1 - t, p); return a / (a + b); };
  const spring = (t) => (t >= 1 ? 1 : 1 - Math.exp(-5.4 * t) * Math.cos(5.2 * t) * (1 - t * t * t));

  /* One kind of shape carries the film: four rounded corners. A line, a window, a dot, a card and the two sheets of the logo are all
     that shape, so each of them can turn into any other. For each corner (top left, then clockwise): its point, how far the rounding
     reaches along both edges, how far the control points stay from the corner, and what the logo's own drawing adds to that ideal. */
  const rect = (x, y, w, h, r) => {
    r = Math.min(r, w / 2, h / 2);
    return [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map((p) => p.concat([r, r, 0.4477, 0.4477, 0, 0, 0, 0, 0, 0, 0, 0]));
  };
  const corner = (c, i, all4) => {
    const v = c[i], out = [0, 0, 0, 0, 0, 0, 0, 0];
    [[(i + 3) % 4, v[2], v[4], 0, 2], [(i + 1) % 4, v[3], v[5], 6, 4]].forEach(([j, reach, ctl, end, mid]) => {
      const dx = c[j][0] - v[0], dy = c[j][1] - v[1], len = Math.hypot(dx, dy) || 1, d = Math.min(reach, len / 2);
      out[end] = v[0] + dx / len * d; out[end + 1] = v[1] + dy / len * d;
      out[mid] = v[0] + dx / len * d * ctl; out[mid + 1] = v[1] + dy / len * d * ctl;
    });
    return all4 ? out : out.map((n, k) => n + v[6 + k]);
  };
  const BACK = [[4, 27, 4, 23, 6, 20, 10, 18], [39, 5, 44, 3, 49, 6, 49, 12], [49, 44, 49, 48, 46, 51, 42, 53], [13, 65, 8, 67, 4, 64, 4, 59]];
  const FRONT = [[27, 35, 27, 31, 29, 28, 33, 26], [62, 13, 67, 11, 72, 14, 72, 20], [72, 52, 72, 56, 69, 59, 65, 61], [36, 73, 31, 75, 27, 72, 27, 67]];
  const sheet = (pts, x, y, s) => {
    const P = pts.map((c) => c.map((v, i) => v * s + (i % 2 ? y : x)));
    const shape = P.map((c, i) => { // the corner point is where the two edges beside it would meet
      const p = P[(i + 3) % 4], n = P[(i + 1) % 4], ax = c[0] - p[6], ay = c[1] - p[7], bx = n[0] - c[6], by = n[1] - c[7];
      const t = ((c[6] - c[0]) * by - (c[7] - c[1]) * bx) / (ax * by - ay * bx), X = c[0] + ax * t, Y = c[1] + ay * t;
      return [X, Y, Math.hypot(c[0] - X, c[1] - Y), Math.hypot(c[6] - X, c[7] - Y), 0.4, 0.4, 0, 0, 0, 0, 0, 0, 0, 0];
    });
    return shape.map((v, i) => { const ideal = corner(shape, i, true); return v.slice(0, 6).concat(P[i].map((n, k) => n - ideal[k])); });
  };
  const FULL = rect(-80, -80, 2080, 1240, 0);
  const hex = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
  const mix = (a, b, p) => { const x = hex(a), y = hex(b); return "#" + x.map((v, i) => Math.round(v + (y[i] - v) * p).toString(16).padStart(2, "0")).join(""); };
  const outline = (shape) => shape.map((_, i) => { const n = corner(shape, i).map((v) => v.toFixed(2)); return (i ? "L" : "M") + n[0] + " " + n[1] + "C" + n.slice(2).join(" "); }).join("") + "Z";

  /** Split an element's text into inline-block words and characters. The HTML keeps the plain sentence, so an edit is one word in one place. */
  function split(el, by) {
    const text = el.textContent;
    el.textContent = "";
    const out = [];
    text.split(" ").forEach((word, i, words) => {
      const w = document.createElement("span");
      w.className = "w";
      if (by === "word") { w.textContent = word; out.push(w); }
      else for (const ch of word) {
        const c = document.createElement("span");
        c.className = "c";
        c.textContent = ch;
        w.appendChild(c);
        out.push(c);
      }
      el.appendChild(w);
      if (i < words.length - 1) el.appendChild(document.createTextNode(" "));
    });
    return out;
  }
  /** Split for typing: one span per character, spaces included. */
  function splitTyped(el) {
    const text = el.textContent;
    el.textContent = "";
    return Array.from(text).map((ch) => {
      const c = document.createElement("span");
      c.className = "c";
      c.textContent = ch;
      el.appendChild(c);
      return c;
    });
  }

  function kit(tl, env) {
    const ft = (el, from, to, at) => tl.fromTo(el, from, Object.assign({ immediateRender: at === 0 }, to), at);
    const size = (el) => parseFloat(getComputedStyle(el).fontSize);
    const k = {
      ft,
      /** Out of the picture before frame `a` and from frame `b` on: what is parked off screen or covered is not there. */
      only: (el, a, b) => {
        if (a) { gsap.set(el, { visibility: "hidden" }); tl.set(el, { visibility: "visible" }, cut(F(a))); }
        if (b) tl.set(el, { visibility: "hidden" }, cut(F(b)));
      },
      /** Letters or words rise out of their own line, one after another, behind a mask. */
      reveal: (el, by, at, o) => {
        const v = Object.assign({ dur: 26, stagger: 0.8, ease: soft }, o), parts = split(el, by), h = size(el) * 1.34;
        all(el, ".w").forEach((w) => w.classList.add("m"));
        parts.forEach((p, i) => {
          if (by === "word") { const c = document.createElement("span"); c.className = "c"; c.textContent = p.textContent; p.textContent = ""; p.appendChild(c); parts[i] = c; }
          tl.fromTo(parts[i], { y: h }, { y: 0, duration: F(v.dur), ease: v.ease, immediateRender: true }, F(at + i * v.stagger));
        });
        return parts;
      },
      /** The way out: the same letters leave through the top of the line. */
      leave: (parts, at, o) => {
        const v = Object.assign({ dur: 14, stagger: 0.5 }, o), h = size(parts[0]) * 1.34;
        parts.forEach((p, i) => tl.fromTo(p, { y: 0 }, { y: -h, duration: F(v.dur), ease: "power3.in", immediateRender: false }, F(at + i * v.stagger)));
      },
      /** Fade and move up into place. */
      rise: (el, at, o) => {
        const v = Object.assign({ y: 44, dur: 24, ease: soft }, o);
        gsap.set(el, { opacity: 0 });
        tl.fromTo(el, { opacity: 0, y: v.y }, { opacity: 1, y: 0, duration: F(v.dur), ease: v.ease, immediateRender: true }, F(at));
      },
      fade: (el, at, dur) => tl.fromTo(el, { opacity: 1 }, { opacity: 0, duration: F(dur || 8), ease: "sine.inOut", immediateRender: false }, F(at)),
      /** Grow into place and settle. */
      pop: (el, at, o) => {
        const v = Object.assign({ scale: 0.5, dur: 20 }, o);
        gsap.set(el, { opacity: 0 });
        tl.fromTo(el, { opacity: 0 }, { opacity: 1, duration: F(5), ease: "none", immediateRender: false }, F(at));
        tl.fromTo(el, { scale: v.scale }, { scale: 1, duration: F(v.dur), ease: spring, immediateRender: true }, F(at));
      },
      /** A button goes down and comes back. */
      press: (el, at) => {
        tl.fromTo(el, { scale: 1 }, { scale: 0.86, duration: F(4), ease: "sine.out", immediateRender: false }, F(at));
        tl.fromTo(el, { scale: 0.86 }, { scale: 1, duration: F(16), ease: spring, immediateRender: false }, F(at + 4));
      },
      type: (el, at, per) => {
        const cs = splitTyped(el);
        cs.forEach((c, i) => { gsap.set(c, { opacity: 0 }); tl.set(c, { opacity: 1 }, cut(F(at + i * per))); });
        return at + cs.length * per;
      },
      /** One shape through several states. A step is { at, dur, to, fill, stroke, ease, lag }; `lag` delays each corner by some frames
          (top left, top right, bottom right, bottom left), so the shape stretches towards where it goes and catches up with itself. */
      morph: (el, first, steps, a, b) => {
        const path = one(el, "path"); let shown = "";
        if (a || b) k.only(el, a, b);
        env.onFrame((t) => {
          const f = t * 30; let p = first.to, fill = first.fill, stroke = first.stroke;
          for (const s of steps) {
            if (f <= s.at) break;
            const lag = s.lag || [0, 0, 0, 0], run = s.dur - Math.max.apply(null, lag), e = s.ease || glide, from = p;
            const u = lag.map((l) => e(Math.min(1, Math.max(0, (f - s.at - l) / run))));
            p = s.to.map((v, i) => v.map((n, j) => from[i][j] + (n - from[i][j]) * u[i]));
            const c = Math.min(1, Math.max(0, (u[0] + u[1] + u[2] + u[3]) / 4));
            if (s.fill) fill = c >= 1 ? s.fill : s.via ? (c < 0.5 ? mix(fill, s.via, c * 2) : mix(s.via, s.fill, c * 2 - 1)) : mix(fill, s.fill, c);
            if (s.stroke) stroke = c >= 1 ? s.stroke : mix(stroke, s.stroke, c);
            if (c < 1) break;
          }
          const d = outline(p), now = d + fill + stroke;
          if (now === shown) return;
          shown = now;
          path.setAttribute("d", d); path.setAttribute("fill", fill);
          if (stroke) path.setAttribute("stroke", stroke);
        });
      },
    };
    return k;
  }

  const scenes = {};
  const C = { blue: "#4a70f0", sky: "#81d4ff", mark: "#2251ff", paper: "#f6f8ff", ice: "#e6edff", ink: "#111a3d", yellow: "#ffd76e", white: "#ffffff", studio: "#101116", rival: "#de7246" };

  /* 1. The headline. One shape: the line under it opens into a browser window, shuts to the full stop, and opens into the next scene. */
  scenes.hook = (root, tl, env, k) => {
    const $ = (s) => one(root, s);
    k.ft($(".sheet-a"), { x: 110, y: 40, rotation: -5 }, { x: -110, y: -30, rotation: 4, duration: F(195), ease: "sine.inOut" }, 0);
    k.ft($(".sheet-b"), { x: 40, y: 150, rotation: -3 }, { x: -140, y: 20, rotation: 6, duration: F(195), ease: "sine.inOut" }, 0);
    k.rise($(".tag-open"), 0, { y: 30 });
    const l1 = k.reveal($(".l1"), "char", 3, { stagger: 1.3, dur: 28, ease: spring }), l2 = k.reveal($(".l2"), "char", 17, { stagger: 1.6, dur: 28, ease: spring });
    k.rise($(".tag-close"), 40, { y: 24, dur: 16 });
    k.fade($(".tag"), 60, 8); k.fade($(".tag-close"), 60, 8);
    k.leave(l1, 60, { stagger: 0.7 }); k.leave(l2, 63, { stagger: 0.7 });
    k.only($(".one"), 0, 86); k.only($(".two"), 76, 0);
    const line = rect(136, 892, 884, 26, 13), win = rect(572, 112, 1200, 412, 44), dot = rect(876.1, 691.4, 71.1, 70.8, 35.6);
    k.morph($(".q1"), { to: rect(136, 892, 26, 26, 13), fill: C.yellow }, [
      { at: 34, dur: 22, to: line, lag: [0, 0, 0, 0] },
      { at: 64, dur: 28, to: win, fill: C.white, lag: [2, 0, 1, 3] },
      { at: 101, dur: 21, to: dot, fill: C.yellow, lag: [1, 3, 2, 0] },
    ], 33, 160);
    k.morph($(".q2"), { to: dot, fill: C.yellow }, [
      { at: 154, dur: 6, to: rect(881, 696, 61, 61, 31), ease: (t) => Math.sin(t * Math.PI / 2) },
      { at: 160, dur: 20, to: FULL, fill: C.paper, lag: [1, 0, 1, 2] },
    ], 154, 0);
    all(root, ".two i").forEach((el, i) => { k.pop(el, 84 + i * 2, { scale: 0.2 }); k.fade(el, 100, 5); });
    k.reveal($(".n1"), "char", 77, { stagger: 1.4, ease: spring });
    const word = k.reveal($(".n2"), "char", 78, { stagger: 1.2 });
    word.forEach((c, i) => tl.fromTo(c, { color: C.blue }, { color: C.white, duration: F(9), ease: "sine.inOut", immediateRender: true }, F(103 + i * 0.8)));
    k.ft($(".n2"), { x: 0 }, { x: -80, duration: F(26), ease: glide }, F(100));
    k.reveal($(".n3"), "char", 104, { stagger: 1.2 });
    k.rise($(".own"), 116, { y: 36 });
  };

  /* 2. The measured numbers. The panel opens out of a line and, at the end, takes the screen into the next scene. */
  scenes.speed = (root, tl, env, k) => {
    const $ = (s) => one(root, s), panel = rect(950, 92, 850, 800, 36), line = (t) => t;
    const nums = all(root, ".num span"), secs = nums.map((el) => Number(el.getAttribute("data-to"))), last = Math.max(...secs);
    const GO = 40, RUN = 98, end = secs.map((v) => GO + RUN * v / last); // one clock for both: the slower render takes RUN frames, the other its share of them
    const track = [rect(950, 464, 850, 96, 28), rect(950, 754, 850, 96, 28)], thin = [rect(950, 507, 850, 10, 5), rect(950, 797, 850, 10, 5)];
    k.reveal($(".h"), "char", 3, { stagger: 0.9 });
    k.rise($(".sub"), 14);
    k.rise($(".stat-a"), 16, { y: 60 }); k.rise($(".stat-b"), 20, { y: 60 });
    k.morph($(".q1"), { to: thin[0], fill: "#e1e9fc", stroke: "#e1e9fc" }, [
      { at: 14, dur: 20, to: track[0], lag: [0, 1, 2, 1] },
      { at: 154, dur: 26, to: panel, fill: C.white, stroke: "#dfe7fb", lag: [1, 0, 2, 3] },
      { at: 260, dur: 24, to: FULL, fill: C.ink, via: C.blue, stroke: C.ink, lag: [2, 0, 0, 2] },
    ], 0, 0);
    k.morph($(".q2"), { to: thin[1], fill: "#e1e9fc" }, [{ at: 18, dur: 20, to: track[1], lag: [0, 1, 2, 1] }], 0, 166);
    [".q1", ".q2"].forEach((c, i) => tl.fromTo($(c), { opacity: 0 }, { opacity: 1, duration: F(8), ease: "none", immediateRender: true }, F(10 + i * 4)));
    k.fade($(".q2"), 154, 12);
    nums.forEach((el, i) => {
      const id = "ab"[i], sel = ".s" + id, pct = $(".pct" + sel);
      let shown = null, part = null;
      env.onFrame((t) => {
        const clock = Math.max(0, t * 30 - GO) / RUN * last, now = Math.min(secs[i], clock).toFixed(1), p = Math.floor(Math.min(1, clock / secs[i] + 1e-6) * 100) + "%";
        if (now !== shown) el.textContent = shown = now;
        if (p !== part) pct.textContent = part = p;
      });
      k.rise($(".run" + sel), 28 + i * 4, { y: 20 }); k.rise(pct, 30 + i * 4, { y: 20 });
      k.fade($(".run" + sel), end[i] - 4, 4); k.pop($(".done" + sel), end[i], { scale: 0.6 });
      k.fade($(".done" + sel), 148, 8); k.fade(pct, 148, 8);
      // the bar runs with the clock; afterwards it is the first bar of the chart
      const bar = $(i ? ".is-b.bar" : ".is-a.bar"), y = track[i][0][1];
      k.morph($(".r-" + id), { to: rect(950, y, 0.5, 96, 28), fill: i ? C.rival : C.blue }, [
        { at: GO, dur: end[i] - GO, to: track[i], ease: line },
        { at: 154, dur: 26, to: rect(1143, i ? 304 : 264, parseFloat(bar.style.width), 38, 5), lag: [1, 0, 0, 1] },
      ], GO, 181);
    });
    k.rise($(".ptitle"), 168, { y: 24 }); k.rise($(".leg"), 171, { y: 24 });
    k.ft($(".base"), { scaleY: 0 }, { scaleY: 1, duration: F(20), ease: soft, immediateRender: true }, F(168));
    all(root, ".cat").forEach((el, i) => k.rise(el, 170 + i * 2, { y: 20 }));
    all(root, ".bar").forEach((el, i) => {
      if (i < 2) k.only(el, 181, 0);
      else k.ft(el, { scaleX: 0 }, { scaleX: 1, duration: F(26), ease: soft, immediateRender: true }, F(170 + i * 1.6));
      tl.fromTo(el, { scaleX: 1 }, { scaleX: 0, duration: F(14), ease: "power3.in", immediateRender: false }, F(246 + i * 0.6));
    });
    all(root, ".val").forEach((el, i) => { k.rise(el, 180 + i * 1.6, { y: 0, dur: 10 }); k.fade(el, 244 + i * 0.6, 7); });
    [".ptitle", ".leg", ".base"].forEach((c) => k.fade($(c), 250, 10));
    all(root, ".cat").forEach((el) => k.fade(el, 250, 10));
    k.rise($(".foot"), 60);
    [".h", ".sub", ".stat-a", ".stat-b", ".foot"].forEach((c) => k.fade($(c), 262, 10));
  };

  /* 3. One word changes; one scene and its two joints are rendered again. Then the picture goes into the next clip. */
  scenes.edit = (root, tl, env, k) => {
    const $ = (s) => one(root, s);
    const h = k.reveal($(".h"), "char", 4, { stagger: 0.8 }), old = k.reveal($(".old"), "char", 14, { stagger: 0.8 });
    k.morph($(".q1"), { to: rect(760, 706, 400, 8, 4), fill: "#2a3050", stroke: "#2a3050" }, [
      { at: 12, dur: 26, to: rect(121, 553, 1678, 314, 32), fill: C.studio, stroke: "#262a3a", lag: [0, 2, 3, 1] },
    ], 0, 0);
    tl.fromTo($(".q1"), { opacity: 0 }, { opacity: 1, duration: F(6), ease: "none", immediateRender: true }, F(9));
    all(root, ".rul").forEach((el, i) => k.rise(el, 26 + i, { y: 10, dur: 14 }));
    all(root, ".clip").forEach((el, i) => k.rise(el, 26 + i * 2.5, { y: 46 }));
    all(root, ".joint").forEach((el, i) => k.pop(el, 40 + i * 2.5, { scale: 0.2 }));
    // the old word rolls out of the line, the new one rolls in
    k.ft($(".strike"), { scaleX: 0 }, { scaleX: 1, duration: F(12), ease: glide, immediateRender: true }, F(34));
    tl.fromTo($(".strike"), { opacity: 1 }, { opacity: 0, duration: F(8), ease: "sine.in", immediateRender: false }, F(46));
    k.leave(old, 45, { stagger: 0.9, dur: 13 });
    k.reveal($(".new"), "char", 52, { stagger: 1.4, ease: spring });
    k.rise($(".cmd"), 60, { y: 30 });
    k.type($(".cmd .ty"), 67, 1);
    k.rise($(".cmdnote"), 96, { y: 0 });
    // Enter is pressed on beat 7
    k.pop($(".ring"), 105, { scale: 1.12 });
    gsap.set($(".sweep"), { opacity: 0 });
    tl.set($(".sweep"), { opacity: 1 }, cut(F(105)));
    k.ft($(".sweep"), { scaleX: 1 }, { scaleX: 0, duration: F(32), ease: glide }, F(107));
    all(root, ".joint div").forEach((el, i) => k.pop(el, 112 + i * 10, { scale: 0.2 }));
    all(root, ".reused").forEach((el, i) => k.rise(el, 110 + i * 3, { y: 14, dur: 16 }));
    k.rise($(".again"), 134, { y: 14, dur: 16 });
    const end = k.reveal($(".end"), "word", 142, { stagger: 2.4 });
    // the wait after the edit, on one clock again
    k.rise($(".re-a"), 146, { y: 40 }); k.rise($(".re-b"), 150, { y: 40 });
    const nums = all(root, ".re span"), secs = nums.map((el) => Number(el.getAttribute("data-to"))), last = Math.max(...secs);
    nums.forEach((el, i) => {
      let shown = null;
      env.onFrame((t) => { const now = Math.min(secs[i], Math.max(0, t * 30 - 156) / 48 * last).toFixed(1); if (now !== shown) el.textContent = shown = now; });
    });
    k.fade($(".re-a"), 248, 8); k.fade($(".re-b"), 248, 8);
    // into the clip: its little cards are the next scene's cards
    k.fade($(".cmd"), 252, 10); k.fade($(".cmdnote"), 252, 10);
    k.leave(end, 250, { stagger: 0.5 });
    [[".z-bg", FULL, [2, 0, 0, 2], C.ice], [".z-stage", rect(110, 64, 1100, 752, 32), [1, 0, 1, 2], C.studio], [".z-notes", rect(1250, 64, 560, 452, 32), [1, 0, 1, 2], C.studio], [".z-frame", rect(142, 142, 1036, 583, 16), [1, 0, 1, 2], C.blue]].forEach(([sel, to, lag, fill]) => {
      const v = $(sel).getAttribute("data-from").split(",").map(Number);
      k.morph($(sel), { to: rect(v[0], v[1], v[2], v[3], v[4]), fill }, [{ at: 256, dur: 28, to, lag }], 256, 0);
    });
  };

  /* 4. A note on a frame, an agent, a revision. The cards are pieces of Mosio Studio, close up. */
  scenes.agents = (root, tl, env, k) => {
    const $ = (s) => one(root, s);
    [".tb", ".lane", ".ftitle-in", ".notes .serif", ".box"].forEach((c, i) => k.rise($(c), 2 + i * 3, { y: 18, dur: 20 }));
    // the note: a box on the frame, a line in the composer, sent on frame 75
    k.ft($(".mk"), { strokeDashoffset: 1000 }, { strokeDashoffset: 0, duration: F(22), ease: glide }, F(26));
    tl.set($(".ph"), { opacity: 0 }, cut(F(46)));
    k.type($(".box .ty"), 46, 1);
    k.press($(".send"), 74);
    tl.set($(".box .ty"), { opacity: 0 }, cut(F(78)));
    k.ft($(".ph"), { opacity: 0 }, { opacity: 1, duration: F(8), ease: "none" }, F(78));
    k.rise($(".note"), 78, { y: 200, dur: 26 });
    k.pop($(".pin"), 82, { scale: 0.1 });
    // the answer, on beat 10: the title grows, the box leaves
    k.fade($(".mark"), 142, 8);
    k.ft($(".ftitle"), { scale: 0.42 }, { scale: 1, duration: F(32), ease: spring, immediateRender: true }, F(148));
    k.rise($(".reply"), 180, { y: 60 });
    k.pop($(".ok"), 195, { scale: 0.7 });
    k.ft($(".pin"), { backgroundColor: C.yellow }, { backgroundColor: "#6fdca4", duration: F(12), ease: "none" }, F(195));
    k.ft($(".chip .v1"), { y: 0, opacity: 1 }, { y: -26, opacity: 0, duration: F(10), ease: "power2.in" }, F(174));
    k.rise($(".chip .v2"), 182, { y: 26, dur: 16 });
    // the revision
    k.rise($(".vers"), 228, { y: 110, dur: 28 });
    k.press($(".undo"), 298);
    // captions: one word a time on the eighth notes; the word being said is blue
    [[".cap-1", 30, 80], [".cap-2", 90, 222], [".cap-3", 240, 314], [".cap-4", 330, 402]].forEach(([sel, from, out]) => {
      const el = $(sel), words = split(el, "word");
      words.forEach((w, i) => {
        const at = from + i * 7.5;
        gsap.set(w, { opacity: 0, color: C.blue });
        tl.fromTo(w, { opacity: 0 }, { opacity: 1, duration: F(5), ease: "none", immediateRender: false }, F(at));
        tl.fromTo(w, { y: 34 }, { y: 0, duration: F(14), ease: soft, immediateRender: true }, F(at));
        tl.fromTo(w, { color: C.blue }, { color: C.ink, duration: F(6), ease: "none", immediateRender: false }, F(at + 7.5));
      });
      k.fade(el, out, 8);
    });
    // the list of versions opens into its history: a second line of work leaves main and comes back into it
    k.fade($(".vers .serif"), 304, 8); k.fade($(".r1"), 304, 8); k.fade($(".r2"), 304, 8);
    k.morph($(".z-vers"), { to: rect(1250, 548, 560, 268, 32), fill: C.studio }, [{ at: 312, dur: 24, to: rect(110, 64, 1700, 752, 32), lag: [0, 2, 3, 1] }], 312, 336);
    k.only($(".vers"), 0, 312); k.only($(".stage"), 0, 336); k.only($(".notes"), 0, 336); k.only($(".graph"), 336, 410);
    k.rise($(".graph .serif"), 336, { y: 24, dur: 18 }); k.rise($(".exp"), 340, { y: 24, dur: 18 }); k.rise($(".tag-main"), 336, { y: 24, dur: 18 });
    k.ft($(".w-main"), { strokeDashoffset: 1300 }, { strokeDashoffset: 0, duration: F(34), ease: glide }, F(337));
    k.ft($(".w-take"), { strokeDashoffset: 1000 }, { strokeDashoffset: 0, duration: F(26), ease: glide }, F(350));
    [[".nd-1", ".lb-1", 341], [".nd-2", ".lb-2", 348], [".nd-3", ".lb-3", 357], [".nd-t", ".tag-take", 361], [".nd-m", ".lb-4", 373]].forEach(([dot, label, at]) => { k.pop($(dot), at, { scale: 0.2 }); k.rise($(label), at + 2, { y: 20, dur: 18 }); });
    k.rise($(".cmd"), 352, { y: 30, dur: 20 });
    // out: the panel becomes the dark of the next scene, the two ends of the merge become the two sheets of the logo
    [".graph .serif", ".exp", ".wire", ".tag-main", ".tag-take", ".nd-1", ".nd-2", ".nd-3", ".lb-1", ".lb-2", ".lb-3", ".lb-4", ".cmd"].forEach((c) => k.fade($(c), 401, 8));
    k.morph($(".z-stage"), { to: rect(110, 64, 1700, 752, 32), fill: C.studio }, [{ at: 410, dur: 24, to: FULL, fill: C.ink, lag: [1, 3, 2, 0] }], 410, 0);
    k.morph($(".z-back"), { to: rect(1188, 258, 44, 44, 22), fill: C.yellow }, [{ at: 410, dur: 25, to: sheet(BACK, 923, 383, 3.6), fill: C.sky, via: "#e8f3ff", lag: [2, 1, 0, 2] }], 410, 0);
    k.morph($(".z-front"), { to: rect(1556, 470, 68, 68, 34), fill: C.mark }, [{ at: 410, dur: 25, to: sheet(FRONT, 923, 383, 3.6), fill: C.mark, lag: [2, 0, 1, 2] }], 410, 0);
  };

  /* 5. What the engine does with a frame: only the part that moves is drawn. Then two particle bursts on canvas. */
  scenes.engine = (root, tl, env, k) => {
    const $ = (s) => one(root, s), at = (x, y, s) => ({ x, y, scale: s });
    const a = [k.reveal($(".a1"), "char", 8, { stagger: 0.8 }), k.reveal($(".a2"), "char", 15, { stagger: 0.8 }), k.reveal($(".a3"), "char", 22, { stagger: 0.8 })];
    k.rise($(".say-1 .t3"), 46);
    k.rise($(".demo"), 8, { y: 0, dur: 20 });
    all(root, ".kept").forEach((el, i) => k.pop(el, 34 + i * 4, { scale: 0.8 }));
    k.pop($(".rect"), 18, { scale: 1.16 }); k.rise($(".lab"), 24, { y: 20, dur: 14 });
    // the mark goes there, comes back, and grows into the big one; its two sheets part and shut on frame 135
    const M = $(".mover");
    gsap.set(M, { transformOrigin: "0 0" });
    [[0, 26, at(0, 0, 1), at(0, 0, 1)], [26, 42, at(0, 0, 1), at(520, -30, 1)], [68, 38, at(520, -30, 1), at(80, 4, 1)], [106, 29, at(80, 4, 1), at(112, -160, 2.28)]].forEach(([s, d, from, to]) => {
      if (s) tl.fromTo(M, from, Object.assign({ duration: F(d), ease: glide, immediateRender: s === 26 }, to), F(s));
    });
    tl.fromTo(M, at(112, -160, 2.28), Object.assign({ duration: F(28), ease: spring, immediateRender: false }, at(89, -180, 2.4)), F(135));
    [[".half-a", -20, -12], [".half-b", 20, 12]].forEach(([sel, x, y]) => {
      tl.fromTo($(sel), { x: 0, y: 0 }, { x, y, duration: F(18), ease: "sine.inOut", immediateRender: false }, F(108));
      tl.fromTo($(sel), { x, y }, { x: 0, y: 0, duration: F(9), ease: "power3.in", immediateRender: false }, F(126));
    });
    k.fade($(".rect"), 100, 8); k.fade($(".lab"), 100, 8); k.fade($(".demo"), 104, 14);
    a.forEach((p, i) => k.leave(p, 104 + i * 3)); k.fade($(".say-1 .t3"), 102, 10);
    // a canvas with nothing on it is taken out of the picture
    k.only($(".fx-sparks"), 135, 182); k.only($(".fx-confetti"), 195, 294);
    g.MosioPrims.sparks(tl, $(".fx-sparks"), { at: F(135), origin: [70, 50], count: 260, angle: 0, spread: 360, speed: 2300, gravity: 1500, life: 1.1, size: 6, trail: 0.045, seed: 7, colors: ["--accent", "--text", "--main"] });
    g.MosioPrims.confettiBurst(tl, $(".fx-confetti"), { at: F(195), origin: [70, 88], count: 420, angle: -90, spread: 110, speed: 2700, gravity: 1300, life: 3.2, size: 22, seed: 11, colors: ["--accent", "--main", "--text", "--brand"] });
    k.reveal($(".t1"), "char", 134, { ease: spring }); k.reveal($(".t2"), "char", 144, { ease: spring });
    k.rise($(".t4"), 168);
    // out: one sheet becomes the paper of the next scene, the other its terminal
    k.only(M, 0, 292);
    k.morph($(".z-back"), { to: sheet(BACK, 1012, 203, 8.64), fill: C.sky }, [{ at: 292, dur: 22, to: FULL, fill: C.paper, lag: [1, 0, 1, 2] }], 292, 0);
    k.morph($(".z-front"), { to: sheet(FRONT, 1012, 203, 8.64), fill: C.mark }, [{ at: 292, dur: 23, to: rect(120, 356, 1680, 132, 32), fill: C.ink, lag: [0, 1, 2, 1] }], 292, 0);
  };

  /* 6. Bring your project, then the logo: the two project cards fold into its two sheets. */
  scenes.outro = (root, tl, env, k) => {
    const $ = (s) => one(root, s);
    const h = k.reveal($(".h"), "char", 6, { stagger: 0.7 });
    k.rise($(".term .p"), 10, { y: 0, dur: 12 });
    const end = k.type($(".term .ty"), 26, 1); // 40 characters: Enter on frame 66
    const cardA = rect(120, 580, 620, 330, 32), cardB = rect(1000, 580, 800, 330, 32), edge = "#dfe7fb";
    k.morph($(".q-a"), { to: rect(180, 640, 120, 60, 30), fill: C.white, stroke: edge }, [
      { at: 22, dur: 26, to: cardA, lag: [0, 1, 2, 1] },
      { at: 154, dur: 26, to: sheet(BACK, 430.7, 279.8, 4.039), fill: C.sky, stroke: C.sky, lag: [1, 0, 1, 2] },
    ], 22, 180);
    k.morph($(".q-b"), { to: rect(930, 730, 30, 30, 15), fill: C.blue, stroke: C.blue }, [
      { at: end + 8, dur: 26, to: cardB, fill: C.white, stroke: edge, lag: [0, 2, 2, 0] },
      { at: 154, dur: 26, to: sheet(FRONT, 430.7, 279.8, 4.039), fill: C.white, stroke: C.white, lag: [0, 2, 3, 1] },
    ], end + 8, 180);
    k.rise($(".file-a .ft"), 40, { y: 20 }); k.rise($(".file-a .fl"), 44, { y: 20 });
    k.only($(".arrow"), end + 1, 0);
    k.ft($(".aw"), { strokeDasharray: 260, strokeDashoffset: 260 }, { strokeDasharray: 260, strokeDashoffset: 0, duration: F(14), ease: soft }, F(end + 1));
    k.rise($(".file-b .ft"), end + 20, { y: 20 });
    all(root, ".file-b .fl").forEach((el, i) => k.rise(el, end + 25 + i * 5, { y: 20 }));
    k.rise($(".imp"), end + 40, { y: 20 }); k.fade($(".imp"), 145, 8);
    k.fade($(".file-a"), 145, 8); k.fade($(".file-b"), 145, 8); k.fade($(".arrow"), 145, 8); k.fade($(".term"), 146, 7);
    k.leave(h, 145, { stagger: 0.3 });
    [".h", ".term", ".file-a", ".file-b", ".arrow", ".imp"].forEach((sel) => k.only($(sel), 0, 172));
    k.morph($(".q-term"), { to: rect(120, 356, 1680, 132, 32), fill: C.ink }, [{ at: 150, dur: 24, to: FULL, fill: C.blue, lag: [1, 0, 1, 2] }], 0, 188);
    k.only($(".panel"), 174, 0);
    k.ft($(".panel .tint"), { opacity: 0 }, { opacity: 1, duration: F(14), ease: "sine.inOut", immediateRender: true }, F(174));
    k.only($(".logo"), 180, 0);
    k.ft($(".sheets"), { scale: 0.94, transformOrigin: "13% 50%" }, { scale: 1, duration: F(26), ease: spring, immediateRender: true }, F(180));
    all(root, ".lt").forEach((el, i) => {
      gsap.set(el, { opacity: 0 });
      tl.fromTo(el, { opacity: 0 }, { opacity: 1, duration: F(8), ease: "none", immediateRender: false }, F(181 + i * 2));
      tl.fromTo(el, { x: -90 }, { x: 0, duration: F(26), ease: soft, immediateRender: true }, F(181 + i * 2));
    });
    k.rise($(".tagl"), 200); k.rise($(".npm"), 210); k.rise($(".fine"), 220, { y: 24 });
  };

  g.Film = {
    build(name, root, tl, env) { scenes[name](root, tl, env, kit(tl, env)); return tl; },
  };
})(window);
