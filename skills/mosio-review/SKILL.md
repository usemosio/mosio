---
name: mosio-review
description: Review a rendered Mosio video and turn the result into a ranked list of fixes - collect inspect findings, read the seam sheet and chosen stills, compare every shot with the brief, and record each problem with its scene frame, source line and the edit to make; also turn people's comments and review notes into edits. Use it after a Mosio render, when asked to critique or QA a video, or when review notes are open.
---

# Mosio review

A review collects evidence from Mosio's own tools, compares it with the brief, and hands back a list of edits. The
`mosio-engine` skill owns the rules and numbers (timing, layout, the codes in `references/checks.md`); this skill is
the order in which to gather findings and the shape to return them in.

Work from the brief and the project. Where the author left notes on intent, read the brief first and the notes last, so
the frames are judged for what they show.

## 1. Collect, most reliable source first

| Source | Command | What it gives |
|---|---|---|
| lint | `mosio check P` | errors and `W_*` warnings with the rule broken |
| rendered checks | `mosio inspect P --motion` | findings with `code`, `at` (file:line), a numeric `fix` and `fix_options`, a crop; craft warnings on reading time, dead spans, a blank opening, a silent film |
| seams | `mosio review-sheet P --ids` | one labelled image of the frame before and after every cut or transition, plus the first and last frame; `--phone` adds the same sheet at phone width |
| chosen moments | `mosio stills P --at ...` | mid-entrance frames, settled holds, click and pointer landings, caption changes, the end; `mosio media frame P --frame N -o f.png` when footage or captions are involved |
| brief | the brief, shot by shot | length, every number and name, required beats in order, the ending |

Machine findings come first because they carry the location and the number; the sheet and stills catch what no check
measures (a mask edge, a wrong shape, a jump at a seam, a label beside its target); the brief catches what is correct on
screen but not what was asked.

## 2. Read the sheet and the stills

Go through `mosio-engine` `references/checks.md` part 3b on the set. In addition, on the review sheet:

- each seam: does the incoming frame continue the outgoing one (same object, same side, same size), or does it reset;
  a seam whose two tiles look unrelated needs a reason;
- first tile: subject visible, not just a ground;
- last tile: the takeaway or action, not a half-faded frame;
- with `--ids`: labels and callouts sit on the element they name.

## 3. Rank by what Mosio says about it

| Level | Use it when | Example |
|---|---|---|
| `block` | `check` or `inspect` reports an error; a number, name or required beat contradicts the brief; something is unreadable in a still | `E_TEXT_OVERFLOW` on the price; the chart shows 64 where the brief says 66 |
| `fix` | a `W_*` warning that was not kept on purpose; a seam or hold that visibly breaks in the sheet or a still | `W_TEXT_HOLD_SHORT` on the step 2 label; the outgoing card jumps 200 px at seam 3 |
| `polish` | taste with no rule broken | the second benefit uses the same entrance as the first |

## 4. Record format

Use the inspect finding's fields where one exists and add the same fields for what you saw yourself:

```json
{ "code": "W_TEXT_HOLD_SHORT", "scene": "steps", "frame": 212, "at": "scenes/steps.html:31",
  "issue": "label 'Every peak meets a dip' readable for 0.9 s, needs 2.0 s",
  "fix": "hold 33 more frames, or cut to 3 words", "level": "fix" }
{ "code": "seen", "scene": "close", "frame": 0, "at": "review-sheet tile 9",
  "issue": "the takeaway line is cut by the right safe margin", "fix": "wrap to two lines or cut two words", "level": "block" }
```

`code` is the Mosio code, or `seen` for something found only in a picture. `scene` and `frame` reopen the moment with
`mosio stills P --scene S --at FRAME`. Return the list sorted `block`, `fix`, `polish`, and end with the `not verified`
line of the hand-off record (`mosio-engine` `references/plan.md` section 5).

## 5. Comments and notes

People's comments in plain words and `mosio notes` entries are handled in `references/comments.md`: what each comment
usually means, the first change to try, and how to resolve notes against a revision.
