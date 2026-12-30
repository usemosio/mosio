/* Hyperframes host for a scene: a paused timeline on window.__timelines, and canvas drawing on the `hf-seek` event, which is the way the
   Hyperframes docs give for canvas. The particle code asks its host for a per-frame callback; here that is hf-seek too. */
(function (g) {
  "use strict";
  g.FilmHost = {
    mount(name, start, frames) {
      const root = document.querySelector('[data-composition-id="' + name + '"] .film');
      const tl = gsap.timeline({ paused: true }), draws = [];
      const onFrame = (fn) => draws.push(fn);
      g.__mosio = { fps: 30, onSeek: onFrame };
      g.Film.build(name, root, tl, { onFrame });
      delete g.__mosio;
      tl.to({}, { duration: frames / 30 }, 0);
      const paint = (t) => draws.forEach((fn) => fn(t));
      paint(0);
      if (draws.length) g.addEventListener("hf-seek", (e) => {
        const f = Math.round((e.detail.time - start) * 30);
        if (f >= 0 && f < frames) paint(f / 30);
      });
      g.__timelines = g.__timelines || {};
      g.__timelines[name] = tl;
    },
  };
})(window);
