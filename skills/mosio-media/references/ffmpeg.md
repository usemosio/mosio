# FFmpeg: preparing files and making deliverables

The Mosio toolchain pins its own FFmpeg (7.1; `mosio doctor` prints the version). Use that binary, in the same
environment where `mosio` runs, for jobs Mosio does not do itself.

## Mosio first, FFmpeg second

| Job | Use |
|---|---|
| trim, split, speed, freeze, crop, fit, transform, fade, gain on a clip in the video | `mosio media edit` (non-destructive, one revision each) |
| look at a file: streams, frames, rotation, alpha | `mosio media probe`, `still`, `filmstrip`, `waveform` |
| a file Mosio refuses or plays badly (format, variable frame rate, interlacing, odd rotation) | FFmpeg, once, then `mosio media import` |
| remove a green screen or a solid colour, or a static background | FFmpeg keying (section 3) |
| remove an ordinary background (a person filmed anywhere, a product photo) | `mosio media cutout` (`cutout.md`) |
| versions of the finished render (GIF, size cap, a master file) | FFmpeg on the rendered MP4 (section 5) |

Rules for every command:

- Never overwrite a source: write to a new file (`prepared/…`, `out/…`) and keep the original.
- After preparing a file, run `mosio media verify` and `mosio media probe` on it, then `mosio media import P FILE`.
- Mosio reads MP4, MOV, MKV, WebM, image sequences (PNG, JPEG, WebP), WAV, MP3, AAC, FLAC and Ogg; anything else is
  `E_MEDIA_UNSUPPORTED`. Playlists and stream URLs are refused on purpose: download the media file first.

## 1. Fix a source file

| Problem | Command |
|---|---|
| unusual codec or container | `ffmpeg -i in.mkv -c:v libx264 -crf 18 -preset slow -pix_fmt yuv420p -c:a aac -b:a 192k prepared/in.mp4` |
| variable frame rate (phone or screen recording; `probe` reports `W_VFR`) | add `-vf fps=30` (the project's rate) to the line above |
| rotated by metadata, shows sideways somewhere | re-encode as above: FFmpeg applies the rotation and writes upright frames |
| interlaced (combing on motion) | add `-vf bwdif` (with `,fps=30` when needed) |
| audio only, for a voice or music track | `ffmpeg -i in.mp4 -vn -ac 2 -ar 48000 -c:a pcm_s16le prepared/voice.wav` |
| a still sequence into a clip | `ffmpeg -framerate 30 -i frames/f_%04d.png -c:v libx264 -crf 18 -pix_fmt yuv420p prepared/seq.mp4` |
| frames out of a clip (for reference or a texture) | `ffmpeg -i in.mp4 -vf fps=2 frames/f_%04d.png` |

Exact cuts happen in Mosio (`trim`, `split`); cut with FFmpeg only to shrink a very long source before import, and
re-encode when you do (`-ss` after `-i`, no `-c copy`): a stream copy can only start at a keyframe, so the cut moves.

## 2. Loudness

A voice or music file that is far too quiet or loud is easier to mix after one normalisation pass to the mix level in
`audio.md`:

```sh
ffmpeg -i voice.wav -af loudnorm=I=-16:TP=-1.5:LRA=11:print_format=summary -f null -          # measure
ffmpeg -i voice.wav -af loudnorm=I=-16:TP=-1.5:LRA=11:measured_I=<I>:measured_TP=<TP>:measured_LRA=<LRA>:measured_thresh=<thresh>:linear=true -ar 48000 prepared/voice.wav
```

The first run prints the measured values; pass them to the second. Do the final balance with `gain_db` on tracks and
clips, and measure the finished mix as `audio.md` describes.

## 3. Keying: turn a background transparent

The result must keep its alpha. Write **WebM VP9 with alpha** (the alpha path Mosio decodes and tests) or a **PNG
sequence**; an H.264 MP4 has no alpha.

**Green or blue screen:**

```sh
ffmpeg -i green.mp4 -vf "chromakey=0x00ff00:0.10:0.06,despill=type=green,format=yuva420p" \
  -c:v libvpx-vp9 -pix_fmt yuva420p -b:v 0 -crf 28 -an prepared/cut.webm
```

- Pick the key colour from the screen itself, not pure `0x00ff00`; a real screen is darker and uneven. Read one pixel
  of the screen area: `ffmpeg -ss 1 -i green.mp4 -frames:v 1 -vf "crop=1:1:X:Y,format=rgb24" -f rawvideo - | xxd -p`
  prints it as `rrggbb`.
- The second number (similarity) widens the colour range, the third (blend) softens the edge. Raise similarity in
  small steps until the screen is gone everywhere, then stop: too high eats into hair and green clothing.
- `despill` removes the green fringe on edges; use `type=blue` for a blue screen.

**A flat colour in graphics** (a logo on white, a render on black):
`colorkey=0xffffff:0.05:0.02` in place of `chromakey`, same output settings.

**A static background with a clean plate** (camera on a tripod, the same shot without the subject): `backgroundkey`
treats the first frame as the background, so put the clean plate first:

```sh
ffmpeg -loop 1 -t 0.1 -i plate.png -i shot.mp4 \
  -filter_complex "[0:v][1:v]concat=n=2:v=1,backgroundkey=threshold=0.08:similarity=0.1:blend=0.02,format=yuva420p,trim=start_frame=3" \
  -c:v libvpx-vp9 -pix_fmt yuva420p -b:v 0 -crf 28 -an prepared/cut.webm
```

(`trim=start_frame=3` drops the plate frames again: the number is how many frames the plate input makes, `-t` times
its own input rate, 25 fps by default, so 0.1 s gives 3.) Lighting changes and shadows
break this method; check stills across the whole shot.

**Check and place:** `mosio media still prepared/cut.webm --time T -o c.png` at several times and look at edges, hair
and shadows; `mosio media probe` must report alpha. (Reading the alpha with FFmpeg itself needs `-c:v libvpx-vp9`
before `-i`: the built-in VP9 decoder drops it.) Then `mosio media import P prepared/cut.webm`: the file lands at
`assets/media/cut.webm`. Put it on a video track above the background with that `src`; the clip's `alpha` stays
`auto` (straight alpha from decoded media).

## 4. Ordinary backgrounds

FFmpeg's filters cannot separate a person from an ordinary background; `mosio media cutout` does (`cutout.md`). Never
fake a cutout with a rough colour key.

## 5. Deliverables from the finished render

Render at the size and rate the destination needs (`mosio render`); re-render for another shape rather than cropping a
render, so text stays inside the safe areas. FFmpeg then makes the extra files:

| Need | Command |
|---|---|
| GIF preview | `ffmpeg -i out.mp4 -vf "fps=12,scale=480:-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse" out.gif` |
| a file under N MB | video bitrate ≈ (N × 8000 / seconds) − 128 kbit/s, then `ffmpeg -i out.mp4 -c:v libx264 -b:v <rate>k -maxrate <rate>k -bufsize <2×rate>k -c:a aac -b:a 128k small.mp4` |
| a poster image | `mosio stills P --at <frame>`, or `ffmpeg -ss <t> -i out.mp4 -frames:v 1 poster.png` |
| silent version | `ffmpeg -i out.mp4 -c:v copy -an silent.mp4` |

Check every deliverable with `ffprobe` (size, rate, duration, audio stream) before handing it over.
