# Delivery: several cuts of one video, and output formats

## Several videos in one project

A lesson for a 16:9 channel and a 9:16 feed, or a 30 s and a 15 s version, can live in one project and share its scenes,
assets, params and history.

```sh
mosio videos P list
mosio videos P duplicate main --as vertical --name "9:16" --ratio 9:16 --base-rev R
mosio render P --video vertical -o out/vertical.mp4
```

- `duplicate` copies the program, transitions, audio and param values under a new id; scene files are shared, not
  copied. Then adjust the new cut in `mosio.json` under `videos.more[]`: which pool scenes it plays and their `frames`,
  and its own `transitions` and `audio` (these do not inherit). A scene used by only one cut sets `"primary": false`.
- The project must list `"videos>=1"` in `requires`. Each cut renders to `out/<id>/`.
- Scenes must work at both sizes: lay out with the frame's width and height (CSS units relative to the frame, a layout
  per orientation) rather than fixed pixel positions, and check stills of each cut.
- Not yet: `preview`, `stills`, `inspect`, `inspect3d`, `review-sheet`, `media`, `notes`, `scene times`, and the edits
  `scene-move`, `scene-retime`, `scene-meta` and `time-point` refuse a project with more than one video
  (`E_VIDEO_UNSUPPORTED`); a project with `videos` cannot have footage tracks or captions yet; `timing.json` applies to
  the whole project, not per cut. So build and review one cut as a single-video project first, set scene titles, roles
  and named time points, then duplicate it into the other cuts.

## Output presets

`output` in `mosio.json` holds named presets; `mosio render P --preset NAME` picks one (default `default`).
`draft` is built in when the project defines none: half size and a quick encode (`{ "scale": 0.5, "preset": "ultrafast",
"crf": 23 }`), about 3x faster than the default, for previews while iterating; `mosio render P --draft` is the same as
`--preset draft`, rendered with the default quality. Hybrid projects keep their full size. Deliver with the default (or the delivery preset), never the draft.

| Need | Preset |
|---|---|
| the usual MP4 | `{ "codec": "h264", "crf": 18 }` (the default) |
| a transparent overlay for an editor (ProRes 4444 MOV) | `{ "codec": "prores_ks", "pix_fmt": "yuva444p10le" }` (always the 4444 profile) |
| a transparent overlay for the web (VP9 WebM) | `{ "codec": "libvpx-vp9", "pix_fmt": "yuva420p" }` |
| a sharper master at twice the size | `"scale": 2` in the preset (a 1280x720 project exports 2560x1440) |
| loudness (-14 LUFS / -1 dBTP is the default; another target, or off) | `"audio": { "loudness": { "target_lufs": -16 } }`; `"mode": "measure"` turns it off |

A transparent export also needs `"background": "transparent"` on the project and pages that paint no ground of their
own. With a transparent background, `mosio check` refuses a `default` preset whose `pix_fmt` has no alpha
(`E_ALPHA_FORMAT`): make the alpha preset the `default`, or leave `pix_fmt` out of the default. H.264 has no alpha: an
MP4 is always opaque. Check the result with `ffprobe` (codec, pixel format, size).

## Render quality: use the default

```sh
mosio render P --draft -o out/draft.mp4                # while iterating: half size, quick encode
mosio render P -o out/final.mp4                        # the final: the default quality (high)
```

Always render with the default: do not pass `--quality` or `--capture`. The default (`high`) captures every frame as
a JPEG q95 screenshot piped to x264, on every platform, and it is the quality for social media, a website, a review, a
client deliverable, an archive or a small file. `--quality fast` is a draft (JPEG q85, x264 veryfast) for iterating; render the
final at the default. Write the scenes as plain HTML/CSS/JS; it never changes how they are written. `execution.capture`
in the result says what ran and why (a `W_CAPTURE_FALLBACK` warning names the reason when transparent output or video
tracks need PNG layers); read it only when a user asks why a render was slow.

| User asks for | Command |
|---|---|
| a quick look / preview video | `--draft` |
| anything else | no flag |

Platform details and measured speeds are in `docs/CLI.md` (`--quality`), not needed to write or render a project.

## Several renders in a row: `MOSIO_DAEMON=1`

With `MOSIO_DAEMON=1` in the environment, `mosio render P` hands the render to a background mosio for that project
(started on first use) that keeps Chromium warm between renders; it exits after 10 minutes idle
(`MOSIO_DAEMON_IDLE_S`). Output, exit code and video are the same as without it; only the start-up time goes. Worth it in
a fix-and-render loop; a one-off render gains nothing. A busy daemon or another `mosio` build simply renders in-process
(or starts a fresh daemon); Ctrl-C cancels the render and ends the daemon. `E_DAEMON` means the hand-off failed: render
again without the variable.
