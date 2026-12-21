# Primitives: pick and install

GSAP building blocks in `primitives/`; `node scripts/prim.mjs list` is the current set, and when it names one this page
does not, read its manifest with `prim.mjs show`. Each adds tweens to your paused timeline, applies the role eases and
durations of `references/timing.md`, and is deterministic (no random, no repeat, no wall clock). They save time on
standard moves; hand-written GSAP (`references/timeline.md`) is better for anything with a specific idea.

## When to pick one (workflow step 3)

Decide before writing scenes, from the storyboard, and install only what the plan names:

1. For every beat, find its job in "Pick by job" below and note the first choice. Hand-write the beat instead when it has
   a specific idea no primitive carries (a drawn object, a diagram).
2. Seams: most are hard cuts. A soft change between two scenes is `wipe-left` or `crossfade` in `mosio.json`; a change
   that needs an effect (iris on a point of interest, `dip-to-color` for a chapter break, `zoom-through` or `blur-swap`
   for energy) is a transition primitive, run as `mode: 'out'` at the end of one scene and `mode: 'in'` at the start of
   the next, or `mode: 'between'` to swap two layers inside one scene. Choose different kinds for different seams.
3. Install the list in one command and use the calls from `primitives/<id>/scene.html`:

```sh
node scripts/prim.mjs install my-video title-card,rise,count-up,cta-lockup,iris
```
```js
MosioPrims.iris(tl, null, { mode: 'out', from: '[data-mosio-id="a/scene"]', at: 2.4, duration: 0.7, cx: 70, cy: 45 }); // end of scene a; scene b runs mode: 'in' with its own `to` layer
```

## Install and use

Run from a checkout of the Mosio repo (the tool is `scripts/prim.mjs`; run it where node is available, i.e. a sandbox):

```sh
node scripts/prim.mjs list                       # id, kind, one line
node scripts/prim.mjs show split-reveal          # manifest: vars with defaults, use_when, avoid_when, pairs_with
node scripts/prim.mjs install PROJECT split-reveal,per-word-rise,pop,cursor-click,count-up,rise,cta-lockup
```

`install` copies `shared/mosio-prims.js` (core plus only the primitives you name), `shared/prim.css` and
`shared/tokens.css` (if absent) into the project and declares them and `gsap@3.15.1` in `mosio.json`. It reformats
`mosio.json` (same content). Install only what you use; the animation lint scans the whole bundle for every scene.
The rules and bars of `title-card`, `lower-third`, `stat-counter` and `bar-chart-reveal` start at a scale of 0.05, so
installing any primitive leaves `check` at 0 warnings.

Then, per scene:

```html
<link rel="stylesheet" href="/shared/tokens.css"><link rel="stylesheet" href="/shared/prim.css">
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script src="/shared/mosio-prims.js"></script>
<h1 data-mosio-id="hook/title">Stale coffee, <em class="acc">again?</em></h1>
<script>
  const tl = gsap.timeline({ paused: true });
  MosioPrims.splitReveal(tl, '[data-mosio-id="hook/title"]', { at: 0.1, duration: 2.4 });
  __mosio.timeline(tl);
</script>
```

- Every call returns `{ at, end, entrance_end, exit_at, hold_s }`: start the next primitive from `end` or `entrance_end`.
- `duration` is the slot: entrance + hold + exit. A longer slot becomes hold; the motion does not slow. A slot too short
  shrinks motion and stagger together. `exit: true` adds an exit of 0.6x the entrance at the end of the slot.
- Unknown vars throw `E_PRIM_VAR`; a missing part throws `E_PRIM_PART`; a missing target `E_PRIM_TARGET`.
- Colours and sizes come from `shared/tokens.css` (`--bg --main --accent --text --text-on-accent --surface --text-dim
  --font-display --font-body --fs-display --fs-body --margin --radius`). Change the tokens, not the primitive. `install`
  writes `tokens.css` sized for the project's canvas (a 9:16 project gets `--w: 1080px; --h: 1920px`). It copies Inter
  into `assets/fonts` and declares it when this machine has it (`--fonts-from DIR`); otherwise `prim.css` has no
  `@font-face` and the primitives use your `--font-display` / `--font-body`.
- The text stays literal in your HTML next to its `data-mosio-id`. Text primitives split text nodes in place and keep
  inline markup.
- Check `use_when` and `avoid_when` in the manifest before using one; `pairs_with` lists what works beside it.

## Pick by job

| Job of the beat | First choice | Second choice |
|---|---|---|
| opening title | `title-card` | `split-reveal` over `ken-burns` |
| one line of explanation | `per-word-rise` | `rise` |
| hero headline of 2 to 8 words | `split-reveal` | `rise` |
| name a speaker or place | `lower-third` | `fade` |
| one big number | `stat-counter` | `count-up` |
| compare 3 to 7 values | `bar-chart-reveal` | `stat-counter` per value |
| show where to click | `cursor-click` with `press` | `pop` on the button |
| a stickman or simple character acts (runs, jumps, fights, reacts) | `stick-figure` with timed `acts` (`references/character.md`) | never hand-written joint maths |
| a hit, a collision or a heavy landing | `impact-burst` on the contact frame, with a camera `shake` and the sound | `sparks` |
| point a label at a part of the picture | `arrow-draw` aimed with `to` (a selector) | `focus-box` |
| make one element the subject, dim the rest | `focus-box` with `on` | `zoom-to` |
| move into a detail and back | `zoom-to` with `on` | `ken-burns` (pictures only) |
| a trend over time from one series | `line-draw` | `bar-chart-reveal` |
| a percentage or a share of a whole | `ring-progress` | `stat-counter` |
| show a screen, app or site | `device-frame` (phone, laptop, browser) | a plain screenshot with `rise` |
| point at the key phrase of a line | `highlight-sweep` | `underline-draw` (lighter) |
| a short title that should feel built | `letter-cascade` | `split-reveal` |
| a statement uncovered softly | `mask-reveal` | `blur-in` |
| one slot in a sentence that changes | `word-swap` | `split-reveal` per sentence |
| a query, command or line being typed | `typewriter` | `per-word-rise` |
| picture or background | `ken-burns` | `blur-in` |
| badge, price, button | `pop` | `fade` |
| panel from an edge | `slide` | `clip-reveal` |
| call to action | `cta-lockup` | `pop` + `fade` |
| change inside a scene | `blur-swap` (soft), `iris` or `shape-wipe` (a point of interest), `split-screen` (before and after) | `dip-to-color` (chapter break) |
| a celebration on a click or a result | `confetti-burst` (at the click time, origin on the button) | `sparks` (dark grounds) |
| depth or atmosphere behind a title | `dust-drift` | `snow` (seasonal, calm) |
| a landing, a vanish, steam | `smoke-puff` | `fade` |
| change with energy | `zoom-through`, `whip-pan` (same direction as the reading) | `glitch-cut` (tech topics only) |
| a hand-made, paper or drawn look (lessons, stories) | `svg-stroke-trace`, `stitched-text-draw`, `paper-collage-reveal`, `ink-bleed-reveal` | `torn-paper-rip`, `page-turn` or `paper-tear` at a seam |
| a word or shape that becomes the next one | `text-match-cut`, `match-cut`, `morph-swap` | `strikethrough-replace`, `text-state-swap` |
| captions driven by word timings | `caption-karaoke`, `caption-dim-progress`, `caption-outline` (calm, readable) | `caption-handwrite`, `caption-bounce-in`, `caption-slot` |
| a number or code that rolls into place | `slot-machine-roll` | `count-up` |
| a region of Indonesia | `indonesia-map` | `focus-box` on a picture of a map |
| a terminal or code being typed | `terminal-simulator` | `typewriter` |

Use at most 3 primitives per scene and one in-scene transition style per video. Do not use the same entrance on
every element: change primitive by role.

## Catalogue

There are 144 primitives (`node scripts/prim.mjs list`, by kind: about 50 text, 36 motion, 23 commerce, 13 transition,
10 structure, 6 data, 6 particles). The table below covers the core set; for any other id, `node scripts/prim.mjs show ID`
gives its parts, variables with defaults, `use_when`, `avoid_when` and a usage line. Some of the newer text primitives
keep moving after they land (gradient drifts, shimmer, neon flicker, endlessly trading lines, dancing letters): they
suit a logo sting or a title held over music, not a line someone must read, and `mosio check` may report them with
`W_MOTION_TITLE_DRIFT` / `W_MOTION_LOOP_TITLE` when used on titles. Keep the warning only with a reason.

| Primitive | Kind | Target and what it needs | Key vars (default) |
|---|---|---|---|
| `fade` | motion | elements | `stagger` 0.09 |
| `rise` | motion | elements; headings, cards, rows | `distance_pct` 40, `stagger` 0.09 |
| `slide` | motion | elements that belong to an edge | `from` left, `distance_pct` 60 |
| `pop` | motion | small accents; the only overshoot | `from_scale` 0.7 |
| `blur-in` | motion | atmospheric reveal; not small body text | `blur_px` 16 |
| `clip-reveal` | motion | images, charts, underlines; clips shadows | `from` left |
| `count-up` | motion | one element whose text is the final number | `from` 0, `to`, `decimals`, `separator` |
| `ken-burns` | motion | a picture inside a clipping parent; not screen recordings | `scale_per_s` 0.03, `max_scale` 1.2, `pan`, `pan_pct` 4 |
| `zoom-to` | motion | the scene's content layer; scales and pans so the element `on` names fills a share of the frame, holds, returns; replaces any transform the layer already has | `on` selector, `fill` 0.6, `max_scale` 4 |
| `split-reveal` | text | text elements; words slide up from a mask | `by` words or chars |
| `letter-cascade` | text | titles of 1 to 4 words; letters drop in a frame apart and straighten | `from` bottom, `tilt_deg` 10 |
| `highlight-sweep` | text | `span`s around the words to mark (at most 3 per sentence) | `tone` accent, `height_pct` 58, `stagger` 0.25 |
| `underline-draw` | text | `span`s around the words; never on a span that also has a highlight | `tone` main, `thickness_em` 0.09 |
| `mask-reveal` | text | a title or statement; not small body text | `from` left, `feather_pct` 35 |
| `word-swap` | text | a slot in a sentence with parts `word` (2 to 5); not inside a title | `hold_each` 1.2, `direction` up |
| `typewriter` | text | one element of 3 letters or more; adds a caret | `cps` 22, `caret` blink |
| `per-word-rise` | text | sentences of 5 to 14 words | `distance_pct` 50 |
| `title-card` | structure | root with `data-mp` parts `title` (required), `eyebrow`, `subtitle`, `rule` | `gap_s` 0.25 |
| `lower-third` | structure | root with parts `name` (required), `role`, `bar` | |
| `cta-lockup` | structure | root with parts `headline`, `button` (required), `sub` | `hold_min_s` 1.5 |
| `arrow-draw` | structure | full-frame layer with part `label` (required); draws a curved leader line from the label to the element `to` names | `to` selector, `curve` 0.18, `head` true, `draw_s` 0.7 |
| `focus-box` | structure | full-frame layer with part `box` (required); outlines the element `on` names and dims the rest, following it | `on` selector, `pad` 0.35, `dim` 0.6 |
| `device-frame` | structure | `.mp-device` with part `screen` (required) holding a screenshot, video or markup | `device` browser, `fill` 0.9, `place` [50, 50] |
| `cursor-click` | structure | full-frame layer with parts `cursor` (required), `ripple`; aims at the `press` element | `press` selector, `from` [15,85], `press_at` [0.5,0.5], `hotspot` |
| `line-draw` | data | `.mp-line-chart` sized by CSS, optional parts `dot`, `label`; one series | `data` array, `smooth` false |
| `ring-progress` | data | `.mp-ring` with part `value` (required), `figure`, `label` | `value`, `max` 100, `sweep` 360 |
| `bar-chart-reveal` | data | root `.mp-bars` with `.mp-bar` children, `--v` 0 to 100, parts `fill` (required), `value`, `label`; class `is-hot` highlights | `stagger` 0.1 |
| `stat-counter` | data | root with parts `figure`, `value` (required), `label`, `rule` | `from`, `to`, `decimals` |
| `iris` | transition | `null`; layers `from` and `to` | `cx` 50, `cy` 50 |
| `zoom-through` | transition | `null`; layers `from`, `to` | `zoom` 2.2 |
| `blur-swap` | transition | `null`; layers `from`, `to` | `blur_px` 24 |
| `dip-to-color` | transition | `null`; layers `from`, `to`; `color` is a token | `color` bg, `id` |
| `whip-pan` | transition | `null`; layers `from`, `to`; not in calm scenes | `dir` left, `blur_px` 40 |
| `shape-wipe` | transition | `null`; layers `from`, `to`; not next to `iris` | `shape` circle or diagonal, `cx`, `cy` |
| `split-screen` | transition | `null`; layers `from`, `to` | `axis` vertical, `style` doors |
| `glitch-cut` | transition | `null`; layers `from`, `to`; short and subtle | `intensity` 1 |

Common vars on all but a few: `at` (start, s), `duration` (slot), `motion` (override natural entrance), `exit`.
Transitions take `mode`: `between` swaps two stacked layers; `out` and `in` cover a hard cut between two scenes.
CSS classes for the structure markup (`mp-scene`, `mp-center`, `mp-display`, `mp-body`, `mp-big`, `mp-button`,
`mp-stat`, `mp-bars`, `mp-bar`, `mp-lower-third`, `mp-cursor-layer`, `mp-eyebrow`, `mp-rule`) are in `prim.css`; copy
the markup from `primitives/<id>/scene.html`, a complete runnable scene for each primitive, and the six-scene
`primitives/example` project.

### Particles

`confetti-burst`, `confetti-rain`, `sparks`, `snow`, `dust-drift`, `smoke-puff` draw into a `<canvas class="mp-fx">` (or a
positioned container) and are computed in closed form from `seed` and time, so any frame renders alone. Shared vars:
`seed`, `count`, `colors` (token names), `gravity`, `drag`, `wind`, `life`, `size`; the burst-type effects (`confetti-burst`, `sparks`, `smoke-puff`) also take `origin` [x, y] percent. More than
2000 particles in one scene raises `W_PARTICLES_BUDGET`. Use one effect as an accent or one as a layer, not several:
additive ones (`sparks`, `dust-drift`) wash out on light grounds, and moving dots behind text compete with reading.
Change `seed` rather than copying a call when two scenes need different-looking bursts.

## Limits worth knowing

- `arrow-draw`, `focus-box` and `zoom-to` aim at an element by selector, like `cursor-click` with `press`: never give them
  typed coordinates. At most three arrows in a scene; past that, use one `focus-box`.
- `zoom-to` past 3x softens screenshots, and pushes neighbouring text out of frame; animate an inner element if the
  layer already has `ken-burns` or `slide`.

- `cursor-click`: give `press` (the selector of the button) and no `to`. The click point is measured from that element at
  the moment of the click, and the tip of the arrow lands on it, wherever layout put the button. `to` (percent of the
  frame) is only for a click on something that is not an element, and then the still at the click frame is mandatory.
- `ken-burns` has a fixed speed (a longer slot holds at the end).
- `blur-in` and `blur-swap` are slow to render at large blur; preview them with `--draft`
  (`delivery.md`).
- `count-up` needs the unit in its own element; `stat-counter` expects one number per scene.
- The primitives are a starting point for taste, not a floor for it: a scene made only of the first-choice primitive for each
  job is the default look. Mix with a hand-written idea per video.
