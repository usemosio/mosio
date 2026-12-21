(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-caption-scramble";
  const NATURAL = 9.3;
  const MARKUP = "<div id=\"cscr-clip\" class=\"cscr-stage clip\" data-start=\"0\" data-duration=\"9.3\" data-track-index=\"0\"> <div id=\"cscr-line\" class=\"cscr-line\" role=\"img\"></div> </div>";
  const ATTRS = {"data-composition-id":"caption-scramble","data-duration":"9.3","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window, CustomEase) {
    
              (function () {
                "use strict";
                var root = document.getElementById("root");
                var line = document.getElementById("cscr-line");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
                function num(v, f, min, max) {
                  var n = Number(v);
                  return Number.isFinite(n) && v !== "" && v !== null ? Math.min(max, Math.max(min, n)) : f;
                }
                function bool(v, f) {
                  if (v === undefined || v === null || v === "") return f;
                  return !(v === false || v === "false" || v === 0 || v === "0");
                }
                function str(v, f) {
                  return typeof v === "string" && v ? v : f;
                }
                function jsonObject(v) {
                  if (v && typeof v === "object" && !Array.isArray(v)) return v;
                  try {
                    var o = JSON.parse(v);
                    return o && typeof o === "object" && !Array.isArray(o) ? o : {};
                  } catch (e) {
                    return {};
                  }
                }
    
                // ---- Captions: parse, page, and look up the page for a time (shared by every caption block) ----
                var DEFAULT_CAPTIONS = "[{\"text\":\" So\",\"startMs\":300,\"endMs\":460},{\"text\":\" here's\",\"startMs\":460,\"endMs\":700},{\"text\":\" the\",\"startMs\":700,\"endMs\":820},{\"text\":\" thing.\",\"startMs\":820,\"endMs\":1240},{\"text\":\" Most\",\"startMs\":1700,\"endMs\":1960},{\"text\":\" demo\",\"startMs\":1960,\"endMs\":2240},{\"text\":\" videos\",\"startMs\":2240,\"endMs\":2680},{\"text\":\" lose\",\"startMs\":2680,\"endMs\":2960},{\"text\":\" people\",\"startMs\":2960,\"endMs\":3320},{\"text\":\" in\",\"startMs\":3320,\"endMs\":3420},{\"text\":\" the\",\"startMs\":3420,\"endMs\":3520},{\"text\":\" first\",\"startMs\":3520,\"endMs\":3820},{\"text\":\" three\",\"startMs\":3820,\"endMs\":4100},{\"text\":\" seconds.\",\"startMs\":4100,\"endMs\":4780},{\"text\":\" Captions\",\"startMs\":5400,\"endMs\":5920},{\"text\":\" keep\",\"startMs\":5920,\"endMs\":6140},{\"text\":\" them\",\"startMs\":6140,\"endMs\":6300},{\"text\":\" watching,\",\"startMs\":6300,\"endMs\":6860},{\"text\":\" even\",\"startMs\":6960,\"endMs\":7180},{\"text\":\" with\",\"startMs\":7180,\"endMs\":7320},{\"text\":\" the\",\"startMs\":7320,\"endMs\":7420},{\"text\":\" sound\",\"startMs\":7420,\"endMs\":7760},{\"text\":\" off.\",\"startMs\":7760,\"endMs\":8300}]";
                var SENTENCE_END = /[.!?…]["')\]]*$/;
                function parseCaptions(raw) {
                  var data = raw;
                  if (typeof raw === "string") {
                    try { data = JSON.parse(raw); } catch (e) { data = null; }
                  }
                  if (!Array.isArray(data)) return null;
                  var out = [];
                  data.forEach(function (c) {
                    if (!c || typeof c.text !== "string") return;
                    var s = c.startMs !== undefined ? Number(c.startMs) : Number(c.start) * 1000;
                    var e = c.endMs !== undefined ? Number(c.endMs) : Number(c.end) * 1000;
                    if (!Number.isFinite(s) || !Number.isFinite(e)) return;
                    out.push({ text: c.text, startMs: s, endMs: Math.max(s, e), speaker: typeof c.speaker === "string" ? c.speaker : undefined });
                  });
                  if (!out.length) return null;
                  out.sort(function (a, b) { return a.startMs - b.startMs; });
                  // Words given without leading spaces ({text, start, end} transcripts) become separate words.
                  var spaced = out.some(function (c, i) { return i > 0 && /^\s/.test(c.text); });
                  if (!spaced) out.forEach(function (c, i) { if (i > 0) c.text = " " + c.text; });
                  return out;
                }
                function buildWindows(list, combine, hold) {
                  var pages = [], cur = null, prev = null;
                  var silenceBreak = Math.max(hold, 300);
                  list.forEach(function (c, i) {
                    if (cur && /^\s/.test(c.text)) {
                      if (prev.breakAfter || c.startMs - cur.startMs >= combine || c.startMs - prev.endMs >= silenceBreak) {
                        pages.push(cur);
                        cur = null;
                      }
                    }
                    if (!cur) cur = { startMs: c.startMs, tokens: [], speaker: c.speaker };
                    cur.tokens.push({ text: c.text, fromMs: c.startMs, toMs: c.endMs });
                    var next = list[i + 1];
                    c.breakAfter = SENTENCE_END.test(c.text.trim()) || (next !== undefined && next.speaker !== c.speaker);
                    prev = c;
                  });
                  if (cur) pages.push(cur);
                  return pages.map(function (p, i) {
                    var speechEnd = p.tokens[p.tokens.length - 1].toMs;
                    var held = speechEnd + Math.max(0, hold);
                    var next = pages[i + 1];
                    var silent = !next || next.startMs > held;
                    return {
                      tokens: p.tokens, index: i, speaker: p.speaker, startMs: p.startMs, speechEndMs: speechEnd,
                      endMs: silent ? held : Math.max(p.startMs, next.startMs), endsInSilence: silent
                    };
                  });
                }
                function tokenStates(tokens, t) {
                  var active = -1;
                  tokens.forEach(function (k, i) { if (k.fromMs <= t) active = i; });
                  return {
                    activeIndex: active,
                    tokens: tokens.map(function (k, i) {
                      var p = t < k.fromMs ? 0 : k.toMs <= k.fromMs ? 1 : Math.min(1, (t - k.fromMs) / (k.toMs - k.fromMs));
                      return {
                        text: k.text.trim(), spaceBefore: i > 0 && /^\s/.test(k.text), fromMs: k.fromMs, toMs: k.toMs,
                        progress: p, status: i < active ? "spoken" : i === active ? "active" : "upcoming"
                      };
                    })
                  };
                }
                function stateAt(windows, t) {
                  var lo = 0, hi = windows.length - 1, found = -1;
                  while (lo <= hi) {
                    var mid = (lo + hi) >> 1;
                    if (windows[mid].startMs <= t) { found = mid; lo = mid + 1; } else hi = mid - 1;
                  }
                  if (found < 0 || t >= windows[found].endMs) return null;
                  var w = windows[found];
                  var ts = tokenStates(w.tokens, t);
                  var before = found > 0 ? windows[found - 1] : null;
                  return {
                    pageIndex: w.index, speaker: w.speaker, timeMs: t, activeIndex: ts.activeIndex, tokens: ts.tokens,
                    sinceStartMs: t - w.startMs, untilEndMs: w.endMs - t, holdRoomMs: w.endMs - w.speechEndMs,
                    endsInSilence: w.endsInSilence,
                    previous: before && !before.endsInSilence
                      ? { pageIndex: before.index, tokens: tokenStates(before.tokens, before.endMs).tokens }
                      : null
                  };
                }
                function groupWords(tokens) {
                  var words = [];
                  tokens.forEach(function (token, index) {
                    var cur = words[words.length - 1];
                    if (!cur || token.spaceBefore) words.push([{ index: index, token: token }]);
                    else cur.push({ index: index, token: token });
                  });
                  return words;
                }
                function normWord(text) {
                  return text.toLowerCase().replace(/[‘’]/g, "'").replace(/[^\p{L}\p{N}']/gu, "");
                }
    
                // ---- Easing, springs, colour ----
                function bezier(x1, y1, x2, y2) {
                  return function (x) {
                    if (x <= 0) return 0;
                    if (x >= 1) return 1;
                    var lo = 0, hi = 1, t = x;
                    for (var i = 0; i < 30; i++) {
                      var cx = 3 * (1 - t) * (1 - t) * t * x1 + 3 * (1 - t) * t * t * x2 + t * t * t;
                      if (cx < x) lo = t; else hi = t;
                      t = (lo + hi) / 2;
                    }
                    return 3 * (1 - t) * (1 - t) * t * y1 + 3 * (1 - t) * t * t * y2 + t * t * t;
                  };
                }
                // Clamped linear map of v from [a, b] to [from, to], optionally eased.
                function ramp(v, a, b, from, to, ease) {
                  var p = b === a ? 1 : (v - a) / (b - a);
                  p = Math.min(1, Math.max(0, p));
                  if (ease) p = ease(p);
                  return from + (to - from) * p;
                }
                // Damped spring from 0 to 1 (zero start velocity), sampled at tSec seconds.
                function spring(tSec, mass, stiffness, damping) {
                  if (tSec <= 0) return 0;
                  var w0 = Math.sqrt(stiffness / mass);
                  var z = damping / (2 * Math.sqrt(stiffness * mass));
                  if (z < 1) {
                    var wd = w0 * Math.sqrt(1 - z * z);
                    return 1 - Math.exp(-z * w0 * tSec) * (Math.cos(wd * tSec) + ((z * w0) / wd) * Math.sin(wd * tSec));
                  }
                  if (z === 1) return 1 - Math.exp(-w0 * tSec) * (1 + w0 * tSec);
                  var q = Math.sqrt(z * z - 1);
                  var r1 = -w0 * (z - q), r2 = -w0 * (z + q);
                  return 1 - (r2 * Math.exp(r1 * tSec) - r1 * Math.exp(r2 * tSec)) / (r2 - r1);
                }
                function mixColor(a, b, t) {
                  var pct = Math.round(Math.min(1, Math.max(0, t)) * 10000) / 100;
                  return "color-mix(in srgb, " + b + " " + pct + "%, " + a + ")";
                }
                var SHADOW = "0 2px 3px rgba(0, 0, 0, 0.5), 0 4px 16px rgba(0, 0, 0, 0.35)";
                var enterEase = bezier(0.2, 0.8, 0.2, 1);
                function mk(tag, parent, css, text) {
                  var e = document.createElement(tag);
                  if (css) e.style.cssText = css;
                  if (text !== undefined) e.textContent = text;
                  parent.appendChild(e);
                  return e;
                }
                function exitFactor(s, exitMs) {
                  return s.endsInSilence ? ramp(s.untilEndMs, 0, Math.max(1, Math.min(exitMs, s.holdRoomMs)), 0, 1) : 1;
                }
                // The usual fade + small rise on page change, and fade out in the pause after the last word.
                function stdLine(s, enterMs, exitMs, riseEm) {
                  var enter = ramp(s.previous ? enterMs : s.sinceStartMs, 0, enterMs, 0, 1, enterEase);
                  line.style.opacity = String(Math.min(enter, exitFactor(s, exitMs)));
                  line.style.transform = "translateY(" + (1 - enter) * riseEm + "em)";
                }
                var builtKey = null, refs = null;
                function ensure(s, build) {
                  var key = s.pageIndex + ":" + (s.previous ? s.previous.pageIndex : "-");
                  if (key !== builtKey) {
                    builtKey = key;
                    line.textContent = "";
                    refs = build();
                  }
                  return refs;
                }
                function rectOf(el) {
                  return { left: el.offsetLeft, top: el.offsetTop, width: el.offsetWidth, height: el.offsetHeight };
                }
                function mix(a, b, t) { return a + (b - a) * t; }
    
                // ---- Common settings ----
                var fontSize = num(vars.font_size, 64, 24, 140);
                var fontWeight = num(vars.font_weight, 800, 400, 900);
                var color = str(vars.color, "var(--text)");
                var combine = num(vars.combine_tokens_within_milliseconds, 1200, 0, 6000);
                var holdMs = num(vars.hold_ms, 600, 0, 2000);
                var shadow = bool(vars.shadow, true);
                var SH = shadow ? SHADOW : "";
                var captions = parseCaptions(vars.captions) || parseCaptions(DEFAULT_CAPTIONS);
                var windows = buildWindows(captions, combine, holdMs);
                line.style.fontSize = fontSize + "px";
                line.style.fontWeight = String(fontWeight);
                line.style.color = color;
    
    
                var glyphColor = str(vars.glyph_color, "var(--text-dim)");
                var GLYPHS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789#%&*/+=";
                // Seeded hash -> [0, 1): the same (page, token, position, step) always draws the same glyph.
                function seeded(key) {
                  var h = 1779033703 ^ key.length;
                  for (var i = 0; i < key.length; i++) {
                    h = Math.imul(h ^ key.charCodeAt(i), 3432918353);
                    h = (h << 13) | (h >>> 19);
                  }
                  h = Math.imul(h ^ (h >>> 16), 2246822507);
                  h = Math.imul(h ^ (h >>> 13), 3266489909);
                  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
                }
                function draw(s) {
                  var r = ensure(s, function () {
                    var toks = [];
                    groupWords(s.tokens).forEach(function (w, wi) {
                      if (wi > 0) line.appendChild(document.createTextNode(" "));
                      var word = mk("span", line, "display:inline-block;white-space:nowrap");
                      w.forEach(function (it) {
                        var wrap = mk("span", word, "position:relative;display:inline-block");
                        var base = mk("span", wrap, "", it.token.text);
                        var over = mk("span", wrap, "position:absolute;left:0;right:0;top:0;white-space:nowrap;clip-path:inset(-50% 0 -50% 0);display:none");
                        over.setAttribute("aria-hidden", "true");
                        var done = mk("span", over, SH ? "text-shadow:" + SH : "");
                        var noise = mk("span", over, "color:" + glyphColor + (SH ? ";text-shadow:" + SH : ""));
                        toks.push({ wrap: wrap, base: base, over: over, done: done, noise: noise, chars: Array.from(it.token.text), index: it.index });
                      });
                    });
                    return { toks: toks };
                  });
                  stdLine(s, 160, 220, 0.14);
                  var step = Math.floor(((s.timeMs / 1000) * 30) / 2);
                  r.toks.forEach(function (t) {
                    var tok = s.tokens[t.index];
                    var sinceMs = s.timeMs - tok.fromMs;
                    t.wrap.style.opacity = sinceMs < 0 ? "0" : "1";
                    var dur = Math.min(tok.toMs - tok.fromMs, 300);
                    var progress = sinceMs < 0 ? 0 : dur <= 0 ? 1 : Math.min(1, sinceMs / dur);
                    if (sinceMs < 0 || progress >= 1) {
                      t.over.style.display = "none";
                      t.base.style.color = "";
                      t.base.style.textShadow = sinceMs >= 0 && SH ? SH : "";
                      return;
                    }
                    var resolved = Math.floor(progress * t.chars.length);
                    t.base.style.color = "transparent";
                    t.base.style.textShadow = "none";
                    t.over.style.display = "block";
                    t.done.textContent = t.chars.slice(0, resolved).join("");
                    t.noise.textContent = t.chars.slice(resolved).map(function (ch, c) {
                      if (/\s/.test(ch)) return ch;
                      return GLYPHS[Math.floor(seeded(s.pageIndex + "-" + t.index + "-" + (resolved + c) + "-" + step) * GLYPHS.length)];
                    }).join("");
                  });
                }
    
                // Every frame is drawn from the time alone, so seeking anywhere draws the same frame.
                function frame(ms) {
                  var s = stateAt(windows, ms);
                  if (!s) {
                    line.style.opacity = "0";
                    return;
                  }
                  line.style.opacity = "1";
                  draw(s);
                }
                var total = parseFloat(root.dataset.duration || "9.3");
                var clock = { t: 0 };
                var tl = gsap.timeline({ paused: true });
                tl.to(clock, {
                  t: total,
                  duration: total,
                  ease: "none",
                  onUpdate: function () { frame(clock.t * 1000); }
                }, 0);
                frame(0);
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines["caption-scramble"] = tl;
              })();
            
  }

  // GSAP's CustomEase is not shipped with the engine: a small equivalent for cubic-bezier path data ("x1,y1,x2,y2" or "M0,0 C ... 1,1")
  const CustomEase = {
    create(name, data) {
      const src = String(data);
      if (/[A-BD-LN-Za-bd-ln-z]/.test(src.replace(/e[-+]?\d/gi, ""))) throw new Error("E_PRIM_ITEM caption-scramble: custom ease path uses commands other than M and C");
      const n = (src.match(/-?\d*\.?\d+/g) || []).map(Number);
      const pts = n.length === 4 && !/[MC]/i.test(src) ? [0, 0, n[0], n[1], n[2], n[3], 1, 1] : n;
      const segs = [];
      for (let i = 2; i + 5 < pts.length; i += 6) segs.push([pts[i - 2], pts[i - 1], pts[i], pts[i + 1], pts[i + 2], pts[i + 3], pts[i + 4], pts[i + 5]]);
      if (!segs.length) throw new Error("E_PRIM_ITEM caption-scramble: custom ease has no curve");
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
  P.define("caption-scramble", {"at":0,"duration":null,"motion":null,"exit":false,"font_size":64,"font_weight":800,"color":"var(--text)","combine_tokens_within_milliseconds":1200,"hold_ms":600,"shadow":true,"glyph_color":"var(--text-dim)","captions":"[{\"text\":\" So\",\"startMs\":300,\"endMs\":460},{\"text\":\" here's\",\"startMs\":460,\"endMs\":700},{\"text\":\" the\",\"startMs\":700,\"endMs\":820},{\"text\":\" thing.\",\"startMs\":820,\"endMs\":1240},{\"text\":\" Most\",\"startMs\":1700,\"endMs\":1960},{\"text\":\" demo\",\"startMs\":1960,\"endMs\":2240},{\"text\":\" videos\",\"startMs\":2240,\"endMs\":2680},{\"text\":\" lose\",\"startMs\":2680,\"endMs\":2960},{\"text\":\" people\",\"startMs\":2960,\"endMs\":3320},{\"text\":\" in\",\"startMs\":3320,\"endMs\":3420},{\"text\":\" the\",\"startMs\":3420,\"endMs\":3520},{\"text\":\" first\",\"startMs\":3520,\"endMs\":3820},{\"text\":\" three\",\"startMs\":3820,\"endMs\":4100},{\"text\":\" seconds.\",\"startMs\":4100,\"endMs\":4780},{\"text\":\" Captions\",\"startMs\":5400,\"endMs\":5920},{\"text\":\" keep\",\"startMs\":5920,\"endMs\":6140},{\"text\":\" them\",\"startMs\":6140,\"endMs\":6300},{\"text\":\" watching,\",\"startMs\":6300,\"endMs\":6860},{\"text\":\" even\",\"startMs\":6960,\"endMs\":7180},{\"text\":\" with\",\"startMs\":7180,\"endMs\":7320},{\"text\":\" the\",\"startMs\":7320,\"endMs\":7420},{\"text\":\" sound\",\"startMs\":7420,\"endMs\":7760},{\"text\":\" off.\",\"startMs\":7760,\"endMs\":8300}]"}, (tl, target, v) => {
    const root = P.one(target, "caption-scramble");
    if (v.font_size != null) P.num("caption-scramble", "font_size", v.font_size, 24, 140);
    if (v.font_weight != null) P.num("caption-scramble", "font_weight", v.font_weight, 400, 900);
    if (v.combine_tokens_within_milliseconds != null) P.num("caption-scramble", "combine_tokens_within_milliseconds", v.combine_tokens_within_milliseconds, 0, 3000);
    if (v.hold_ms != null) P.num("caption-scramble", "hold_ms", v.hold_ms, 0, 2000);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET caption-scramble: the target is already mounted");
    root.dataset.mpCat = "caption-scramble";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "font_size": v.font_size, "font_weight": v.font_weight, "color": v.color, "combine_tokens_within_milliseconds": v.combine_tokens_within_milliseconds, "hold_ms": v.hold_ms, "shadow": v.shadow, "glyph_color": v.glyph_color, "captions": v.captions };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake, CustomEase); } catch (e) { throw new Error("E_PRIM_ITEM caption-scramble: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART caption-scramble: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT caption-scramble: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
