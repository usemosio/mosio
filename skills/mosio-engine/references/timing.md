# Timing: clock, eases, stagger, holds

Units: seconds. At 30 fps a frame lasts 0.033 s and 0.1 s is 3 frames; put every start and length on whole frames. The
numbers are starting values; when a brief says faster or calmer, change numbers.

## 1. The clock of a scene

Scene length = lead-in (0.2 to 0.5 s) + entrances + stagger spread + hold + exit.

- Entrance lengths: small parts 0.2 to 0.45; captions and fades 0.4 to 0.5; a line of text 0.5 to 0.8; cards and slides 0.5
  to 0.6; panel or full-frame move 0.7 to 1.2; bars and clip reveals 0.8; blur-in 0.7; snap-in for kinetic words 0.15 to 0.3;
  count-up 1.2 to 1.6.
- Group the lengths into tiers (very quick, quick, medium, slow) and use each tier for a type of thing; keep the slowest
  entrance at least three times the quickest. All entrances equal reads as one voice reading a list.
- Seam lengths: 0.3 to 0.6 s for engine transitions; a calm film may use up to 1.0 s.
- Pace: something new every 0.5 to 1.5 s, never a gap above 3 s, social 0.4 to 0.8 s. A scene carries one idea and lasts 2.5 to
  5 s (explainer 3 to 8 s, social 0.8 to 3 s); the payoff scene is longest. Scene count: 15 s is 3 or 4 scenes, 30 s is 5 to 7,
  60 s is 8 to 12. A single set that stays on screen past 7 s needs a cut.
- Opening: subject, ground or first mark visible at frame 0, readable by 0.1 s, first motion by 0.3 s, first message by 1 s.
- Closing: the last line holds 2 s or more, the last second has a moving part, the last image outlasts speech by about 1 s.
- Make a payoff land at normal speed after a 0.3 to 0.75 s pause, with the process before it running fast.
- A treatment gets old after about 6 s. Add a new treatment or a hold; never stretch tweens.

## 2. Eases by job

| Job | Ease | Notes |
|---|---|---|
| arrive (entrance, reveal, count) | `power3.out`; hero `expo.out` | decelerates into rest |
| depart (exit) | `power2.in` (`power3.in` for a punchy one) | never an arrival ease |
| travel between two resting points | `power2.inOut`; gentle long moves `sine.inOut` | |
| accent mark | `back.out(1.5)` | small, non-text, once per scene at most |
| slow drift over a still | `sine.inOut` | |
| constant (spin, progress, ticker) | `none` | the only legitimate linear |

- Linear on a visible move above 0.3 s looks mechanical (`W_MOTION_LINEAR_UI`).
- Use one or two eases in a scene, picked by job. Nearly all tweens on one curve is the signature of generated work
  (`W_MOTION_SAME_MOTION`).
- Overshoot suggests a light, springy object, so keep it for small marks that then rest. Not on read text, panels, UI,
  opacity, colour or numbers; a counter ends exactly on its value (`W_MOTION_OVERSHOOT_TEXT`).
- Entrances never start at scale 0 (`W_MOTION_SCALE_FROM_ZERO`): use 0.85 with opacity 0 and 40 to 120 px of travel; a rule or bar
  grows from 0.05.
- Quick arrival then a soft landing; if a curve spends half a second slowing, shorten the tween and give the hold the time.
- Vary speed in a beat: quick in, slow while read, quick out.
- Larger parts move slower and bounce less (a panel 0.9 s, no bounce; a chip 0.35 s, may bounce). Anticipation before a big
  move: a counter-move of 5 to 20 % for 0.12 to 0.2 s. Trailing parts lag 0.05 to 0.15 s.
- Blur suits quick moves and blur-to-sharp type (24 px to 0 in 0.4 s); above about 40 px per frame (1200 px/s at 1080p) a
  moving object strobes without blur; about 700 px/s can be followed by eye.

## 3. Stagger

| Items | Gap (s) |
|---|---|
| rows, cards, bars | 0.06 to 0.12, default 0.09 |
| words | 0.06 to 0.12; ten words span about 1 s |
| letters | 0.02 to 0.05, only for a name or kicker, 24 letters at most |

Spread of a whole cascade: about 0.5 to 0.6 s, never above 1.2; beyond seven items stagger a few, bring the rest as one block.
Three or more starts on one frame raise `W_MOTION_NO_STAGGER`. Keep gaps within 30 % of their average. Use a different rhythm
in neighbouring scenes. The next move starts 0.1 to 0.3 s before the last one settles; secondary parts start 0.06 to 0.2 s
after the hero and travel half to two thirds as far. Reading order sets the order.

## 4. Exit

0.35 to 0.7 of the entrance, default 0.6, depart ease, no stagger (`W_MOTION_LONG_EXIT` fires above 0.7). Optional for the
last scene and for scenes that leave by a moving seam. To swap text, clear the old text first (0.15 to 0.3 s) rather than
cross-dissolving.

## 5. Hold

Hold is time with all text fully legible, counted from the last character settling.

- Floor: `max(1.2, 0.4 + 0.32 x words)` s. Comfortable, for lines that carry the story: `1 + 0.3 x words`.
- Ceiling: read time + 1.5 s, at most 5 s; cut any line beyond 8 words instead of holding it.
- Narration: plan 2.5 to 3 words per second, then measure the real voice (words divided by audio length) and fit the
  scenes to it.
- If a line is too short on screen, add hold or cut words; do not slow the motion or shrink the type.

## 6. Settled means still

After landing, titles and numbers stay put (`W_MOTION_TITLE_DRIFT`, `W_MOTION_LOOP_TITLE`). Keep a held frame alive with one
other part: a background shape drifting 1 to 3 s on `sine.inOut`, a counter, a caret, a rule still drawing, a picture
pushing 1.03 to 1.08. Motion everywhere does not count.

## 7. Camera and depth

Move the camera only for a reason. Push 1.03 to 1.10 over 2 to 5 s on `sine.inOut`; 1.15 inside 2 s looks like a stock
zoom. One move per shot, then hold; no push-and-return within 2 s, no chained zooms of 1.5x or more, no reversal. Moves under
2 s use an arrival ease, longer ones `sine.inOut`. A camera that stops and restarts within 0.45 s jolts. Parallax factor 0.2
to 0.5 for far layers, three to four times that for near ones. To focus, dim the rest to 25 to 40 % for 1 to 1.2 s. Keep
camera motion under about 60 % of the film.

## 8. Seams

A transition says something (time passed, place changed, this became that); otherwise cut.

**Choose per beat, on the storyboard, before building.** For each change between two shots decide:

| What changes | Seam |
|---|---|
| the next shot continues the same thought (a benefit after a benefit, a step after a step) | hard cut |
| the story turns (problem to answer, feature to proof, proof to offer) | `wipe-left`, or `crossfade` when no text is on screen at the seam |
| a chapter or mood break, or the close | `dip-to-color` or `iris` (the iris centre on the thing that matters next) |
| a burst of energy, once or twice a film | `zoom-through`, or `blur-swap` for a softer version |
| a clip that must feel like moving on in space | `push-left`, sparingly; it is the loudest engine kind |

Rules: start from cuts and promote only seams with a reason; most seams of a film stay cuts. Never use one transition
type on every seam: three or more changes where one kind carries more than 70 % raise `W_MOTION_SAME_TRANSITION`, and a
slide on every seam is the repeated move viewers notice first. Vary the kind and the length (9 to 18 frames, a calm
film up to 1.0 s). Never crossfade text over text. Engine kinds are `crossfade`, `wipe-left`, `push-left`; the rest are
primitives (`iris`, `zoom-through`, `blur-swap`, `dip-to-color`) that run inside a scene, or as an `out` in one scene and
an `in` in the next across a hard cut (`zoom-through` there takes `fade: false`, or the seam dips to the background for
about 0.3 s). Carry a shape or card across a seam with matching centres.

## 9. Verify motion

Stills show layout, not timing. Verify timing in three passes:

1. **Table from code:** for each line note lands, leaves, words, hold, floor.
2. **Frame hashes:** `mosio frames P --scene S --frames all -o h.json`, then `node $SK/scripts/spans.mjs h.json`. Read
   `first_change_s` (motion within 0.3 s of a cut; after a seam the first frames may be static), `static_spans` (15 frames
   or more is a pause: fine under a hold, a defect if nothing else moves), `static_tail_s` (the last second should change)
   and `changing_share`. Hashes say that something changed, not what; the code table says what.
3. **Frame samples** at entrance start, one third, two thirds, settled, exit start, last frame. An arrival on `power3.out`
   covers about 88 % of its distance by the halfway point.

If a cut feels crowded, delete the tweens that do not point at the hero and re-run the hash check. If the note is "too fast", stretch camera moves only, to roughly 1.4x their current length, and leave entrances alone.

## 10. Primitives

Primitives (`references/kit-primitives.md`) follow these numbers themselves; reuse them beside hand-written tweens.
