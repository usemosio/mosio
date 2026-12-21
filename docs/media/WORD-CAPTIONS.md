# Word-by-word captions

The `word-highlight` caption style preset renders short-form captions: a few words on screen at a time, the word
being spoken in a highlight colour, an optional pop as each word starts, placed clear of the platform UI on vertical
video. It is a style of the native caption track (libass through FFmpeg's `ass` filter, declared fonts only), not a
separate renderer, so it has the same determinism, font isolation and per-window caching as plain captions (see
Caching for how page boundaries move).

## Example

`fixtures/word-captions-916` (run `scripts/gen-media-fixtures.sh` first for the footage and font):

```json
"assets": ["assets/phone.mp4", "captions/words.json", "assets/fonts/Inter-Bold.otf"],
"captions": [
  { "id": "words", "src": "captions/words.json", "fonts": ["assets/fonts/Inter-Bold.otf"],
    "style": { "preset": "word-highlight", "font": "Inter", "size_px": 76, "color": "#FFFFFF", "highlight_color": "#FFD400",
      "outline_color": "#000000", "outline_px": 5, "pop": true, "max_words_per_line": 3, "max_lines": 2,
      "position": "bottom", "safe_area": true } }
]
```

`captions/words.json`:

```json
{ "words": [
  { "text": "Every", "start": 0.12, "end": 0.38 },
  { "text": "word",  "start": 0.38, "end": 0.62 },
  { "text": "lands", "start": 0.62, "end": 0.94 }
] }
```

```sh
mosio check fixtures/word-captions-916
mosio media frame fixtures/word-captions-916 --frame 15 -o word.png
mosio render fixtures/word-captions-916 -o word-captions.mp4
```

## Word timings

The track's `src` gives the words and their times, in one of three forms:

| Source | Timing |
|---|---|
| `.json` word list | `{"words": [{"text", "start", "end"}]}`, seconds. `word` is accepted for `text`, and `start_s`/`end_s` for the times, so the `mosio media transcribe --json` document (`-o words.json`) is read as it is; other fields (a transcriber's `probability`, `language`) are ignored. Words must be in order, without whitespace or control characters, at most 64 characters. An end past the next word's start is cut back to it. |
| `.vtt` with inline timestamps | `00:01.000 --> 00:02.000` then `Hi <00:01.400>there <00:01.500>you`: each timestamp starts the words after it. Other tags (`<v>`, `<c>`, `<i>`) are dropped. |
| `.srt` / `.vtt` without timestamps | The cue's time is shared between its words in proportion to their length. An approximation: use word timings when you have them. |

SRT/VTT cues are taken in time order, and each cue is cut where the next one starts: overlapping, rolling cues
(as in auto-generated WebVTT) show one page at a time, and a word that starts after the next cue begins is dropped.

Han and kana text has no spaces: each character is its own word unit (CJK punctuation stays with the character
before it), and no space is drawn between two CJK units. A CJK word in the JSON list is split the same way, its
time shared by length.

Times are rounded to centiseconds (the ASS resolution) once, so the same input gives the same frames on every run
and the page intervals Mosio uses for caching match the drawn events exactly.

## Pages and lines

Lines fill word by word up to `max_words_per_line` words and the width between the side margins (estimated from
`size_px`: wide CJK characters count 1 em, others about 0.6 em), so unspaced CJK text wraps too. A page holds
`max_lines` lines. A word ending in `.`, `!`, `?`, `。`, `！` or `？`, a pause of 600 ms or more, and (for SRT/VTT) the
end of a cue also end a page. A page appears when its first word starts and stays until its last word ends, or until
the next page starts. libass does not re-wrap the lines. A single word wider than the line still overflows.

Inside a page the active word is highlighted from its start until the next word starts (pauses keep the last word
lit). With `pop`, the word scales 70 % → 112 % → 100 % over its first 140 ms.

## Style fields

| Field | Default | Values |
|---|---|---|
| `preset` | none | `word-highlight` |
| `highlight_color` | `#FFD400` | `#RRGGBB` |
| `pop` | `true` | boolean |
| `max_words_per_line` | 3 | 1..=8 |
| `max_lines` | 2 | 1..=3 |
| `position` | `bottom` | `bottom`, `center`, `top` |
| `safe_area` | `true` | boolean |

`font`, `size_px`, `color`, `outline_color`, `outline_px`, `bold` and `margin_v_px` work as for plain captions.

With `safe_area` on a portrait frame (height > width), the bottom 24 % (`bottom`) or top 15 % (`top`) and 12 % on each
side stay clear; on landscape or square frames, 8 % at the edge and 6 % at the sides. `margin_v_px` can push the
captions further in. The outline width is added to the margins, so outlined glyphs stay clear of the bands; only
the pop's short 112 % overshoot can cross a side band edge by a few pixels. `center` ignores the vertical band.

## Caching

Pages are part of the render-window cache keys, like plain cues. Pagination runs over a whole cue (SRT/VTT) or the
whole word list (JSON), so adding or removing a word, or a sentence end, can move every later page boundary and
re-render every later window. Editing a word's text or timing without changing page boundaries re-renders only the
windows that page overlaps.

## Errors

| Code | Cause |
|---|---|
| `E_CAPTION_PRESET` | Unknown preset, or a preset on an `.ass`/`.ssa` script (those are rendered as written). |
| `E_CAPTION_STYLE` | `highlight_color` not `#RRGGBB`, a count or position out of range, or a word field without a preset. |
| `E_CAPTION_FORMAT` | A `.json` caption file without a word preset. |
| `E_CAPTION_WORDS` | The word list is not valid JSON, is empty or has over 20 000 words; a word is empty, contains whitespace or a control character, is over 64 characters, has an invalid time, ends before it starts or is out of order; an inline VTT timestamp is out of order or outside its cue; the generated script would exceed 32 MiB (every word event repeats its page: use fewer words per page or split the track). |
| `E_CAPTION_TEXT` | `mosio media edit caption-text` on a `.json` word list (edit the JSON file instead). |

## Tests

`cargo test -p mosio captions::` covers pagination, timing sources, the generated script and validation.
`word_captions_golden_916` renders a 360×640 clip through the real caption path, checks that two runs are
bit-identical, that the active word carries the highlight colour and that nothing enters the safe bands, and compares
frame hashes with `crates/mosio/tests/golden/word-captions-916.txt` (`MOSIO_BLESS=1` rewrites it after a reviewed
toolchain change). The golden records the font's BLAKE3 and the FFmpeg version line: with another font file or FFmpeg
build the structural checks still run and only the hash comparison is skipped, with a message.
