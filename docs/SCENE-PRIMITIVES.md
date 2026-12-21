# Scene primitives (`/_lib/mosio/mosio.min.js`)

A thin layer of composable motion primitives on a paused GSAP timeline, built into the engine. A scene loads it after
GSAP, with no `libraries` entry (it ships with the engine, like the runtime, so there is no version to pin):

```html
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>
<script src="/_lib/mosio/mosio.min.js"></script>
```

It never replaces GSAP. Every primitive adds tweens or a frame hook to *your* `gsap.timeline({ paused: true })`, takes
`duration`, `ease` and `offset` overrides, and mixes with plain `tl.to(...)`. Every one is a pure function of the
timeline's time: no wall clock, no unseeded randomness, so a frame seeked to directly equals the same frame played in
order (tests/runtime/mosio-lib.test.mjs checks this in Chromium).

| Primitive | What it does |
| --- | --- |
| `Mosio.captions(script, opts)` | The reading clock: word times from the script (2.5 words a second, longer for long and key words, gaps between phrases). Returns `{ words, phrases, end, at(word), after(word, s), render(tl, el, opts) }`. `at("segi enam?")` is the second that word appears; a word not in the script throws `E_CAPTION_WORD`. In a script string, `*word*` marks a key word and `{two words}` keeps words together. `render` lays out word-by-word lines (one pre-laid line per state, never a reflow) or kinetic words (`mode: "kinetic"`). |
| `Mosio.camera(tl, opts)` | A focus point plus a zoom over parallax layers (`layers: { "#far": 0.5, "#world": 1, "#near": 1.5 }`). Moves: `.to`, `.pushIn`, `.pullBack`, `.pan`, `.drift` (until the next move), `.keys([[t, x, y, zoom], ...])` (monotone, no overshoot), `.shake`. A move's `arrive: true` makes it land on its time (a word). Readers: `.view(t)`, `.toScreen(x, y)`, `.end()`, `.onUpdate((view, t) => ...)`. `anchor: [x, y]` frames the focus off centre. **Handoff between scenes:** write the path once in film seconds and give each scene `sceneStart`; the camera of one scene ends exactly where the next begins. |
| `Mosio.counter(tl, el, { to, from, decimals, prefix, suffix, locale }, t)` | A number counting to an exact value (the last frame is `to`), formatted for the page's `lang` (`4,56` in Indonesian): counters and HUD readouts. |
| `Mosio.spring(tl, targets, vars, t)` / `Mosio.spring.ease(opts)` | A damped-spring ease (`stiffness`, `damping`, `mass` or `bounce`) and its settle time as the duration. |
| `Mosio.safe({ platform })` | The safe zone of this frame (9:16, 16:9, 4:5, 1:1) as a box, `.fits(el)`, and `.css(el)` setting `--safe-*`. |
| `Mosio.ease` | Named eases registered with GSAP: `mosio.land`, `mosio.launch`, `mosio.move`, `mosio.camera`, `mosio.drift`, `mosio.overshoot`, `mosio.snap`, `mosio.breathe`, `mosio.spring`. |
| `Mosio.monotone(keys)`, `Mosio.onFrame(tl, fn)`, `Mosio.readableOn(hex)` | A monotone cubic track; a frame hook that does not replace the timeline's `onUpdate`; black or white text for a colour. |

```js
const tl = gsap.timeline({ paused: true });
const cap = Mosio.captions(["Kenapa sarang lebah *{segi enam?}", "Dinding segi enam *{paling sedikit.}"]);
cap.render(tl, "#cap");
Mosio.camera(tl, { layers: { "#far": 0.5, "#world": 1 } })
  .drift(0)
  .pushIn(cap.at("segi enam?"), { x: 700, y: 900, zoom: 1.6, arrive: true })
  .pan(cap.at("Dinding"), { x: 1700, y: 820, zoom: 1 });
Mosio.counter(tl, "#num", { to: 4.56, decimals: 2 }, cap.at("paling sedikit."));
tl.to("#tag", { autoAlpha: 1, duration: 0.3, ease: "mosio.land" }, cap.at("Dinding"));
window.__timelines = { main: tl };
```

## Source and build

`crates/mosio/src/adapters/mosio.js` is the source; the served file is built from it with
`node scripts/build-mosio-lib.mjs` (esbuild, minified). The build's banner carries the source's sha256, and a unit test
(`server::tests::mosio_lib_min_is_built_from_the_current_source`) fails when the source changed without a rebuild.

## Recipe helpers

A recipe can ship the code for its signature craft on top of these primitives as `role: "helper"` files under
`shared/` (for example `@mosio/visual-story`'s `shared/visual-story.js`). `mosio add` installs them into the project's
`shared/` (listed in `"shared"`) and into every example project of the recipe; `mosio registry get` does not print them,
the recipe's SKILL.md gives their API.
