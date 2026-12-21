# Particle effects

Six canvas 2D effects for scenes, packaged as primitives: `confetti-burst`, `confetti-rain`, `sparks`, `snow`, `dust-drift` (dust and bokeh),
`smoke-puff`. They are seekable and deterministic like everything else in Mosio: any frame can be rendered first, last, twice or on another
machine and gives the same pixels.

```html
<canvas class="mp-fx" data-mosio-id="hook/fx"></canvas>
<script src="/_lib/gsap@3.15.1/gsap.min.js"></script><script src="/shared/mosio-prims.js"></script>
<script>
  const tl = gsap.timeline({ paused: true });
  MosioPrims.dustDrift(tl, '[data-mosio-id="hook/fx"]', { bokeh: 0.3 });
  MosioPrims.confettiBurst(tl, '[data-mosio-id="hook/fx"]', { at: 1.27, origin: [60, 55], count: 240 });   // a burst on a click
  __mosio.timeline(tl);
</script>
```
Install them like the other primitives (`node scripts/prim.mjs install my-video snow,sparks`); the bundle then also carries the particle engine
(`primitives/shared/particles.js`). `prim.css` has the `.mp-fx` rule that sizes the canvas to its parent. The target can also be any positioned
container: a full-size canvas is created in it. The bitmap takes the size the canvas has in layout, so it follows the project size.

## Why a closed form and not a simulation

A particle library normally keeps state: each step moves every particle from where the last step left it. That is the wrong shape for Mosio,
where a frame must not depend on which frames were drawn before it. Making such a library seekable means replaying from frame 0 with a fixed step
and caching checkpoints, which costs O(frame) per cold seek and one more place where state can leak.

These effects have no state. A counter-based hash gives particle `i` its random numbers from `(seed, i, cycle, slot)`, and its motion is the exact
solution of

    dv/dt = acc - k (v - wind)

(gravity `acc`, drag `k`, ambient `wind`), so the position at age `a` is

    p(a) = p0 + vt * a + (v0 - vt) * (1 - exp(-k a)) / k,      vt = wind + acc / k

Sway, flutter, growth and fades are functions of the age. Streams (rain, snow, dust) give each particle a period equal to its life and a phase from
its hash, so a particle respawns with new random numbers each cycle and `prewarm` starts the stream mid-flight at the first frame. Drawing a frame costs
O(particles) and touches nothing but its own inputs. Sparks get their motion trail for free: the streak joins the particle's position now and `trail`
seconds ago, both closed form. Everything uses the same Chromium and canvas as the rest of the render, so the guarantee is the usual one
([`REPRODUCIBILITY.md`](REPRODUCIBILITY.md)): same project, same machine class, same frames.

There is no randomness, wall clock, timer or endless loop in the code, and the colours are theme tokens (`--accent`), never literals, so the effect
follows the theme. The unit tests check the closed form against a numeric integration of the same equation.

## Presets

| Primitive | Shape | Emitter | Notes |
|---|---|---|---|
| `confetti-burst` | rectangles, discs, streamers that flutter | one shot at `at` from `origin` in a cone | fade out over the last 30 % of life; pair with `cursor-click` for a burst on a click |
| `confetti-rain` | the same pieces | stream from above the frame | `wind` and `sway` |
| `sparks` | streaks with a trail, additive | `mode: burst` or `stream` (fountain) | reads best on dark backgrounds |
| `snow` | soft flakes at three depths | stream from above, in flight at frame 0 | far flakes are smaller, dimmer and slower |
| `dust-drift` | tiny motes plus large soft discs | stream, in flight at frame 0 | `bokeh` is the share of large discs; they breathe |
| `smoke-puff` | soft blobs that rise and swell | burst over `emit_s` | `grow`, `opacity`, buoyant `gravity` |

Vars (all typed; see `node scripts/prim.mjs show <id>` for each preset's defaults):

| Var | Meaning |
|---|---|
| `seed` | integer; the same seed gives the same arrangement |
| `at`, `duration` | start (scene seconds) and, for streams, how long new particles are born (`null` = to the end of the scene); particles in flight finish |
| `count` | particles; hard cap 4000 (150 for `smoke-puff`) |
| `colors` | 1 to 8 theme token names, for example `["--accent", "--text"]` |
| `gravity`, `drag`, `wind` | px/s squared, 1/s, px/s (positive = right) |
| `life`, `life_var` | seconds and random variation (0 to 0.9) |
| `size` | px |
| `origin`, `angle`, `spread`, `speed` | emitter position in percent, cone direction (-90 = up) and width in degrees, launch speed |

Lengths are in 1080p pixels and scale with the canvas height, so the same call looks the same at 640x360 and at 1920x1080. Unknown vars, a `count`
outside the preset's range, a colour that is not a token name and a bad `mode` throw `E_PRIM_VAR`.

## Budgets

| Limit | Value | Where |
|---|---|---|
| particles per effect | 4000 (`smoke-puff`: 150, its large soft blobs are fill-rate bound) | `E_PRIM_VAR` at run time |
| particles per scene | 2000 | `mosio check` warns with `W_PARTICLES_BUDGET` (never fails the check) |
| draw time | 2000 particles at 1920x1080 (150 for `smoke-puff`) stay under 80 ms per frame in the seek stage, where the draw runs, and 200 ms for the whole frame (draw, capture, hash) in the sandbox | `scripts/particles-e2b.sh` |

Measured in the 8 vCPU sandbox (software canvas, no GPU), with an empty scene at 2.5 ms seek and 25 to 38 ms per frame as the baseline: confetti, sparks and
snow at 2000 particles draw in 5 to 17 ms, `smoke-puff` at its cap of 150 in about 33 ms, `dust-drift` with its large additive discs in 32 to 51 ms. A frame
of 2000 particles costs 50 to 80 ms end to end (`dust-drift` 120 to 155 ms), much of it the capture every frame pays.

The check adds up the `count` of every particle call it finds in the scene and its scripts (the preset's default when a call names none) and
reports the call that crosses the budget with `file:line`. It reads literal numbers only, as the other motion checks do.

## Tests

`node --test tests/primitives` runs without a browser: manifests and drift against the code, the state at `t` forwards, backwards and shuffled,
the closed form against numeric integration, caps and typed vars, and the whole drawing of a frame on a recording canvas in any order.
`scripts/prims-e2b.sh` compares three golden frames per primitive. `scripts/particles-e2b.sh` renders every preset twice, in shuffled order on one
page (so it seeks backward and forward), shuffled over three independent pages and along an explicit backward and forward list, and requires identical
frame hashes; it measures the budget above, checks the warning and renders a demo MP4.
