(function (P) {
  "use strict";
  // Converted from a permissively licensed catalogue item (see primitive.json "source"). The item runs unchanged in a stage
  // whose short side is 1080 px, scaled to the target; its own timeline is nested into yours and time-scaled when the slot is
  // shorter than the item (a longer slot holds the last frame). Colours are theme tokens, fonts are the theme font.
  const ROOT = "mp-c-testimonial-card";
  const NATURAL = 4;
  const MARKUP = "<div id=\"testimonial-card-clip\" class=\"tc-clip clip\" data-start=\"0\" data-duration=\"4\" data-track-index=\"0\" > <article class=\"tc-card\" aria-label=\"Customer testimonial\"> <div class=\"tc-proof\"> <div class=\"tc-rating\" role=\"img\" aria-label=\"5 out of 5 stars\"> <span class=\"tc-stars\" aria-hidden=\"true\"> ★★★★★ <span class=\"tc-stars-fill\">★★★★★</span> </span> <span class=\"tc-rating-value\" aria-hidden=\"true\">5 / 5</span> </div> <blockquote class=\"tc-quote\"></blockquote> </div> <footer class=\"tc-attribution\"> <div class=\"tc-avatar tc-attribution-item\" aria-hidden=\"true\"></div> <div class=\"tc-author tc-attribution-item\"></div> <div class=\"tc-handle tc-attribution-item\"></div> </footer> </article> </div>";
  const ATTRS = {"data-composition-id":"testimonial-card","data-duration":"4","data-fps":"30"};
  const ROOT_ID = "root";
  function item(document, window) {
    
              (function () {
                "use strict";
    
                var root = document.getElementById("root");
                var compositionId = "testimonial-card";
                var card = root.querySelector(".tc-card");
                var proof = root.querySelector(".tc-proof");
                var quoteEl = root.querySelector(".tc-quote");
                var avatarEl = root.querySelector(".tc-avatar");
                var authorEl = root.querySelector(".tc-author");
                var handleEl = root.querySelector(".tc-handle");
                var ratingEl = root.querySelector(".tc-rating");
                var ratingValueEl = root.querySelector(".tc-rating-value");
                var attributionItems = root.querySelectorAll(".tc-attribution-item");
                var vars =
                  window.__mpHost && window.__mpHost.getVariables
                    ? window.__mpHost.getVariables()
                    : {};
    
                /* INVARIANT: getVariables() is the sole owner of content. Missing
                   values use the declared defaults, while intentional empty
                   strings remain empty. Rating zero is valid and cannot fall
                   through to the default. */
                var quoteText = vars.quote == null ? "This changed how we ship." : String(vars.quote);
                var authorText = vars.author == null ? "Ken Tanaka" : String(vars.author);
                var handleText = vars.handle == null ? "@ken" : String(vars.handle);
                var rawRating = Number(vars.rating);
                var rating = Number.isFinite(rawRating) ? Math.max(0, Math.min(5, rawRating)) : 5;
                var ratingText = Number.isInteger(rating) ? String(rating) : rating.toFixed(1);
                var initials = authorText
                  .trim()
                  .split(/\s+/)
                  .filter(Boolean)
                  .slice(0, 2)
                  .map(function (part) {
                    return part.charAt(0);
                  })
                  .join("")
                  .toUpperCase();
    
                quoteEl.textContent = quoteText;
                authorEl.textContent = authorText;
                handleEl.textContent = handleText;
                avatarEl.textContent = initials === "" ? "?" : initials;
                ratingEl.style.setProperty("--tc-rating-fill", rating * 20 + "%");
                ratingEl.setAttribute("aria-label", ratingText + " out of 5 stars");
                ratingValueEl.textContent = ratingText + " / 5";
    
                /* RETIME RANGE: these constants own the complete lifecycle. The
                   reveal uses --ease-standard's GSAP form, power2.out, with the
                   quote first and three attribution items staggered beneath. */
                var IN_BASE = 1.5;
                var OUT_BASE = 0.45;
                var QUOTE_START_BASE = 0.12;
                var QUOTE_DURATION_BASE = 0.7;
                var ATTRIBUTION_START_BASE = 0.82;
                var ATTRIBUTION_DURATION_BASE = 0.56;
                var ATTRIBUTION_STAGGER_BASE = 0.06;
                var durationValue = Number(root.dataset.duration);
                var duration = Number.isFinite(durationValue) && durationValue > 0 ? durationValue : 4;
                var scale = duration < IN_BASE + OUT_BASE ? duration / (IN_BASE + OUT_BASE) : 1;
                var IN = IN_BASE * scale;
                var OUT = OUT_BASE * scale;
                var HOLD = Math.max(0, duration - IN - OUT);
                var OUT_START = IN + HOLD;
    
                var tl = gsap.timeline({ paused: true });
    
                tl.fromTo(
                  proof,
                  { y: "18%", opacity: 0 },
                  {
                    y: "0%",
                    opacity: 1,
                    duration: QUOTE_DURATION_BASE * scale,
                    ease: "power2.out",
                  },
                  QUOTE_START_BASE * scale,
                );
                tl.fromTo(
                  attributionItems,
                  { y: "34%", opacity: 0 },
                  {
                    y: "0%",
                    opacity: 1,
                    duration: ATTRIBUTION_DURATION_BASE * scale,
                    stagger: ATTRIBUTION_STAGGER_BASE * scale,
                    ease: "power2.out",
                  },
                  ATTRIBUTION_START_BASE * scale,
                );
                tl.to(card, { opacity: 0, duration: OUT, ease: "power2.in" }, OUT_START);
    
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
  P.define("testimonial-card", {"at":0,"duration":null,"motion":null,"exit":false,"rating":5,"quote":"This changed how we ship.","author":"Ken Tanaka","handle":"@ken"}, (tl, target, v) => {
    const root = P.one(target, "testimonial-card");
    if (v.rating != null) P.num("testimonial-card", "rating", v.rating, 0, 5);
    const p = P.plan(v, NATURAL, { hold: 0 });
    if (root.dataset.mpCat) throw new Error("E_PRIM_TARGET testimonial-card: the target is already mounted");
    root.dataset.mpCat = "testimonial-card";
    root.classList.add(ROOT);
    const W = root.offsetWidth || P.tokenPx(root, "w") || 1920, H = root.offsetHeight || P.tokenPx(root, "h") || 1080;
    const s = Math.min(W, H) / 1080, doc = root.ownerDocument;
    const wrap = P.el("div", "mp-cw", root);
    wrap.style.width = W / s + "px"; wrap.style.height = H / s + "px"; wrap.style.transform = "scale(" + s + ")";
    const stage = P.el("div", "mp-cr", wrap);
    stage.id = ROOT_ID;
    for (const k of Object.keys(ATTRS)) stage.setAttribute(k, ATTRS[k]);
    stage.innerHTML = MARKUP;
    const vars = { "rating": v.rating, "quote": v.quote, "author": v.author, "handle": v.handle };
    const timelines = {};
    const own = { __timelines: timelines, __mpHost: { getVariables: () => vars } };
    const fake = new Proxy(window, {
      get: (t, k) => { if (k in own) return own[k]; const x = window[k]; return typeof x === "function" && !/^[A-Z]/.test(String(k)) ? x.bind(window) : x; },
      set: (t, k, x) => { own[k] = x; if (k === "__timelines") Object.assign(timelines, x); return true; },
      has: (t, k) => k in own || k in window,
    });
    P.afterFonts(() => {
      try { item(scoped(stage, doc), fake); } catch (e) { throw new Error("E_PRIM_ITEM testimonial-card: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
      try {
      const kids = Object.keys(timelines).map((n) => timelines[n]);
      if (!kids.length) throw new Error("E_PRIM_PART testimonial-card: the item registered no timeline");
      for (const kid of kids) {
        kid.paused(false);
        const dur = kid.duration();
        if (p.k < 1 && dur > 0) kid.timeScale(dur / Math.max(P.frames(1), P.q(dur * p.k)));
        tl.add(kid, p.at);
      }
      } catch (e) { throw new Error("E_PRIM_MOUNT testimonial-card: " + e.message + " @" + String(e.stack).split("\n").slice(1, 3).join(" | ").slice(0, 300)); }
    });
    P.exitFade(tl, p, [root]);
    return p.result;
  });
})(window.MosioPrims);
