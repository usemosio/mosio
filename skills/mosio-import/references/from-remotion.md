# From a Remotion project

Remotion computes every frame in React from `useCurrentFrame()`; Mosio plays a paused GSAP timeline in plain HTML. There
is no automatic converter: you translate each composition by hand, then prove the translation by comparing renders.
Both are frame-exact, so a careful port matches to the frame.

## 1. Inventory first

Read the project's root (`registerRoot`, `<Composition>` entries) and list for each composition: `id`, `width`,
`height`, `fps`, `durationInFrames`, `defaultProps`, and the tree of `<Sequence>` / `<Series>` / transitions under it.
Render the original once with the project's pinned Remotion, `npx remotion render <entry> <CompositionId> original.mp4`:
it is the reference for the comparison.

## 2. Map the structure

| Remotion | Mosio |
|---|---|
| `<Composition width height fps durationInFrames>` | `mosio.json` `width`, `height`, `fps` (whole rates only); scene frames minus transition frames add up to the duration |
| top-level `<Series.Sequence durationInFrames>` or back-to-back `<Sequence>` | one scene per sequence, `frames` = its duration |
| a nested `<Sequence from={n}>` inside a scene | a position on the scene's timeline: start the tweens at `n / fps` |
| transitions between sequences (fade, slide, wipe) | an engine transition (`crossfade`, `push-left`, `wipe-left`) or a transition primitive; overlapping frames shorten the total, as they do in Remotion |
| `<AbsoluteFill>` | a full-frame absolutely positioned `div` |
| `defaultProps`, input props | constants in a shared script or tokens in `shared/tokens.css`; text written literally in the HTML |
| `staticFile('x.png')` | `/assets/x.png`, declared in `assets` |
| `<Img>` | `<img>` with a declared asset |
| `<Video>`, `<OffthreadVideo>` | a clip on a video track (`mosio-media` skill), with `source_in` from `startFrom` and `speed` from `playbackRate` |
| `<Audio>` | a clip on an audio track; volume as `gain_db`, fades as `fade_in` / `fade_out` |
| fonts loaded at render time | font files in `assets/fonts/` with `@font-face` (`mosio-engine` `references/project.md`); a family loaded under an alias (`fontFamily: 'TitleFace'`) must be renamed to the name stored in the file (`fonts.sh` prints it), everywhere it is used |
| `delayRender` for data or fonts | not needed: bake data into the project and declare fonts; scenes have no network |
| three.js through its React wrapper | the `mosio-3d` skill |

## 3. Map the motion

| Remotion | Mosio (inside a paused timeline) |
|---|---|
| `interpolate(frame, [a, b], [x, y], { extrapolateLeft: 'clamp', extrapolateRight: 'clamp' })` | `tl.fromTo(el, { prop: x }, { prop: y, duration: (b - a) / fps, ease: 'none' }, a / fps)` |
| an `easing` option (`Easing.out(Easing.cubic)`, `Easing.inOut(Easing.quad)`, ...) | the matching GSAP ease (`power2.out` for cubic out, `power1.inOut` for quad in-out, ...) |
| `Easing.bezier(...)` | the closest named ease; check the motion in the comparison |
| several input points (`[0, 20, 40]`) | keyframes on one tween, one segment per pair of points |
| `interpolate` without clamping | the value keeps moving outside the range: extend the tween to the scene edges with the same rate |
| `spring({ frame, fps, config })` | sample it with the project's own `remotion` package (snippet below) and paste the values as keyframes; do not re-implement the spring |
| `random(seed)` | the same numbers written as literals, or `__mosio.random()` stored in constants once |
| values computed from `frame` in render (`Math.sin(frame / 10)`) | precompute them per frame as keyframes, or rewrite as tweens; Mosio refuses function values (`W_GSAP_FUNCTION_VALUE`) |

Sampling a spring exactly (run once with Node in the Remotion project, then paste the output into the scene):

```js
// sample.mjs: values of the original spring, one per frame
import { spring } from "remotion";
const fps = 30, delay = 10, frames = 150, config = { damping: 12, stiffness: 120, mass: 1 };
const v = [];
for (let f = delay; f < frames; f++) v.push(+spring({ frame: f - delay, fps, config }).toFixed(4));
console.log(JSON.stringify(v));
```
```js
// in the Mosio scene: one keyframe per frame from the delay on, the value mapped as the original maps it
const S = [/* pasted values */], from = -400, to = 0, fps = 30, delay = 10;
tl.set(box, { x: from }, 0);
tl.to(box, { keyframes: S.map(s => ({ x: from + (to - from) * s, duration: 1 / fps, ease: "none" })) }, delay / fps);
```

Rules that matter more than they look:

- Remotion's `interpolate` is linear by default. Keep it linear where the original is linear (fidelity first). A linear
  move (x, y, scale) raises `W_MOTION_LINEAR_UI`; linear fades are not flagged. Keep the warning with a reason in
  `IMPORT.md`, or ease it if the person asked for a better version rather than a copy.
- Every value must come from the timeline: no reading the clock, no state that carries from one frame to the next.
- Give each text and moving element a `data-mosio-id` as you write it.

## 4. Verify against the original

```sh
mosio check P && mosio inspect P
mosio render P -o out/port.mp4
replicate-video diff original.mp4 port.mp4 -o .import/diff
```

Open `worst.jpg` and `shots.jpg`. The usual differences: an ease that is close but not exact (compare a `strip` of the
move from both), a font substitution, a transition whose overlap shortened or lengthened the film, video that starts at
the wrong source time. Fix the conversion errors that affect timing, cuts or words, run a second diff, and list what
is left in `IMPORT.md`.
