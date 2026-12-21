# Beat and onset detection

`mosio media beats FILE` finds the tempo, the beats, a downbeat guess and the onsets of a music file, so authors and
agents can cut and animate on the beat.

```sh
mosio media beats music.mp3                       # times only
mosio media beats music.mp3 --project P           # plus the nearest frame of P's frame rate
mosio media beats music.mp3 --fps 30 -o beats.json
mosio media beats music.mp3 --project P --write-markers
```

## Output (`mosio.beats/1`)

```json
{
  "schema": "mosio.beats/1",
  "media": "<blake3 of the file>",
  "fps": 30,
  "analysis": { "sample_rate": 48000, "hop_samples": 240, "hop_ms": 5, "bpm_range": [55.0, 215.0] },
  "duration_ms": 20000,
  "pulse": { "detected": true, "confidence": 0.98, "contrast": 0.61, "min_confidence": 0.3, "min_contrast": 0.05 },
  "tempo": { "bpm": 128.0, "confidence": 0.71 },
  "beats_per_bar": 4,
  "downbeat": { "time": 0.37, "ms": 370, "frame": 11, "strength": 1.0 },
  "beats": [ { "time": 0.37, "ms": 370, "frame": 11, "strength": 1.0, "beat": 1, "downbeat": true }, … ],
  "onsets": [ { "time": 0.37, "ms": 370, "frame": 11, "strength": 1.0 }, … ]
}
```

- `time` / `ms`: seconds and milliseconds from media time zero, on the 5 ms analysis grid. An audio stream that
  starts later than the file's first video frame is placed the way the timeline places it, so beats line up with the
  footage.
- `frame`: the nearest project frame (ties round up). Present only with `--project` (its `fps`) or `--fps`.
- `strength`: onset strength relative to the strongest onset in the file, 0 to 1.
- `beat`: position in the bar, 1 to `--beats-per-bar` (default 4). `downbeat` is the first beat of a bar.
- `tempo.bpm` is fitted to the tracked beats; `confidence` is the autocorrelation peak of the onset envelope (0 to 1).
- `pulse` says whether the file has a steady pulse and why. `confidence` must reach `min_confidence`, and
  `contrast` (mean onset strength at the beats over the mean signal level) must reach `min_contrast`. Without a pulse
  `tempo` and `downbeat` are `null` and `beats` is empty: silence, steady tones, mains hum, sustained chords, noise,
  and clips under about 2.2 s. Onsets are still listed (a tone that starts is one onset).

The downbeat is a guess: the beat phase whose beats carry the strongest low-frequency onsets (kick drums). Check it
for music without a clear kick, and in other metres pass `--beats-per-bar`.

## Method

The file is decoded through the pinned FFmpeg build (first audio stream, 48 kHz). The analysis is plain Rust:
three-band onset strength (low, mid, high band energy rise per 5 ms hop), tempo from the autocorrelation of that
envelope (55 to 215 BPM), beat tracking by dynamic programming, then the downbeat phase. The band level of each
hop is averaged over a 20 ms triangular window and an onset must rise above the maximum of the previous 25 ms, so
the ripple of steady periodic sounds (hum and its harmonics) is not mistaken for a pulse.

Tempo choice: the candidates are the strongest autocorrelation peaks and their metrical relatives (x2, x1/2, x3/2,
x3/4, x2/3, x4/3). Each is scored by a beat comb at that period and its best phase: under every tooth, the onset
strength minus a baseline (half the mean strength of the clear onsets), so teeth on silence or weak off-beats cost.
The score is weighted by a broad prior around 120 BPM, and the best wins. Syncopated patterns therefore read at
their metrical tempo (a drum & bass two-step at 174 reads 174, not the 130 its 4/3-beat kick spacing suggests), a
click at 180 BPM reads 180, and a comb twice as fast only wins when the off-beats are nearly as strong as the beats.
A reading below 90 BPM whose double is at most 180 BPM is read at the double tempo when most of the double's extra
beats (half way between the slow ones) land on onsets, so songs with a two-beat feel read at the beat (136, not 68).
Sparse half-time patterns whose in-between beats are mostly empty (an 808 trap at 140) can still read at the half
tempo (70); the beats are then on the music's grid, every other beat. A dry trap loop whose 808 onsets are much weaker than its hi-hats can
fail to read at all (no pulse) rather than at a wrong tempo.

Known limits: a pattern with nothing but a kick on 1 and a snare on 3 (one hit every two beats, so its own pulse
is below the 55 BPM floor) reports no pulse. Some songs with a strong two-beat feel still read at half tempo (a
136 BPM song as 68); the beats are then every other beat of the grid.

`confidence` is the strongest autocorrelation of the chosen pulse's family (half beat, beat, two beats) over its
zero-lag value. Runner-up tempi that are metrically related to the winner (ratios 2, 3, 4, 3/2, 4/3 and their
inverses, within 3 %) describe the same pulse and do not count against it. Only when an unrelated tempo fits within
20 % of the best one is `confidence` scaled down by the margin, so a genuinely ambiguous file can fall under
`min_confidence` and report no pulse rather than a wrong tempo.

The PCM is streamed from FFmpeg into the analysis, which keeps about 100 bytes per 5 ms hop (about 60 MB for an
hour). Files whose audio ends more than 6 hours after media time zero (duration plus the stream's start offset)
fail with `E_AUDIO_TOO_LONG` before decoding.

## Determinism

Given the same decoded PCM, the analysis gives the same JSON bytes on every machine: it uses only basic arithmetic
and square roots in a fixed order, every time is a whole number of milliseconds and every other number is rounded
(`bpm` to 0.01, `strength`, `confidence` and `contrast` to 0.001). The PCM comes from the pinned FFmpeg build, whose
floating-point decoders (MP3, AAC) and resampler may use CPU-specific code, so the guarantee is: same file, same
FFmpeg build and platform, same bytes. Lossless sources (WAV, FLAC) at 48 kHz are the most portable.

## Markers

`--write-markers` (needs `--project`, format 1) writes one marker per beat to `extensions."mosio.markers"` in
`mosio.json` and records a revision (`media beats: markers`). It takes the project lock and, like `media edit`,
`--base-tree` / `--base-rev` preconditions (`E_REVISION_CONFLICT`); the result has `markers.revision` and
`markers.tree`:

```json
"extensions": {
  "mosio.markers": {
    "schema": "mosio.markers/1",
    "markers": [
      { "frame": 11, "kind": "downbeat", "label": "1.1", "source": "beats" },
      { "frame": 25, "kind": "beat", "label": "1.2", "source": "beats" }
    ]
  }
}
```

`label` is `bar.beat`; beats before the first downbeat are bar 0. Two beats that round to the same frame give one
marker (the downbeat if either is one). Beats at or after the end of the project are left out with
`W_MARKERS_PAST_END`. Running it again replaces the previous `beats` markers and keeps markers from other sources. Extensions never change pixels or cache keys, so writing markers
does not invalidate a render. A format-0 project fails with `E_FORMAT_FIELD` (run `mosio migrate P` first).

## Errors

| Code | Meaning |
|---|---|
| `E_MEDIA_NO_AUDIO` | The file has no audio stream. |
| `E_ARGS` | `--fps` outside 1 to 120, `--beats-per-bar` outside 1 to 16. |
| `E_AUDIO_TOO_LONG` | The audio is longer than 6 hours. |
| `W_MARKERS_PAST_END` | Some beats are after the end of the project and were not written as markers. |
| `E_MARKERS_INVALID` | `extensions."mosio.markers".markers` exists and is not an array. |
