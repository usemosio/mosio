# Cutout: a person out of their background

`mosio media cutout` removes the background around a person in a video (or a still), offline, and writes a WebM with
alpha that goes on a track like any clip. For objects and products it works on **still images only**. Every option and
the measured speeds: `docs/media/CUTOUT.md` in the Mosio repo.

## When to use it

| Footage | Route |
|---|---|
| a person on a green or blue screen, or a flat colour | FFmpeg keying (`ffmpeg.md`, section 3): faster and cleaner |
| a person filmed anywhere (talking head, interview, presenter) | `mosio media cutout` |
| a product or object in a photo | `mosio media cutout photo.png --model subject` (slow, needs about 7 GiB of memory) |
| a product or object moving in a video | not supported: cut it from a still and animate the still in Mosio, or ask for a green-screen shot |

Cost: about 45 s of compute per second of 1080p video on one core (a 30-second clip is roughly 20 minutes). Tell the
person before starting a long clip. The result is cached: re-running with the same input and options is a copy.

## The loop

1. **Look first.** Take a still from the middle and one near each end (`mosio media still in.mp4 --time T -o s.png`).
   Note where the person moves (a raised hand, a lean) and what else is in frame (a chair, a desk, a plant, a sign).
2. **Draw a keep box.** For a shot where the person stays in one area, one `--keep x,y,w,h` around everywhere they
   reach, in percent of the frame, is the cleanest result: it removes chairs, desks and anything outside it. Leave room
   for raised hands and leans. Add `--drop` boxes for a fixed object that touches the person inside the keep box (a
   chair back, a microphone stand).
3. **Run it.**
   ```sh
   mosio media cutout in/talk.mp4 --keep 30%,10%,45%,90% -o prepared/talk-cutout.webm
   ```
4. **Check stills of the result** at the same times and at any fast gesture: hair and hands intact, no chair or desk
   left, no dark rim, no flicker between neighbouring frames. Fix with one change at a time:

   | You see | Change |
   |---|---|
   | a fixed object still attached | a `--drop` box over it, or a tighter `--keep` |
   | a dark or coloured rim | `--erode 2` (default 1); keep edge decontamination on |
   | a hard, cut-out edge | `--feather 2` or 3 |
   | edges or small parts flickering | `--smooth 2` |
   | faint ghosts in the background or holes in the body | adjust `--clamp` (default `12,243`) |
   | a title card or empty frames left half-cut | `--skip-empty` |
   | a second person removed (or wanted removed) | `--keep-all` keeps every person; a box removes one |

5. **Place it.** `mosio media import P prepared/talk-cutout.webm`, then a video track whose clip uses
   `assets/media/talk-cutout.webm`. For text behind the person, stack it: the new background lowest, the HTML scene with
   the text above it, the cutout on top (track `z` above `html_layer.z`), captions highest. The person's voice stays on
   its own audio track from the original file.
6. **Look at the composite** with `mosio media frame P --frame N -o f.png` at the same moments.

## Limits to say out loud

- One frame at a time: very fine hair, motion blur and transparent things (glasses, smoke) stay imperfect.
- A person partly hidden by an object in front of them loses that part.
- The models' training data carries research-only terms for some sets; whether the output may be used commercially
  is the person's decision (`docs/media/CUTOUT.md`, licences). Mention it once when the video is for a client.
