# Motion primitives

Thirty-nine GSAP building blocks, twenty-four commerce, structure and text blocks and six particle effects for Mosio scenes. The GSAP blocks add tweens to a paused timeline that you register with `__mosio.timeline(tl)`,
so they render the same on every machine: no randomness, no endless repeats, no wall clock. Colours come from the theme tokens
(`shared/tokens.css`); text stays literal in your scene HTML, next to its `data-mosio-id`.

| Kind | Primitives |
|---|---|
| Motion | `fade` `rise` `slide` `pop` `blur-in` `clip-reveal` `count-up` `ken-burns` `zoom-to` |
| Text | `split-reveal` `per-word-rise` `letter-cascade` `highlight-sweep` `underline-draw` `mask-reveal` `word-swap` `typewriter` `nested-zoom-words` |
| Structure | `title-card` `lower-third` `cta-lockup` `cursor-click` `arrow-draw` `focus-box` `device-frame` `notification-stack` `hud-viewfinder` |
| Data | `bar-chart-reveal` `stat-counter` `line-draw` `ring-progress` `slot-machine-roll` `indonesia-map` |
| Transition | `iris` `zoom-through` `blur-swap` `dip-to-color` `whip-pan` `shape-wipe` `split-screen` `glitch-cut` |
| Commerce | `receipt-print` `voucher-ticket` `qr-pay-scan` `order-tracker` `product-callouts` `rating-summary` `price-drop` `review-card-stack` `loyalty-stamp-card` `bundle-builder` `product-grid-reveal` `variant-picker` `store-location-pin` `open-sign-flip` `payment-methods-row` `scroll-menu-phone` `glass-price-card` `before-after-wipe` `split-screen-compare` `step-explainer` `chat-review-typed` `flash-sale-burst` `menu-price-board` (see below) |
| Particles | `confetti-burst` `confetti-rain` `sparks` `snow` `dust-drift` `smoke-puff` (canvas 2D, closed form; see below) |
| Character | `stick-figure` `impact-burst` (see below) |

Rules for picking and tuning them (ease per role, stagger, exit, hold formula): [`skills/mosio-engine/references/timing.md`](../skills/mosio-engine/references/timing.md).

## Use
```sh
node scripts/prim.mjs list                       # id, kind, one line
node scripts/prim.mjs show rise                  # manifest: vars with defaults, use_when / avoid_when / pairs_with, usage
node scripts/prim.mjs install my-video rise,pop  # copies shared/{mosio-prims.js,prim.css,tokens.css}, declares them and gsap@3.15.1
```
```html
<link rel="stylesheet" href="/shared/tokens.css"><link rel="stylesheet" href="/shared/prim.css">
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script src="/shared/mosio-prims.js"></script>
<h1 data-mosio-id="hook/title">Ship faster</h1>
<script>
  const tl = gsap.timeline({ paused: true });
  MosioPrims.rise(tl, '[data-mosio-id="hook/title"]', { at: 0.3, duration: 3, exit: true });
  __mosio.timeline(tl);
</script>
```
Every call returns `{ at, end, entrance_end, exit_at, hold_s }`, so the next primitive can start where the last one ends. `install` sizes
`tokens.css` for the project's canvas, and copies and declares Inter when it finds it (`--fonts-from DIR`, `$MOSIO_FONT_DIR`);
without it `prim.css` carries no `@font-face`, so set `--font-display` / `--font-body` to the project's fonts.

## Reels, stacks and maps
`slot-machine-roll` turns the characters of `[data-mp=value]` into vertical reels (`charset`: `digits`, `letters`, `alnum` or your own list) that start together, stop `stagger` apart and settle with a small overshoot; characters outside the charset stay still. `notification-stack` slides phone-style cards in from the top (pass `items`, or write `.mp-notif` cards in the HTML), `interval` apart, and compresses the older ones behind the newest (`maxVisible`); `clear` slides the stack back out at the end. `indonesia-map` draws the 33 provinces from simplified Natural Earth shapes and lights the provinces of `highlight` (ISO 3166-2:ID codes) in turn, with optional pins and `values`. Source, version and the simplification: [`indonesia-map/README.md`](indonesia-map/README.md). All three are closed form on the frame clock: no randomness, no wall clock.

## Elastic duration
`duration` is the slot: entrance + hold + exit. Give it more time and the extra becomes hold, the motion keeps its natural
speed. Give it less than the motion needs and motion and stagger shrink together by one factor. `exit: true` adds an exit of
0.6 x the entrance at the end of the slot. Unknown vars throw `E_PRIM_VAR`; a missing part throws `E_PRIM_PART`.

## Commerce
Twenty-three shop-video blocks that build their own markup inside an empty `.mp-com` box (the box sits inside the safe `--margin`, and all sizes are `em` of `--fs-body`).
Their content is typed vars, not HTML: `items` and `callouts` are lists of objects, prices are whole rupiah integers, codes are validated (`E_PRIM_VAR` on a bad value).
Money and numbers are formatted by hand, never with `Intl` or the locale, so every machine prints the same text: `MosioPrims.rp(45000)` is `Rp45.000` and
`MosioPrims.idNumber(1248)` is `1.248` (comma decimals: `idNumber(4.8, 1)` is `4,8`). The only random-looking parts (the QR-like pattern, the voucher code scramble) come from
a seeded generator (`seed` var), so a frame is the same on every render. The QR pattern in `qr-pay-scan` is decoration only: it encodes nothing and cannot be scanned. `variant-picker` takes colours as theme token names (`--main`, `--accent`, ...), never hex values. `store-location-pin` draws an abstract street grid from a seed: it is not a real map. `product-callouts` aims its leader lines at points of a `[data-mp=product]` box through the shared aiming rule below.
```html
<div class="mp-scene"><div class="mp-com" data-mosio-id="shop/root"></div></div>
<script>
  const tl = gsap.timeline({ paused: true });
  MosioPrims.priceDrop(tl, '[data-mosio-id="shop/root"]', { old: 28000, now: 20000, exit: true });
  __mosio.timeline(tl);
</script>
```

## Particles
Six effects drawn on a canvas in the scene: confetti burst, confetti rain, sparks, snow, dust and bokeh drift, smoke puff.
They are not simulated. The state of every particle at time `t` is a closed-form function of `(seed, vars, t)`, so any frame
renders on its own, in any order, forwards or backwards, with no replay and no hidden state. Same call, same pixels.
```html
<canvas class="mp-fx" data-mosio-id="hook/fx"></canvas>
<script>
  const tl = gsap.timeline({ paused: true });
  MosioPrims.snow(tl, '[data-mosio-id="hook/fx"]', { count: 320, wind: 40 });                       // ambient layer
  MosioPrims.confettiBurst(tl, '[data-mosio-id="hook/fx"]', { at: 1.27, origin: [60, 55] });        // at the click
  __mosio.timeline(tl);
</script>
```
Typed vars (see `node scripts/prim.mjs show snow`): `seed`, `count`, `colors` (theme token names such as `--accent`, never literals), `gravity`,
`wind`, `drag`, `life`, `size` and per preset `origin`, `angle`, `spread`, `speed`, `sway`, `bokeh`, `trail`. Lengths are in 1080p pixels and scale
with the canvas. Caps: `count` above 4000 (150 for `smoke-puff`) throws `E_PRIM_VAR`; `mosio check` warns (`W_PARTICLES_BUDGET`) when the effects of one scene add
up to more than 2000. Details, the model and the performance budget: [`docs/PARTICLES.md`](../docs/PARTICLES.md).

## Characters
`stick-figure` is a rigged stickman driven by timed acts: `run`/`walk` arrive at `until`, a `jump` takes off at `at` and lands at
`until`, a `strike` (`punch`, `kick`, `uppercut`) makes contact at `at`, `hit`, `block`, `roll`, `fall`, `get_up`, named poses and faces.
The craft is built in: a wind-up or crouch before the action, a two-frame snap into contact and a short hold, head and arms trailing
the body by `overlap` frames, squash on landing and stretch on take-off, the lower foot kept on the floor, a contact shadow, and the far
limbs drawn dimmer for depth. Joint angles live on `rig.state`, so a custom move is a GSAP tween of those numbers. `impact-burst` is the
contact frame of a hit: put it, the sound and the camera shake on the `contact` time a strike returns in `times`. Lengths are 1080p design
px (the shorter side of the box is 1080), so the same acts fit any output size. Directing them: `skills/mosio-engine/references/character.md`.
```html
<div class="stage" data-mosio-id="fight/hero"></div><div class="stage" data-mosio-id="fight/fx"></div>
<script>
  const tl = gsap.timeline({ paused: true });
  const hero = MosioPrims.stickFigure(tl, '[data-mosio-id="fight/hero"]', { x: 200, ground: 860, acts: [
    { at: 0.2, run: { to: 620, until: 1.1 } }, { at: 1.6, strike: 'punch', lunge: 40 } ] });
  MosioPrims.impactBurst(tl, '[data-mosio-id="fight/fx"]', { at: hero.times[1].contact, point: [52, 55] });
  __mosio.timeline(tl);
</script>
```

## Layout of a primitive
```text
primitives/<id>/primitive.json   manifest (mosio.primitive/1): typed vars + defaults, parts, timing, tokens, use_when, avoid_when, pairs_with, usage, golden frames
primitives/<id>/<id>.js          the implementation (registers MosioPrims.<id> and MosioPrims.<camelId>)
primitives/<id>/scene.html       a complete runnable scene: the usage example and the golden-frame test scene
primitives/<id>/golden/*.png     3 committed 640x360 stills, the only binary data
primitives/shared/               mosio-prims.js (core), particles.js (particle engine, bundled only with a particle primitive), prim.css (layout), tokens.css (theme tokens)
primitives/example/              a seven-scene project that uses 17 of the primitives (check + inspect clean, renders)
```
Structure, data and transition primitives find their pieces by `data-mp="part"` attributes (see the manifest `parts`) or take `from`/`to`
layers (transitions: `between` swaps two stacked layers, `out` and `in` cover a hard cut between two scenes).
`highlight-sweep` and `underline-draw` paint the stripe or line as the background of an inline element you wrap around the words (do not put both on one element); `word-swap` takes `data-mp="word"` children inside a slot element. `typewriter` and `glitch-cut` take no randomness: letters and glitch steps land on whole frames from a fixed table or rate.

## Aiming at an element
`cursor-click` (`press`), `arrow-draw` (`to`), `focus-box` (`on`) and `zoom-to` (`on`) take a selector for the element they aim at, and
share one rule: the element's box is measured at the moment the primitive needs it (the click, the start of the line, every
frame of the focus, the start of the zoom), so transforms, percentages and grid are all included. The measuring waits until
every declared font face has loaded (`MosioPrims.afterFonts`, which holds the frame with a `delayFrame` handle), so text is
measured in its real face, and it runs after the scene script has finished, on the whole timeline: call order does not matter.
The measured fields of the return value (`point_px`, `from_px`/`to_px`, `box_px`, `scale`/`offset_px`) are filled in then, so
they are `null` right after the call. Inside the box, `press_at`, `to_at` and `from_at` pick a point as `[fx, fy]` fractions.

```html
<div class="mp-arrow-layer" data-mosio-id="demo/arrow"><div data-mp="label" style="left:10%;top:12%" data-mosio-id="demo/arrow-label">One click to share</div></div>
<div class="mp-focus-layer" data-mosio-id="demo/focus"><div class="mp-focus-box" data-mp="box" data-mosio-id="demo/focus-box"></div></div>
<script>
  MosioPrims.arrowDraw(tl, '[data-mosio-id="demo/arrow"]', { at: 1.2, to: '[data-mosio-id="demo/export"]' });
  MosioPrims.focusBox(tl, '[data-mosio-id="demo/focus"]', { at: 3, on: '[data-mosio-id="demo/row-2"]', duration: 2.5, exit: true });
  MosioPrims.zoomTo(tl, '[data-mosio-id="demo/content"]', { at: 6, on: '[data-mosio-id="demo/chart"]', fill: 0.6, duration: 3 });
</script>
```
`arrow-draw` adds its SVG line inside the layer and `focus-box` dims the rest of the frame with the box's shadow, so neither covers
the text under it. `zoom-to` returns to the full view by default (`exit: false` stays zoomed); with `clamp` the layer keeps
covering the frame. It starts from the layer's identity transform, so put any other motion (ken-burns) on an inner element. `line-draw` takes its values as `data` (one series) and `ring-progress` reads its final number from the HTML,
like `stat-counter` (`.` is the decimal point). `device-frame` sizes the phone, laptop or browser to `fill` of the safe area (the frame inside `--margin`; it does not avoid 9:16 platform UI zones);
the chrome is CSS in `prim.css`, scaled by the device width. Word-by-word captions are not a primitive: use the Core caption
preset `word-highlight` ([`docs/media/WORD-CAPTIONS.md`](../docs/media/WORD-CAPTIONS.md)).

## Catalogue conversions
Primitives with a `source` block in `primitive.json` were converted by `scripts/convert-catalogue.mjs` from permissively licensed
catalogues (origin, path, licence and commit are in that block; licence texts in [`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md)).
They follow the same API as the others (`MosioPrims.<id>(tl, target, vars)`, elastic `duration`, `exit`). The target is one root
element: an empty one gets the item's default markup, one holding text keeps that text. The CSS of each is in its own
`prim.css` under a `.mp-c-<id>` root class and is appended to `shared/prim.css` by the install and gallery tools. Items the tool cannot
convert cleanly, behavioural duplicates and exclusions are listed in `scripts/catalogue/<batch>-report.json`.
`scripts/catalogue-e2b.sh` is the per-item acceptance run (scene check and inspect, a determinism double render, goldens).

## Tests
`node --test tests/primitives` (manifests, drift between manifest and code, house rules, timing maths; no browser) and, in a sandbox,
`scripts/prims-e2b.sh` (role-ease equivalence, gallery check, golden frames within tolerance, example check/inspect/render) and
`scripts/particles-e2b.sh` (particle frames identical when rendered twice, shuffled, on independent pages and seeking backward; 2000 particles at 1080p under the frame budget; the budget warning; a demo render).
`--update-goldens` regenerates the stills after an intended visual change.
