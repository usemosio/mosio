# Sound: what Mosio supports, and how to use it

Mosio mixes audio natively (placement exact to the sample, 48 kHz) and encodes it into the MP4. Every render measures
the mix (EBU R128), normalises it to -14 LUFS with a -1 dBTP true-peak limit (social and web) and reports it as
`loudness`; you do not need to set anything. Another target goes in `output.<preset>.audio.loudness.target_lufs` (-16
for a podcast, -23 for broadcast); `"mode": "measure"` opts out (then `mosio check` warns `W_LOUDNESS_OFF`), only for a
mastered mix that must pass through unchanged. The built-in `draft` preset normalises too, so a draft sounds like the
final. It does not generate or
play audio; it transcribes speech locally (`mosio media transcribe`, `captions.md`). You cannot hear the result: measure
what can be measured, say what could not be checked, and list the moments a person should listen to.

## What you can declare

Simple (legacy array, fine for a bed and a voice track):

```json
"assets": ["assets/audio/music.wav", "assets/audio/vo.wav"],
"audio": [ { "id": "music", "src": "assets/audio/music.wav", "start_frame": 0, "gain_db": -18 },
           { "id": "vo",    "src": "assets/audio/vo.wav",    "start_frame": 6, "gain_db": 0 } ]
```

Tracks (native media; needed for fades, trims and ducking):

```json
"tracks": [ { "id": "music", "kind": "audio", "gain_db": -16, "clips": [
  { "id": "bed",  "src": "assets/audio/music.wav", "start": 0,   "frames": 420, "fade_in": 15, "fade_out": 45 } ] } ]
```

Clip fields: `start` and `frames` (record range), `source_in` (seconds into the file), `speed` (rational, 1/4 to 8, pitch
preserving), `gain_db`, `mute`, `fade_in`, `fade_out` (frames; on audio tracks they are gain fades). Track fields: `gain_db`,
`mute`, `solo`, `duck`. Overlapping audio clips on one track get an automatic equal-power crossfade over the overlap.

Duck the bed under the voice with one field on the music track, never by cutting the bed into quiet and loud pieces:

```json
{ "id": "music", "kind": "audio", "gain_db": -8, "duck": { "under": "vo", "db": -10 }, "clips": [ ... ] }
```

The music then sits at -8 dB alone and about -18 dB under the voice, dips 150 ms before each phrase, stays down through
short pauses and comes back 400 ms after the voice stops. Moving or retiming the voice moves the duck with it. Set
`attack_ms`, `release_ms`, `threshold_db` only when a listen point asks for it.
Declare every file in `assets` (`E_UNDECLARED_ASSET`). Edit by operation: `mosio media edit P gain CLIP DB`,
`fade CLIP --in N --out N`, `move`, `trim`, `split`, `mute`, `track TRACK --gain-db DB`.

Useful commands:

| Command | Use |
|---|---|
| `mosio media probe FILE` | duration, sample rate, channels, codec before you place it |
| `mosio media waveform FILE` | peaks, to see where sound starts and ends |
| `mosio media verify FILE` | strict decode; catches corrupt files (`E_MEDIA_CORRUPT`) |
| `mosio media mix P -o mix.wav` | render the audio only, report placement and crossfades and the PCM hash |
| `ffprobe` on the final MP4 | audio stream present, duration equals video |

Limits: the mixer holds the whole timeline in memory (`E_AUDIO_MEMORY`); slow-motion audio sits early by tens of
milliseconds, so beat-exact sync at slow speeds is not supported; WAV is the dependable input. Native clips with a video
file play their own audio unless `"audio": false`.

## Decide first

- For each scene write down what the viewer hears: silence, a sound of its own, music, or effects tied to what moves. Music
  is chosen scene by scene rather than laid under everything. A piece of 20 s or more with a story typically gets a bed plus effects on the
  visible actions, unless silence was asked for or it plays muted. Sound starts on frame 0 with the picture.
- If the cut follows music or narration, choose the audio first: its phrases set the timing of everything. Narrated pieces land
  each text on the word that says it; music pieces put payoffs on strong beats; picture cuts follow motion, not the drum. With no
  music file, deliver silent and say how to add one; do not synthesise chimes.
- Use only audio you were given or that is openly licensed (CC0, or CC BY with the credit kept; never ND; NC is unsafe for paid
  work). Note source and licence per file in the hand-off record.

## Beat grid and cues

- Frames per beat = `fps x 60 / BPM`. Place beat n at `round(n x fps x 60 / BPM)`, computed from the index each time; stacking a
  rounded interval drifts. Worked example: 30 fps at 100 BPM gives 18 frames per beat exactly; at 126 BPM it is 14.2857, so bar
  starts (every 4 beats) fall at frames 0, 57, 114, 171 (not 0, 56, 112, 168).
- Prefer measured beats and phrase changes of the actual track over a constant tempo. On calm music a tracker may report a
  false steady beat at double speed; cut on phrase and energy changes there.
- Cut rate follows energy: sparse in quiet parts, on the bar in the middle, quicker through a build, the biggest change at the drop.
- Something that must land on a hit starts 40 to 190 ms early; a reaction follows 0 to 45 ms after; the hit is an instant, not
  an eased move. A sound peaks within a frame of its picture event (over 1.5 frames late is a defect). Whooshes begin about
  150 ms before the movement's peak; clicks and pops sit on the frame where the object appears.
- Each cue names the visible event behind it; drop cues with none. Click for a real pointer click, whoosh for a scene change or
  large fast move, soft tick for text arriving, pop for a badge or number landing. One swell per film, one riser into one impact,
  one or two hard sync points in a short film. Repeated cues sound mechanical when identical: vary the file or its pitch slightly from one to the next; cues closer than about 70 to 110 ms smear. A cue 6 dB or more from the median cue level deserves a second look.

## Effects that do not sound generic

Agent-made sound fails in recognisable ways: an effect on every move, the same sample again and again, effects talking
over the narrator, sounds the wrong size for what moves. Each rule below has a test.

| Rule | Test |
|---|---|
| Sound only what matters: an object arriving or landing, a change of scene, a key action, the reveal. Small moves, hovers and drifting decoration stay silent | a calm lesson or story with music has roughly 1 effect per 5 to 10 s; a busy montage without music may have 1 to 3 per second, never while a line is being read |
| Under a narrator, effects go between words | from the word timings: no effect peak inside a spoken word; effects there at about half their usual level |
| The sound's size matches the thing | big, slow objects get lower, longer sounds; small, quick ones higher and shorter; a whoosh lasts about as long as the move (0.25 to 0.5 s for a quick slide, 1 s or more for a large reveal) |
| Short sounds stay short | interface ticks and taps 150 ms or less, notifications 500 ms or less, with almost no tail running into the next event |
| One family per video | all effects come from one set (similar character and loudness; one-shots within about 2.5 dB of each other) |
| No identical runs | never the same file five times in a row; typing never repeats a sample back to back and stays at or under 12 keys per second |
| Align on the attack, not the file start | find where the sound actually begins in `mosio media waveform` (rarely at 0) and set the clip's `start` so that onset falls on the event frame. A sound may lead the picture by up to one frame and must never lag by two |
| One heavy low sound at a time | two booms or two sub hits never overlap; nothing useful lives below about 25 Hz, and phones play in mono, so a sound that only works in stereo width disappears |
| A pause before the big moment | for the one or two biggest reveals, drop the music 6 to 12 dB, or to silence, for 0.1 to 0.5 s, then let the reveal land |
| Recorded beats synthetic | prefer recorded, openly licensed effects over plain beeps and noise sweeps; no constant hum or static under speech; a calm lesson gets no trailer-style impacts |
| The last card gets a finished sound | one closing sound whose decay is complete by the last frame; the mix is never silent over the final card unless silence is the idea |
| No accidental silence | the first sound by 0.5 s unless silence is the idea; flag any unplanned gap longer than 2.5 s |

## The bundled effects: `mosio media sfx`

Mosio has a curated pack of recorded effects (88 sounds, most in two or three takes) for lessons and stories, in four
roles: `ui` (clicks, ticks, pops, toggles, taps, notifications), `motion` (swishes, swipes, whooshes, landings, impacts),
`story` (doors, cloth, books, footsteps, drips, glass, coins, bells) and `ending` (closing dings and confirmations).

```sh
mosio media sfx list --role motion --json          # id, tags, duration_s, lead_s, align, takes; no download needed
mosio media sfx add swish-soft --to P              # fetches the pack once, copies the file into assets/media/
mosio media sfx add swish-soft --take 2 --to P     # a second take (`takes` in the list says how many)
mosio media sfx add impact-punch --to P --scene fight --at 2.8 --gain -4   # and place it: lands on 2.8 s into "fight"
```

- Choose by the rules above before you choose by name: what in the picture deserves a sound, its size, one family. A
  lesson usually needs a handful of `motion` and `story` sounds and one `ending`; `ui` sounds belong to screens and
  interface moments.
- Land it on the event with `--scene S --at SECONDS`: the time is the one in the scene's script (a strike's contact,
  a `T` constant), and `add` subtracts the sound's lead (`lead_s`, the time from the file start to the attack or the
  loudest point of a whoosh), puts the clip on the `sfx` audio track (`--track` for another) and records a revision.
  Never compute global frames by hand: a clip placed inside its scene moves with it when `mosio edit` retimes or
  moves the scene. If you change a time inside the scene, move its sound too (`mosio media edit P move CLIP --to N`,
  or remove the clip and add it again).
- By hand (a clip that spans scenes): start it at `F - round(lead_s x fps)` on an `audio` track,
  `{ "id": "land1", "src": "assets/media/land-wood.flac", "start": 118, "frames": 12 }`. Give a short sound at least the
  frames `add` printed; do not trim, fade or re-encode it (keep FLAC).
- Alternate takes in a run of the same sound (`--take`), so it never repeats one file back to back.
- The licences (MIT and CC0) need no credit in the video.

## Mix levels (against voice at 0 dB, master near -14 LUFS)

| Layer | Level |
|---|---|
| voice | 0 dB (the reference) |
| music under voice | 12 dB or more below: -16 to -22; up to about -12 where the voice stops (`gain_db` about -8 with `duck.db` -10) |
| music alone | -8 to -12 |
| UI effects | -8 to -14 |
| whooshes | -8 to -12 |
| foley | -16 to -22 |
| effects under speech | duck about 9 dB |

Fades: music in over 0.4 to 0.5 s, out over 1 to 1.5 s; give anything that starts or stops at a hard cut at least 12 ms of
fade; join sounds with equal-power crossfades, never edge to edge. Enter the music on its strongest bar rather than a quiet
intro, and end on a bar line with a brief fade beneath the end card. A short library loop (15 to 30 s) must repeat without an audible seam. A track
should change over time: one held pad is a drone. Keep music back until the payoff when the story is about a reveal. For a
split edit let the next scene's sound start 0.4 to 0.8 s early, or let the old sound run past the picture cut, with
roughly 0.35 s fades on both.

Voice: plan and measure the speaking rate as `mosio-engine` `references/timing.md` (section 5) describes, and fit the scenes to
the measured voice; have each name visible when spoken. The closing image outlasts the voice (`timing.md` section 1).
When the voice runs long, cut script, not pad picture.

## Measure after render

You cannot hear it, so measure. `mosio render` already reports `loudness` (integrated LUFS, loudness range, true
peak); for the mix alone, or for more detail, with the toolchain's FFmpeg:

```sh
mosio media mix P -o mix.wav
ffmpeg -hide_banner -nostats -i mix.wav -af ebur128=peak=true -f null - 2>&1 | tail -14
```

Read integrated loudness (target -14 LUFS for web and social, acceptable -16 to -14; -16 for podcast style; -23 for
broadcast), loudness range (4 to 10 LU for a music film or explainer), true peak (at or below -1 dBTP) and check for
clipping (none; generated audio often clips). Check the MP4 has an audio stream and the same duration as the video. Then
write: "measured loudness X, peak Y; not heard; listen at these timestamps: ...". For each listen point give a timestamp and what to listen for:

| Group | Listen points |
|---|---|
| sync | every effect tied to a picture event; the cut points |
| balance | where music ducks under speech; the effect closest to a spoken word; the loudest single effect |
| density | the second with the most sound events |
| edges | the opening, the final card, any planned or unplanned silence |

A mix-level problem is a gain change (`gain_db` or `mosio media edit P gain`), never a new file. A sync problem is a clip
`start` change by whole frames; one frame is 33 ms at 30 fps.
