# Troubleshooting

Every failure of `mosio` is one JSON document with a stable `code`, a message and, where one is known, a `fix`:

```json
{"ok": false, "code": "E_UNDECLARED_READ", "error": "...", "fix": "..."}
```

Exit status is `2` for an error and `130` for a cancel. A command that ran but reports problems (for example `check`)
exits `1`. Codes that start with `W_` are warnings and do not fail a command. The first thing to do for any
unexplained failure is to run `mosio doctor` and fix what is not `ok`.

## Setup and environment

| Code | Meaning | Fix |
|---|---|---|
| `E_ROOT_SANDBOX` | `mosio` was started as root with the Chromium sandbox required (`MOSIO_SANDBOX=1` or `--sandbox`). Chromium refuses to run its sandbox as root. | Run as an unprivileged user: `useradd -m mosio && su mosio -c 'MOSIO_HOME=/home/mosio/.mosio mosio render <project>'` (run `mosio setup` as that user first), or unset `MOSIO_SANDBOX` (auto mode starts Chromium with `--no-sandbox` as root and warns). |
| `W_NO_SANDBOX` | Warning, in the render result's `warnings` and on stderr. Auto mode (`MOSIO_SANDBOX` unset) could not start Chromium's sandbox and ran it with `--no-sandbox`; the message says why: `root`, `apparmor` (Ubuntu 23.10+ restricts user namespaces) or `userns` (no user namespaces here, typical in containers and agent sandboxes). `execution.browser.sandbox` says `"off (reason)"`. | Nothing is needed to render. For the sandbox: run as a normal user (`root`), or follow [the AppArmor fix](#chromium-sandbox-blocked-by-apparmor-e_browser_sandbox_userns). `MOSIO_SANDBOX=0` silences the warning. |
| `E_BROWSER_SANDBOX_USERNS` | Chromium could not start its sandbox because the kernel refuses it a user namespace: AppArmor on Ubuntu 23.10+ (`kernel.apparmor_restrict_unprivileged_userns=1`), also inside a plain Docker container on such a host. Only raised with the sandbox required (`MOSIO_SANDBOX=1` or `--sandbox`); in auto mode mosio falls back to `--no-sandbox` with `W_NO_SANDBOX` instead. Export, Storyboard stills and note thumbnails fail, and the preview then times out. | Unset `MOSIO_SANDBOX` (auto: runs without the sandbox and warns), or allow `userns` for the pinned browser with an AppArmor profile: see [Chromium sandbox blocked by AppArmor](#chromium-sandbox-blocked-by-apparmor-e_browser_sandbox_userns). `mosio doctor` prints the exact commands. |
| `E_PORT_BUSY` | `mosio studio` could not listen: the port is held by another Studio or program. | Pick another with `--port N`, or stop the other one. |
| `E_MOTION_BLUR` | `__mosio.motionBlur` got bad settings (`samples` not a whole number from 2 to 32, `shutter` not in (0, 1], `ranges` not `[[from, to], ...]` in seconds), or a sub-frame capture had another size. | Fix the call in the scene script; see `skills/mosio-engine/references/timeline.md` (Motion blur). |
| `E_IMPORT` | `import-hyperframes` could not read the source. The message names the element (with its line in `index.html`) and what to add. | Fix the composition root (`data-composition-id`, `data-width`, `data-height`, `data-duration` as plain numbers), or choose a DST that does not exist. |
| `E_BROWSER_MISSING` | The pinned Chromium is not installed. | npm install: run `mosio setup`. Checkout: `scripts/bootstrap.sh`. Check `MOSIO_HOME` and `MOSIO_CHROME`. |
| `E_BROWSER_MISMATCH` | The Chromium binary's SHA-256 differs from `toolchain.lock.json`. | Reinstall with `scripts/bootstrap.sh`. Do not point `MOSIO_CHROME` at another build. |
| `E_FFMPEG_MISSING` | FFmpeg or ffprobe could not be started. | Install the pinned packages with `scripts/bootstrap.sh` and check `mosio doctor`. |
| `E_BLENDER_MISSING` | No Blender found (`MOSIO_BLENDER`, `$MOSIO_HOME/blender`, `PATH`). | Run `scripts/bootstrap-3d.sh`. |
| `E_BLENDER_VERSION` | Blender is not the version pinned in the lock file. | Install the pinned one. `MOSIO_BLENDER_ANY_VERSION=1` accepts another, but then every Blender cache key changes. |
| `E_BLENDER_LAUNCH` | Blender did not start. | Run `mosio caps --blender-render-test` to see why. |
| `E_CAPABILITY_UNAVAILABLE` | The project's `requires` (or a GPU renderer profile) needs something this machine lacks. | Run `mosio caps --project P`. Remove the requirement, or run on a machine that has it. For WebGPU, set `renderer.webgpu` to `swiftshader` or `gpu`. |
| `E_CAPABILITY_UNKNOWN` | `requires` lists a name Mosio does not know. | Use a name from `docs/3d/RENDERERS.md`. |
| `E_RENDERER_PROFILE` | `renderer.webgl` or `renderer.webgpu` has an invalid value. | Use `swiftshader` or `gpu` for WebGL, and `off`, `swiftshader` or `gpu` for WebGPU. |

### Chromium sandbox blocked by AppArmor (`E_BROWSER_SANDBOX_USERNS`)

By default (auto) mosio starts Chromium with its sandbox and, when AppArmor refuses it, falls back to `--no-sandbox` with
the warning `W_NO_SANDBOX` (reason `apparmor`), so you only meet this error after requiring the sandbox with
`MOSIO_SANDBOX=1` or `--sandbox`. Without the sandbox, a malicious page that exploits a Chromium bug runs as your user; keep it on for HTML you did not write. The quickest fix when you do not need the sandbox is to unset `MOSIO_SANDBOX`.

Chromium's sandbox needs an unprivileged user namespace. Stock Ubuntu 23.10+ (including 24.04) sets
`kernel.apparmor_restrict_unprivileged_userns=1`, which denies that to every program that has no AppArmor profile
granting `userns`. The pinned `chrome-headless-shell` under `$MOSIO_HOME` has none, so with the sandbox on it dies at
launch with `No usable sandbox`. Mosio reports that as `E_BROWSER_SANDBOX_USERNS` (not just `E_BROWSER_CRASHED`) and
does not silently fall back to `--no-sandbox` when the sandbox is required.

Check whether you are affected:

```sh
cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns   # 1 means restricted
MOSIO_SANDBOX=1 mosio doctor | jq '.checks[] | select(.name == "chrome.sandbox_userns")'
```

`doctor` prints the profile with the real browser path and the commands. They look like this (the path is yours):

```sh
sudo tee /etc/apparmor.d/mosio-chrome >/dev/null <<'EOF'
# managed by mosio: allows unprivileged user namespaces for the pinned Chromium
abi <abi/4.0>,
include <tunables/global>

profile mosio-chrome /home/you/mosio/.mosio-home/browsers/chrome-headless-shell-<ver>/chrome-headless-shell-linux64/chrome-headless-shell flags=(unconfined) {
  userns,
  include if exists <local/mosio-chrome>
}
EOF
sudo apparmor_parser -r /etc/apparmor.d/mosio-chrome
```

The profile covers that one binary and does not touch any other profile. Run `mosio doctor` again; it should report
`chrome.sandbox_userns` as `ok`. The path changes when the pinned Chromium version changes: run `scripts/install.sh`
again (it rewrites its own `mosio-chrome` file) or repeat the commands.

**Inside a container.** AppArmor is enforced by the host kernel, so nothing inside the container can fix it. On the
host, load a profile that allows `userns` and start the container with it:

```sh
sudo tee /etc/apparmor.d/mosio-container >/dev/null <<'EOF'
abi <abi/4.0>,
include <tunables/global>

profile mosio-container flags=(unconfined) {
  userns,
}
EOF
sudo apparmor_parser -r /etc/apparmor.d/mosio-container
docker run --security-opt apparmor=mosio-container ...
```

That container is then not confined by `docker-default`; use it only for containers you already trust to render. The
alternative is the per-binary profile above, loaded on the host with the browser's path as the host sees it.
Switching the restriction off for the whole host (`sysctl kernel.apparmor_restrict_unprivileged_userns=0`) also works
but removes a protection for every program, so prefer a profile.

## Project and manifest (reported by `mosio check`)

| Code | Meaning | Fix |
|---|---|---|
| `E_MANIFEST` | `mosio.json` could not be read or parsed. | Fix the JSON. The message names the field. |
| `E_NOT_A_PROJECT` | The directory has no `mosio.json` (nothing is created in it). | Pass a project directory, or `mosio init DIR` first. |
| `E_USAGE` | A command line the CLI cannot parse (unknown command or flag, missing argument). The JSON carries the parser's `usage`. | Run the command with `--help`. |
| `E_FORMAT_VERSION` | Unsupported `"mosio"` version. | Set `"mosio": 0`. |
| `E_FPS`, `E_SIZE` | fps outside 1 to 120 or not an integer. Width or height zero or odd. | Use an integer fps and even dimensions. |
| `E_NO_SCENES`, `E_DUPLICATE_SCENE` | No scenes, or a scene ID used twice. | Add a scene, or give every scene a unique ID. |
| `E_BACKGROUND` | `background` is not `#RRGGBB[AA]` or `transparent`. | Fix the value. |
| `E_PRESET` | The named output preset does not exist, a hybrid project uses a preset with scale other than 1, or Chromium cannot draw the size a `scale` gives (under half the project's size; the message names the size). | Add the preset to `mosio.json` `output`, or use `default`; use a `scale` of 0.5 or more. |
| `E_OUTPUT_FORMAT` | An `output` entry names a `pix_fmt` or x264 `preset` that is not on Mosio's list (it is checked before anything reaches FFmpeg). | Pick a value from the list the error prints (docs/PROJECT-FORMAT.md, `output`). |
| `E_SYMLINK` | A project file is a symlink, or lies in a linked folder (checked on every load, a render's included). | Replace it with a regular file (copy it in or `mosio media import` it). Mosio never reads, serves or tracks symlinks. |
| `E_ASSET_MISSING` (from `mosio check`, for a read) | A scene reads a file that is not in the project at all (not just undeclared). The message names the scene and the path. | A pinned library (`gsap`, `three`, `lottie`, `d3`): run `mosio fix`. A font file: put it under `assets/` and declare it, or run `mosio fix` to download it from Google Fonts. Anything else: put the file there and declare it, or remove the reference. |
| `E_UNDECLARED_READ` | At render time: the page asked for a file the scan of its scene did not find (a computed URL), or for the network. Pages have no network. The message names the URL. | Load the file by a literal path (`/assets/...`), or download it into the project. |
| `W_SCENE_AUDIO_NOT_MIXED` | `mosio check` and `mosio render`: a scene holds an `<audio>` (or a `<video data-has-audio="true">`) whose file mosio.json does not mix. A page's own media never reaches the render's sound track, so the render has no sound from it. | Add the file to mosio.json as an audio track clip with the same start and length (or to `audio`), then remove the element. `mosio import-hyperframes` does this for HyperFrames projects. |
| `W_UNDECLARED_READ` | `mosio check`: a scene reads a file the project has but `mosio.json` does not declare. The render serves it all the same. | Run `mosio fix` (every command that reads scenes runs it) or add the file to `assets` (`shared` for `shared/` files). |
| `E_REMOTE_URL` | A scene references an `http(s)` URL. | Download the file into `assets/` and use `/assets/...`. |
| `E_UNDECLARED_LIBRARY` | A scene loads `/_lib/<name>` that `libraries` does not list. | Add it to `libraries`. |
| `E_LIBRARY_PIN` | A library has no version. | Write it as `name@version`. |
| `E_LIBRARY_MISSING` | `libraries` lists a library that is not in `$MOSIO_HOME/lib` (or its file does not match the SHA-256 in toolchain.lock.json). `mosio check` reports it, and every render, still or frame stops with it before the page loads; before, the page only failed to import it and the canvas stayed blank. | Run `mosio setup` (npm install; downloads GSAP, three.js, lottie-web and d3 and checks each hash), or `scripts/bootstrap.sh` in a checkout. `mosio doctor` lists each library as `lib.<name>`. |
| `E_UNDECLARED_ASSET` | An audio entry or clip uses a file not in `assets`. | Add the file to `assets`. |
| `E_BASE_REQUIRED` | `mosio edit … write-file` was called without `--base-tree` or `--base-rev`. | Read the file and its tree token first, then write with that token. |
| `E_TOO_LARGE`, `E_ENCODING`, `E_PARAMS` | `write-file` content over 1 MiB, not UTF-8, or a params file that is not a `mosio.recipe-lock/1` document. | Fix the content. |
| `E_TRANSITION_KIND`, `E_TRANSITION_FRAMES`, `E_TRANSITION_ORDER`, `E_TRANSITION_SCENE` | Invalid transition. | Use `crossfade`, `wipe-left` or `push-left`, between neighbouring scenes, with a frame count that fits both scenes. |

## Animation lint (`mosio check`, warnings)

`mosio check` reads every scene that uses GSAP and reports these as warnings. Each one names the scene, the file and
line of the call, and a computed fix. They never fail `check` and never change what is rendered. The scan reads the
literal calls in a scene (`gsap.timeline()`, `.to`, `.from`, `.fromTo`, `.set` with a selector string and a vars
object); calls it cannot resolve, such as computed selectors, label positions or rules inside `@media`, are skipped.

| Code | Meaning | Fix |
|---|---|---|
| `W_GSAP_REPEAT_INFINITE` | A tween or timeline has `repeat: -1`, so its duration is infinite. | Use the finite `repeat` the fix computes from the scene length. |
| `W_GSAP_RANDOM` | `gsap.utils.random()` or a `"random(...)"` value. The values shift when tweens are added or reordered, so a small edit moves unrelated elements. | Write the values as literals. |
| `W_GSAP_FROM_HIDDEN` | `from()` animates opacity on an element that starts hidden (CSS, inline style or an earlier `set`), so it animates from 0 to 0 and never appears. | Use `fromTo()` with an explicit end value, or remove the initial hiding. |
| `W_GSAP_OVERLAP` | Two tweens of one timeline animate the same property of the same element at the same time. | Start the later one when the earlier one ends (the fix gives the time), or animate another property. |
| `W_GSAP_LATE_TIMELINE` | A registered timeline is built after `await`, `.then`, or a timer, so early frames can be captured before its tweens exist. | Hold the frame with `__mosio.delayFrame()` until the build ends, then register the timeline. |
| `W_GSAP_FUNCTION_VALUE` | A property value is a function. It runs when the tween first renders and can read layout or state that differs between renders. | Compute the values first and pass literals. |
| `W_GSAP_NESTED_SVG` | A tween moves, scales or turns an `<svg>` that sits inside another `<svg>`. A nested `<svg>` is a viewport, not a group: the browser places its transform about a different origin than GSAP computes, so it lands far off (hundreds of px) with no error. | Wrap its content in a `<g>` and animate the `<g>`, or make it a top-level `<svg>` inside an HTML element and animate that element. |
| `W_MOTION_NO_STAGGER` | Three or more elements start entering on the same frame. A taste suggestion: a deliberate simultaneous reveal can stay. | Offset them by 60 to 120 ms (`stagger: 0.08`). |
| `W_MOTION_LINEAR_UI` | An entrance or exit longer than 0.3 s that moves an element (position or scale) uses a linear ease. Continuous moves (progress bars, marquees, drifts), size changes, fades, spins and repeating tweens are exempt, and so is a camera-style push: a `fromTo` that starts visible, lasts at least 1.5 s, changes scale by at most 0.15 and travels at most 60 px (1.00 to 1.06 with a 14 px pan over the beat). | `power3.out` for entrances, `power2.in` for exits, `power2.inOut` for moves. |
| `W_MOTION_TITLE_DRIFT` | A title (`h1`, `h2`, or an id, class or `data-mosio-id` containing "title" or "headline") keeps moving after its entrance ends. | Hold the title still after it lands; move the drift to a background element. |
| `W_MOTION_LONG_EXIT` | An element's exit (to opacity 0) takes more than 0.7 times its entrance. | Make the exit about 0.6 times the entrance (the fix gives the duration). |
| `W_MOTION_LOOP_TITLE` | A title tween repeats (a float or a pulse). | Remove the repeat; loop only ambient elements. |
| `W_MOTION_SAME_MOTION` | Every entrance in the scene is the same motion, across three or more kinds of element. | Give each role its own entrance and keep one ease family. |
| `W_MOTION_SAME_TRANSITION` | One transition family (for example slide, wipe or iris, counting `mosio.json` transitions and scene-level exits, entrances and transition primitives) carries more than 70 % of the scene changes, with at least 3 changes. Hard cuts and plain crossfades never count as the repeated family. | Keep a hard cut by default, add a soft transition only where the story changes, and vary the kind (`crossfade`, `wipe-left`, or `iris`, `zoom-through`, `blur-swap`, `dip-to-color` from the primitives). |
| `W_3D_2D_TRANSITION` | A `push-left` or `wipe-left` transition in `mosio.json` starts or ends a scene that draws in 3D (three.js or a WebGL canvas): the seam slides a flat picture of the world across the frame, which reads as a slideshow. | Remove that transition (`transitions: []`, or drop the seam's entry) and hand the camera over inside the scenes: the outgoing scene ends on a camera move the next continues in the same direction (or one shared world and timeline); otherwise keep a hard cut. |
| `W_MOTION_SCALE_FROM_ZERO` | An entrance starts from `scale` (or `scaleX`/`scaleY`) 0. Not for one axis growing from its own edge (a bar from its baseline: `scaleY: 0` with `transformOrigin: "50% 100%"`; a line from its left or right end). | Start from about 0.85 together with `opacity: 0`. |
| `W_LINT_SKIPPED` | The scene is too large or complex for the animation lint (a file over 2 MiB, a scene with its scripts over 8 MiB, more than 20 000 elements, more than 500 hiding style selectors or more than 2 000 tweens); it got no animation findings. | Split the scene or its scripts. |
| `W_MOTION_OVERSHOOT_TEXT` | A `back` or `elastic` ease on text (headings, paragraphs, inline text, titles). `mosio inspect --motion` reports the same code, measured, for any ease that overshoots by more than 5%. | Use `power3.out` for text; keep overshoot for small non-text marks. |
| `W_PARTICLES_BUDGET` | The particle primitives (`confettiBurst`, `confettiRain`, `sparks`, `snow`, `dustDrift`, `smokePuff`) called in one scene add up to more than 2 000 particles (`count`, or the preset default when a call names none). One effect is capped at 4 000 and throws `E_PRIM_VAR` above that. | Lower `count` or drop a layer; 2 000 particles at 1080p render within the performance budget in `docs/PARTICLES.md`. |
| `W_MOTION_BLUR_COST` | A scene calls `__mosio.motionBlur` without `ranges`, or with literal ranges that cover more than half of the scene. Every moving frame there costs `samples` captures. | Give `ranges` around the fast moves only (0.2 to 0.8 s each); held or slow frames look the same without blur. |
| `W_REPLAY_FALLBACK` | A scene script (not a vendored library) calls `requestAnimationFrame`, `setTimeout` or `setInterval`. The scene cannot seek straight to a frame: a render replays it from frame 0 and renders it on one page, so a long scene is slow. | Drive the picture from a paused GSAP timeline or `__mosio.onSeek(t)`; remove leftover loops from imported projects. |
| `W_BIG_ANIMATED_LAYER` | A scene CSS box is 4000 px or more on a side (an endless canvas) and the scene names no `will-change`. A camera that moves or scales it makes Chromium re-rasterise it every frame, several times slower (60 s project: 339 s, 114 s with the fix). | `will-change: transform` on the element the timeline moves or scales; keep far-away content out of the DOM. |
| `W_NONDETERMINISTIC_API` | A scene script uses entropy or a clock the page runtime does not seed or freeze: a worker or worklet (its `Math.random`, `Date` and timers are real), `document.timeline.currentTime`, performance timing entries (`performance.mark`, `getEntries`, `timing`), `Event.timeStamp` (on a parameter named `e`, `ev`, `evt` or `event`), `crypto.subtle.generateKey`, or another frame's `contentWindow`. Frames can then differ between renders, and preview can differ from the render. Reported once per API and file. Vendored files (`*.min.js`, or under a `vendor`, `node_modules` or `third_party` directory) are not scanned. `Math.random`, `crypto.getRandomValues`, `crypto.randomUUID`, `Date`, `performance.now` and `requestAnimationFrame` are seeded or virtual and are not reported. | Derive values from the seeded APIs and the scene time (`__mosio.time`, `__mosio.onSeek`); pass `__mosio.seed` and the frame time to a worker. |

## Format 1 (`mosio check`, `migrate`, `init`)

| Code | Meaning | Fix |
|---|---|---|
| `E_FORMAT_FIELD` | A format-1 field in a `"mosio": 0` manifest. | Run `mosio migrate P`. |
| `E_MIGRATE` | `migrate` could not change only the version (or the result is not valid format 1), or the one-time revision-store migration found a record, log line or HEAD it cannot read. Nothing was changed. | For `migrate`: set `"mosio": 1` by hand and run `mosio check`. For the store (`E_MIGRATE_RECORD`): run `mosio migrate P --quarantine ID`, which moves that record to `.mosio/quarantine/` (kept), then run the command again; its revision is then not in the history. |
| `W_UNKNOWN_FIELD` | A format-1 manifest has a top-level key this engine does not know (a newer minor version?). Reported by `check`, `plan` and `render`. | Upgrade mosio, remove the key, or put tool data under `extensions`. |
| `W_LOUDNESS_OFF` | An output preset sets `"loudness": { "mode": "measure" }`, which turns off the default normalisation (-14 LUFS, -1 dBTP), and the project has voice, music or effects: that render keeps whatever level the clip gains add up to (often -18 to -22 LUFS, quieter than every other post in a feed). Reported by `check`. | Remove `"mode": "measure"` (or set `target_lufs`: -16 for a podcast, -23 for broadcast). Keep it only for a mastered mix that must pass through unchanged. |
| `E_EXTENSION_NAME` | An `extensions` key is not namespaced. | Name it `vendor.name`. |
| `E_REQUIRES_UNKNOWN`, `E_REQUIRES_UNSATISFIED` | `requires` names an unknown constraint, or one this engine does not meet. | Use `mosio>=X.Y.Z` / `engine>=N` / `key_schema>=N` / `videos>=N`; upgrade mosio. |
| `E_MOSIO_TOO_OLD` | The project says `"requires": ["mosio>=X.Y.Z"]` and this mosio is older (`mosio --version` prints the version, commit and date). Checked before any field, so an older CLI says this instead of "unknown field". | Upgrade mosio (`npm i -g @usemosio/cli`) or use a newer image. |
| `E_FPS_AMBIGUOUS` | `fps` is a decimal such as 29.97. | Write `"30000/1001"` or `{"num": 30000, "den": 1001}`. |
| `E_FPS_UNSUPPORTED` | A fractional fps: valid format, but this engine renders integer fps only. | Use an integer fps for now. |
| `E_TIME_UNSUPPORTED` | `time` asks for something other than `cfr` at 48 kHz. | Leave `time` out or use the defaults. |
| `E_ASSET_HASH` | An asset's `sha256` is malformed or does not match the file. | Update the hash, or restore the file it names. |
| `E_TRANSITION_UNSUPPORTED` | A namespaced transition kind, `params` or a non-linear `easing` this engine does not render. | Use a built-in kind without params, linear. |
| `E_REPLAY_UNSUPPORTED` | `replay` other than `canonical`. | Use `canonical` or leave it out. |
| `E_SEEK_MODE` | A scene's `seek` is neither `direct` nor `replay`. | Use `"direct"` (single frames seek straight to the frame) or leave it out. |
| `E_COLOR_UNSUPPORTED` | An output colour other than BT.709 / limited range / 8 bit. | Use the defaults or leave `color` out. |
| `E_AUDIO_UNSUPPORTED` | An output audio setting the muxer cannot do (sample rate, channels, codec, loudness range). | See PROJECT-FORMAT.md, output audio. |
| `E_PARAM_SCHEMA`, `E_PARAM_UNKNOWN`, `E_PARAM_VALUE` | A param type, default or value is invalid, or a param is not declared. | Fix `params` (types: string, number, color, boolean, enum, font, image, asset). |
| `E_PROJECT_EXISTS` | `mosio init` on a directory that already holds `mosio.json`. | Use a new directory. |

## Videos (`mosio videos`, `--video`)

| Code | Meaning | Fix |
|---|---|---|
| `E_VIDEO_UNKNOWN` | `--video`, `videos.default`, `set-active` or `duplicate` names a video the project does not have. The message lists the ids. | Use an id from `mosio videos P list`. |
| `E_VIDEO_EXISTS` | A video id is used twice, or the `duplicate --as` target is taken. | Choose another id. |
| `E_VIDEO_ID` | A video id is not `[a-z0-9][a-z0-9-]{0,31}`. | Use lowercase letters, digits and `-`. |
| `E_VIDEO_REQUIRES` | The manifest has a `videos` block but `requires` does not list `"videos>=1"`. | Add `"videos>=1"` to `requires`. |
| `E_VIDEO_SCENE_UNKNOWN`, `E_VIDEO_SCENES`, `E_VIDEO_PARAMS` | A video plays a scene that is not in the project, has no scenes, or sets param values while the project has no `params` schema. | Fix the video's `scenes` or `params`. |
| `E_VIDEO_POOL` | A scene has `"primary"` but the manifest has no `videos` block. | Remove it, or add the block (`mosio videos P duplicate`). |
| `E_VIDEO_SIZE` | `--ratio` is not `A:B` or `--size` is not `WxH`. | Write `9:16` or `1080x1920`. |
| `E_VIDEO_UNSUPPORTED` | The command is not video-aware yet and the project has more than one video (or the project combines `videos` with native media tracks or captions). The Core refuses instead of silently using the primary video. | Use `render`, `plan`, `frames` or `cache explain` with `--video`; for the rest, work on a project with one video. |
| `W_VIDEO_ACTIVE_STALE` | `.mosio/active-video` names a video that no longer exists; the default video was used. | Run `mosio videos P set-active ID`. |

## Revisions (C-04)

| Code | Meaning | Fix |
|---|---|---|
| `E_IDEMPOTENCY_KEY` | The idempotency key is malformed. | Use 8 to 128 of `A-Z a-z 0-9 . _ : -`. |
| `E_IDEMPOTENCY_CONFLICT` | The key was already used for a different request (message, author or preconditions). | Use a new key for a new change. |
| `E_REVISION_IDMAP` | `.mosio/revs/id-map.json` is not a JSON object of revision ids. | Restore it from a backup, or remove it (ids from before the migration then stop resolving). |
| `W_LOUDNESS_UNMEASURED` | The default loudness measurement failed; the render is unaffected (no samples change). | Check the FFmpeg installation with `mosio doctor`. |
| `E_AUTHOR` | `--author` is not `agent:ID`, `human:ID` or `system:ID`. | Fix the value. |
| `E_SECRET_IN_TEXT` | A revision message, a `--prompt` entry or note text looks like a credential (API key, token, JWT, `Bearer ...`, `token=...`, a long mixed-case string). The value is not echoed. | Write `[REDACTED]` in its place, or describe the change without the value. |
| `E_PROMPT` | More than 20 `--prompt` entries, or an entry that is empty or over 2000 characters. | Pass the requests that led to the revision, short. |
| `E_MODEL` | `--model` is empty, over 128 characters or has spaces. | Use the model id, for example `claude-sonnet-4-5`. |
| `E_AGENTS_MD` | `AGENTS.md` has only one of the `<!-- mosio:start -->` and `<!-- mosio:end -->` markers, or they are out of order. | Fix or remove the markers, or run `mosio init --no-agents-md`. |

## Rendering

| Code | Meaning | Fix |
|---|---|---|
| `E_BARRIER_TIMEOUT` | A font, image, video or `__mosio.delayFrame` handle did not become ready within `--timeout-ms`. The error lists what was pending. | `W_MARK_OUTSIDE_CARD` is a warning: look at the still before acting. If the overhang is a mistake (a barcode wider than its label), grow the card, move the element, or shrink the marks, using the numbers in `fix`; if it is on purpose (a pin, handle or tab across the edge), leave it. It sees DOM and SVG marks only: a barcode painted into a `<canvas>` is not measured. Declare the font with `@font-face`, check that images and videos load, call `done()` on every `delayFrame` handle. Raise `--timeout-ms` for slow assets. |
| `E_NONDETERMINISTIC` | The determinism canary re-rendered a frame and got different pixels. The scene is not cached. | Use `Math.random`, `__mosio.random` or `crypto.getRandomValues` (all seeded) and scene time. Do not use workers, the browser's animation clock or external state; `mosio check` reports the ones it can see (`W_NONDETERMINISTIC_API`). On a GPU profile the message gives the measured pixel numbers; read `<output>.canary/*.json` and the `*-diff.png` next to the output (whether a second fresh page agreed says if state carries across frames). The evidence directory is `<output file name>.canary/` (`out.mp4.canary/`). On a GPU profile `renderer.canary: "auto"` already accepts a difference within the documented tolerance when no channel is more than 2/255 off, or when fresh pages disagree with each other; `"tolerance"` accepts any difference within it; `"exact"` keeps failing (docs/REPRODUCIBILITY.md). |
| `E_SCENE_SCRIPT_ERROR` | A scene script threw. The message names scene and frame. | Fix the exception. `mosio inspect` also reports console errors. |
| (slow render) | `profile.stages` shows most of the time in the page (`seek_barrier_ms`, `capture_ms`) and `execution.browser.raster` is `"cpu"`: the page is rasterised in software. | On a machine with a GPU `renderer.raster: "auto"` already uses it; check `raster_reason`. Force it with `renderer.raster: "gpu"` or `MOSIO_RASTER=gpu`; docs/3d/RENDERERS.md. |
| `E_SCRIPT_LOAD`, `E_STYLESHEET_LOAD` | A `<script>` (or a module it imports) or a stylesheet the scene loads did not load: HTTP 404, a MIME type the browser refuses, or a content-policy block. Nothing throws, so without this every frame would show the elements in their starting state (a timeline that never ran). The detail names each URL and why, e.g. `/_lib/three@0.187.0/build/three.core.js (HTTP 404)`. | Fix the path. A library must be listed in `mosio.json` `libraries` and loaded from `/_lib/<name>@<version>/`. In the Studio preview the scene shows the error instead of the frame. |
| `E_SCENE_LOAD` | A scene document did not load. | Check the HTML and the files it references. |
| `E_ASSET_MISSING`, `E_ASSET_DECODE` | A referenced file is missing, corrupt or in an unsupported format. | Replace the file. `mosio media verify FILE` checks media. |
| `E_CAPTURE` | The browser returned no frame, or one of the wrong size. | Retry. If it persists, check `mosio doctor`. |
| `E_TMP_SPACE` | The temp directory has less free space than the render's working files need (twice the expected output, at least 512 MB). The message names the directory. It is checked when the render starts and again before the mux. | Free space there, or point the temp directory at a bigger disk: `TMPDIR=$HOME/.cache/mosio-tmp mosio render ...` (Windows: `TEMP`). A small tmpfs `/tmp` is the usual cause. |
| `E_CAPTURE_MODE` | `--capture` is not valid. | Use `png` or `jpeg:1` to `jpeg:100`. |
| `E_ENGINE` | `$MOSIO_ENGINE` is not `chromium`, `mnext` or `auto`. | Set one of those, or unset it (the default is `auto`). |
| `E_ENGINE_MISSING` | `--engine mnext` found no mnext program. | Name it in `$MOSIO_MNEXT`, put it next to `mosio`, or use `--engine auto`. |
| `E_GL_ADAPTER` | `MNEXT_GL_ADAPTER` names a graphics card mnext cannot draw on: no card has that name, the system is not Windows, or the mnext program is older than the option. The message lists the cards. | Name a card from the list (`mosio doctor` shows them under `mnext.webgl`), or unset the variable. |
| `E_ENGINE_REFUSED`, `E_ENGINE_FAILED` | `--engine mnext`: mnext does not draw this video as Chromium does, cannot honour an option of the render, or broke off. The message has the reasons. | Use `--engine auto`, or leave out `--engine`. |
| `E_QUALITY` | `$MOSIO_QUALITY` is not `master`, `fast`, `small` or `lossless`. | Set one of those, or unset it (the default is `master`). |
| `E_FRAME_RANGE` | A requested frame is outside the scene, or not a number. | Use `all`, `12`, `0,5,9` or `3..10` (the end is exclusive), inside `0..frames`. |
| `E_OUTPUT` | The `-o` output directory cannot be created, or the project's `out/` (or `out/<id>/`) is a symlink. | Choose a writable path; make `out/` a plain folder. |
| `E_CDP_TIMEOUT` | A browser call took too long. | Retry. Reduce `--workers` on a loaded machine. |
| `E_RENDERER_CRASHED`, `E_TARGET_CLOSED`, `E_BROWSER_CRASHED` | The renderer process, the page or the browser died. Mosio already retried the unit once. | Check memory (`dmesg`), simplify the scene, reduce `--workers`. Scenes with huge blurs or textures are the usual cause. |
| `E_ENCODE` | FFmpeg failed while encoding. | Read the message for FFmpeg's reason. Check disk space. |
| `E_CACHE` | A cached unit is missing or corrupt and could not be rebuilt. Corrupt entries are normally treated as a miss and repaired. | Re-run the render. If it persists, delete `<project>/.mosio/cache`. It is only a cache. |
| `E_CANCELLED` | The command was interrupted (Ctrl-C or SIGTERM). Exit code 130. | Run it again. Finished units, and the finished pieces of a long scene, are reused (`mosio plan` shows them) and no partial output was written. |
| `E_RANGE` | `mosio render --start/--end` names a range with no frame: `--start` at or past the end of the video, or `--end` not after `--start`. | Give times inside the video (`mosio plan` prints `total_frames`). |
| `E_RANGE_UNSUPPORTED` | A time range was asked for a project with video clips on tracks or with burned-in captions. | Render the whole video and cut it, or render without captions. |
| `E_PANIC`, `E_INTERNAL` | A bug in Mosio. | Report it with the full JSON output. |
| `W_FRAME_CACHE` | Stderr after a render with video tracks: old scene frames over the budget (`MOSIO_FRAME_CACHE_MB`) could not be removed, either the whole trim or one frame of a dropped run. The video is finished and correct. A trim that did not run is done by a later render; a frame whose removal failed stays until `mosio gc P` frees it (no later trim sees it again). | Run `mosio fsck P` if it repeats. `mosio gc P` frees what no cache entry or revision uses (after 14 days by default); do not run it while a render of the project is running. |
| `W_LOW_POWER_MODE` | `mosio render` on a Mac in Low Power Mode. macOS then throttles the CPU, GPU and media engines, so a render can take several times longer (the x264 encode and the page raster most of all). The render result reports `execution.power` (`low_power_mode`, `on_battery`, and `caffeinate`: whether mosio kept the Mac from idling during the render). | Turn Low Power Mode off in System Settings > Battery > Low Power Mode and plug in the charger, then render again. Include `execution.power` when reporting render speed. |

### Profiling a slow scene

Inside a render `performance.now()` and `Date.now()` are the virtual frame clock (docs/REPRODUCIBILITY.md): they
stand still while a frame is drawn, so timing code in a scene reports 0 ms and `console.time` the same. To find where
the time goes:

- Every render writes `<output>.trace.json` next to the video (`out.mp4` gives `out.trace.json`), in the Chrome trace
  format: open it in `chrome://tracing` or https://ui.perfetto.dev. Each scene's frame ranges (`<scene>#<n>`) are
  spans on the worker that rendered them, so the slow scene is the one with the long spans; divide a span by its
  frames for the time per frame.
- To time your own code, open the scene in a normal browser (the Studio preview, or `mosio studio`), where the clock
  is real, and profile it there with the browser's performance panel. Timing code left in a scene measures nothing
  during a render.
- A heavy WebGL scene on SwiftShader (the default software renderer) is the usual cause of minutes per frame.

## Motion registry (`mosio registry`)

| Code | Meaning | Fix |
|---|---|---|
| `E_REGISTRY_NOT_INSTALLED` | The registry pack (or a GSAP plugin it needs) is not installed. | Run `mosio registry fetch` once. |
| `E_REGISTRY_HASH` | The pack, the GSAP tarball or an item file does not match the sha256 in `toolchain.lock.json` or the catalogue. Nothing is installed. | Run `mosio registry fetch` again; `--from FILE` installs a known-good copy. |
| `E_REGISTRY_OFFLINE` | The download failed. | Connect once, or pass `--from FILE`. |
| `E_REGISTRY_BACKGROUND` | `--background` is not a colour, `transparent` or a gradient. | Use a value such as `#112233` or `linear-gradient(...)`. |
| `E_REGISTRY_NOT_FOUND`, `E_REGISTRY_CATEGORY`, `E_REGISTRY_PAGE`, `E_REGISTRY_QUERY`, `E_REGISTRY_VAR` | Unknown item, category, page, empty query, or a bad `--var`. | The message lists the valid ids, categories or variables. |
| `E_REGISTRY_LICENSE` | A namespaced registry item declares no license. | Not read; ask its publisher to add one. |
| `E_REGISTRY_TYPE`, `E_REGISTRY_FORMAT`, `E_REGISTRY_PATH`, `E_REGISTRY_ID`, `E_REGISTRY_NAMESPACE`, `E_REGISTRY_CONFIG`, `E_REGISTRY_ENV`, `E_REGISTRY_TARGET_EXISTS` | Namespaced registry: unknown type, malformed document, unsafe file path, bad `@ns/name`, unknown namespace, bad `registries` entry, unset `${VAR}` in a header, or a file `add` would overwrite. | See [`REGISTRY.md`](REGISTRY.md#errors). |
| `E_REGISTRY_DEPENDENCY` | A namespaced item's `registryDependencies` entry is malformed, unreadable, not a `mosio:font` item, too deep (4) or too many (16), or cyclic. Nothing is written. | Report the item to its publisher. |
| `E_REGISTRY_FETCH` | A font file an item references by URL was refused (not `https://raw.githubusercontent.com/...`, for `@gfonts` not below `/google/fonts/<commit>/`), could not be downloaded, answered a redirect, or is over 16 MiB. Nothing is written. | Connect once (the file is cached by hash afterwards); report the item if the URL is wrong. A size or sha256 mismatch is `E_REGISTRY_HASH`. |
| `E_REGISTRY_NOT_A_PROJECT` | `mosio add` without `--to` found no `mosio.json` at or above the current directory, or `mosio registry add @ns/<font> --to P`: `P` has no `mosio.json`. Nothing is written. | Create the project first (`mosio init P`), run `mosio add` from inside it (or pass `--to P`). |
| `E_REGISTRY_ARGS` | `--weights` names a weight the font has no face for (the message lists the weights it has) or is not numbers such as `400,700`; or `--dry-run` / `--weights` was given for an item that is not a font. | Pick from the listed weights; drop the flag for other items. |
| `E_REGISTRY_ITEM`, `E_REGISTRY_EXTERNAL` | The item is not a sub-composition, or loads a script from the network. | Not added; report the item id. |
| `E_SCENE_EXISTS` | The project already has that scene id or file. | Pass `--as <other-id>`. |
| `E_REGISTRY_SNAPSHOT`, `W_REGISTRY_SNAPSHOT` | A pinned recipe's snapshot `.mosio/registry/<ns>/<name>@<version>.json` is missing, edited, or not the pinned sha256 (`get` refuses it; `mosio check` warns). | `mosio registry get @ns/name@<version> --to .` restores it from a registry that keeps that version. |
| `E_REGISTRY_VERSION` | `@ns/name@version`: the registry does not host that version. | Read the latest without a version, or ask the publisher to keep `<name>@<version>.json`. |
| `W_REGISTRY_PIN_LOST` | `mosio check`: `.mosio/registry-lock.json` records a recipe pin that `mosio.json` no longer lists (or lists with another version or hash), usually after the manifest was rewritten without its `extensions`. | `mosio registry get @ns/name --to .` records it again; keep `extensions` when rewriting `mosio.json`. |
| `W_NORMALIZED_LIBRARIES`, `W_NORMALIZED_DOWNLOADED`, `W_NORMALIZED_FONTS`, `W_NORMALIZED_PATHS`, `W_NORMALIZED_MANIFEST` | `mosio fix` (it runs before `check`, `render`, `preview` and the other commands that read scenes) changed the project: pinned libraries, files downloaded into `assets/ext/`, fonts fetched from Google Fonts, relative paths made root-absolute, or a missing `mosio.json` written. Each warning carries its fix line. | Keep the changed files (commit them); nothing else is needed. |
| `E_FETCH` | `mosio fix` could not download a URL a scene names (not a public http(s) address, an HTTP error, too large, too slow, too many files). The message names the URL. | Use another URL, or put the file in the project under `assets/` and link it from there. |
| `W_REGISTRY_FONTS`, `W_REGISTRY_RANDOM`, `W_REGISTRY_WEBGL` | `registry add` notes: the item asked for fonts from a font service; uses `Math.random` (seeded per scene); draws with WebGL (slower in software). | Declare the fonts from `assets/`; the others are informational. |

## Revisions and edits

| Code | Meaning | Fix |
|---|---|---|
| `E_RESTORE_BLOB_MISSING`, `E_RESTORE_BLOB_CORRUPT` | A rollback (or `export`) needs a blob that is not in `.mosio/cache` or no longer hashes to its name. Every blob is checked before the first write, so the tree is unchanged. | Restore `.mosio/cache` from a backup, or roll back to a revision whose blobs are intact. |
| `E_RESTORE_LINK`, `E_RESTORE_PATH` | A rollback would write through a symlink, over a hardlinked file or over something that is not a file. Nothing was written. | Replace the link with a real directory or file, then retry. (A revision that names a path outside the project is refused with `E_REVISION`.) |
| `E_REVISION_CONFLICT` | `--base-tree` or `--base-rev` no longer matches. Someone changed the project. `details` has the current value. | Run `mosio status`, re-apply your change on the current tree and retry with the new token. |
| `E_PROJECT_LOCKED` | Another process held the project lock for more than 60 s, or `MOSIO_LOCK_FD` is invalid. | Wait for the other command, or stop it. The lock is released when its process exits. |
| `W_CANARY_WITHIN_TOLERANCE` | A GPU-profile render passed its determinism canary within the tolerance, not bit-exact (the message gives the pixel numbers and the GPU and driver). | Nothing, for a GPU render. Set `"renderer": { "canary": "exact" }` to make it fail instead, or render on the CPU baseline when the output must repeat bit for bit on any machine. |
| `W_WEBGL_ON_CPU` | `mosio check` / `mosio caps --project`: the project uses three.js and renders WebGL on the CPU (SwiftShader), but this machine has a GPU. A heavy 3D scene then takes minutes per frame. | Add `"renderer": { "webgl": "gpu" }` to mosio.json (seconds per frame; exact only on the same GPU and driver), or keep the CPU baseline when the output must be bit-exact on any machine. |
| `W_GPU_NOT_SELECTED` | `mosio caps`, `mosio doctor` or a render with `"renderer": { "webgl": "gpu" }`: the engine could not make the browser use the wanted GPU (on a hybrid laptop: the NVIDIA/AMD GPU). The render then runs on the second GPU or on the browser's default adapter, often the integrated one; the message names the renderer actually used. | Check `chromium["webgl-gpu"].tried` in `mosio caps` (each flag set and the renderer it gave). Update the GPU driver; on Windows set the browser to "High performance" under Settings > Display > Graphics. `MOSIO_GPU=nvidia` (or `integrated`, `amd`, an adapter index) picks another adapter; docs/3d/RENDERERS.md "Choosing the GPU". |
| `W_TREE_CHANGED_DURING_RENDER` | The files changed while a render ran. The output matches the reported revision, not the later files. The render's own output (`-o` and its `.frames.json`) does not count, even inside the project. | Render again. Render into `out/` (never part of a revision) rather than the project root, so an old video is not committed with every render. |
| `E_UNKNOWN_ID`, `E_DUPLICATE_ID` | No element, or several, with that `data-mosio-id`. | Run `mosio ids P`. Use `ids --write` to add missing IDs. |
| `E_EDIT_TEXT` | A plain text could not be mapped onto an element with inline children (for example `<h1>Make <span class="hl">videos</span> faster</h1>`): the highlighted text changed, or occurs twice. The message lists the runs. | Send one string per run: `mosio edit P text ID --runs '["Bikin ","video"," lebih cepat"]'`. `mosio text-runs P ID` shows the runs. |
| `E_EDIT_TEXT_STRUCTURE` | The run count differs, or the element holds block, nested, self-closing or commented content that an in-place text edit would have to restructure. | Give as many strings as there are runs. For a different structure use `mosio edit P write-file`. |
| `E_EDIT_STYLE` | Invalid CSS property or value. | Use a valid property and value. |

## Inspection findings (`mosio inspect`)

These are reported as findings with a `fix`, not as command errors: `E_TEXT_OVERFLOW` (text extends beyond its box),
`E_TEXT_OUTSIDE_CARD` (a line of text hangs out of the card that holds it, and the card does not clip), `W_MARK_OUTSIDE_CARD` (a bar, rule, chip, svg, img or canvas runs past the card that holds it, and the card does not clip: a barcode wider than its label), `E_OFF_CANVAS`, `E_COVERED_TEXT` (another element covers the text), `E_FONT_FALLBACK` (a requested font is not
declared), and `E_NONDETERMINISTIC`; plus `W_ONE_FRAME_POP` and `W_POSITION_JUMP` from the opt-in `--motion` check. Craft warnings: `W_BLANK_FIRST_FRAME` (the film opens on one flat colour and is still empty 0.5 s later), `W_FRAME_EMPTY_BAND` (a vertical scene leaves a band of 25% of the height or more empty inside the safe area at half its beats: scale the hero or split the frame) and `W_NO_AUDIO` (over 15 s with no sound), and with `--motion` `W_TEXT_HOLD_SHORT` (a line leaves before it can be read: it needs `max(1.2, 0.4 + 0.32 x words)` s) and `W_DEAD_SPAN` (nothing changes for more than 3 s); see [Craft checks](CLI.md#craft-checks). `W_TEXT_NO_ID` (visible text with no `data-mosio-id` on it or an ancestor: run `mosio ids <project> --write`; see [Text without an ID](CLI.md#text-without-an-id)). A scene with a camera block is also checked for readability: `W_CAMERA_READ_TIME` (a hold is shorter than `max(0.8, characters / 15)` s), `W_CAMERA_TEXT_CUT` (text inside the target is cut by the frame), `W_CAMERA_MOVE_SPEED` (zoom or pan too fast while text is readable), `W_CAMERA_MOTION_BEHIND_TEXT` (layers moving behind text), `W_CAMERA_SHAKE` (a shake over 0.6 s, or more than 2 in 5 s), `W_CAMERA_EMPTY_EDGES` (the frame shows past the stage), `W_CAMERA_SAFE_ZONE` (9:16 text in the platform bands) and `W_CAMERA_SKIPPED` (the pass failed for the scene); see [Camera checks](CLI.md#camera-checks). Motion-physics findings, also with `--motion` ([Motion-physics checks](CLI.md#motion-physics-checks)): `W_MOTION_FAST_UNBLURRED` (moves more than 5% of the canvas per frame with no blur: add `filter: blur()` while it moves or slow it), `W_TEXT_MOVES_WHILE_READ` (a line never holds still for its reading time: settle, then hold), `W_MOTION_OVERSHOOT_TEXT` with `"source": "measured"` (text passes its end by more than 5%: use `power3.out`), `I_MIXED_DIRECTIONS` (advisory: siblings enter the same beat from different sides) and `W_POINTER_MISS` (a cursor presses outside the reacting element: add the target's tweens before `cursorClick`, or fix `hotspot`). Declare the font with `@font-face`, resize or move the element, or fix the z-order. Each finding has the source `file:line`, a numeric `fix` and a crop image; see [Inspect findings](CLI.md#inspect-findings). `E_ANCHOR` is the command error of `mosio stills --at` for an unknown anchor.

## Native media

| Code | Meaning | Fix |
|---|---|---|
| `E_MEDIA_MISSING` | The media file does not exist. | Check the path and the `assets` list. |
| `E_MEDIA_TOO_LARGE` | `media import` refuses a source over its limit (8 GiB by default), or `media upload` a file over Mosio Cloud's limit for its kind (photos 8 MB, footage 300 MB, sound 50 MB). | Raise it with `--max-gib`, or trim or re-encode the file. |
| `E_CLOUD_UPLOAD` | `media upload` could not put the file into the storage: the presigned URL refused it (expired after 30 minutes, or a different size or type) or the transfer broke. | Run `mosio media upload` again; it reserves a new slot. |
| `E_CLOUD_MEDIA_FAILED` | `media upload` sent the file but Mosio Cloud could not prepare an edit copy (a file that does not decode, or an unsupported codec inside a supported container). | Check that the file plays (`mosio media verify FILE`), re-encode it if needed, and upload it again. |
| `E_DISK_FULL` | `media import` checked free space first: the copy plus a margin does not fit on the project's disk. | Free space or import a smaller file. |
| `W_ASSET_REPLACED` | `media import` replaced an asset that already existed at that path. | Expected when re-importing; use `--as` for a new path. |
| `E_MEDIA_CORRUPT` | The file is empty, truncated, or fails a strict decode. | Re-export or re-download the file. `mosio media verify FILE` confirms. |
| `E_MEDIA_UNSUPPORTED` | A codec, or a playlist or manifest file, that Mosio does not accept. | Convert to a plain file in a common codec. |
| `E_MEDIA_HDR_UNSUPPORTED` | HDR (PQ or HLG) footage. Mosio does not tone-map. | Convert to SDR before importing. |
| `E_MEDIA_NO_VIDEO`, `E_MEDIA_NO_AUDIO`, `E_MEDIA_NO_STREAMS` | The file lacks the stream the operation needs. | Use the right file or track kind. |
| `E_AUDIO_TOO_LONG` | `media beats` analyses at most 6 hours of audio. | Cut the file into parts. |
| `E_MARKERS_INVALID` | `extensions."mosio.markers".markers` in `mosio.json` is not an array, so `media beats --write-markers` cannot merge into it. | Fix or remove that extension. |
| `W_MARKERS_PAST_END` | `media beats --write-markers` left out beats after the end of the project. | Expected when the music is longer than the project. |
| `E_MEDIA_DECODE`, `E_MEDIA_SEEK`, `E_MEDIA_TIMESTAMP` | The decoder failed, or a verified seek did not land on the requested frame. | Verify the file. Re-encode footage with irregular timestamps. |
| `E_SPEED` | Speed outside `1/4` to `8` (and `0` for freeze). | Use a supported rate. |
| `E_RATIONAL` | A rational (`speed`, `source_in`) has a zero denominator or overflows. | Use a smaller exact fraction or a decimal. |
| `E_CLIP_RANGE`, `E_CLIP_FRAMES`, `E_UNKNOWN_CLIP`, `E_DUPLICATE_CLIP`, `E_TRACK_KIND`, `E_UNKNOWN_TRACK` | Invalid clip or track in the manifest or in an edit. | Run `mosio media clips P` and correct the ID or range. |
| `E_AUDIO_MEMORY`, `E_AUDIO_TOO_LONG` | The audio mix would not fit in memory, or exceeds the WAV size limit. | Shorten the timeline or use fewer or shorter audio sources. |
| `E_CAPTION_FORMAT`, `E_CAPTION_PARSE`, `E_CAPTION_FONT`, `E_CAPTION_STYLE`, `E_CAPTION_TEXT` | A caption file or style is invalid. | Use `.srt`, `.vtt`, `.ass` or `.ssa`, in UTF-8. Declare every font. Colours are `#RRGGBB`. ASS must start with `[Script Info]`. |
| `E_CAPTION_PRESET`, `E_CAPTION_WORDS` | A word caption preset or its word timings are invalid. | Use `"preset": "word-highlight"` with a `.json` word list, `.vtt` or `.srt` (not ASS). Words need text, `start` < `end`, in order. See `docs/media/WORD-CAPTIONS.md`. |
| `E_CUTOUT_PARAM` | A bad `media cutout` option, an unknown model, a stills-only model (`subject`) given a video, or a PNG output directory that is not empty. | Read the message: it lists the valid models or the range. Use `--model portrait` for video. |
| `E_CUTOUT_MODEL_MISSING`, `E_CUTOUT_RUNTIME`, `E_CUTOUT_OFFLINE` | The cutout model or the ONNX Runtime library is not installed (and downloads are off, or failed). | Run `mosio media cutout --fetch` once while online (or `scripts/bootstrap.sh --cutout`), then work offline. |
| `E_MODEL_MISSING` | `mosio media transcribe` needs a speech model that is not installed. Models are never downloaded automatically. | Run the command in the message, `mosio models pull turbo-q8` (about 874 MB), once. `mosio models list` shows what is installed. |
| `E_MODEL_HASH`, `E_MODEL_DOWNLOAD`, `E_MODEL_DIR`, `E_MODEL_UNKNOWN` | A speech model download failed its sha256 check or could not run, the models directory is not writable, or the id is not a known model. | Run `mosio models pull ID` again (it resumes); set `MOSIO_MODELS_DIR` to a writable folder; use an id from `mosio models list`. |
| `E_TRANSCRIBE_UNAVAILABLE`, `E_TRANSCRIBE_MODEL`, `E_TRANSCRIBE_FAILED`, `E_TRANSCRIBE_ARGS` | This build has no speech engine (built without the `transcribe` cargo feature), the model file could not be loaded, decoding failed, or an option is out of range. | Use the release binary from npm; re-pull the model; check `--language` and `--threads`. |
| `E_ALIGN_RUNTIME`, `E_ALIGN_INFER` | The word aligner could not start (the ONNX Runtime library or the toolchain lock is missing, `mosio models pull align-id` could not fetch the library) or its helper failed. In `mosio media transcribe` this is not an error: the words keep Whisper's times and `alignment_detail.note` says why. | Run `mosio models pull align-id` while online; check `MOSIO_HOME` and that `toolchain.lock.json` is found; `--no-align` skips the aligner. |
| `E_CUTOUT_MODEL_HASH` | A cutout model on disk or just downloaded does not match the sha256 pinned in `toolchain.lock.json`. | Delete the file and run `mosio media cutout --fetch --model ID`. `mosio doctor` shows which file is wrong. |
| `E_CUTOUT_INFER`, `E_CUTOUT_MEMORY` | The inference helper crashed or was killed (usually out of memory), or the machine has less RAM than the model needs. | `portrait` needs little; `subject` needs about 7 GiB and is for single images. |
| `E_CUTOUT_FORMAT` | The cutout output name has the wrong extension, or FFmpeg has no `libvpx-vp9`. | Use `.webm` (video), `.png` (image) or `--png` with a directory. Check `mosio doctor` (`cutout.encoder`). |
| `W_CUTOUT_EMPTY_MASK`, `W_CUTOUT_FRAME_SKIPPED` | Some frames have no subject, or fell under `--skip-empty`; their alpha is fully transparent. `frames` lists them. | Expected when nobody is in shot; lower or drop `--skip-empty` if a person was removed by mistake. |
| `E_TRACK_DUCK` | A track's `duck` is not valid: the track is not audio, `under` names itself, a missing or non-audio track, or a track that ducks too, or a value is out of range. | Name another audio track in `under`; `db` -40..-1, `attack_ms` 0..2000, `release_ms` 0..4000, `threshold_db` -80..-10. |
| `E_SFX_ROLE`, `E_SFX_UNKNOWN`, `E_SFX_TAKE` | A bad `--role`, an unknown sound id, or a take number the sound does not have. | `mosio media sfx list` shows the roles, ids and number of takes. |
| `E_SFX_MISSING`, `E_SFX_OFFLINE` | The SFX pack is not installed (and downloads are off), or the download failed. | Run `mosio media sfx fetch` once while online. |
| `E_SFX_SCENE`, `E_SFX_AT`, `E_SFX_TRACK` | `sfx add --scene S --at T`: no scene `S`, a time outside the scene (or so early that the sound's lead would start before frame 0), or a `--track` that is not an audio track. | `mosio media clips P` lists the scenes and their spans; pick a later time or another track. |
| `E_SFX_HASH`, `E_SFX_PACK` | The SFX archive or an installed file does not match the sha256 pinned in `toolchain.lock.json` or the pack's catalogue. Nothing bad is installed. | Run `mosio media sfx fetch --force`; `mosio doctor` shows which file is wrong. |
| `E_NOT_HYBRID` | A media command was used on a project without tracks or captions. | Use `mosio preview` for such projects. |
| `E_ARTIFACT_*` (`HASH`, `SCHEMA`, `MISSING`, `FRAMES`, `SIZE`, `RATE`, `PATH`, `LIMIT`, `FORMAT`, ...) | An external-renderer artifact failed validation. | Run `mosio media artifact MANIFEST`. Re-deliver the frames, or `--seal` a finished delivery. |

## 3D

| Code | Meaning | Fix |
|---|---|---|
| `E_BACKEND_UNAVAILABLE` | `mosio-three` asked for WebGPU and no adapter exists, or the WebGPU renderer fell back to WebGL. | Use the WebGL backend. WebGPU with Three.js is not supported (see `CAPABILITIES.md`). |
| `E_BLENDER_UNTRUSTED` | A render would run scene code in the sandbox, but bubblewrap is missing. | Install bubblewrap. Use `"trust": "trusted"` only for code you trust. |
| `E_BLENDER_GPU_UNAVAILABLE` | `"device": "gpu"` with no Cycles GPU device. Mosio never falls back to CPU. | Use `"device": "cpu"`. |
| `E_BLENDER_TIMEOUT` | The render exceeded its `timeout_s` (default 3600). | Raise `timeout_s` or reduce samples and frames. |
| `E_BLENDER_CRASHED`, `E_BLENDER_INCOMPLETE`, `E_BLENDER_RENDER`, `E_BLENDER_OUTPUT`, `E_BLENDER_PROTOCOL` | Blender died, returned too few frames, or returned invalid output. | Re-run `mosio renders P` (missing frames are retried). Run `mosio caps --blender-render-test`. |
| `E_BLENDER_SCENE_LOAD`, `E_BLENDER_SCENE_SCRIPT`, `E_BLENDER_CAMERA`, `E_BLENDER_VIEW` | The scene, its script, camera or view setting is invalid. | Fix the scene. The message names the cause. |
| `E_BSCENE_READ` | The scene spec of a render is missing, too large (over 1 MiB), a link, or not UTF-8. | Create the `*.blender.json` file in the project and declare it in `assets`. |
| `E_BSCENE_PARSE` | The scene spec is not valid JSON, has an unknown field (code is never accepted: there is no `script` or `python` field), or a value of the wrong type. | Fix the field the message names. The full list is in `docs/3d/BLENDER-SCENES.md`. |
| `E_BSCENE_VERSION` | `schema` is missing or is not `mosio.blender-scene/1`. | Start the file with `"schema": "mosio.blender-scene/1"`. |
| `E_BSCENE_VALUE` | A field is out of range, has an unknown name in an enum, is the wrong colour format, or does not apply to its `kind`. | The message gives the JSON path, and the fix lists the allowed values. |
| `E_BSCENE_TIME` | A span or keyframe time is outside the render (`frames / fps` seconds), reversed, or not increasing. | Use seconds from the start, inside the render, in increasing order. |
| `E_BSCENE_REF` | `look_at`, `target`, `focus` or an animation names a model id that does not exist. | Use an id from `models`, or a point `[x, y, z]` where a point is allowed. |
| `E_BSCENE_MODEL` | A model `src` is not a plain project-relative `.glb`/`.gltf`, is not declared in `assets`, is missing, is a link, leaves the project, is not valid glTF, or references external files. | Declare a real, embedded `.glb` inside the project in `assets`. |
| `E_BSCENE_MATERIAL` | A material preset is unknown, or an override names a material the GLB does not have. | The fix lists the preset names and the GLB's material names (`*` matches all). |
| `E_BSCENE_LIMIT` | More models, lights, animations, keys or points than the limits, or an unsupported frame count. | Reduce the scene; limits are in `docs/3d/BLENDER-SCENES.md`. |
| `E_BSCENE_RENDER` | The spec's `render` block is inconsistent (for example `device: "gpu"` with `eevee`). | Use Cycles for the GPU, or `device: "cpu"`. |
| `E_BSCENE_BUILD` | Blender could not build the scene from a valid spec (for example a GLB that imports nothing or has no meshes). | Open the model in Blender or re-export it; the message names the model. |
| `W_BSCENE_IGNORED` | Warning. The `renders` entry sets `engine`, `device`, `samples`, `transparent`, `view`, `camera` or `trust`, which a declarative scene ignores, or `denoise` was set for EEVEE. | Move the setting into the spec's `render` block and remove it from the `renders` entry. |
| `E_PROXY_EXPORT` | A proxy render was used for export. | Render with `--render-quality final`. |
| `E_RENDER_FORMAT` | A scene shows an EXR render. | Render to PNG. |
| `E_RENDER_KIND`, `E_RENDER_ENGINE`, `E_RENDER_DEVICE`, `E_RENDER_TRUST`, `E_RENDER_ID`, `E_RENDER_SCENE` (the scene is not a `.blender.json`, `.py` or `.blend`), `E_RENDER_FRAMES`, `E_RENDER_OUTPUT`, `E_UNKNOWN_RENDER` | A `renders` entry in `mosio.json` is invalid. | Use `blender`, engine `eevee` or `cycles`, device `cpu` or `gpu`, trust `sandboxed` or `trusted`. |
| `E_GLTF_PARSE`, `E_GLTF_PATH`, `E_GLTF_EXTENSION_UNSUPPORTED` | A glTF/GLB asset is invalid or uses an unsupported extension. | Re-export the asset. `mosio assets3d P` reports details. |

## Studio focus

| Code | Meaning | Fix |
|---|---|---|
| `E_FOCUS_INVALID` | `mosio focus` found a `.mosio/focus.json` that is not `mosio.focus/1` JSON. | Select something in Studio (the file is rewritten on every change), or update `mosio` and Studio to the same version. |
| `E_BAD_FOCUS` | The Studio host refused a focus update that does not match the schema (HTTP 400). | A Studio page bug: the body must be `{projectId, selection, playhead, scene_id, note_id?}`. |
| `E_NOT_OPEN` | A focus update named a project this Studio host has not opened (HTTP 409). | Open the project first; send the `projectId` the host returned. |
| `E_FOCUS_WRITE` | The project's `.mosio` is not a directory. | Remove whatever is at `.mosio` (a file or a link) and reopen the project. |

## Kits

| Code | Meaning | Fix |
|---|---|---|
| `E_KIT_NOT_A_PROJECT` | The folder has no `mosio.json` (or it is not a JSON object). | Run `mosio kit` inside a project, or pass `--project DIR`. |
| `E_KIT_NOT_FOUND` | `kit/kit.md`, the library Kit or the file given to `kit check`, `kit use` or `kit path` is missing. | `mosio kit list` shows the library; `mosio kit init NAME` makes a Kit; `mosio kit use NAME` copies it into the project. |
| `E_KIT_INVALID` | The document does not parse or validate (`kit check` lists the issues), or the cloud refused it. | Fix the listed keys and sections; `mosio kit check`. |
| `E_KIT_NO_COLORS` | `kit apply` found no `colors.background` and `colors.primary`, so there is no theme. | Add both colours to the front matter. |
| `E_KIT_LOCK` | `kit/kit.lock.json` cannot be read, or is another format. | `mosio kit pull --force` writes it again. |
| `E_KIT_NOT_PULLED` | `restore`, `diff --rev` or `status` of the cloud needs a Kit linked to Mosio Cloud, and this one is not. | `mosio kit push` creates a local Kit in the cloud; `mosio kit pull ID` copies one. |
| `E_KIT_LOGIN` | A cloud command (`push`, `pull`, `log`, `restore`, `diff --rev`, `list --cloud`) has no login. Everything else in `mosio kit` works offline without an account. | `mosio login` (or set `MOSIO_API_KEY`), or stay local. |
| `E_KIT_NONE_NAMED` | `kit pull` was given no Kit and the copy is not linked to the cloud (no workspace default is pulled implicitly), or `kit use` was given no Kit. | `mosio kit pull <id>` (`mosio kit list --cloud`), `mosio kit pull default` for the workspace's suggested Kit, or `mosio kit use NAME`. |
| `E_KIT_EXISTS` | `kit init` would overwrite an existing `kit.md`. | Edit it, pick another name, or pass `--force`. |
| `E_KIT_TEMPLATE` / `E_KIT_NAME` | `kit init --template` names no template (they are plain, bold, soft, elegant), or the name is empty, over 80 characters or has no letters or digits. | Pick a listed template or another name. |
| `E_KIT_NO_BASE` | `kit/kit.base.md` is missing or was edited, so there is no base to diff or merge with. | `mosio kit diff --rev N` compares with the cloud; `mosio kit pull --force` restores the base (and drops the edits). |
| `E_KIT_LOCAL_CHANGES` | `kit/kit.md` has edits that are not saved in a Kit (never pushed, or not in the library Kit), and `pull`, `restore`, `use` or `use --none` would overwrite or drop them. | Push them, `mosio kit pull --merge`, copy them into the library Kit, or `--force` to drop them. |
| `E_KIT_MERGE_CONFLICT` | `pull --merge`: your edits and the cloud's revision change the same key or section differently. | Edit `kit/kit.md` by hand, or pull with `--force` and redo the edit. |
| `E_KIT_CONFLICT` | `push`: the Kit has a newer revision in the cloud than this copy. | `mosio kit pull --merge`, then push again. |
| `E_KIT_FILE` | The cloud named a Kit file with a path outside `assets/kit/`, a size over 64 MiB, a plain-http URL, or the download failed. | Pull again (the download links last 15 minutes); report a bad path. |
| `E_KIT_FILE_HASH` | A downloaded Kit file does not match its size or SHA-256; nothing was written for it. | Pull again. |
| `E_KIT_DASHBOARD_ONLY` | `kit duplicate` is a person's action. | Open the Kit's page in the dashboard (the error names it) and choose Duplicate. |
| `W_KIT_NOT_LINKED` | `kit apply`: a scene does not link `/shared/base.css`, so it does not get the Kit's colours and fonts. | Add `<link rel="stylesheet" href="/shared/base.css">` to the scene's `<head>`. |
| `W_KIT_FONT_IMPORT` | `kit apply`: a Kit font is not in the project, so the theme imports it from Google Fonts. | Run `mosio kit pull` or `mosio kit apply` once while online: the font goes into `assets/kit/fonts/` and renders are offline after that. |
| `W_KIT_FONT_MISSING` | `kit apply`: a Kit font Mosio Cloud bundles (Space Grotesk, Noto Sans, ...) is not in the project, so a local render draws a system font. | Run `mosio kit pull` or `mosio kit apply` once while online: it copies the font into `assets/kit/fonts/`. |

## Agent host

Errors from `mosio-agent` carry the same fields plus a `retryable` flag. HTTP status follows the code.

| Code | Meaning | Fix |
|---|---|---|
| `E_SANDBOX_UNAVAILABLE` | bubblewrap is not installed. | `apt install bubblewrap`. Use `--sandbox none` only on a trusted development machine. If user namespaces are disabled on the host, enable them or run elsewhere. |
| `E_UNAUTHORIZED` | The host token is missing or wrong. | Use the token printed at start, or the one in `--token-file`. |
| `E_FORBIDDEN`, `E_PERMISSION_DENIED`, `E_PATH_DENIED` | Origin not allowed, the session is closed, a permission was denied, or a path left the workspace. | Add the UI's origin with `--allow-origin`. Approve the request in the UI. Use project-relative paths. |
| `E_UNKNOWN_PROVIDER`, `E_PROVIDER_UNAVAILABLE`, `E_PROVIDER_SPAWN` | The provider is unknown, not installed, or did not start. | `mosio-agent providers` shows what can run here. Set the provider's API key in the host environment. |
| `E_PROVIDER_EXITED`, `E_PROVIDER_PROTOCOL`, `E_PROVIDER_ERROR`, `E_AUTH_REQUIRED` | The provider died, spoke invalid ACP, reported an error, or needs credentials. | `mosio-agent probe PROVIDER` checks the handshake. Check the host log (`MOSIO_AGENT_LOG`). |
| `E_TURN_ACTIVE` | A turn is already running in the session. | Wait for it or cancel it. |
| `E_REVISION_CONFLICT` | The project changed since the proposal's base. | Refresh the proposal and approve the new digest. |
| `E_STALE_VERSION` | An artifact edit was based on a version that is no longer the latest. | Reload the artifact and edit the latest version. |
| `E_ALREADY_RESOLVED` | The proposal or permission was already decided. | Nothing to do. |
| `E_UNSUPPORTED` | The Core is too old for a feature (for example proposal apply without lock hand-off), or an unknown `--sandbox` value. | Rebuild `mosio` from the same tree. Use `bwrap`, `auto` or `none`. |
| `E_TIMEOUT`, `E_CANCELLED` | A turn or tool call timed out (`--turn-timeout-s`) or was cancelled. | Retry, or raise the timeout. |
