# Captions

## 1. Choose the route

| Route | Pick it when | Mosio provides |
|---|---|---|
| native (`captions[]` in `mosio.json`, an `.srt`, `.vtt` or `.ass` file) | plain subtitles, long videos, speech that only needs showing | libass burns whole cues over footage and HTML with the fonts you declare |
| native `word-highlight` preset (same `captions[]` track, word timings) | short-form captions: a few words at a time, the spoken word in a highlight colour, an optional pop | the caption track does it; no scene code |
| HTML (a scene of caption groups you tween) | a brand look or animation the preset cannot do | ordinary scene code |

Subtitles and spoken-word highlighting are native. Reach for HTML only for a look the preset does not have.

## Native captions

```json
"assets": ["assets/captions.srt", "assets/fonts/Inter-Bold.otf"],
"captions": [ { "id": "cc", "src": "assets/captions.srt", "z": 100, "offset_frames": 0,
                "fonts": ["assets/fonts/Inter-Bold.otf"],
                "style": { "font": "Inter", "size_px": 64, "color": "#FAFAFA", "outline_color": "#0A0A0F",
                           "outline_px": 4, "margin_v_px": 380, "bold": true } } ]
```

- Every font must be listed (`fonts` and `assets`): libass sees only declared files, never system fonts. `style.font` is the
  font's internal family name (see `references/project.md` in the `mosio-engine` skill): the family (name ID 1, `Lilita One`)
  or the typographic family that groups the weights (`Inter` for `Inter-ExtraBold.otf`; the declared weight nearest to
  `bold` is used). Mosio reads the names from the files itself (no fc-scan), the same on Linux, macOS and Windows; an
  unknown name is `E_CAPTION_FONT` with the names the files provide. Sizes and margins are output pixels; colours `#RRGGBB`.
- A project with `captions` or `tracks` takes the hybrid path; `mosio media frame P --frame N -o out.png` renders one exact
  composited frame to look at, and `mosio media edit P caption-text cc INDEX "text"` fixes one cue's text.
- Errors: `E_CAPTION_FORMAT` (also a `.json` word list on a track without the preset), `E_CAPTION_PARSE`,
  `E_CAPTION_FONT`, `E_CAPTION_STYLE`, `E_CAPTION_PRESET`, `E_CAPTION_WORDS`, `E_CAPTION_TEXT`.
- `margin_v_px` lifts the line from the bottom edge: use it to clear the platform band (below).

### Word by word

Set `"style": { "preset": "word-highlight", ... }` on a caption track whose `src` carries word times: a JSON word list
`{"words": [{"text", "start", "end"}]}` (seconds), a `.vtt` with inline timestamps, or a plain `.srt`/`.vtt` (times are
then shared out by word length, an approximation). Useful style keys: `highlight_color`, `pop`, `max_words_per_line`,
`max_lines`, `position`, `safe_area` (on by default; keeps vertical captions clear of the platform UI). Check one frame with `mosio media frame P --frame N -o f.png`.
Every option: `docs/media/WORD-CAPTIONS.md` in the Mosio repo.

## 2. Timing

Times come from the audio, never from dividing a phrase's span into equal parts. Three sources, best first:

1. **Word times from the voice** (word-by-word captions, a cut on a word). Once per machine:
   `mosio models pull turbo-q8` (874 MB, about 1.1 GB RAM while it runs) and, for Indonesian, `mosio models pull align-id`
   (317 MB, a forced aligner). Then
   `mosio media transcribe VO --language id --json -o words.json --vtt vo.vtt`.
   Read `alignment` in the result: `"ctc"` means every word sits on the audio within about 20 ms; `"whisper"` means the
   word times are about half a second off (the note says why), so snap each phrase's first word to the speech onset
   from `mosio media silences VO` (fields `start_s`, `end_s`).
2. **A transcript the person provides** (SubRip or WebVTT): `mosio media captions FILE` lists the cues; it gives phrase
   times, not word times. With a recorded voice, still take word times from step 1.
3. **A script without audio**: no times yet; time the captions to the voice once it exists.

When the person gave the script (a VTT, the text they recorded), it wins on spelling: compare the transcribed words with
it word by word and correct the text, keeping the times (the transcriber writes "saling" for "salin", splits "CV-mu").
`words.json` is a word list as it is: use it as the source of a word-caption track (`docs/media/WORD-CAPTIONS.md`), or
read its `words` (`text`, `start_s`, `end_s`) to time HTML captions.

Model: each group has `a` (on) and `b` (off), in seconds, taken from the cue.

- On at about 2 frames before the cue start; later than the stamp looks late. Start at 0.1 to 0.3 s into the film, not at 0.
- Off at or after the last word; the fade-out lasts 0.12 to 0.16 s. Then add an explicit `set` to opacity 0 so no group can
  remain after its time. Only one group is visible at any moment, and at least 2 frames separate two groups: when the
  next group comes on less than about 0.3 s after this one's `b` (speech that runs on), skip the fade and cut this one
  off 2 frames before the next comes on.
- A cut or move aligned to speech uses the word's start from the cue, not a guess.
- More than about 0.25 s between caption and speech is a defect; check by arithmetic from the cue file.
- After cutting a talk, take the caption words from `mosio media tighten --words-out` (they follow the cuts, and the
  punctuation of dropped fillers is gone), never from the uncut transcript.

Spelling and sanity: use the script's spelling for names, products and places, not the transcriber's. Reject a transcript
that is full of non-words, contains filler repeated over silence, or does not match what is said; ask for a better one.
Keep captions for the whole video if they were requested.

## 3. Layout

| Property | Value |
|---|---|
| size and weight | the caption sizes and weights in `mosio-engine` `references/layout.md` |
| group size | about one second of speech per group: words per group = speech rate in words per second (usually 2 to 3); slow speech may take up to 5; never above 6 |
| line | one line, measured in the real font, at most about 42 characters, box 70 to 90 % of the frame, no more than 20 characters per second |
| position | inside the safe areas of `mosio-engine` `references/layout.md` (landscape and vertical); with the native preset, `safe_area` does it |
| over footage | off the speaker's face; on a bright ground put a dark patch of 35 to 50 % opacity behind only the text, or an outline |

Break groups at sentence ends, after punctuation, or at pauses of 150 to 300 ms (about 8 frames). Keep the band clear of
burned-in text in the footage and of UI that uses it.

## HTML captions: a template

Write the groups in markup, literally, one element per group, stacked in the same place; give each its start and end from
the cues. Keep the cue times in one constants array.

```html
<div class="cap-band" data-mosio-id="cap/band">           <!-- bottom edge 400 px up, width 86 %, centred -->
  <p class="cap" data-mosio-id="cap/g1"><span>Make</span> <span>it</span> <span>once</span></p>
  <p class="cap" data-mosio-id="cap/g2"><span>Change</span> <span>one</span> <span>word</span></p>
</div>
<style> .cap-band{position:absolute;left:7%;width:86%;bottom:400px;height:140px}
        .cap{position:absolute;inset:0;display:flex;justify-content:center;gap:.3em;font:800 76px/1.1 "Inter Display";
             opacity:0;text-align:center} .cap .hit{color:#e4572e} </style>
<script>
  const CUES = [ { id: 'g1', a: 0.3, b: 1.3, hit: 3 }, { id: 'g2', a: 1.5, b: 2.8, hit: 2 } ];   // seconds, from the transcript
  const tl = gsap.timeline({ paused: true });
  for (const c of CUES) {
    const el = `[data-mosio-id="cap/${c.id}"]`;
    tl.fromTo(el, { opacity: 0, y: 16 }, { opacity: 1, y: 0, duration: 0.1, ease: 'power3.out' }, c.a - 0.07);
    tl.fromTo(`${el} span:nth-child(${c.hit})`, { color: '#ffffff' }, { color: '#e4572e', duration: 0.1 }, c.a);
    tl.to(el, { opacity: 0, duration: 0.13, ease: 'power2.in' }, c.b);
    tl.set(el, { opacity: 0 }, c.b + 0.13);                 // hard off: nothing stale remains
  }
  __mosio.timeline(tl);
</script>
```

- Animate opacity on the group or on its words, never on both, because the two multiply. One highlight style at a time; change it every 2 to 4 groups; an
  emphasised word may be larger or accent-coloured; one animation per word. Colour on every group is noise.
- To follow the spoken word, move one highlight element to each word (0.12 s `power3.out`) instead of fading boxes; scale
  the spoken word about 1.06 and mute the others.
- Fit each caption group to its band: measure the rendered width (`offsetWidth`) before building tweens, step the font size
  down until the widest group fits the safe width, and never below the caption floor in `layout.md`. Leave room for a
  word that scales up. Confirm with `boxes.mjs` (in the `scripts/` folder of the `mosio-engine` skill) on a still (`references/timeline.md` in `mosio-engine`).
- Over footage use a transparent scene (`"background": "transparent"`, transparent `body`) in a hybrid project
  (`docs/media/PROJECT-FORMAT-MEDIA.md`).

## 4. Checks

Preview one frame inside every group and one at each switch. Confirm one group visible, inside the safe box, clear of faces,
readable on the shrunk sheet, and on time against the cue file.
