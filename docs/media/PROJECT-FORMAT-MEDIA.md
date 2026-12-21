# Project format: native media extension (additive to `mosio.json` v0)

A v0 project without these fields is unchanged and renders through the M2 path. With `tracks` or `captions`, `mosio
plan` and `mosio render` use the hybrid path. Older Core builds reject these projects (`deny_unknown_fields`) rather
than silently ignoring media.

```jsonc
{
  "mosio": 0, "name": "nm-hybrid-demo", "width": 1080, "height": 1920, "fps": 30, "background": "#0a0a0f",
  "assets": ["assets/phone.mp4", "assets/cam-a.mp4", "assets/cube/artifact.json", "assets/captions.srt", "assets/fonts/Inter-Bold.otf"],
  "scenes": [ … ],                       // HTML program (optional when tracks exist); page background is transparent
  "html_layer": { "z": 0 },              // where the HTML program sits in the stack (default 0)
  "tracks": [
    { "id": "footage", "kind": "video", "z": -10, "clips": [
      { "id": "cam", "src": "assets/cam-a.mp4", "start": 255, "frames": 225,
        "label": "Camera A, wide",       // optional display name: 1-80 characters of plain text; `id` stays the key
        "source_in": "0.5",              // seconds from media time zero: number, "a/b" or exact decimal string
        "speed": "1/2",                  // exact rational, 0 = freeze on source_in; does NOT change "frames"
        "fit": "cover",                  // contain (default) | cover | fill | none
        "crop": { "left": 120 },         // source pixels per edge (display orientation)
        "transform": { "x": 0, "y": -60, "scale": 1, "rotation": 0 },   // centre offset px, × fit scale, clockwise °
        "transform_keys": [ { "frame": 0, "scale": 1 }, { "frame": 90, "scale": 1.15, "y": -40 } ],  // animated transform
        "retime": "blend",               // nearest (default) | blend: mix the two source frames around each output frame
        "opacity": 1, "fade_in": 0, "fade_out": 20,                      // fades in frames (picture opacity)
        "transition": { "kind": "crossfade", "frames": 15 },             // entry transition: crossfade | wipe-left
        "grade": { "exposure": 0.3, "contrast": 1.1, "saturation": 0.9, "temperature": -0.2 },  // colour correction
        "audio": false,                  // video clips play their own audio by default
        "gain_db": 0, "mute": false,
        "alpha": "auto"                  // auto | straight | premultiplied | ignore
      } ] },
    { "id": "render3d", "kind": "video", "z": 5, "clips": [
      { "id": "cube", "src": "assets/cube/artifact.json", "start": 240, "frames": 210, "fit": "none" } ] },
    { "id": "music", "kind": "audio", "gain_db": -16, "mute": false, "solo": false, "clips": [
      { "id": "bed", "src": "assets/music.wav", "start": 0, "frames": 660, "fade_in": 20, "fade_out": 60 } ] }
  ],
  "captions": [
    { "id": "cc", "src": "assets/captions.srt", "z": 100, "offset_frames": 0, "fonts": ["assets/fonts/Inter-Bold.otf"],
      "style": { "font": "Inter", "size_px": 54, "color": "#FAFAFA", "outline_color": "#0A0A0F", "outline_px": 4, "margin_v_px": 170, "bold": true } }
  ]
}
```

## Semantics

- **Duration** = max(HTML program length, end of the last clip).
- **Clip timing (OpenTimelineIO terms):** `start` + `frames` is the record range. `source_in` + `speed` define the
  source mapping: frame `k` samples `source_in + (k+½)·speed/fps` and shows the last source frame at or before it.
  Past the end of the media, the last frame holds and the audio is silent (`W_SOURCE_OVERRUN`).
- **Grade** corrects one clip's picture before it is composited. `exposure` is in stops (-4..4, a gain in linear
  light), `temperature` warms (+, up to 1) or cools (-) the white balance by about 1000 K, `contrast` (0..3) pivots on
  mid grey, `saturation` (0..3, 0 is black and white) mixes with Rec. 709 luma. Omitted fields are neutral. A graded
  clip is never stream-copied. Out-of-range values fail `check` with `E_GRADE`.
- **Transform keys** animate `transform` over the clip: each key has a clip-local `frame` (increasing, at most
  `frames`) and any of `x`, `y`, `scale`, `rotation`; a field a key leaves out keeps the previous key's value (the first
  key starts from `transform`). Before the first key and after the last the transform holds. `ease` on a key shapes the
  move to the next key: `in-out` (default; zero speed at both keys), `linear`, or `hold`. Position and rotation move
  linearly in value, scale in log space (1 to 2 takes as long as 2 to 4). The clip is decoded for its largest scale.
  An animated clip is never stream-copied. Bad keys fail `check` with `E_TRANSFORM_KEYS`.
- **Retime** `blend` takes each output frame's start instant on the source timeline (`source_in + k·speed/fps`) and
  mixes the source frame at or before it with the next one, weighted by distance (in 1/256 steps, integer). 24 or 25
  fps footage in a 30 fps project then moves evenly instead of repeating every fourth or fifth frame, and slow motion
  (`speed` below 1) glides instead of stepping. Fast movement shows a soft double image on the in-between frames. A
  same-rate, frame-aligned clip gets weight 0 on every frame and is bit-identical to `nearest`. A blended clip is
  never stream-copied. Anything else is `E_RETIME`.
- **Overlaps** on a video track: the later clip is on top. Without a `transition` the cut is hard (`W_CLIP_OVERLAP`).
  On audio tracks, overlapping clips get an automatic equal-power crossfade over the overlap.
- **Audio** is placed at `start·48000/fps` samples. Speed uses pitch-preserving time stretch; freeze is silent. Solo:
  when any track is soloed, only soloed tracks play. The legacy `audio` array keeps working and is mixed by the same
  native mixer.
- **Ducking**: an audio track with `"duck": { "under": "vo", "db": -10, "attack_ms": 150, "release_ms": 400,
  "threshold_db": -45 }` goes down by `db` while the audio track `under` sounds (only `under` is required; the others
  are the defaults). The key is `under`'s own audible mix, measured as RMS in 10 ms blocks against `threshold_db` dBFS;
  pauses under 250 ms count as speech. The reduction ramps in (linear in dB) over `attack_ms` before the speech starts,
  so the first word is already clear, and back over `release_ms` after it. It is computed from the samples only, so
  the mix stays deterministic. A key track cannot duck itself (`E_TRACK_DUCK`; ranges: `db` -40..-1, `attack_ms`
  0..2000, `release_ms` 0..4000, `threshold_db` -80..-10).
- **External renderer clips** (`…/artifact.json`, v2; v1 manifests still load) are placed by each frame's `pts·timebase` and
  keyed by the artifact's `content_key` (docs/media/EXTERNAL-RENDERER-CONTRACT.md).
- **Speeds** are 0 (freeze) or 1/4..=8, for pictures and audio alike (`E_SPEED` otherwise).
- **Captions** need every font declared. libass sees only those files, never system fonts. Sizes are output pixels.
  Colours are `#RRGGBB` (`E_CAPTION_STYLE`); files are `.srt`, `.vtt`, `.ass` or `.ssa` (`E_CAPTION_FORMAT`), UTF-8,
  at most 4 MiB. ASS scripts must start with `[Script Info]` and may not embed fonts or graphics (`E_CAPTION_PARSE`).
  The `word-highlight` style preset renders word-by-word captions from word timings (a `.json` word list or VTT
  inline timestamps): see [WORD-CAPTIONS.md](WORD-CAPTIONS.md) (`E_CAPTION_PRESET`, `E_CAPTION_WORDS`).
- **Rationals** (`speed`, `source_in`, artifact `timebase`/`rate`): denominator ≥ 1, both parts ≤ 2³¹−1 after
  reduction, otherwise `E_RATIONAL` (never a crash).
- **Validation codes** (`mosio check`): `E_TRACK_KIND`, `E_DUPLICATE_CLIP`, `E_CLIP_FRAMES`, `E_UNDECLARED_ASSET`,
  `E_RATIONAL`, `E_SPEED` (0..=16), `E_SOURCE_IN`, `E_FIT`, `E_ALPHA_MODE`, `E_OPACITY`, `E_FADE`, `E_CLIP_LABEL`,
  `E_TRANSITION_KIND`, `E_TRANSITION_FRAMES`.

- **Clip labels**: `label` is an optional display name (1 to 80 characters of plain text, no control characters;
  `E_CLIP_LABEL`). It is for timelines and lists; edits and references still use `id`. `mosio media clips` returns it
  on each `clips[]` entry (`null` when unset), and a `split` keeps it on both halves.

## Edits (`mosio media edit P [--base-tree T] [--base-rev R] <op>`; each records a revision)

Each edit is one transaction under the project lock `.mosio/lock` (same lock as the Core's edits): lock
(waits up to 60 s, then `E_PROJECT_LOCKED`), check the preconditions, load, apply, validate, atomic write (temp file,
fsync, rename), commit a revision, release. `--base-tree` is the working-tree token (`mosio status`), `--base-rev` is
`.mosio/HEAD` (`none` before the first revision). A mismatch exits 2 with `E_REVISION_CONFLICT` and
`details {kind: "tree"|"revision", base, current}`. The success JSON returns the new `tree` and `revision`, so a client
can chain edits.

| Op | Effect (OTIO semantics) |
|---|---|
| `trim CLIP --head N --tail M` | Head: `start += N`, `frames -= N`, `source_in += N·speed/fps`. Tail: `frames -= M`. Negative extends. |
| `split CLIP --at F [--new-id ID]` | Two continuous clips. The right one starts at `F` with `source_in` advanced. |
| `slip CLIP --by S` | `source_in += S` (seconds, exact). Record range unchanged. |
| `move CLIP --to F` | `start = F` |
| `speed CLIP R [--keep-source-range]` | `speed = R`. With the flag, `frames` changes so the same source span plays. |
| `freeze CLIP --at F --frames N` | Splits at F and inserts an N-frame hold (`speed 0`). The rest continues after it (no ripple). |
| `crop`, `fit`, `transform`, `opacity`, `gain`, `fade`, `mute`/`unmute`, `transition` | Set the field |
| `track TRACK [--gain-db] [--mute] [--solo]` | Track mix |
| `caption-text CAPTIONS INDEX TEXT` | Replace one cue's text, keeping its timing (only windows overlapping the cue re-render) |

`mosio media import P FILE` copies a file into `assets/media/`, declares it, and runs a strict full decode of the copy
before placing it. The directory of `FILE` is resolved once, so directory links on the way are followed, including links someone else planted: the CLI trusts the directories its operator types, and protocol callers must use the SDK import resolver, which admits only files physically inside an import root. From there, nothing is followed: the file itself must be a
regular file, and a symlink is refused with `E_PATH`, because it could point at any file on the host. The probe and the
decode read the copy through its open descriptor, and placing it checks that the placed file is that same copy, so the
bytes that were verified are the bytes that are declared. Only `import` places bytes into a project. `media probe`,
`media verify`, `media bench` and caption commands read the path they are given and change nothing.
