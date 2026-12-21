# Footage: video clips on tracks

Native media places video and audio files on tracks next to the HTML scenes, decodes them frame-exactly and composites
them in one render. Use it for screen recordings, camera footage, b-roll and rendered 3D clips. A `<video>` element in a
scene is not the route: it is not frame-exact and every edit would re-render the whole scene.

## 1. Bring a file in

```sh
mosio media probe in/cam-a.mp4              # streams, frame count, variable frame rate, rotation, colour, audio layout
mosio media verify in/cam-a.mp4             # full decode; a damaged file fails here, not halfway through a render
mosio media import P in/cam-a.mp4           # copy into assets/media/ and declare it
mosio media filmstrip P/assets/media/cam-a.mp4 -o strip.png    # ten thumbnails to find the usable part
mosio media still P/assets/media/cam-a.mp4 --time 12.4 -o f.png  # one exact source frame
```

Look before you cut: the filmstrip and a few stills tell you where the good material is, which way the camera faces and
whether the file is rotated. `W_VFR` from `probe` means the frame rate varies; Mosio still places frames exactly, but
expect uneven motion in the source.

Frame rate: check `r_frame_rate` for every clip against the project's `fps`. Mosio shows the source frame at or before
each output frame and does not blend, so 24 (23.976) fps footage in a 30 fps project repeats every fourth frame: a slow
pan judders. For a montage made mostly of 24 fps clips, set the project to 24 fps (captions and scenes follow the
project rate). If the project must stay at 30, set `"retime": "blend"` on the 24/25 fps clips with slow, even camera
moves (pans, drone shots): the repeat becomes an even glide. Keep `nearest` on fast action, where blending shows a
double image. Slow motion (`speed` 1/2 or slower) also looks smoother with `blend`.

## 2. Place it

```json
"tracks": [
  { "id": "footage", "kind": "video", "z": -10, "clips": [
    { "id": "demo", "src": "assets/media/cam-a.mp4", "start": 0, "frames": 150, "source_in": "4.2", "fit": "cover" } ] },
  { "id": "music", "kind": "audio", "gain_db": -16, "clips": [
    { "id": "bed", "src": "assets/media/music.wav", "start": 0, "frames": 450, "fade_in": 15, "fade_out": 45 } ] }
]
```

- `start` and `frames` are where the clip sits in the video (project frames). `source_in` is where it starts in the file
  (seconds; a number, `"a/b"` or an exact decimal string). `speed` is an exact fraction (`"1/2"`, `"2"`, `0` freezes),
  between 1/4 and 8.
- Stacking: `z` on each track; the HTML scenes sit at `html_layer.z` (0 by default). Put footage below (negative `z`) and
  titles, captions and callouts above. Scene pages are transparent over footage.
- Framing: `fit` (`contain`, `cover`, `fill`, `none`), `crop` in source pixels, `transform` (`x`, `y` offset from centre,
  `scale`, `rotation`), `opacity`, `fade_in` / `fade_out` in frames.
- Movement: `transform_keys` animates `transform` (keys at clip-local frames, `ease` `in-out` by default). A slow
  push-in (`scale` 1 to 1.08 over the whole clip) keeps a held shot alive; a quick punch-in (1 to 1.2 over 6-8 frames,
  then hold) lands an emphasis; a pan moves `x` across a wide shot cropped to 9:16.
- A subject that moves in landscape footage cropped to 9:16 walks out of a fixed crop. Look at
  `mosio media still FILE --time SOURCE_IN`, take the subject's box (a face: forehead to chin, a little wider than
  the face), then `mosio media track P CLIP --box x,y,w,h --apply`. Check `lost_frames` and a few frames with
  `mosio media frame`; a box with texture (a face, a logo) tracks better than a plain shirt.
- Colour: `"grade": {"exposure": EV, "contrast": C, "saturation": S, "temperature": T}` per clip. Clips from different
  cameras rarely match: pull a frame of each (`mosio media frame`), compare brightness and white balance side by side,
  and grade the odd ones toward the hero shot (exposure first, then temperature, then saturation). Small steps:
  exposure ±0.3, temperature ±0.3 and saturation 0.8-1.2 cover most mismatches; a whole-video look belongs on every
  clip, not just one.
- Joins: overlapping clips on one video track stack, the later on top; give the later clip a `transition`
  (`crossfade` or `wipe-left`) or the overlap is a hard cut (`W_CLIP_OVERLAP`). A clip that runs past the end of its file
  holds the last frame (`W_SOURCE_OVERRUN`): trim it or start earlier.
- Video clips play their own sound unless `"audio": false`; set it for b-roll under a voice.
- The video lasts until the later of the last scene and the last clip.

## 3. Edit by operation

Every change is one command and one revision, so it can be diffed and rolled back:

| Need | Command |
|---|---|
| shorten or extend an edge | `mosio media edit P trim CLIP --head N --tail N` |
| cut in two | `mosio media edit P split CLIP --at FRAME` |
| use a later part of the file without moving the clip | `mosio media edit P slip CLIP --by SECONDS` |
| move in time | `mosio media edit P move CLIP --to FRAME` |
| slow down, speed up, freeze | `mosio media edit P speed CLIP RATE`, `freeze CLIP --at FRAME --frames N` |
| reframe | `crop`, `fit`, `transform`, `opacity` |
| colour match | set `grade` on the clip in `mosio.json` |
| join | `transition CLIP crossfade --frames N` |
| sound | `gain CLIP DB`, `fade CLIP --in N --out N`, `mute`, `track TRACK --gain-db DB` |

`mosio media clips P` lists every clip with its resolved source range and the scene program, which is what you need
before moving anything.

## 4. Look at the result

- `mosio media frame P --frame N -o f.png` renders one exact composited frame (footage, scenes and captions together).
  Use it at every cut, at the first frame of each clip and wherever text sits over footage.
- Contrast over footage is not measured reliably by `inspect`; judge it in the frame and add a scrim or a text shadow when
  the picture is busy.
- `mosio plan P` shows that a footage edit re-renders only the frames it touches.

## 5. Montage to music

- Beats first: `mosio media beats music.wav --fps F` on the exact range the video uses (cut the file to that range, or
  set the clip's `source_in` to match). Check the reported tempo by ear against a few beats: a tracker can lock onto
  half or double the tempo; cut on every beat, every second or every fourth beat, whichever matches the music's bar.
- Put every cut on a beat frame. With an entry `transition`, centre it on the beat (start `frames/2` early).
- A speed ramp is two clips of the same file: the first at speed 1, the second continuing where it stopped
  (`source_in` = previous `source_in` + speed x frames / fps) at `"1/2"`. The join is seamless because both read the
  same source timeline.
- Colour: shots from different cameras and stock sites differ a lot. Grade every clip toward one look before judging
  the rhythm (`grade` on each clip, exposure and temperature first).
- Keep the music unducked and at full level (`gain_db` about -6 before loudness normalisation); the picture has no
  voice to make room for.

## 6. Working with screen recordings

- Record or export at the delivery size or larger; a recording scaled up looks soft.
- Cut the dead parts (loading, mouse searching) with `trim` and `split` rather than speeding the whole clip; waits
  you keep follow `editing.md`, section 5.
- Move into the part that matters with `transform` (scale and offset) over a few frames, then hold; shrinking the whole
  screen to fit makes its text unreadable.
- A cursor already in the recording must not fight a `cursor-click` primitive on top: use one or the other.

## 7. Someone talking to camera

An interview, a tip, a lesson clip: one person whose words carry the video.

- Which takes to keep, how tight to cut the pauses, where b-roll goes: `editing.md`.
- Landscape footage in 9:16: `crop` around the speaker, and on every other cut a small punch-in (`transform`, about
  1.1x) so the jump does not show.
- Overlays (a callout, a number, a lower third) one at a time, gone within about 4 s, never over the face: callouts at
  the top, the lower third above the captions. Pick the two or three claims worth remembering; a number only when it is
  said out loud.
- Captions follow `captions.md`, retimed to the cut. End on a 2 to 3 s card with one line and one action.

## 8. Rendered clips from elsewhere

A clip whose `src` is an `artifact.json` comes from an external renderer (for example a 3D render); it is placed and
cached like any clip. The manifest format and `mosio media artifact` are described in the Mosio repo
(`docs/media/EXTERNAL-RENDERER-CONTRACT.md`).
