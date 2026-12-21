# Editing footage: takes, pace, b-roll, waits

For a recording where people talk or a screen is worked on: a lesson, an interview, a tip, a tutorial. The cutting
operations are in `footage.md`; this file is how to choose the cuts.

Tools measure, you decide. Times come from the tools (`mosio media silences`, `waveform`, `still`, `filmstrip`, the
transcript); never type a time you could have measured. A measurement is not a decision either: a silence is a
candidate, not a cut. Write each decision down with its reason.

## 1. Before the first cut

- Look at the source (`filmstrip`, a few `still`s) and list the stretches without speech:
  `mosio media silences FILE --pad-ms 120` prints each silence (`start_s`, `end_s`, `dur_s`) and the speech between them.
  It reports pauses of 350 ms or more (`--min-ms`) and already stops 120 ms short of the speech on either side. On a
  noisy recording that finds no silences, raise `--threshold-db` (default -35) a few dB at a time. With a transcript,
  line its words up with the speech spans.
- With word timings (a transcript), let `mosio media tighten WORDS --project P --src assets/media/talk.mp4
  --words-out captions/words.json -o plan.json` make the first cut list. It drops fillers and words said twice, cuts long
  pauses between words, snaps every clip to the frame grid and retimes the kept words, including the punctuation a
  dropped "uh," leaves behind. Put its `clips` on the track as they are. Add a false start or an aside with
  `--drop-index`, and listen at the joins it marks `listen`. Do not rebuild this by hand: retiming captions to cuts by
  arithmetic is where edits drift.
- Write a cut list before editing: each range, `cut`, `keep` or `ask`, and a one-line reason. You cannot hear the file;
  every `ask` goes to the person with its time range (a review note), and only `cut` and `keep` are applied.

## 2. Choosing a take

- A line said more than once: keep the take delivered best (complete, clear, the energy of the lines around it, a
  settled ending). That is often the last attempt, since people repeat until it is right, but compare, do not assume.
- A speaker who corrects themselves keeps the corrected version: drop the false start and the words that announce the
  correction ("eh salah", "maksudnya"). Keep the slip only when it is the point.
- Asides said lower or to someone off camera ("bentar ya", "udah jalan belum?") are cut unless asked for.
- Half a sentence from one take joined to half from another is an `ask`: it only works when the picture is covered
  (b-roll, a punch-in) and the level and pitch match.
- A filler at the start of a line ("eh", "em", "jadi gini", "anu") goes. One in the middle goes only when both edges
  fall in silence and no word is clipped.

## 3. Pace

- Tighten pauses by cutting inside the reported silences: with `--pad-ms 120` their edges leave about 0.12 s before the
  next word and after the last one, so breaths and word endings stay.
- Keep the pauses that land something: after a question to the viewer, before a reveal, after a number (about 0.4 to
  0.8 s). With every pause removed the speaker sounds out of breath; edit for a rhythm, not for the shortest file.
- Every cut edge sits in silence, never inside a word. Look at the frame on both sides of each join and list the joins
  a person should listen to.
- A cut inside one framing jumps: hide it with a small punch-in on every other cut (`footage.md`, section 7), or with
  b-roll over the join.

## 4. B-roll: describe first, make later

- First pass, nothing fetched or made: each spot is one line of the plan, with the words it sits under, what it shows,
  why (it shows or proves what is being said) and its length.
- Show the list; make only the spots the person approves.
- About one spot per 30 s of talk, each held 2 to 5 s, starting on a word or a beat; the speech runs on underneath (the
  clip has `"audio": false`).
- Leave the face on screen when it carries the moment: a reaction, a joke, the key sentence.
- Material, in order: the person's own footage, a scene drawn in the film's look, a registry scene. Never invent a
  screenshot, a UI or a product shot.

## 5. Speeding through waits

- Waiting in a recording (an install, an export, a page loading, a long command being typed): cut it, or keep a short
  stretch sped 4 to 8x (`speed`) so the viewer sees that time passed. Mark the speed on screen ("4x") when it matters.
- Speech is never sped: `split` so the talking stays at 1x, or mute the sped part and lay the voice over it.
- A wait under about 2 s is simply cut.

## 6. Before handing over

Frames at each join, the list of joins to listen to, the `ask` items still open, the sped stretches with their rate,
and b-roll spots per minute. Put the open items in the hand-off record.
