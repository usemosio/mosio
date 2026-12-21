# Plan: brief, storyboard, params, genre defaults

Order of use: write the brief (1), turn it into a direction and storyboard (2), decide how it becomes a project
(3), then read the starting numbers for your kind of video (4). Close with the
hand-off record (5).

## 1. Brief block

Fill these lines before any file exists. Ask the person only what you cannot decide.

| Line | What it fixes |
|---|---|
| audience and screen | aspect, type floors, safe area |
| destination and maximum length | width, height, fps, scene budget, caption rules |
| takeaway: the sentence the viewer repeats afterwards | the spine; two sentences means two videos |
| tone | the numbers in the direction block |
| look: a recipe from `mosio registry search --type recipe` with its look sheet (five to eight traits), or `none` and why | art direction, beat plan, palette, type; the traits the stills are checked against |
| assets on hand: logo, screens, footage, voice, music, font files | what you may not draw or invent |
| next action for the viewer | the closing scene |

Write any assumption in one line. Fix the ending first and plan backwards from it.

**Tone words become parameters.** For each word in the brief, write the values that implement it in this project:

| Word | Parameters to write down (example values) |
|---|---|
| "calm" | entrances 0.8 s `sine.inOut` or `power3.out`, stagger 0.12, holds at the comfortable formula, transitions 0.5 s |
| "urgent" | entrances 0.2 to 0.3 s, a change every 0.5 s, cuts instead of transitions, one accent overshoot per scene |
| "trustworthy" | real screens at 60 % of frame width, no overshoot, one weight pair, ink on paper, numbers with sources |
| "bold" | one word at 240 px or more per scene, ground colour changes at every second seam, 2 to 5 words per scene |

A word left unconverted hands the decision to the default look of whatever model writes the scenes.

## 2. Direction and storyboard

**Direction block**, five lines: ground, ink and one accent (hex values); sizes for hero, support and label; ease and
duration for land, launch, move; how one scene hands over to the next; one idea that only this video has. Put colours and
sizes in `shared/` tokens and times in a `T` constants object per scene.

Sources for the look, strongest first: the project's design spec, the brand's own files and tokens, a reference the
person supplied (borrow its pacing and entrance style, not its subjects or words), then the world of the subject itself
(material, era, where it will be seen).

**Before committing to a look**, sketch two or three different directions in a few lines each (what the first two seconds
show, what the sound is). Pick one on purpose; the first idea tends to be the default look.

**Storyboard line** (one per shot):

`n | start-end s | on screen | motion | hero move | hand-over to next shot`

Write the hand-over as `cut` or as one named transition (`wipe-left`, `iris`, ...) with its reason; most are `cut`, and no
kind repeats on most seams (`timing.md` section 8). A shot whose hand-over you cannot name becomes a hard cut and probably needs rethinking. Each shot should cause the next.
Make the two or three holds that matter as stills first; judge each as a poster before animating.

Rules for the spine:
- Give the film one thread the viewer can follow: a person, an object, a number or a shape that is there from the first shot to the last.
- Win the viewer in the opening 2 to 3 s (about 1 s for social). Frame 0 doubles as the thumbnail, so it shows the subject, not just a logo.
- Show, do not list: a problem the viewer recognises before the answer, two to four benefits each with its own picture, at most three steps; no bullet slides, no identical cards side by side.
- Proof is the real artefact at the moment of the claim. Every claim on screen must be checkable in the material you were given; mark sample numbers as sample.
- A new element comes out of one already on screen. Plant the next set early, small and dim.
- Two tests: sound off (does picture plus on-screen words carry the argument), and logo covered (is the angle still specific).
- How time divides: in `examples/product-ad` (11 s, four scenes), as shares of the scene lengths, hook 22 %, demo 24 %, proof 28 %, close 26 %. In longer films the proof takes the largest share and the opening stays short.
- Ending: one action, performed on screen, held 2 to 3 s with a live part. Cutdowns are separate edits with their own opening.

## 3. Into a project

Pick the route by fit, not by habit.

| Situation | Route |
|---|---|
| a registry recipe was chosen in step 1 | hand-written scenes in its look, from its beat plan and `reference/<name>/` (`references/registry.md`) |
| standard motion on custom layout | hand-written scenes plus primitives: `references/kit-primitives.md` |
| a specific visual idea | hand-written scenes: `references/timeline.md` |

Splitting scenes between authors breaks what should carry across them: a card that jumps at a cut, two sizes for one
headline, an empty first frame. For a short film one author writes all scenes; split only a long piece, by chapter, with
shared tokens and `T` constants agreed first. Extra agents are most useful as reviewers.

## 4. Starting numbers by kind of video

Concrete values to start from (sizes and durations from `layout.md` and `timing.md`; shot lengths and a few accents are
starting picks), then adjust with the tone words of section 1 (energy 0.6 calm to 1.3 hype, 1.0 by
default). Sizes are for 1080 p; durations in seconds; eases use the roles of `timing.md` section 2.

| Kind | Length | One shot | Hero / support type | Eases | Mosio pieces |
|---|---|---|---|---|---|
| promo, launch, ad | 15 to 45 | 2 to 6 | hero 140 to 200, title 96 to 140 / 44 to 60, weight 700 to 800 | hero `expo.out`, rest `power3.out`, out `power3.in` | `product-ad` recipe, `cta-lockup`, `cursor-click`, `pop` |
| explainer, lesson | 20 to 90 | 3 to 7 | 96 to 140 / 44 to 60 | `power3.out`; long moves `sine.inOut` | hand-written SVG, `per-word-rise`, `highlight-sweep`, `underline-draw` |
| title, kinetic type | 3 to 30 | 1 to 3 | 240 to 300 / about 150 | quick `power3.out`, exits 0.4 | `split-reveal`, `letter-cascade`, `mask-reveal`, `word-swap` |
| data story | 15 to 30 | 3 to 5 | value 120 to 200 / labels 32 to 40 | counts `expo.out` over 1.2 to 1.6 | `stat-counter`, `count-up`, `bar-chart-reveal`, `data-infographic` recipe |
| UI walkthrough | 20 to 90 | 3 to 6 | screen at 60 % of width or more / captions 60 to 92 | moves `power2.inOut`, clicks 3 frames | screenshots, `cursor-click` with `press`, `typewriter` |
| talking head, footage | 60 to 600 | follows the speech | lower third at secondary 32 to 44 / label 28 to 36 | cards in 0.4, out 0.25 | `talking-head` recipe, `lower-third`, captions |
| logo sting | 3 to 6 | one | tagline 48 or more | one hit 1 to 3 s in | `pop`, `clip-reveal`, `shape-wipe` |

**Promo.** Open on the problem in words, give the product one decisive reveal, then a few benefits of about 2.5 s each,
every one with a different picture, and end on the action held. "A different picture" means a new framing, not a new
caption: with one product, cut or push to its label, its texture, it in use, it beside the result. The first 1 to 3 s
show the most striking frame of the video (a hero close-up, the claim at full size), not a slow build. Real UI and a cursor that clicks beat any illustration;
a rule or a panel is the only emphasis a screen needs. Pitfalls Mosio flags or you will see in stills: overshoot on headlines
(`W_MOTION_OVERSHOOT_TEXT`), breathing ambient loops, two energetic transitions in a row, UI the product does not have, a
cursor that misses its `press` target. Example: `examples/product-ad`.

**Explainer.** Each scene teaches one idea and each step gets roughly 4 s. Let a single drawing grow as the ideas arrive,
and place every label at the moment its part appears, so words and picture are read together. Hold each label for
`max(1.2, 0.4 + 0.32 x words)` s (`timing.md` section 5). Watch for bullet lists, a finished drawing on the first frame,
and narration that reads the screen aloud.

**Kinetic type.** About ten words in a scene (fewer on a phone), one hero word clearly larger than the rest,
and an entrance chosen for what each word means rather than the same rise for all. Change the layout when the music or
voice turns, and clear the old words together in 0.15 to 0.3 s (`timing.md` section 4). `W_MOTION_SAME_MOTION` catches the one-entrance habit. Example:
`examples/kinetic-quote`.

**Data story.** Let a single figure lead each shot. Keep all values in one constant in the scene so text, bars and
counters always agree, and say where the numbers come from. Make the hero by dimming the rest to 25 to 40 %
(`timing.md` section 7). Frame 0 already shows the empty chart or the starting value. `E_COVERED_TEXT` catches labels
that collide with bars.

**UI walkthrough.** One task from start to finish on real screens. Each click causes exactly one change, on the click
frame; move closer to the part that matters instead of shrinking the screen. Take a still on every click frame.

**Talking head.** The face stays clear. One card per fact the speaker states, never two at once; lower thirds in the
bottom third of the frame; a punch-in of 1.08 to 1.25 held until the sentence ends; captions a phrase at a time
(the `mosio-media` skill).

**Vertical, any kind.** 1080x1920, the subject visible on frame 0, type at 1.3 to 1.4 times the landscape sizes with at most six words a line,
captions in a band of their own for the whole length, everything inside the safe areas of `references/layout.md`. Small
events can come every 0.4 to 0.8 s; a scene still lasts 0.8 to 3 s (`timing.md` section 1) so it can be understood. Seams that move the old
text off (push, cover) read better than fades.

**Logo sting.** Already moving on frame 0, one hit, the wordmark about 0.6 s after the mark, and something still settling
in the last second.

## 5. Hand-off record

End every turn with a short record the next turn (or person) can trust, built from what you ran:

```
revision: <id from mosio log>
ran: check (0 E / n W, kept: CODE reason), inspect [--motion] (n findings fixed), stills at <anchors>, spans <scene>, ffprobe
decided: <the direction chosen and one dropped>
look: <recipe@version, or none and why>; LOOK.md traits ticked n/n (missing: <trait>); palette yours vs example: ground,
      top accents with family, chromatic_share
weakest: <scene@frame> -> <the change you would make next>
not verified: <what no command covered, e.g. sound by ear, playback on a phone>
```
