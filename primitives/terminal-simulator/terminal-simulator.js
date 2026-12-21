(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-terminal-simulator";
  const NATURAL = 10;
  const MARKUP = "<div id=\"tsm-clip\" class=\"tsm-stage clip\" data-start=\"0\" data-duration=\"10\" data-track-index=\"0\"> <div id=\"tsm-win\" class=\"tsm-win\"> <div id=\"tsm-chrome\" class=\"tsm-chrome\"> <div class=\"tsm-light\" style=\"background: var(--accent)\"></div> <div class=\"tsm-light\" style=\"background: var(--accent)\"></div> <div class=\"tsm-light\" style=\"background: var(--main)\"></div> <div id=\"tsm-title\" class=\"tsm-title\"></div> </div> <div class=\"tsm-body\"><div id=\"tsm-buffer\" class=\"tsm-buffer\"></div></div> </div> </div>";
  const ATTRS = {"data-composition-id":"terminal-simulator","data-duration":"10","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
                var root = document.getElementById("root");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                function num(value, fallback, min, max) {
                  var n = Number(value);
                  return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback;
                }
                function str(value, fallback) {
                  return typeof value === "string" && value.trim() ? value : fallback;
                }
                function pick(value, list, fallback) {
                  return list.indexOf(String(value)) >= 0 ? String(value) : fallback;
                }
                function bool(value, fallback) {
                  return typeof value === "boolean" ? value : value === "true" ? true : value === "false" ? false : fallback;
                }
                // Easing.bezier(x1, y1, x2, y2) as a function of t (Newton, then bisection).
                function bez(x1, y1, x2, y2) {
                  function cx(s) { return 3 * x1 * s * (1 - s) * (1 - s) + 3 * x2 * s * s * (1 - s) + s * s * s; }
                  function cy(s) { return 3 * y1 * s * (1 - s) * (1 - s) + 3 * y2 * s * s * (1 - s) + s * s * s; }
                  return function (t) {
                    if (t <= 0) return 0;
                    if (t >= 1) return 1;
                    var lo = 0, hi = 1, s = t;
                    for (var i = 0; i < 40; i++) {
                      var x = cx(s);
                      if (Math.abs(x - t) < 1e-6) break;
                      if (x < t) lo = s; else hi = s;
                      s = (lo + hi) / 2;
                    }
                    return cy(s);
                  };
                }
                // interpolate(f, [a, b], [from, to]) with both ends clamped, like source's extrapolate "clamp".
                function interp(f, a, b, from, to, ease) {
                  var t = b === a ? 1 : Math.min(1, Math.max(0, (f - a) / (b - a)));
                  return from + (to - from) * (ease ? ease(t) : t);
                }
                // Fit one line to 90 % of the frame width: shrinks the font size when it overflows.
                function fit(root, line, size) {
                  line.style.fontSize = size + "px";
                  var maxWidth = Math.max(1, root.clientWidth * 0.9);
                  if (line.scrollWidth > maxWidth) {
                    size = Math.max(12, size * (maxWidth / line.scrollWidth));
                    line.style.fontSize = size + "px";
                  }
                  return size;
                }
                // Drives draw(frame) from the paused timeline: frame = time * 30 * speed (source's useCurrentFrame() * speed).
                function drive(tl, total, speed, draw) {
                  var clock = { t: 0 };
                  tl.to(clock, { t: total, duration: total, ease: "none", onUpdate: function () { draw(clock.t * 30 * speed); } }, 0);
                  draw(0);
                }
    
                var total = parseFloat(root.dataset.duration || "10");
                var DEFAULT_LINES = [
                  { text: "npm run build", type: "command", delay: 0 },
                  { text: "Resolving dependencies...", type: "log", delay: 6 },
                  { text: "> my-app@1.0.0 build", type: "log", delay: 4 },
                  { text: "> next build", type: "log", delay: 4 },
                  { text: "Compiling...", type: "log", delay: 12 },
                  { text: "Compiled successfully in 4.2s", type: "success", delay: 14 },
                  { text: "Generating static pages (24/24)", type: "log", delay: 10 },
                  { text: "Build completed without errors", type: "success", delay: 12 }
                ];
                var TYPE_COLORS = { command: "var(--text)", log: "var(--text-dim)", success: "var(--main)", error: "var(--accent)" };
                var lines = DEFAULT_LINES;
                try {
                  var parsed = typeof vars.lines === "string" ? JSON.parse(vars.lines) : vars.lines;
                  if (Array.isArray(parsed) && parsed.length) {
                    lines = parsed.filter(function (l) { return l && typeof l.text === "string"; }).map(function (l) {
                      return { text: l.text, type: TYPE_COLORS[l.type] ? l.type : "log", delay: l.delay, pause: l.pause };
                    });
                    if (!lines.length) lines = DEFAULT_LINES;
                  }
                } catch (e) { lines = DEFAULT_LINES; }
                var prompt = str(vars.prompt, "$");
                var fontSize = num(vars.font_size, 18, 10, 32);
                var charsPerFrame = num(vars.chars_per_frame, 1, 0.25, 6);
                var chunkSize = Math.round(num(vars.chunk_size, 1, 1, 20));
                var speed = num(vars.speed, 1, 0.25, 4);
                var win = document.getElementById("tsm-win");
                var buffer = document.getElementById("tsm-buffer");
                win.style.background = str(vars.background, "var(--bg)");
                document.getElementById("tsm-chrome").style.background = str(vars.chrome_color, "var(--bg)");
                document.getElementById("tsm-title").textContent = str(vars.title, "~/projects/my-app");
                // The design-size window (900 x 480) scales to fit 90 % of the frame.
                var k = Math.min(4, 0.9 * Math.min(root.clientWidth / 900, root.clientHeight / 480));
                win.style.transform = "scale(" + k + ")";
    
                var lineHeight = Math.round(fontSize * 1.6);
                var visibleLines = 8;
                function autoPause(l) {
                  if (l.pause !== undefined && l.pause !== null) return Number(l.pause) || 0;
                  return l.text.replace(/\s+$/, "").slice(-3) === "..." ? 18 : 0;
                }
                // Start frame of each line: 10 frames of lead-in, then each line's delay, its typing time and its pause.
                var starts = [], acc = 10;
                lines.forEach(function (l) {
                  acc += l.delay === undefined || l.delay === null ? 8 : Number(l.delay) || 0;
                  starts.push(acc);
                  acc += Math.ceil(l.text.length / (chunkSize * charsPerFrame)) + autoPause(l);
                });
    
                var rows = lines.map(function (l, i) {
                  var row = document.createElement("div");
                  row.id = "tsm-row-" + i;
                  row.className = "tsm-row";
                  row.style.height = lineHeight + "px";
                  row.style.fontSize = fontSize + "px";
                  row.style.color = TYPE_COLORS[l.type];
                  row.style.visibility = "hidden";
                  var p = null;
                  if (l.type === "command") {
                    p = document.createElement("span");
                    p.className = "tsm-prompt";
                    p.textContent = prompt;
                    row.appendChild(p);
                  }
                  var t = document.createElement("span");
                  row.appendChild(t);
                  var block = document.createElement("span");
                  block.className = "tsm-block";
                  block.style.width = fontSize * 0.55 + "px";
                  block.style.height = fontSize + "px";
                  block.style.background = TYPE_COLORS[l.type];
                  row.appendChild(block);
                  buffer.appendChild(row);
                  return { row: row, text: t, block: block, line: l };
                });
    
                // `frame` is source's useCurrentFrame() * speed. A row is mounted by a Sequence at
                // round(start / speed) and counts its own frames from there, also times speed.
                function draw(frame) {
                  var raw = frame / speed;
                  var ty = 0;
                  for (var i = visibleLines; i < lines.length; i++) if (frame >= starts[i]) ty -= lineHeight;
                  buffer.style.transform = "translateY(" + ty + "px)";
                  rows.forEach(function (r, i) {
                    var from = Math.round(starts[i] / speed);
                    if (raw < from) { r.row.style.visibility = "hidden"; return; }
                    r.row.style.visibility = "visible";
                    var local = (raw - from) * speed;
                    var n = r.line.text.length;
                    var linear = Math.floor(interp(local, 0, n / charsPerFrame, 0, n));
                    var revealed = Math.min(n, Math.ceil(linear / chunkSize) * chunkSize);
                    r.text.textContent = r.line.text.substring(0, revealed);
                    var done = revealed >= n;
                    r.block.style.display = !done && Math.floor((local / 30) * 2) % 2 === 0 ? "inline-block" : "none";
                  });
                }
                var tl = gsap.timeline({ paused: true });
                drive(tl, total, speed, draw);
                if (tl.duration() < total) tl.to({}, { duration: total - tl.duration() });
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["terminal-simulator"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM terminal-simulator: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM terminal-simulator: custom ease has no curve");
      const bz = (a, b, c, d, t) => { const u = 1 - t; return u * u * u * a + 3 * u * u * t * b + 3 * u * t * t * c + t * t * t * d; };
      const fn = (p) => {
        if (p <= 0) return 0;
        if (p >= 1) return 1;
        let s = segs[segs.length - 1];
        for (const g of segs) if (p <= g[6]) { s = g; break; }
        let lo = 0, hi = 1;
        for (let k = 0; k < 32; k++) { const mid = (lo + hi) / 2; if (bz(s[0], s[2], s[4], s[6], mid) < p) lo = mid; else hi = mid; }
        return bz(s[1], s[3], s[5], s[7], (lo + hi) / 2);
      };
      if (name) gsap.registerEase(name, fn);
      return fn;
    },
  };
  function scoped(stage, real) {
    const find = (sel) => stage.querySelector(sel);
    return {
      getElementById: (x) => (x === ROOT_ID ? stage : stage.querySelector("#" + x.replace(/([^\w-])/g, "\\$1"))),
      querySelector: (s) => (stage.matches(s) ? stage : find(s)),
      querySelectorAll: (s) => (stage.matches(s) ? [stage].concat(Array.from(stage.querySelectorAll(s))) : stage.querySelectorAll(s)),
      createElement: (t) => real.createElement(t), createElementNS: (n, t) => real.createElementNS(n, t), createTextNode: (t) => real.createTextNode(t),
      createDocumentFragment: () => real.createDocumentFragment(), createTreeWalker: (...a) => real.createTreeWalker(...a), createRange: () => real.createRange(), createComment: (t) => real.createComment(t),
      body: stage, documentElement: stage, fonts: real.fonts, head: stage,
    };
  }
  P.define("terminal-simulator", {"at":0,"duration":null,"motion":null,"exit":false,"background":"var(--bg)","chrome_color":"var(--bg)","font_size":18,"chars_per_frame":1,"chunk_size":1,"speed":1,"lines":"[{\"text\":\"npm run build\",\"type\":\"command\",\"delay\":0},{\"text\":\"Resolving dependencies...\",\"type\":\"log\",\"delay\":6},{\"text\":\"> my-app@1.0.0 build\",\"type\":\"log\",\"delay\":4},{\"text\":\"> next build\",\"type\":\"log\",\"delay\":4},{\"text\":\"Compiling...\",\"type\":\"log\",\"delay\":12},{\"text\":\"Compiled successfully in 4.2s\",\"type\":\"success\",\"delay\":14},{\"text\":\"Generating static pages (24/24)\",\"type\":\"log\",\"delay\":10},{\"text\":\"Build completed without errors\",\"type\":\"success\",\"delay\":12}]","prompt":"$","title":"~/projects/my-app"}, (tl, target, v) => {
    const root = P.one(target, "terminal-simulator");
    if (v.font_size != null) P.num("terminal-simulator", "font_size", v.font_size, 10, 32);
    if (v.chars_per_frame != null) P.num("terminal-simulator", "chars_per_frame", v.chars_per_frame, 0.25, 6);
    if (v.chunk_size != null) P.num("terminal-simulator", "chunk_size", v.chunk_size, 1, 20);
    if (v.speed != null) P.num("terminal-simulator", "speed", v.speed, 0.25, 4);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET terminal-simulator: the target is already mounted");
    root.dataset.mpCat = "terminal-simulator";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "background": v.background, "chrome_color": v.chrome_color, "font_size": v.font_size, "chars_per_frame": v.chars_per_frame, "chunk_size": v.chunk_size, "speed": v.speed, "lines": v.lines, "prompt": v.prompt, "title": v.title };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM terminal-simulator: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART terminal-simulator: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT terminal-simulator: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
