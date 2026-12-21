---
name: mosio-media
description: Work with footage, captions and sound in a Mosio video - screen recordings, camera clips and b-roll on tracks, subtitles and word-by-word captions, voice-over, music beds and sound effects, trims, speed, fades and the audio mix. Use it alongside the mosio-engine skill whenever a Mosio project has video or audio files or needs captions.
---

# Mosio media

Mosio composites real footage, captions and sound with the HTML scenes in one deterministic render. Everything here is
declared in `mosio.json` (`tracks`, `captions`) and changed with `mosio media edit`, so each change is a revision.

The `mosio-engine` skill owns the project contract, timing, layout and the work loop; this skill adds what media needs.
When a number here and one there seem to disagree, the engine skill wins.

## Before you start

- Ask for the real files. The local `mosio` does not generate, record or play media; it places, cuts, mixes and burns
  in what it is given. A voice-over, music or a sound effect that does not exist yet can be made with the Mosio Cloud
  MCP tools (`list_voices`, `create_voiceover`, `create_sound`; the `mosio-cloud` server that `mosio mcp install` adds)
  when the person has signed in to it: ElevenLabs runs on the workspace's Mosio voice credits with no key saved, or on
  its own Gemini or ElevenLabs key if one is saved (`references/voice.md` section 4); otherwise say plainly that the
  file is needed. A
  transcript with word times it can make locally from a recorded voice (`mosio media transcribe`,
  `references/captions.md` section 2).
- Check each file once: `mosio media probe FILE` and `mosio media verify FILE`.
- For a video made in Mosio Cloud (`render_composition`), a local file reaches the person's cloud media library with
  one command once they have run `mosio login`: `mosio media upload FILE --wait` prints `path`
  (`assets/media/upl_….m4a`), the `src` to write in the cloud composition. Without `--wait`, or when it says
  `processing`, look the path up later with `mosio cloud call list_media`. A local render does not need it.
- A transcript or word timing must be in the language actually spoken, and should be checked against the audio: some
  transcribers translate silently, or invent words over silence.
- You cannot hear the result. Measure what can be measured and list the moments a person should listen to.

## Which reference

| Task | Open |
|---|---|
| put video clips on tracks, trim, speed, reframe, join, screen recordings | `references/footage.md` |
| cutting a talk or a tutorial: choosing takes, tightening pauses, planning b-roll, speeding through waits | `references/editing.md` |
| subtitles, word-by-word captions, HTML caption groups, caption placement | `references/captions.md` |
| music, sound effects, levels, cues on the beat, effects that do not sound generic, measuring the mix | `references/audio.md` |
| voice-over: writing for the ear, pace, directing a generated voice, making one with Mosio Cloud (script to `create_voiceover` to word timings to captions), checking a take, word timings | `references/voice.md` |
| fix a file before import, green screen or colour keying to alpha, loudness pass, GIF and size-capped versions | `references/ffmpeg.md` |
| remove the background around a person in a video, or around a product in a photo | `references/cutout.md` |

## Loop additions

These slot into the engine skill's loop:

1. **Plan:** mark on the storyboard which shots are footage, where the voice speaks, and where music changes; fit scene
   lengths to the measured voice, not the other way round.
2. **Build:** place files on tracks; HTML scenes go on top for titles and callouts.
3. **Check:** `mosio check P` also validates tracks, clips and captions (`E_TRACK_KIND`, `E_CLIP_FRAMES`,
   `E_UNDECLARED_ASSET`, `E_CAPTION_*`, `W_CLIP_OVERLAP`, `W_SOURCE_OVERRUN`).
4. **Look:** `mosio media frame P --frame N -o f.png` at every cut, at each caption change you care about and wherever text
   sits over footage. `mosio media mix P -o mix.wav` for the audio alone.
5. **Render** and `ffprobe` the file: an audio stream is present and its duration equals the video.

## Commands

| Command | For |
|---|---|
| `mosio media probe FILE`, `verify FILE` | metadata; full-decode integrity check |
| `mosio media import P FILE` | copy into `assets/media/` and declare |
| `mosio media filmstrip FILE -o strip.png`, `still FILE --time T -o f.png` | look at a source |
| `mosio media waveform FILE` | where sound starts, peaks and stops |
| `mosio media silences FILE [--min-ms 350] [--pad-ms 80] [--threshold-db -35]` | pauses and the speech between them, in seconds (`references/editing.md`) |
| `mosio media tighten WORDS --project P --src FILE [--words-out W]` | a talking-head cut plan from word timings: fillers, repeats and long pauses out, clips on the frame grid, caption words retimed (`references/editing.md`) |
| `mosio media sfx list [--role R]`, `sfx add ID --to P [--scene S --at SECONDS]` | the bundled recorded effects; with `--scene`/`--at` it places the clip so the sound lands on that scene time (`references/audio.md`) |
| `mosio media track P CLIP --box x,y,w,h [--apply]` | keys that keep a moving subject in frame when reframing (landscape to 9:16); box from a still of the first frame (`references/footage.md`) |
| `mosio media clips P` | clips with resolved source ranges, and the scene program |
| `mosio media cutout FILE [--keep x,y,w,h] [--drop ...] -o out.webm` | a person out of their background (WebM with alpha); `--model subject` for a product photo |
| `mosio media edit P OP ...` | `trim`, `split`, `slip`, `move`, `speed`, `freeze`, `crop`, `fit`, `transform`, `opacity`, `gain`, `fade`, `mute`, `transition`, `track`, `caption-text` |
| `mosio media frame P --frame N -o f.png` | one exact composited frame |
| `mosio media mix P -o mix.wav` | the audio mix alone, with placement and crossfades |

Through `mosio mcp` the read side is `media_probe`, `media_silences`, `media_waveform` and `media_stills` (1 to 8 times
per call); their paths are inside the project, so import a file into `assets/` first. A failure there arrives as
`E_CORE` with the real code in `details.core_code`.

Every option: `docs/CLI.md` (Native media) and `docs/media/` in the Mosio repo.
