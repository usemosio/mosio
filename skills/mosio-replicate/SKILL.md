---
name: mosio-replicate
description: Rebuild any video, or its structure and style, as an editable Mosio project - measure the reference (cuts, shots, camera moves, captions, sound), sort each shot by how it was made, write a beat table, build it in Mosio, then compare the render with the reference frame by frame. Use when asked to replicate, recreate, remake, reverse, copy or match a video, or to make one "like this".
---

# Replicate a video in Mosio

You hand back two things: a Mosio project that renders like the reference, and `REPLICATE.md` saying where it is exact
and where it is not. The CLI `replicate-video` measures the reference and compares renders; you check, decide and
build. The `mosio-engine` skill owns the project contract and the loop.

Mosio puts every tween on a whole frame, and the boundary strips show exactly which frame each change happens on. Use
those frame numbers for every start and length; a time read off a thumbnail lands between frames.

## Stage 1. Inputs

- `replicate-video doctor` reports ffmpeg, ffprobe and cv2 as `ok`; install with
  `uv tool install git+https://github.com/usemosio/replicate` (or `pipx install ...`) and FFmpeg if not.
- The reference as a file (not a link), and the answer to whose it is (`references/rights.md`).
- What the person wants: an **exact copy** of their own video, or an **adaptation** that keeps the form and changes the
  content. Ask once if it is not clear.

## Stage 2. Evidence

```sh
replicate-video analyze <video> -o .replicate/<name>          # --transcribe when speech matters
```

Keep `.replicate/` outside the Mosio project. Then read, in this order (`references/measure.md` explains each file and
how it misleads):

1. `contact.jpg` for the whole film, then `SUMMARY.md`.
2. Every strip in `strips/`: give each `cut`, `candidate`, `transition` and `flash` your own verdict.
3. `frames/` for each shot, against its camera moves.
4. `captions.jpg`: copy each group's words exactly.
5. Wherever an element arrives, leaves or changes and no strip covers it, make one:
   `replicate-video strip <video> --range a,b [--roi x,y,w,h]` (every frame in the range, up to `--max`, labelled;
   `--roi` is in fractions of the frame).

## Stage 3. Plan

**Sort the shots.** Mosio builds motion graphics; it does not film or generate footage.

| The shot is | Build it with |
|---|---|
| type, shapes, charts, UI, illustration in motion | HTML scenes and primitives (`mosio-engine`) |
| filmed footage or a screen recording | a clip on a video track, from a file the person supplies (`mosio-media`) |
| generated (AI) footage | the same, from a supplied file; say plainly that Mosio cannot generate it |
| a 3D object or space | the browser kit or a Blender scene (`mosio-3d`) |
| footage with graphics on top | a footage clip below and an HTML scene above |

Ask for missing files now, before building around them.

**Write `BEATS.md`** as one table, one row per beat, covering every frame of the reference:

| frames | made with | layers (back to front) | on-screen words | camera | in / out | Mosio piece | copy or adapt |
|---|---|---|---|---|---|---|---|

The last column follows the request. For an exact copy of the person's own video, every column is kept. For an
adaptation, keep `frames`, `camera`, `in / out` and the composition, and replace the words, logos, people and places with
the person's own; characters are redrawn in the same drawing style, and handles and watermarks are always left out.

## Stage 4. Build

Turn `BEATS.md` into the project with `references/mosio.md` (measurements to `mosio.json`, editability). Match each layer
with `references/match.md` and the sound with `references/sound.md`. Ready to compare when every row is built, `mosio
check` has no errors and each warning is fixed or kept with a reason (a constant scroll or ticker in the reference
keeps its `W_MOTION_LINEAR_UI`), the render has the reference's size, rate and length, and no reference pixels are in the project.

## Stage 5. Compare

```sh
replicate-video diff <reference> out.mp4 -o .replicate/diff
```

`worst.jpg` and `shots.jpg` set reference and render side by side. Read them with `BEATS.md` open and label every
difference **asked for**, **approximate on purpose** or **wrong**. Fix every `wrong` item that touches timing, a cut or
the words; render and diff again. A second round is the last: whatever is still `wrong` after it goes into the report.

The diff counts hard cuts only; check every transition on its strip and in `mosio stills` by eye. Its similarity score
is not a pass mark: procedurally drawn curves (waves, particles) keep it near 0.84 even with exact timing and words.

## Stage 6. REPLICATE.md

```
reference: <file>, <w>x<h>, <fps>, <frames> frames
mode: exact copy | adaptation
per beat: <frames>  exact | approximate (why) | changed on request | supplied footage
substitutions: <fonts, frame rate, simplified drawings>
diff: <cuts matched / total>, length delta <frames>, <the tool's summary numbers>
voice/copy mismatch: <scenes where kept speech contradicts new copy, or none>
not verified: <what no comparison covers, e.g. the sound by ear>
```
