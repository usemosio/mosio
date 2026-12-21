// mosio.js: composable scene primitives on a paused GSAP timeline, served built in at /_lib/mosio/mosio.min.js.
//
// A scene loads GSAP first, then this file. It is part of the engine: mosio.json "libraries" does not list it.
//
//   <script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
//   <script src="/_lib/mosio/mosio.min.js"></script>
//
// Every primitive adds to YOUR timeline (`gsap.timeline({ paused: true })`, registered with __mosio.timeline(tl)) and
// takes the same overrides: `duration`, `ease` (any GSAP ease name or function) and `offset` (seconds added to the time
// it is given). Plain `tl.to(...)` tweens mix freely with them. Each one is a pure function of the timeline's time: no
// wall clock, no Math.random, no state carried from one frame to the next, so any frame renders the same alone or in
// order. The per-frame work runs from the timeline's onUpdate (use Mosio.onFrame(tl, fn) for your own, not
// tl.eventCallback("onUpdate"), which would replace it).
//
//   Mosio.captions(script, opts)          reading clock: word times from the script, at("word") returns one
//     .render(tl, el, opts)               word-by-word lines (one pre-laid line per state) or kinetic words
//   Mosio.camera(tl, opts)                focus point + zoom over parallax layers; `sceneStart` hands one camera
//     .to / .pushIn / .pullBack / .pan /  path from scene to scene
//     .drift / .shake / .keys, .view(t), .toScreen(x, y), .end()
//   Mosio.counter(tl, el, opts, t)        a number counting to an exact value, formatted per locale (counters, HUDs)
//   Mosio.spring(tl, targets, vars, t)    tl.to with a damped-spring ease and its settle time as the duration
//   Mosio.spring.ease(opts)               { ease, duration } for any tween
//   Mosio.safe(opts)                      the safe zone of this frame size (9:16, 16:9, 4:5, 1:1) as a box
//   Mosio.ease                            named eases ("mosio.land", "mosio.move", ...), registered with GSAP
//   Mosio.monotone(keys)                  monotone cubic track through [t, v...] keys (no overshoot)
//   Mosio.onFrame(tl, fn)                 fn(t) on every frame the timeline renders
//   Mosio.readableOn(hex)                 black or white text, whichever reads on that colour
(function (g) {
  "use strict";
  const VERSION = "0.1.0";
  if (g.Mosio && g.Mosio.version === VERSION) return;
  const Mosio = g.Mosio || {};

  // ---------- small shared pieces ----------
  const fps = () => (g.__mosio && g.__mosio.fps) || 30;
  const snap = (t) => Math.round(t * fps()) / fps();
  const clamp01 = (v) => (v < 0 ? 0 : v > 1 ? 1 : v);
  const lerp = (a, b, u) => a + (b - a) * u;
  const r2 = (v) => Math.round(v * 100) / 100;
  const gsapOf = () => {
    if (!g.gsap) throw new Error("E_MOSIO_GSAP: load /_lib/gsap@3.15.1/gsap.min.js before /_lib/mosio/mosio.min.js");
    return g.gsap;
  };
  // ---------- ease presets ----------
  // Named for what a move does, the same roles the runtime's opt-in role eases use. Each is registered with GSAP as
  // "mosio.<name>", so a plain tween can say ease: "mosio.land"; Mosio.ease.<name> is the GSAP ease string it stands for.
  const EASE = {
    land: "power3.out", //       an entrance settling into place
    launch: "power2.in", //      an exit leaving
    move: "power2.inOut", //     a move from one place to another
    camera: "power3.inOut", //   a big camera move arriving on its word
    drift: "none", //            a slow linear drift during a hold
    overshoot: "back.out(1.6)", // a pop that passes its mark and comes back
    snap: "expo.out", //         fast start, long soft landing (bars, wipes)
    breathe: "sine.inOut", //    a loop that swells and settles
  };
  let registered = false;
  const registerEases = () => {
    if (registered || !g.gsap || !g.gsap.registerEase) return;
    registered = true;
    for (const k in EASE) g.gsap.registerEase("mosio." + k, g.gsap.parseEase(EASE[k]));
  };
  const easeOf = (e, fallback) => {
    registerEases();
    if (typeof e === "function") return e;
    if (e && EASE[e]) e = EASE[e];
    return gsapOf().parseEase(e || fallback) || gsapOf().parseEase(fallback);
  };
  const all = (t) => {
    if (!t) return [];
    if (typeof t === "string") return Array.from(document.querySelectorAll(t));
    if (t.nodeType === 1) return [t];
    return Array.from(t).filter((x) => x && x.nodeType === 1);
  };
  const one = (t, what) => {
    const el = all(t)[0];
    if (!el) throw new Error(`E_MOSIO_TARGET: ${what}: ${typeof t === "string" ? JSON.stringify(t) : "the target"} matches no element`);
    return el;
  };
  // Seconds on `tl` for a GSAP position (number, label, "<", ">", "+=1"); numbers pass through untouched.
  const at = (tl, p) => {
    if (typeof p === "number") return p;
    if (p == null) return 0;
    tl.set({}, {}, p);
    return tl.recent().startTime();
  };
  // Keep `tl` at least `t` long, so its playhead (and the frame hooks) reach `t`.
  const reach = (tl, t) => {
    if (t > tl.duration()) tl.set({}, {}, t);
  };

  // ---------- frame hooks ----------
  const HOOKS = new WeakMap();
  /** Calls fn(t) with the timeline's time on every render (any seek, forward or back) and once now. */
  function onFrame(tl, fn) {
    let h = HOOKS.get(tl);
    if (!h) {
      h = { fns: [], prev: tl.eventCallback("onUpdate") };
      HOOKS.set(tl, h);
      tl.eventCallback("onUpdate", function () {
        const t = tl.time();
        for (const f of h.fns) f(t);
        if (h.prev) h.prev.apply(this, arguments);
      });
    }
    h.fns.push(fn);
    fn(tl.time());
    return fn;
  }

  // ---------- monotone cubic track (Fritsch-Carlson) ----------
  /** keys: [[t, v], ...] or [[t, a, b, ...], ...]; returns f(t) -> v (or [a, b, ...]), flat outside the keys. */
  function monotone(keys) {
    const K = keys.slice().sort((a, b) => a[0] - b[0]);
    const ch = K[0].length - 1;
    const one = (j) => {
      const n = K.length, x = K.map((k) => k[0]), y = K.map((k) => k[j]), d = [], m = new Array(n).fill(0);
      for (let i = 0; i < n - 1; i++) d.push((y[i + 1] - y[i]) / (x[i + 1] - x[i] || 1e-9));
      for (let i = 1; i < n - 1; i++) m[i] = d[i - 1] * d[i] <= 0 ? 0 : (d[i - 1] + d[i]) / 2;
      for (let i = 0; i < n - 1; i++) {
        if (!d[i]) { m[i] = m[i + 1] = 0; continue; }
        const a = m[i] / d[i], b = m[i + 1] / d[i], s = a * a + b * b;
        if (s > 9) { const k = 3 / Math.sqrt(s); m[i] = k * a * d[i]; m[i + 1] = k * b * d[i]; }
      }
      return (t) => {
        if (t <= x[0]) return y[0];
        if (t >= x[n - 1]) return y[n - 1];
        let i = 0;
        while (t > x[i + 1]) i++;
        const h = x[i + 1] - x[i], u = (t - x[i]) / h, u2 = u * u, u3 = u2 * u;
        return (2 * u3 - 3 * u2 + 1) * y[i] + (u3 - 2 * u2 + u) * h * m[i] + (-2 * u3 + 3 * u2) * y[i + 1] + (u3 - u2) * h * m[i + 1];
      };
    };
    const fs = Array.from({ length: ch }, (_, j) => one(j + 1));
    return ch === 1 ? fs[0] : (t) => fs.map((f) => f(t));
  }

  // ---------- captions: the reading clock ----------
  const SENTENCE_END = /[.?!…]["')\]]*$/;
  // "Kenapa sarang lebah *{segi enam?}" -> ["Kenapa", "sarang", "lebah", "*segi enam?"]; arrays pass through.
  const tokens = (phrase) => {
    if (Array.isArray(phrase)) return phrase.map(String);
    const out = [], re = /(\*?)\{([^}]*)\}|(\S+)/g;
    let m;
    while ((m = re.exec(String(phrase)))) out.push(m[3] !== undefined ? m[3] : m[1] + m[2]);
    return out;
  };
  const norm = (s) => String(s).replace(/\u00a0/g, " ").trim();
  const loose = (s) => norm(s).toLowerCase().replace(/[.,!?;:…"'()\[\]]+$/g, "");

  /**
   * Word times from the script at reading pace. `script` is a list of phrases (a string, or a list of words; `*` marks
   * the key word, `{two words}` keeps words together). Times are snapped to whole frames.
   * opts: start 0.2, wps 2.5 (words per second), longWord 9 / longExtra 0.1 (a long word adds time), keyHold 0.25
   * (after a key word), gap 0.3 between phrases, sentenceGap 0.4 after . ? !, minPhrase 1.2 (shortest time on screen).
   */
  function captions(script, opts) {
    const o = Object.assign({ start: 0.2, wps: 2.5, longWord: 9, longExtra: 0.1, keyHold: 0.25, gap: 0.3, sentenceGap: 0.4, minPhrase: 1.2 }, opts);
    const words = [], phrases = [];
    let t = o.start + (o.offset || 0);
    for (const raw of script) {
      const p = { index: phrases.length, a: words.length, b: words.length - 1, key: -1, t0: snap(t), t1: 0 };
      for (const tok of tokens(raw)) {
        const key = tok.startsWith("*"), text = norm(key ? tok.slice(1) : tok);
        if (!text) continue;
        if (key) p.key = words.length;
        words.push({ index: words.length, text, t: snap(t), key, phrase: p.index });
        t += text.split(/\s+/).length / o.wps + (text.length > o.longWord ? o.longExtra : 0) + (key ? o.keyHold : 0);
      }
      p.b = words.length - 1;
      if (p.b < p.a) continue;
      t = Math.max(t, p.t0 + o.minPhrase) + (SENTENCE_END.test(words[p.b].text) ? o.sentenceGap : o.gap);
      phrases.push(p);
    }
    phrases.forEach((p, i) => (p.t1 = i + 1 < phrases.length ? phrases[i + 1].t0 : snap(t)));
    const end = snap(t);
    /** The time of `text` (its n-th occurrence). A word that is not in the script throws, so a typo never lands silently at 0. */
    const find = (text, n = 0) => {
      let hits = words.filter((w) => w.text === norm(text));
      if (!hits.length) hits = words.filter((w) => loose(w.text) === loose(text));
      const w = hits[n];
      if (!w) throw new Error(`E_CAPTION_WORD: no word ${JSON.stringify(text)}${n ? " #" + n : ""} in the captions (words: ${words.map((x) => x.text).join(" | ")})`);
      return w;
    };
    const api = {
      words, phrases, end,
      at: (text, n = 0) => find(text, n).t,
      word: find,
      /** The time `seconds` after a word: at("word") + seconds. */
      after: (text, seconds = 0, n = 0) => find(text, n).t + seconds,
      render: (tl, el, ro) => renderCaptions(tl, el, api, ro),
    };
    return api;
  }

  /**
   * Word-by-word lines in `el`: one line per reveal state, swapped on the word's frame (a line never reflows when a word
   * turns bold). The newest word rises from `from` to full opacity over `rise` seconds; earlier words stay plain; the
   * phrase hard-cuts `cut` seconds before the next one. Classes: line `lineClass`, word `wordClass`, the newest word
   * and the key word also `onClass`, the key word `keyClass`. onKey(span, word, t) decorates the key word of each state
   * (a selection box, an underline); onLine(line, phrase, k) anything else.
   */
  function renderCaptions(tl, el, cap, ro) {
    const F = 1 / fps();
    const o = Object.assign({ mode: "lines", rise: 3 * F, from: 0.25, cut: 3 * F, end: null, lineClass: "mosio-cap-line", wordClass: "mosio-cap-word", onClass: "on", keyClass: "key", textClass: "mosio-cap-text" }, ro);
    const box = one(el, "captions.render");
    if (o.mode === "kinetic") return kinetic(tl, box, cap, o, F);
    const W = cap.words, lines = [];
    cap.phrases.forEach((p, pi) => {
      const last = pi + 1 === cap.phrases.length;
      const out = last ? (o.end == null ? Infinity : o.end) : W[cap.phrases[pi + 1].a].t - o.cut;
      for (let k = p.a; k <= p.b; k++) {
        const line = box.appendChild(document.createElement("div"));
        line.className = o.lineClass;
        line.style.visibility = "hidden";
        for (let i = p.a; i <= k; i++) {
          const w = W[i], s = line.appendChild(document.createElement("span"));
          s.className = [o.wordClass, i === k || w.key ? o.onClass : "", w.key ? o.keyClass : ""].filter(Boolean).join(" ");
          const tx = s.appendChild(document.createElement("span"));
          tx.className = o.textClass;
          tx.textContent = w.text;
          if (w.key && o.onKey) o.onKey(s, w, w.t);
          if (i < k) line.appendChild(document.createTextNode(" "));
        }
        const hide = k < p.b ? W[k + 1].t : out;
        tl.set(line, { visibility: "visible" }, W[k].t);
        if (hide !== Infinity) tl.set(line, { visibility: "hidden" }, hide);
        if (o.rise > 0) tl.fromTo(line.lastChild, { opacity: o.from }, { opacity: 1, duration: o.rise, ease: "none", immediateRender: false }, W[k].t);
        if (o.onLine) o.onLine(line, p, k);
        lines.push(line);
      }
    });
    return lines;
  }

  /**
   * Kinetic words: each phrase is laid out whole once (so nothing reflows) and every word enters on its own time.
   * opts (render): enter { from vars } (default { opacity: 0, yPercent: 60 }), duration 6 frames, ease "mosio.land",
   * exit { to vars } (default { opacity: 0, yPercent: -40 }) over `exitDuration` (4 frames) ending `cut` before the next
   * phrase, plus the class names and onKey/onLine of the lines mode.
   */
  function kinetic(tl, box, cap, o, F) {
    const enter = Object.assign({ opacity: 0, yPercent: 60 }, o.enter), exit = Object.assign({ opacity: 0, yPercent: -40 }, o.exit);
    const dur = o.duration != null ? o.duration : 6 * F, xd = o.exitDuration != null ? o.exitDuration : 4 * F;
    const E = easeOf(o.ease, "power3.out"), W = cap.words, lines = [];
    cap.phrases.forEach((p, pi) => {
      const last = pi + 1 === cap.phrases.length;
      const out = last ? (o.end == null ? Infinity : o.end) : W[cap.phrases[pi + 1].a].t - o.cut;
      const line = box.appendChild(document.createElement("div"));
      line.className = o.lineClass;
      line.style.visibility = "hidden";
      const spans = [];
      for (let i = p.a; i <= p.b; i++) {
        const w = W[i], s = line.appendChild(document.createElement("span"));
        s.className = [o.wordClass, w.key ? o.onClass : "", w.key ? o.keyClass : ""].filter(Boolean).join(" ");
        s.style.display = "inline-block";
        const tx = s.appendChild(document.createElement("span"));
        tx.className = o.textClass;
        tx.textContent = w.text;
        if (i < p.b) line.appendChild(document.createTextNode(" "));
        tl.fromTo(s, Object.assign({}, enter), { opacity: 1, xPercent: 0, yPercent: 0, scale: 1, rotation: 0, duration: dur, ease: E, immediateRender: true }, w.t);
        if (w.key && o.onKey) o.onKey(s, w, w.t);
        spans.push(s);
      }
      tl.set(line, { visibility: "visible" }, W[p.a].t);
      if (out !== Infinity) {
        const rest = { opacity: 1, xPercent: 0, yPercent: 0, scale: 1, rotation: 0 };
        tl.fromTo(spans, rest, Object.assign({}, exit, { duration: xd, ease: "power2.in", immediateRender: false }), Math.max(W[p.b].t + dur, out - xd));
        tl.set(line, { visibility: "hidden" }, out);
      }
      if (o.onLine) o.onLine(line, p, p.b);
      lines.push(line);
    });
    return lines;
  }

  // ---------- camera ----------
  /**
   * A 2D camera: a focus point in world pixels plus a zoom. A world point (x, y) lands on screen at
   * anchor.x + (x − focus.x)·zoom, anchor.y + (y − focus.y)·zoom; the anchor is the frame centre unless you frame off
   * centre (a text column beside the world: `anchor: [1230, 540]`). Each layer follows by its parallax factor (0.5 far,
   * 1 the world, 1.5 near): its zoom is 1 + (zoom − 1)·factor and it moves factor × as far from where the camera starts.
   * opts: layers ({ "#far": 0.5, "#world": 1 } or [[el, factor], ...] or one target), width/height (default: the
   * composition root), start { x, y, zoom } (default: the frame centre at zoom 1), anchor [x, y] on screen.
   * Moves take (t, opts) with t when the move starts (`arrive: true`: when it lands) and opts duration, ease, offset.
   *
   * Handoff between scenes: write the camera path once in a shared file, in seconds of the whole film, and give each
   * scene `sceneStart` (the film second its time 0 sits at). Every scene then evaluates the same path, so the camera of
   * one scene ends exactly where the next one begins (use a hard cut or `transitions: []` between them, not a slide).
   */
  function camera(tl, opts) {
    const o = opts || {};
    const S0 = o.sceneStart || 0; // film time = this timeline's time + S0
    const root = document.querySelector("[data-composition-id]") || document.body;
    const W = o.width || root.offsetWidth || g.innerWidth, H = o.height || root.offsetHeight || g.innerHeight;
    const L = [];
    const layer = (t, k) => all(t).forEach((el) => { el.style.transformOrigin = "0 0"; L.push([el, k]); });
    const ls = o.layers;
    if (Array.isArray(ls) && ls.length && Array.isArray(ls[0])) ls.forEach(([t, k]) => layer(t, k == null ? 1 : k));
    else if (ls && typeof ls === "object" && !ls.nodeType && typeof ls.length !== "number") for (const s in ls) layer(s, ls[s]);
    else if (ls) layer(ls, 1);
    const start = Object.assign({ x: W / 2, y: H / 2, zoom: 1 }, o.start);
    const AX = o.anchor ? o.anchor[0] : W / 2, AY = o.anchor ? o.anchor[1] : H / 2; // where the focus sits on screen
    const moves = [], shakes = [], listeners = [];
    let track = null, trackEnd = 0, segs = null, seq = 0, last = null;

    // segments in start order: each starts from wherever the camera is at its start (a move still running is cut there)
    function plan() {
      if (segs) return segs;
      segs = [];
      const sorted = moves.slice().sort((a, b) => a.t0 - b.t0 || a.seq - b.seq);
      sorted.forEach((m, i) => {
        const from = base(m.t0, segs);
        const t1 = m.until ? (i + 1 < sorted.length ? Math.max(m.t0, sorted[i + 1].t0) : m.t0 + m.fallback) : m.t1;
        segs.push({ t0: m.t0, t1, from, to: Object.assign({}, from, m.make(from)), ease: m.ease });
      });
      return segs;
    }
    // the camera at film time f, without shake
    function base(f, S) {
      if (track) { const [x, y, zoom] = track(f); return { x, y, zoom }; }
      let s = null;
      for (const x of S) if (x.t0 <= f) s = x;
      if (!s) return Object.assign({}, start);
      const u = s.t1 > s.t0 ? clamp01((f - s.t0) / (s.t1 - s.t0)) : 1, e = s.ease(u);
      return { x: lerp(s.from.x, s.to.x, e), y: lerp(s.from.y, s.to.y, e), zoom: lerp(s.from.zoom, s.to.zoom, e) };
    }
    const shakeAt = (f) => {
      let dx = 0, dy = 0;
      for (const s of shakes) {
        const d = f - s.t0;
        if (d <= 0 || d >= s.duration) continue;
        const v = Math.sin(d * s.freq) * s.amp * (1 - d / s.duration);
        if (s.axis !== "x") dy += v;
        if (s.axis !== "y") dx += v;
      }
      return [dx, dy];
    };
    const viewFilm = (f) => {
      const v = base(f, plan()), [dx, dy] = shakeAt(f);
      v.dx = dx;
      v.dy = dy;
      return v;
    };
    const transformFor = (v, k) => {
      const s = 1 + (v.zoom - 1) * k, fx = lerp(start.x, v.x, k), fy = lerp(start.y, v.y, k);
      return `translate(${r2(AX - fx * s + v.dx)}px, ${r2(AY - fy * s + v.dy)}px) scale(${s.toFixed(4)})`;
    };
    function apply(t) {
      const v = (last = viewFilm(t + S0));
      for (const [el, k] of L) {
        const tr = transformFor(v, k);
        if (el.style.transform !== tr) el.style.transform = tr;
      }
      for (const f of listeners) f(v, t);
    }
    // film seconds of a position: a number is film time already, a label or "+=1" is placed on this timeline
    const filmAt = (t) => (typeof t === "number" ? t : at(tl, t) + S0);
    const touched = (filmEnd) => {
      segs = null;
      reach(tl, filmEnd - S0);
      apply(tl.time());
      return cam;
    };
    function add(t, m, defaults, make) {
      const v = Object.assign({}, defaults, m);
      const until = m == null || m.duration == null ? !!defaults.until : false;
      const d = until ? 0 : v.duration;
      let t0 = filmAt(t) + (v.offset || 0);
      if (v.arrive) t0 -= d;
      moves.push({ seq: seq++, t0, t1: t0 + d, ease: easeOf(v.ease, defaults.ease), make: (from) => make(from, v), until, fallback: defaults.fallback || 2 });
      return touched(until ? t0 + (defaults.fallback || 2) : t0 + d);
    }
    const pick = (from, v) => {
      const out = {};
      if (v.x != null) out.x = v.x; else if (v.dx != null) out.x = from.x + v.dx;
      if (v.y != null) out.y = v.y; else if (v.dy != null) out.y = from.y + v.dy;
      if (v.zoom != null) out.zoom = v.zoom; else if (v.by != null) out.zoom = from.zoom * v.by;
      return out;
    };
    const cam = {
      width: W, height: H, sceneStart: S0, anchor: [AX, AY],
      /** Any move: { x, y, zoom } (or dx, dy, by = zoom factor); default 0.6 s, ease "mosio.camera". */
      to: (t, v) => add(t, v, { duration: 0.6, ease: EASE.camera }, pick),
      /** Push in onto a point: default ×1.3 zoom (or `zoom`) in 0.4 s. */
      pushIn: (t, v) => add(t, v, { duration: 0.4, ease: EASE.camera, by: 1.3 }, pick),
      /** Pull back: default ÷1.3 (or `zoom`) in 0.8 s. */
      pullBack: (t, v) => add(t, v, { duration: 0.8, ease: EASE.move, by: 1 / 1.3 }, pick),
      /** Pan to a point (x, y or dx, dy), zoom kept unless given; 0.8 s. */
      pan: (t, v) => add(t, v, { duration: 0.8, ease: EASE.move }, pick),
      /** A slow linear drift so a hold is never dead still: default zoom ×1.04 (`by`), until the next move starts. */
      drift: (t, v) => add(t, v, { ease: EASE.drift, by: 1.04, until: true, fallback: 2 }, pick),
      /** Keyframes instead of moves: [[t, x, y, zoom], ...] in film seconds, through a monotone cubic track (no overshoot). */
      keys: (K) => {
        track = monotone(K.map((k) => [k[0], k[1], k[2], k[3] == null ? 1 : k[3]]));
        trackEnd = Math.max(...K.map((k) => k[0]));
        return touched(trackEnd);
      },
      /** A bump: a damped sine on the screen (`amp` px, `freq` rad/s) on top of any move. Default 5 px, 0.35 s, 90 rad/s, y. */
      shake: (t, v) => {
        const s = Object.assign({ amp: 5, duration: 0.35, freq: 90, axis: "y" }, v);
        s.t0 = filmAt(t) + (s.offset || 0);
        shakes.push(s);
        return touched(s.t0 + s.duration);
      },
      /** The camera at this timeline's time t (default: the frame last drawn): { x, y, zoom, dx, dy }. */
      view: (t) => (t == null ? Object.assign({}, last) : viewFilm(t + S0)),
      /** The camera at a film second, for handing it to the next scene or checking a path. */
      film: (f) => viewFilm(f),
      /** Where the path ends: the camera after its last move (the next scene's `start` when it is not a shared path). */
      end: () => {
        const p = plan(), f = track ? trackEnd : p.reduce((m, s) => Math.max(m, s.t1), 0);
        return base(f, p);
      },
      /** Where a world point is on screen at time t (default: the frame last drawn), for a layer of parallax factor k. */
      toScreen: (x, y, t, k = 1) => {
        const v = t == null ? last : viewFilm(t + S0), s = 1 + (v.zoom - 1) * k;
        return [AX + (x - lerp(start.x, v.x, k)) * s + v.dx, AY + (y - lerp(start.y, v.y, k)) * s + v.dy];
      },
      /** fn(view, t) after the layers move each frame: place what follows the camera (a character, a pen, a label). */
      onUpdate: (fn) => { listeners.push(fn); fn(last, tl.time()); return cam; },
      /** Add a layer later. */
      layer: (t, k = 1) => { layer(t, k); apply(tl.time()); return cam; },
    };
    onFrame(tl, apply);
    return cam;
  }

  // ---------- counter ----------
  /**
   * A number counting from `from` (0) to `to` on its own frame clock, the last frame exactly `to`.
   * opts: to (required), from, duration 0.8, ease "power2.out", offset, decimals (default: those of `to`), locale
   * (default: <html lang>, else "en"), prefix, suffix, format(v) to write it yourself. `t` is when it starts.
   */
  function counter(tl, target, opts, t) {
    const o = Object.assign({ from: 0, duration: 0.8, ease: "power2.out" }, opts);
    if (typeof o.to !== "number") throw new Error("E_MOSIO_COUNTER: counter needs a number `to`");
    const els = all(target);
    if (!els.length) one(target, "counter");
    const dec = o.decimals != null ? o.decimals : ((String(o.to).split(".")[1] || "").length);
    const lang = o.locale || (document.documentElement.getAttribute("lang") || "en");
    const nf = new Intl.NumberFormat(lang, { minimumFractionDigits: dec, maximumFractionDigits: dec, useGrouping: o.grouping !== false });
    const fmt = o.format || ((v) => (o.prefix || "") + nf.format(v) + (o.suffix || ""));
    const t0 = at(tl, t) + (o.offset || 0), E = easeOf(o.ease, "power2.out"), p = Math.pow(10, dec);
    const value = (time) => {
      const u = o.duration > 0 ? clamp01((time - t0) / o.duration) : time >= t0 ? 1 : 0;
      return u >= 1 ? o.to : Math.round(lerp(o.from, o.to, E(u)) * p) / p;
    };
    let shown = null;
    onFrame(tl, (time) => {
      const s = fmt(value(time));
      if (s !== shown) { shown = s; for (const el of els) el.textContent = s; }
    });
    reach(tl, t0 + o.duration);
    return { value, text: (time) => fmt(value(time)), start: t0, end: t0 + o.duration };
  }

  // ---------- spring ----------
  /**
   * A damped spring as an ease: { ease(p), duration } where duration is the time it takes to settle within 0.1%.
   * opts: stiffness 200, damping 16, mass 1, velocity 0 (initial, in units of the distance per second); or `bounce`
   * 0..1 (0 no overshoot, 0.5 springy) which sets the damping ratio to 1 − bounce.
   */
  function springEase(opts) {
    const o = Object.assign({ stiffness: 200, damping: 16, mass: 1, velocity: 0 }, opts);
    const k = o.stiffness, m = o.mass, w0 = Math.sqrt(k / m);
    const z = o.bounce != null ? Math.max(0.05, 1 - o.bounce) : o.damping / (2 * Math.sqrt(k * m));
    const v0 = o.velocity;
    let x; // displacement from the target, starting at −1
    if (z < 1) {
      const wd = w0 * Math.sqrt(1 - z * z), A = -1, B = (v0 + z * w0 * A) / wd;
      x = (t) => Math.exp(-z * w0 * t) * (A * Math.cos(wd * t) + B * Math.sin(wd * t));
    } else if (z === 1) {
      const A = -1, B = v0 + w0 * A;
      x = (t) => (A + B * t) * Math.exp(-w0 * t);
    } else {
      const s = Math.sqrt(z * z - 1), r1 = -w0 * (z - s), r2 = -w0 * (z + s), C2 = (v0 + r1) / (r2 - r1), C1 = -1 - C2;
      x = (t) => C1 * Math.exp(r1 * t) + C2 * Math.exp(r2 * t);
    }
    let settle = 0;
    for (let t = 0; t <= 10; t += 1 / 240) if (Math.abs(x(t)) >= 0.001) settle = t;
    const duration = snap(Math.max(1 / fps(), settle + 1 / 240));
    return { duration, ease: (p) => (p >= 1 ? 1 : p <= 0 ? 0 : 1 + x(p * duration)), dampingRatio: z };
  }
  /** tl.to(targets, vars, t) with a spring ease and its settle time; vars may carry stiffness, damping, mass, velocity, bounce, and override duration, ease, offset. */
  function spring(tl, targets, vars, t) {
    const v = Object.assign({}, vars), sp = {};
    for (const k of ["stiffness", "damping", "mass", "velocity", "bounce"]) if (k in v) { sp[k] = v[k]; delete v[k]; }
    const e = springEase(sp), off = v.offset || 0;
    delete v.offset;
    if (v.duration == null) v.duration = e.duration;
    if (v.ease == null) v.ease = e.ease;
    return tl.to(targets, v, at(tl, t) + off);
  }
  spring.ease = springEase;

  // ---------- colour ----------
  function readableOn(hex) {
    const m = /^#?([0-9a-f]{6})$/i.exec(String(hex || ""));
    if (!m) return "#ffffff";
    const n = parseInt(m[1], 16), c = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((v) => {
      v /= 255;
      return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    });
    const l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    return (l + 0.05) / 0.05 >= 1.05 / (l + 0.05) ? "#0b0b0c" : "#ffffff";
  }

  // ---------- safe zones ----------
  // The insets the composition guide gives, at the guide's reference sizes (the short side 1080), scaled to this frame:
  // 9:16 keeps text out of the top 250 px, the bottom 420 px (the platform's buttons and captions) and 80 px each side
  // (`platform: "tiktok"`: 140 px on the right, under its buttons); 4:5 and 1:1 keep 80 px on every edge; 16:9 keeps
  // 120 px left and right and 80 px top and bottom.
  const SAFE = {
    "9:16": { top: 250, right: 80, bottom: 420, left: 80 },
    "4:5": { top: 80, right: 80, bottom: 80, left: 80 },
    "1:1": { top: 80, right: 80, bottom: 80, left: 80 },
    "16:9": { top: 80, right: 120, bottom: 80, left: 120 },
  };
  /**
   * The safe box of this frame: { top, right, bottom, left } insets and { x, y, width, height, cx, cy } of the box
   * inside them, in px. opts: width/height (default: the composition root), aspect ("9:16", "16:9", "4:5", "1:1";
   * default: the nearest to the frame), platform ("tiktok"), pad (extra px on every side). `.fits(el)` says whether an
   * element's box (layout, no transforms) lies inside; `.css(el)` sets --safe-top/right/bottom/left on el (default :root).
   */
  function safe(opts) {
    const o = opts || {};
    const root = document.querySelector("[data-composition-id]") || document.body;
    const W = o.width || root.offsetWidth || g.innerWidth, H = o.height || root.offsetHeight || g.innerHeight;
    const r = W / H;
    const aspect = o.aspect || Object.keys(SAFE).reduce((best, k) => {
      const [a, b] = k.split(":").map(Number);
      return Math.abs(Math.log(a / b / r)) < Math.abs(Math.log(best[1] / r)) ? [k, a / b] : best;
    }, ["9:16", 9 / 16])[0];
    const ins = Object.assign({}, SAFE[aspect] || SAFE["9:16"]);
    if (o.platform === "tiktok" && aspect === "9:16") ins.right = 140;
    const k = Math.min(W, H) / 1080, pad = o.pad || 0;
    for (const side in ins) ins[side] = Math.round(ins[side] * k + pad);
    const box = {
      aspect, top: ins.top, right: ins.right, bottom: ins.bottom, left: ins.left,
      x: ins.left, y: ins.top, width: W - ins.left - ins.right, height: H - ins.top - ins.bottom,
    };
    box.cx = box.x + box.width / 2;
    box.cy = box.y + box.height / 2;
    box.fits = (el) => {
      const n = one(el, "safe.fits"), rr = n.getBoundingClientRect(), rb = root.getBoundingClientRect();
      const x = rr.left - rb.left, y = rr.top - rb.top;
      return x >= box.x - 0.5 && y >= box.y - 0.5 && x + rr.width <= box.x + box.width + 0.5 && y + rr.height <= box.y + box.height + 0.5;
    };
    box.css = (el) => {
      const n = el ? one(el, "safe.css") : document.documentElement;
      for (const side of ["top", "right", "bottom", "left"]) n.style.setProperty("--safe-" + side, box[side] + "px");
      return box;
    };
    return box;
  }

  const easeNames = Object.assign({}, EASE);
  Object.assign(Mosio, {
    version: VERSION,
    captions, camera, counter, spring, safe, monotone, onFrame, readableOn,
    ease: easeNames,
    frames: (n) => n / fps(),
    snap,
  });
  g.Mosio = Mosio;
  // "mosio.<name>" in any tween, and "mosio.spring" (the default spring, as an ease over the tween's own duration)
  if (g.gsap && g.gsap.registerEase) {
    registerEases();
    g.gsap.registerEase("mosio.spring", springEase().ease);
  }
})(typeof window !== "undefined" ? window : globalThis);
