# GSAP in Mosio: deterministic timelines and patterns

Mosio seeks your timeline to the frame it is rendering. That works only when every visible value is a pure function of
the timeline position. The rules below keep it that way; the lint codes (`W_GSAP_*`) enforce most of them.

## The contract

```html
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script>      <!-- and "gsap@3.15.1" in mosio.json libraries -->
<script>
  const tl = gsap.timeline({ paused: true });                // always paused
  tl.fromTo(sel, { opacity: 0, y: 40 }, { opacity: 1, y: 0, duration: 0.6, ease: 'power3.out' }, 0.5);
  __mosio.timeline(tl);                                      // last line of the script
</script>
```

- One paused master timeline per scene, registered once with `__mosio.timeline(tl)`. Do not call `tl.play()`, and do not
  create free-standing `gsap.to` tweens (they run on the ticker, not on frame time). Put them in `tl`.
- Time is scene-local, in seconds, starting at 0. Absolute positions in the third argument (`0.5`) are the clearest;
  use labels sparingly (the lint cannot read them).
- Exactly one library is available: `gsap` core with its default eases. There is no plugin bundle (no text splitter,
  no draw plugin, no motion-path plugin) and no network. Split text by hand in markup or with a tiny loop at load.

## Never

| Do not | Why | Instead |
|---|---|---|
| `repeat: -1` (`W_GSAP_REPEAT_INFINITE`) | infinite duration | a finite `repeat` that fits the scene, or one longer tween |
| `gsap.utils.random`, `"random(...)"`, `Math.random` driving layout (`W_GSAP_RANDOM`) | values shift when tweens are added | literals; or `__mosio.random()` (seeded per scene) computed once into constants |
| `Date.now()`, `performance.now()`, `setTimeout` for visuals | wall-clock thinking; in a render they are the frame time and stand still within a frame (timing code measures 0 ms: profile in a normal browser or read `<output>.trace.json`) | timeline positions |
| function-valued properties (`x: () => ...`, `W_GSAP_FUNCTION_VALUE`) | run at first render and can read layout | compute numbers first, pass literals |
| building the timeline after `await`/`.then`/timer (`W_GSAP_LATE_TIMELINE`) | early frames render before tweens exist | build synchronously; if you must wait, hold the frame with `const h = __mosio.delayFrame('data'); ... h.done()` before registering |
| `gsap.from()` or `from` on an element that is already hidden (`W_GSAP_FROM_HIDDEN`) | animates 0 to 0, never appears | `fromTo` with explicit start and end |
| two tweens on one property of one element at the same time (`W_GSAP_OVERLAP`) | the later one wins in a surprising way | start the later one when the earlier ends, or use another property |
| `fetch` or any request the page makes while it runs | a render has no network | put the data in the project (`data/*.json`). A CDN `<script src>`, `<link>` or Google Fonts tag is fine: `mosio fix` (it runs before every check and render) downloads it into `assets/ext/`, or points a known library (gsap, three, lottie, d3) at the pinned local copy |

Prefer `fromTo` for every entrance and exit: both ends are explicit, the result is the same wherever you seek, and
the first frame is defined. Without a start state an element is visible before its entrance starts; hide things with
the `fromTo` start values (`opacity: 0`, `yPercent: 115`), not with CSS `display:none`.

## Timing constants and the frame grid

Put every beat time in one object at the top of the script and derive tweens from it, so a retime is one edit:

```js
const T = { land: 0.1, gap: 0.2, sub: 0.9, end: 3.0 };
tl.fromTo(a, ..., T.land);
tl.fromTo(b, ..., T.land + T.gap);
```

Keep each start and duration on the frame grid (at 30 fps, multiples of 1/30: 0.1, 0.2, 0.5, 0.6 are fine; 0.45 is
not, it is 13.5 frames). Convert each time to frames once and round that single value; do not chain rounded steps.

**Named time points.** For moments a person may want to move without opening the code, name them with
`__mosio.at(label, default)`; it returns seconds:

```js
const T = { titleIn: __mosio.at("title-in", 0.8), labelIn: __mosio.at("label-in", 2.0) };
```

Overrides live in `timing.json` and are set with `mosio edit P time-point SCENE LABEL SECONDS` (one revision);
`mosio scene times P` lists the labels and values. The overrides apply to the whole project (in a project with several
cuts these commands are refused; set the points before duplicating). Use it for the beats that are likely to be retimed (a title landing
on a word of the voice), not for every tween.

## Springs

`__mosio.spring({ stiffness, damping, mass })` is a damped spring computed in closed form, so its value depends only on
time. Create it once, then use it as a GSAP ease over its own settling time:

```js
const s = __mosio.spring({ stiffness: 170, damping: 12 });
tl.to(".card", { y: 0, duration: s.duration, ease: s.ease }, T.land);
```

Under-damped springs overshoot: the engine's overshoot rule applies (small, non-text things only; `W_MOTION_OVERSHOOT_TEXT`).
Raise `damping` for a spring that settles without bouncing. `damping: 0` and non-positive `stiffness` or `mass` throw a
`TypeError`; a spring still moving after 60 s (very light damping) throws a `RangeError`: raise `damping` or `stiffness`.

## Motion blur

A fast move (a whip, a punch, a slam, a fly-in above about 40 px per frame) strobes without blur: the eye sees separate
copies. One line in the scene script makes the camera's shutter real: each frame is the mean of `samples` instants over
the `shutter` share of the frame before it.

```js
__mosio.motionBlur({ samples: 8, shutter: 0.5, ranges: [[2.6, 3.4], [5.0, 5.6]] });  // scene seconds
```

- `shutter: 0.5` is a film camera (180 degrees); 0.3 is crisper, 1 is a long smear. `samples` 6 to 12; more is smoother
  and slower.
- Render cost is up to `samples` captures per blurred frame (a frame that did not change over its shutter costs two),
  so give `ranges` around the fast moves: blur without `ranges`, or over more than half of a scene, is
  `W_MOTION_BLUR_COST` in `mosio check`. A static frame looks the same blurred or not; text that has landed stays sharp.
- Blur only what moves fast: a slow drift with blur looks out of focus. Do not fake it with `filter: blur()` on a
  moving element (it blurs in every direction and has no direction of travel).

## Entrance patterns that work

- **Mask rise** (hero text). Markup `<span class="mask"><span>Word</span></span>`; CSS `.mask{display:block;overflow:hidden;padding:.12em 0 .22em;margin:-.12em 0 -.22em}`;
  tween the inner span `yPercent: 115 -> 0`, `expo.out`, 0.7 to 0.9 s, 0.1 to 0.2 s between lines. The padding
  stops descenders being sliced (0.3 em total).
- **Blur to sharp** for a single word or a short line: `filter: 'blur(24px)' -> 'blur(0px)'` with opacity 0 to 1 over
  0.4 to 0.5 s. Blur only on fast or short moves; heavy blur costs render time.
- **Slide** `x: -140 -> 0` with opacity, `power3.out`, 0.5 s.
- **Fade and lift** `opacity 0 -> 1`, `y: 24 -> 0`, 0.6 s. The quiet default for support text.
- **Draw a rule** `scaleX: 0.1 -> 1` with `transform-origin: left center` (start from a stub, not 0, so frame 0 shows
  something and the scale-from-zero warning does not fire).
- **Stagger** with `stagger: 0.09` on a list; values in `references/timing.md`.

## SVG

Draw-on stroke, without measuring anything: give the path `pathLength="1"` and animate the dash offset.

```html
<path id="line" d="M0 80 C 60 10, 120 120, 200 30" pathLength="1" fill="none" stroke="#b8431f" stroke-width="8"
      style="stroke-dasharray:1;stroke-dashoffset:1"/>
```
```js
tl.fromTo('#line', { strokeDashoffset: 1 }, { strokeDashoffset: 0, duration: 1.2, ease: 'power2.inOut' }, 0.4);
```
Dash flow along a path: keep `stroke-dasharray` fixed and tween `strokeDashoffset` by a multiple of the pattern length
over a finite duration (never repeat forever).

Transform origins: for HTML elements use `transformOrigin: 'left center'` (relative to the element). For SVG
children use `svgOrigin: '120 80'` (coordinates in the SVG's user space) when the pivot is a point on the drawing, and
`transformOrigin: '50% 50%'` for the element's own centre. Mixing them on one element moves it.

SVG text and strokes: lines and leaders drawn over labels will strike the text. Keep labels in HTML above the SVG or give them
a background rect; check the stills.

## Measuring layout safely

`fromTo` renders its start values immediately, so by the time a later line asks `getBoundingClientRect()` the element
may already be shifted, scaled or hidden. Measure first, before any tween is created, or use measurements that ignore
transforms (`offsetWidth`, `offsetHeight`, `offsetLeft`, `scrollWidth`, and `getBBox()` for SVG). Turn the numbers into
constants and pass literals to the tweens (not function values).

## Counters and numbers

```js
const o = { v: 0 };
tl.to(o, { v: 98, duration: 1.4, ease: 'expo.out', onUpdate: () => { el.textContent = Math.round(o.v).toLocaleString('en-US'); } }, 0.6);
```
- Set the element's text to the final value in HTML (so the editor and a still without motion read the truth), and let
  the tween overwrite it. Use `font-variant-numeric: tabular-nums` and a fixed or right-aligned box so digits do not jitter.
- Ease with `expo.out` or `power4.out`; a counter never overshoots its true value. Keep the unit in its own element.
- `count-up` and `stat-counter` primitives do this for you (`references/kit-primitives.md`).

## Charts

Build bars with `transform: scaleY()` from a baseline (one px-per-unit constant), labels riding the bar end, values from one
data array in the script so every number agrees. Bars grow over 0.8 s, 0.07 to 0.1 s apart; lines draw in 1 to 3 s with the
dash trick; annotate the one point that matters on the mark itself, and fade the rest to 25 to 30 % to make a hero.
A bar or rule that grows from a stub (`scaleY: 0.04`) shows a baseline on frame 0.

## Role ease flag (optional)

By default a tween without `ease` uses GSAP's `power1.out`. Setting `__mosio.roleEase = true` before registering the
timeline makes un-eased tweens take a role ease (arrival `power3.out`, leaving `power2.in`, travel `power2.inOut`).
Writing the ease on every tween is clearer and is what the lint reads.

## Debugging a timeline

- Wrong at a frame: `mosio preview P --scene S --frames N` shows frame N exactly; compare the frames either side.
- Nothing moves: `mosio frames P --scene S --frames all -o h.json` then `node $SK/scripts/spans.mjs h.json` lists static spans;
  a whole scene static means the timeline was not registered or was built late.
- Element visible too early or never: check the `fromTo` start state and the stacking order, not the position.
- `E_SCENE_SCRIPT_ERROR` names the exception; `mosio inspect` also lists console errors (`W_CONSOLE_ERROR`).
