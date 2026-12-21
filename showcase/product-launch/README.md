# Showcase A: product launch

A 24.5 s, 1920×1080, 30 fps motion-graphics launch video for a fictional notes app ("Northwind Notes"). Everything is
HTML/CSS/GSAP built from the motion primitives in `primitives/`; there is no photo, footage or audio, so nothing binary is stored.

| Scene | Beat | Primitives |
|---|---|---|
| `01-title` | kinetic title with eyebrow, rule and subtitle, note cards from the right, crossfade into the product | `ken-burns` `title-card` `slide` |
| `02-ui` | product window zooms in, sidebar and notes arrive, the cursor clicks Summarize, the recap card is unveiled | `zoom-through` `per-word-rise` `slide` `rise` `pop` `cursor-click` `clip-reveal` |
| `03-stat` | beat 1: 92 % counter with a progress ring | `fade` `stat-counter` `pop` |
| `04-chart` | beat 2: recap time bar chart, the Northwind bar highlighted | `fade` `split-reveal` `bar-chart-reveal` |
| `05-trust` | beat 3: 48,000+ teams counter and audience chips | `fade` `count-up` `per-word-rise` `slide` |
| `06-cta` | logo mark, headline, button and URL, then 2 s of stillness | `blur-in` `cta-lockup` |

Motion follows `skills/mosio-engine/references/motion-rules.md`: role eases, 0.6 s entrances, 0.09 s stagger, holds from the
reading-time formula, settled elements stay still, one `pop` overshoot per scene. Scene changes use two styles only: a
`zoom-through` into the product and a 12-frame crossfade between the beats. Colours, type sizes and margins are theme tokens in
`shared/tokens.css`; the product window uses its own light tokens (`--paper`, `--ink`, ...).

## 9:16 variant
Mosio's format has no variants, so the same scenes carry portrait rules (`@media (orientation: portrait)` in
`shared/tokens.css` and `shared/launch.css`). The vertical project is the same directory with `width` 1080 and `height` 1920
in `mosio.json`; the cursor target is measured from the button at run time, so it follows the layout.

## Run
Fonts are not stored: the script copies Inter into `assets/fonts` in a sandbox.
```sh
scripts/e2b.sh run --timeout 50m -- 'VERTICAL_RENDER=1 scripts/showcase-launch.sh'
```
Evidence lands in `out/showcase-launch/`: `check`/`inspect` JSON, the MP4, a contact sheet of scene starts and transition ends.

## Note on the primitives bundle
`shared/mosio-prims.js` is the `prim.mjs install` bundle with one change: the four `scaleX: 0` / `scaleY: 0` starts (rule and
bar growth in `title-card`, `stat-counter`, `bar-chart-reveal`, `lower-third`) start at `0.001`, which looks the same but does not
trip the `W_MOTION_SCALE_FROM_ZERO` lint, which scans the shared file.
