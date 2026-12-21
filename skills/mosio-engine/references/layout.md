# Layout: frame, grid, type, colour

Numbers for 1920x1080 unless noted; scale by short side for other frames. Sizes count on screen after any camera zoom,
so a label that is fine at 100 % can drop below its floor after a push.

## 1. The frame

| Frame | Essential content stays inside | Captions and key text |
|---|---|---|
| landscape 1920x1080 | 96 px margin as a floor, 120 to 144 default | 80 % box |
| square 1080x1080 | 80 to 96 px | 80 % box |
| 4:5 | top 110, bottom 170, sides 60 | same |
| vertical 1080x1920, destination unknown | top 220 to 290, bottom 380 to 420 (672 for captions that must clear everything), right 120 to 140, sides 60 | same |

Where the destination is known, use its fractions of the frame (top/bottom/left/right): a feed with a bottom button row
0.10/0.22/0.05/0.14; a stories-like layout 0.08/0.20/0.05/0.12; a shorts-like layout 0.06/0.18/0.05/0.12; others 0.05.
Lower thirds sit in the bottom 30 % (raise them in vertical work). Text may not touch the frame edge or a neighbour's box
(`E_OFF_CANVAS`, `E_TEXT_CLIPPED`, `E_TEXT_OVERFLOW`); `inspect` samples only three frames, so run
`$SK/scripts/boxes.mjs` on the frames you choose.

## 2. Grid and composition

- Spacing steps: 8, 16, 24, 32, 48, 64, 96, 128 px; tighter inside a group than between groups.
- A 12-column grid, 96 to 144 px margins; two or three x positions per scene, at most three distinct left edges within 4 px;
  multi-line text and lists left-aligned.
- Unequal splits (4/8 or 7/5), the hero on a third line with room ahead of its direction of travel, optical centre near 46 %
  of the height. Centre only a short title, a lone object or an end card.
- One focal point, off centre; a second item enters after the first has landed. Emphasis comes from contrast against the
  ground, not from raw brightness.
- Scale: the hero should span 40 % or more of one frame dimension (a cluster 40 to 70 %), a screenshot 60 % of the width or
  more, and any graphic that carries a beat roughly 400 x 400 px or larger. A small object alone in an empty frame is
  not a shot: crop, push in, or give it a setting.
- Vertical 9:16: the hero spans 45 to 65 % of the height (an object, a figure, a stacked headline), or the frame is
  split into two zones (picture over words, each about half). A band of plain ground over a third of the height that
  stays empty for more than one beat is the most common vertical failure: a product at 25 % of the height above an empty
  lower half, side-view action on a floor that fills the bottom third. Fix it by framing (scale the subject up, raise the
  horizon so the floor is under a quarter, a low camera), not by adding filler. Measure it: the hero's box height over
  1920 in `mosio inspect` boxes or a still, at the start and middle of every beat. `mosio inspect` warns
  `W_FRAME_EMPTY_BAND` when half a scene's beats leave a quarter of the height bare; a textured floor still counts as
  content there, so judge a floor by eye.
- Empty space must do something: isolate the subject (a beat may be 40 to 60 % empty), or be filled. Emptiness that exists
  because the subject is small is passive.
- Between neighbouring scenes change at least three of layout, scale, value, ground, hue, motion. Light and dark grounds
  alternate (the examples go paper, ink; paper, tomato, ink). Three scenes in one 40 degree hue range are monotone.
- Logo mark at least 5 % of the frame height, lockup 15 to 30 % of the width, in a light and a dark version.
- Demos: the cursor 4 to 7 % of the frame, enters from outside, its click causes the next change on the same frame. Show
  real UI large (text 32 to 45 px or more on screen), establish the workspace, isolate the action at 1.6 to 2x, put the
  result back. Label any missing screen as a placeholder; do not tilt product UI in 3D.
- Never cover a speaker's face with a card or caption; picture-in-picture sits 28 px from the edge at its source aspect.

## 3. Type

Sizes (px at 1080p):

| Level | Size | Use |
|---|---|---|
| hero | 140 to 260 (caps up to 300) | one per moment, the word the scene is about |
| title | 96 to 140 | 4 to 9 % of the frame height |
| reading line | 44 to 60 | never under 36 |
| secondary | 32 to 44 | |
| label, axis, credit | 28 to 36 | never under 24 |
| big number | 120 to 200 | the largest thing on screen |
| burned-in caption | 60 to 92 | subtitles under a video 28 to 34 |

Plan three levels per scene, six distinct sizes at most per frame. Steps between levels are at least 1.25x, the hero at least
1.6x the next level. Support text is smaller and quieter (a muted colour, arrives later, moves less); reduce weight or colour
rather than only size. In vertical frames scale type by 1.3 to 1.4, let hero lines span 70 to 90 % of the width, and use the
full height.

Setting type:

- Display: tracking about -0.03 em, line height about 1.05. Small caps labels +0.04 em; lower case is never tracked out.
  Body: line height about 1.3, 55 to 65 characters per line.
- Weights: titles 700 to 800, body 400 to 500. Thin weights (under 300) shimmer in motion and in compression. Pair a light
  and a heavy weight of one family rather than two close ones.
- Tabular figures for any counter (`font-variant-numeric: tabular-nums`) in a fixed-width box.
- Balanced two-line titles; no lone short word on the last line; numbers stay with their unit.
- Accent colour on one word per line and two per screen at most, at the same weight.
- Words on screen: a title at most 6 words per line; a kinetic scene about 10; about 25 per screen; any line over 8 words is
  cut. Kinetic scenes take 3 to 7 words (1 to 2 for social). When text does not fit, cut words, never size.
- Measure the box after layout rather than trusting the numbers: a headline can pass on paper and cross the edge by 13 px.
- Copy: avoid hype words ("seamless", "unlock", "supercharge", "game-changer", "effortless", "next-level"), "Introducing" and "Meet" as
  openers, "not X, it is Y" turns, triples of adjectives, em dashes and decorative separators; no full stop on a title.
  Spell names exactly as the brief does.

## 4. Colour

- Roles as tokens in `:root`: ground, ink, muted, one accent (a second only if needed), semantic colours. The same thing keeps
  its colour in every scene; palette, faces, radii and stroke widths do not vary between scenes.
- Contrast: 4.5:1 for normal text, 3:1 for large (24 px, or 18.7 px bold); aim for 7:1 on headlines because motion and
  compression erode it. `inspect` measures solid backgrounds only; over gradient, image or video measure in the still and add a
  scrim (30 to 60 % under captions, 55 to 72 % under glass).
- Headlines sit on a flat area, not on a gradient hot spot or a moving blob. Solid ink on a colour field; gradient text only on
  dark grounds and rarely.
- Accent share about 10 % of a frame (25 % at most); use it for one thing: a word, the payoff, the end card, a caret.
  Semantic colours differ from the accent. Colour is never the only signal.
- Tint neutrals (warm ink, cool grey); skip pure black, pure white and mid-grey unless asked.
- Banding: a full-frame dark linear gradient bands in H.264; prefer radial gradients, a solid with a local glow, short ramps or
  1 to 5 % grain. Vignette light. Glow only at a bright point as a flash that settles. No flashes above 3 per second over a
  large area. Never fade a full-bleed ground out (a white flash appears).
- Look from one medium (paper and ink, glass, clay, photographs) with its own rules, not just a palette.
