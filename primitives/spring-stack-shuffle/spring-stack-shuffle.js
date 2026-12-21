(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-spring-stack-shuffle";
  const NATURAL = 4;
  const MARKUP = "<div id=\"spring-stack-shuffle-clip\" class=\"sss-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <div class=\"sss-stage\"> <section class=\"sss-card\" aria-label=\"Card 1\"> <div class=\"sss-slot\" data-slot=\"card-1\"> <div class=\"sss-default\" aria-hidden=\"true\"> <div class=\"sss-chip\">01</div> <div class=\"sss-bar\"></div> <div class=\"sss-line\"></div> <div class=\"sss-line\"></div> </div> </div> <div class=\"sss-veil\"></div> <div class=\"sss-ring\"></div> </section> <section class=\"sss-card\" aria-label=\"Card 2\"> <div class=\"sss-slot\" data-slot=\"card-2\"> <div class=\"sss-default\" aria-hidden=\"true\"> <div class=\"sss-chip\">02</div> <div class=\"sss-bar\"></div> <div class=\"sss-line\"></div> <div class=\"sss-line\"></div> </div> </div> <div class=\"sss-veil\"></div> <div class=\"sss-ring\"></div> </section> <section class=\"sss-card\" aria-label=\"Card 3\"> <div class=\"sss-slot\" data-slot=\"card-3\"> <div class=\"sss-default\" aria-hidden=\"true\"> <div class=\"sss-chip\">03</div> <div class=\"sss-bar\"></div> <div class=\"sss-line\"></div> <div class=\"sss-line\"></div> </div> </div> <div class=\"sss-veil\"></div> <div class=\"sss-ring\"></div> </section> <section class=\"sss-card\" aria-label=\"Card 4\"> <div class=\"sss-slot\" data-slot=\"card-4\"> <div class=\"sss-default\" aria-hidden=\"true\"> <div class=\"sss-chip\">04</div> <div class=\"sss-bar\"></div> <div class=\"sss-line\"></div> <div class=\"sss-line\"></div> </div> </div> <div class=\"sss-veil\"></div> <div class=\"sss-ring\"></div> </section> <section class=\"sss-card\" aria-label=\"Card 5\"> <div class=\"sss-slot\" data-slot=\"card-5\"> <div class=\"sss-default\" aria-hidden=\"true\"> <div class=\"sss-chip\">05</div> <div class=\"sss-bar\"></div> <div class=\"sss-line\"></div> <div class=\"sss-line\"></div> </div> </div> <div class=\"sss-veil\"></div> <div class=\"sss-ring\"></div> </section> </div> </div>";
  const ATTRS = {"data-composition-id":"spring-stack-shuffle","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                // Literal id: mount flattening strips data-composition-id from
                // the live root before this timeline registers.
                var compositionId = "spring-stack-shuffle";
                var stage = root.querySelector(".sss-stage");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                var accentColors = {
                  green: "var(--brand, var(--main))",
                  blue: "var(--accent, var(--main))",
                  violet: "var(--accent-2, var(--main))",
                };
                var accent = Object.prototype.hasOwnProperty.call(accentColors, vars.accent)
                  ? vars.accent
                  : "green";
                root.style.setProperty("--sss-accent", accentColors[accent]);
                var exit = vars.exit === "fade" || vars.exit === "up" ? vars.exit : "none";
    
                var cardCountRaw = Number(vars.cards);
                var cardCount = Number.isFinite(cardCountRaw)
                  ? Math.max(3, Math.min(5, Math.round(cardCountRaw)))
                  : 4;
                var cardEls = Array.prototype.slice.call(root.querySelectorAll(".sss-card"));
                cardEls.slice(cardCount).forEach(function (el) {
                  el.remove();
                });
                cardEls = cardEls.slice(0, cardCount);
    
                // Stack geometry in px measured once from the mounted root:
                // cq-unit transform tweens are not seek-safe, px numbers are.
                var rect = root.getBoundingClientRect();
                var W = Math.max(1, rect.width);
                var H = Math.max(1, rect.height);
                var STEP_Y = -0.055 * H; // deeper cards peek above the front card
                var STEP_S = 0.05;
                var APEX_Y = STEP_Y * (cardCount - 1) - 0.09 * H; // arc above the stack
                var KICK_X = 0.12 * W; // lateral kick during the throw
                var BUMP_Y = 0.012 * H; // stack compress as the flyer lands
    
                function poseFor(depth) {
                  return {
                    y: depth * STEP_Y,
                    s: 1 - depth * STEP_S,
                    veil: Math.min(0.5, depth * 0.15),
                  };
                }
    
                // RETIME RANGE: fixed IN and OUT; HOLD is the only elastic span.
                var THROW = 0.85;
                var RISE = THROW * 0.4;
                var LAND = THROW * 0.6;
                var SHIFT = 0.55;
                var OUT = exit === "none" ? 0 : 0.45;
                var duration = Math.max(0.001, parseFloat(root.dataset.duration || "4"));
                var OUT_START = duration - OUT;
                var CUE_MIN = 0.85;
                var CUE_MAX = Math.max(CUE_MIN, OUT_START - THROW - 0.05);
    
                var cues = String(
                  vars.cues == null || String(vars.cues).trim() === "" ? "0.9, 1.7, 1.95" : vars.cues,
                )
                  .split(",")
                  .map(function (token) {
                    return Number(token);
                  })
                  .filter(function (value) {
                    return Number.isFinite(value);
                  })
                  .map(function (value) {
                    return Math.min(CUE_MAX, Math.max(CUE_MIN, value));
                  })
                  .sort(function (a, b) {
                    return a - b;
                  });
    
                /* Author-time motion compiler. A track is one (element, property)
                   pair holding non-overlapping segments; every segment is a pure
                   curve with explicit endpoints. cutAt() is the L1 primitive: it
                   evaluates value and velocity at the cut analytically, truncates
                   the covering segment to a renormalized copy of its own curve,
                   and drops everything later. redirect() continues from the cut
                   with a Hermite ease whose start slope IS the cut velocity. */
                function easeFn(ease) {
                  return typeof ease === "function" ? ease : gsap.parseEase(ease);
                }
    
                function makeTrack(el, prop, initial) {
                  return { el: el, prop: prop, initial: initial, segs: [] };
                }
    
                function endValue(track) {
                  return track.segs.length > 0 ? track.segs[track.segs.length - 1].to : track.initial;
                }
    
                function cutAt(track, time) {
                  var segs = track.segs;
                  while (segs.length > 0 && segs[segs.length - 1].t0 >= time) segs.pop();
                  if (segs.length === 0) return { value: track.initial, velocity: 0 };
                  var last = segs[segs.length - 1];
                  if (last.t1 <= time) return { value: last.to, velocity: 0 };
                  var curve = easeFn(last.ease);
                  var span = last.t1 - last.t0;
                  var f = (time - last.t0) / span;
                  var lo = Math.max(0, f - 0.001);
                  var hi = Math.min(1, f + 0.001);
                  var slope = (curve(hi) - curve(lo)) / (hi - lo);
                  var progress = curve(f);
                  var value = last.from + (last.to - last.from) * progress;
                  var velocity = ((last.to - last.from) * slope) / span;
                  last.t1 = time;
                  last.to = value;
                  if (progress > 1e-6) {
                    last.ease = (function (fullCurve, cutFraction, cutProgress) {
                      return function (u) {
                        return fullCurve(u * cutFraction) / cutProgress;
                      };
                    })(curve, f, progress);
                  }
                  return { value: value, velocity: velocity };
                }
    
                // Cubic Hermite: h(0)=0, h(1)=1, h'(0)=m, h'(1)=0. A hot start
                // slope overshoots past the target and eases back, which is the
                // spring read; the clamp keeps it in the quiet register (L2).
                function hermite(m0) {
                  var m = Math.max(-4, Math.min(4, m0));
                  return function (u) {
                    return u * u * u * (m - 2) + u * u * (3 - 2 * m) + m * u;
                  };
                }
    
                var smooth = hermite(0); // smoothstep: zero slope both ends
    
                // Landing ease: zero-slope start (ballistic hang at the apex),
                // small overshoot past the target, zero-slope settle. C1 all the
                // way through, pure function of progress.
                function landEase(overshoot) {
                  return function (u) {
                    if (u < 0.62) {
                      var a = u / 0.62;
                      return (1 + overshoot) * a * a * (3 - 2 * a);
                    }
                    var b = (u - 0.62) / 0.38;
                    return 1 + overshoot - overshoot * b * b * (3 - 2 * b);
                  };
                }
    
                function addSeg(track, t0, dur, to, ease) {
                  track.segs.push({ t0: t0, t1: t0 + dur, from: endValue(track), to: to, ease: ease });
                }
    
                function redirect(track, time, dur, to) {
                  var cut = cutAt(track, time);
                  var delta = to - cut.value;
                  var ease = Math.abs(delta) < 1e-4 ? smooth : hermite((cut.velocity * dur) / delta);
                  track.segs.push({ t0: time, t1: time + dur, from: cut.value, to: to, ease: ease });
                }
    
                var powerOut = gsap.parseEase("power3.out");
                var cards = cardEls.map(function (el, index) {
                  var pose = poseFor(index);
                  return {
                    el: el,
                    depth: index,
                    landing: null,
                    x: makeTrack(el, "x", 0),
                    y: makeTrack(el, "y", pose.y + 0.05 * H),
                    s: makeTrack(el, "s", pose.s * 0.985),
                    veil: makeTrack(el.querySelector(".sss-veil"), "veil", pose.veil),
                    ring: makeTrack(el.querySelector(".sss-ring"), "ring", 0),
                  };
                });
                var zEvents = [];
    
                // IN: staggered entrances, back card first, front card last.
                cards.forEach(function (card, index) {
                  var pose = poseFor(index);
                  var tIn = (cardCount - 1 - index) * 0.07;
                  addSeg(card.y, tIn, 0.5, pose.y, powerOut);
                  addSeg(card.s, tIn, 0.5, pose.s, powerOut);
                  if (index === 0) addSeg(card.ring, 0.45, 0.3, 0.9, smooth);
                });
    
                // SHUFFLES: one per cue. The back card throws over the top; the
                // rest step one slot deeper. Any card still in flight when a cue
                // fires is cut and redirected, velocity preserved (L1).
                cues.forEach(function (cue) {
                  var back = cards.reduce(function (a, b) {
                    return b.depth > a.depth ? b : a;
                  });
                  cards.forEach(function (card) {
                    if (card.landing && card.landing.t > cue) card.landing.canceled = true;
                    card.landing = null;
                    card.depth = card === back ? 0 : card.depth + 1;
                    zEvents.push({
                      t: cue,
                      el: card.el,
                      z: card === back ? 60 : 40 - card.depth,
                      canceled: false,
                    });
                  });
    
                  cards.forEach(function (card) {
                    var pose = poseFor(card.depth);
                    if (card === back) {
                      // Throw arc: velocity-matched rise to a ballistic apex,
                      // then a landing with one small sanctioned overshoot.
                      redirect(card.x, cue, RISE, KICK_X);
                      addSeg(card.x, cue + RISE, LAND, 0, smooth);
                      redirect(card.y, cue, RISE, APEX_Y);
                      addSeg(card.y, cue + RISE, LAND, pose.y, landEase(0.06));
                      redirect(card.s, cue, RISE, 1.05);
                      addSeg(card.s, cue + RISE, LAND, pose.s, landEase(0.04));
                      redirect(card.veil, cue, THROW, pose.veil);
                      redirect(card.ring, cue, THROW, 0.9);
                      var landing = { t: cue + THROW, el: card.el, z: 40, canceled: false };
                      zEvents.push(landing);
                      card.landing = landing;
                    } else {
                      redirect(card.x, cue, SHIFT, 0);
                      redirect(card.y, cue, SHIFT, pose.y);
                      redirect(card.s, cue, SHIFT, pose.s);
                      redirect(card.veil, cue, SHIFT, pose.veil);
                      redirect(card.ring, cue, SHIFT, 0);
                    }
                  });
    
                  // Compress-resettle: the stack takes the flyer's weight.
                  cards.forEach(function (card) {
                    if (card === back) return;
                    var rest = endValue(card.y);
                    addSeg(card.y, cue + THROW - 0.05, 0.16, rest + BUMP_Y, smooth);
                    addSeg(card.y, cue + THROW + 0.11, 0.22, rest, smooth);
                  });
                });
    
                // EMIT: initial states, then every compiled segment as an
                // explicit fromTo. Segments never overlap per track, both
                // endpoints are authored, eases are pure functions: seek-safe.
                var propFor = {
                  x: function (value) {
                    return { x: value };
                  },
                  y: function (value) {
                    return { y: value };
                  },
                  s: function (value) {
                    return { scale: value };
                  },
                  veil: function (value) {
                    return { opacity: value };
                  },
                  ring: function (value) {
                    return { opacity: value };
                  },
                };
    
                gsap.set(stage, { opacity: 1, y: 0 });
                cards.forEach(function (card, index) {
                  gsap.set(card.el, { opacity: 0, zIndex: 40 - index });
                });
    
                var tl = gsap.timeline({ paused: true });
    
                cards.forEach(function (card, index) {
                  var tIn = (cardCount - 1 - index) * 0.07;
                  tl.fromTo(
                    card.el,
                    { opacity: 0 },
                    { opacity: 1, duration: 0.4, ease: "power2.out" },
                    tIn,
                  );
                  ["x", "y", "s", "veil", "ring"].forEach(function (prop) {
                    var track = card[prop];
                    var toProps = propFor[prop];
                    gsap.set(track.el, toProps(track.initial));
                    track.segs.forEach(function (seg) {
                      var dur = seg.t1 - seg.t0;
                      if (dur < 1 / 120) {
                        tl.set(track.el, toProps(seg.to), seg.t1);
                        return;
                      }
                      var to = toProps(seg.to);
                      to.duration = dur;
                      to.ease = easeFn(seg.ease);
                      tl.fromTo(track.el, toProps(seg.from), to, seg.t0);
                    });
                  });
                });
    
                zEvents.forEach(function (event) {
                  if (event.canceled) return;
                  tl.set(event.el, { zIndex: event.z }, event.t);
                });
    
                // HOLD: completely still after the last landing bump.
    
                // OUT: optional departure; exit none holds until the frame cuts.
                if (exit === "fade") {
                  tl.to(stage, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
                } else if (exit === "up") {
                  tl.to(
                    stage,
                    { opacity: 0, y: -0.07 * H, duration: OUT, ease: "power2.in" },
                    OUT_START,
                  );
                }
    
                tl.seek(0);
                window.__timelines = window.__timelines || {};
                window.__timelines[compositionId] = tl;
              })();
            
  }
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
  P.define("spring-stack-shuffle", {"at":0,"duration":null,"motion":null,"exit":false,"cards":4,"cues":"0.9, 1.7, 1.95","accent":"green","item_exit":"none"}, (tl, target, v) => {
    const root = P.one(target, "spring-stack-shuffle");
    P.oneOf("spring-stack-shuffle", "accent", v.accent, ["green","blue","violet"]);
    P.oneOf("spring-stack-shuffle", "item_exit", v.item_exit, ["none","fade","up"]);
    if (v.cards != null) P.num("spring-stack-shuffle", "cards", v.cards, 3, 5);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET spring-stack-shuffle: the target is already mounted");
    root.dataset.mpCat = "spring-stack-shuffle";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "cards": v.cards, "cues": v.cues, "accent": v.accent, "exit": v.item_exit };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM spring-stack-shuffle: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART spring-stack-shuffle: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT spring-stack-shuffle: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
