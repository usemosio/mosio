# Mosio project format (formats 0 and 1)

The contract scenes and fixtures are written against. Anything not listed here is not part of the format. The machine-
readable description is [`schemas/mosio.project-1.schema.json`](../schemas/mosio.project-1.schema.json); the Core and
the TypeScript protocol package are tested against it.

Format 1 (`"mosio": 1`) adds the fields in [Format 1](#format-1) below. Format 0 files keep working unchanged, and
`mosio migrate P` upgrades one (only the version number changes). `mosio init` creates format-1 projects.

## Layout

```text
mosio.json          project manifest (below)
scenes/*.html       one self-contained document per scene = the cache and invalidation unit
shared/*            CSS/JS imported by several scenes; declared in "shared"
data/*              hand-authored inputs (JSON, text), declared in "assets"
assets/*            binary inputs (images, video, audio, fonts), pinned by content hash on import
timing.json         optional: hand-tuned named time points (below)
kit/                optional: the project's copy of a Kit (kit.md, kit.base.md, kit.lock.json), only when a Kit was picked (`mosio kit use`); metadata, never read by a render
assets/kit/*        optional: the Kit's files (logo, fonts), written by `mosio kit use` or `mosio kit pull`
```

`kit/` is metadata for people and tools: scenes never request it (a request would be `E_UNDECLARED_READ`, like any
undeclared file), `mosio check` and the render ignore it, and revisions track it like any other file, so a revision
records which Kit the video was made with. The Kit reaches the scenes through the theme block `mosio kit apply` writes
into `shared/base.css` and through the files under `assets/kit/`. See [KIT-FORMAT.md](KIT-FORMAT.md).

Scenes address files with **root-absolute URLs**: `/assets/img/a.png`, `/shared/brand.css`, `/data/x.json`.
Optional libraries are served by Mosio from its pinned store: `/_lib/gsap@3.15.1/gsap.min.js`.
The pinned set (`toolchain.lock.json`, `libraries`; each verified by SHA-256 at install): `gsap@3.15.1`, `three@0.187.0`,
`lottie-web@5.13.0` (`/_lib/lottie-web@5.13.0/build/player/lottie.min.js`) and `d3@7.9.0` (`/_lib/d3@7.9.0/d3.min.js`).
Declare the exact `name@version` in `libraries`; a scene that loads one it does not list fails with `E_UNDECLARED_LIBRARY`.
The engine's own scene primitives, `/_lib/mosio/mosio.min.js` (global `Mosio`: camera, captions, counter, spring, safe
zones, ease presets on a GSAP timeline), are built in and need no entry: see [SCENE-PRIMITIVES.md](SCENE-PRIMITIVES.md).
Pages have no other network and no `file://` access. Project files must be regular files: symlinks are never served
by the asset origin nor tracked by revisions, and `mosio check` reports them as `E_SYMLINK`. A request for anything not declared is an error
(`E_UNDECLARED_READ`), never a silent success.

## `mosio.json`

```jsonc
{
  "mosio": 1,                       // format version (0 or 1)
  "name": "w3-promo",
  "width": 1920, "height": 1080,
  "fps": 30,                        // 30, "30000/1001" or {"num": 30000, "den": 1001}; time is frame / fps
  "seed": 7,                        // seeds Math.random, __mosio.random and crypto per scene
  "background": "#000000",          // or "transparent" (needs an alpha-capable output preset)
  "libraries": ["gsap@3.15.1"],     // optional adapters; empty = plain JS/CSS/WAAPI only
  "shared": ["shared/brand.css"],
  "assets": ["assets/img/hero.png", "data/sales.json"],
  "scenes": [ { "id": "hook", "src": "scenes/01-hook.html", "frames": 315 } ],
  "transitions": [ { "from": "hook", "to": "product", "kind": "crossfade", "frames": 15 } ],
  "audio": [ { "id": "music", "src": "assets/audio/music.wav", "start_frame": 0, "gain_db": -8 } ],
  "output": { "default": { "codec": "h264", "crf": 18, "preset": "medium", "pix_fmt": "yuv420p", "gop_frames": 60 } }
}
```

- Scene order is array order. A transition overlaps the end of `from` and the start of `to` by `frames`, so
  total frames = Σ scene frames − Σ transition frames (5 scenes of 72 frames with 4 transitions of 12 frames: 312 frames, not
  360). Without a transition the cut is hard.
- Transition kinds (v0, composited outside the page): `crossfade`, `wipe-left`, `push-left`.
- Every scene's time is **scene-local**: frame 0 is the first frame of that scene, whatever comes before it.
- `output` names encoder presets for `mosio render --preset NAME` (`default` when omitted). `draft` is built in when
  the project defines none: `scale` 0.5 (half width and height), x264 `ultrafast`, `crf` 23, for a fast preview
  (measured on a 10 s 1080x1920 scene: 25.0 s to 9.2 s with one worker). A `draft` of the project's own is
  encoded with `ultrafast` too, whatever `preset` it names; every other field of it is used. A hybrid project keeps 1x for it.
  A `scale` that gives an odd width or height makes the video one pixel longer on that side, with the last column or row
  of the picture repeated (1080x1350 at 0.5 is drawn at 540x675 and is a video of 540x676); see `--preset` in docs/CLI.md.

## Scene order and duration

A scene has no absolute start: the scene program is the `scenes` in array order, and scene *i* starts where scene *i-1*
ends minus the transition between them. So a scene's start is derived from the order and the durations before it, in
every project, including hybrid ones (media clips and captions sit at absolute frames on their own tracks, over the
scene program, and are never moved by a scene edit). `mosio edit` changes the program with two ops, each one revision
under the project lock with a required base:

- `mosio edit P scene-move SCENE --index N` reorders: the scene ends up at zero-based position N. Later scenes ripple.
- `scene-retime SCENE --duration D` changes `frames` (frames, or seconds rounded as `floor(s * num / den + 1/2)`; exact
  for a rational fps). Later scenes ripple.

**Transitions are entries.** A transition belongs to the scene it leads into (`to`) and travels with that scene. After a
move, every scene other than the first keeps its entry transition (same kind and length), re-attached to whichever scene
now precedes it (`from` is rewritten); a scene with no entry transition has a hard cut. The first scene has nothing to
lead in from, so a transition into a scene that became first is dropped. The result lists both (`retargeted_transitions`,
`dropped_transitions`) and a rollback restores them. A retime never touches transitions. Audio clips on media tracks ripple with the scenes: a clip that starts inside a
scene that moved or shifted (a reorder, or a retime of an earlier scene) moves by that scene's shift and keeps its
offset into the scene (`moved_clips`: `id`, `track`, `scene`, `from`, `to`). A clip that crosses a scene boundary,
such as music or a full-length voiceover, stays at its frame and is listed in `unmoved_clips` with
`reason: "spans_scenes"`. Captions and video clips do not move. Notes anchored to a scene (`scene` and `scene_frame`) follow it too: their `frame`, `time_s`, `end_frame` and `end_time_s` are rewritten from the scene's new start plus `scene_frame`, a range keeps its length (cut at the scene's end when a retime shortens the scene) and `moved_notes` lists `{id, scene, from, to}`. A note whose scene no longer exists keeps its absolute time and is listed in `orphaned_notes`. `notes list` and `notes show` also compute the time from the anchor, so a project edited before this was done reads correctly. The result is then validated
like any manifest, so an edit the format refuses (a transition longer than a neighbour, a scene no longer than its
transitions) fails with `E_TRANSITION_FRAMES` / `E_SCENE_FRAMES` and nothing is written.

**What re-renders.** Scene keys do not contain the scene's position or start, and a unit's key covers the scene's own key,
its length and the part of it the program plays (`range`, which depends on the transitions around it). So a reorder or
retime invalidates only the scenes whose own length or neighbouring transitions changed and the transitions that touch them;
a reorder that keeps every seam (moving a scene that has no transitions, or among scenes with none) invalidates nothing.
`mosio plan` shows exactly that. Scene documents are not edited: only `mosio.json` changes, and a scene that animates for
longer than its new length is cut at its last frame.

## Scene title and role

A scene can carry an optional `title` (free text, 1 to 80 characters, trimmed, no control characters, for example
"Pembuka" or "Produk") and a `role` (what the scene is for). Both are labels for people and tools: they never change a
frame, so they are never part of a cache key, and a project without them is byte-identical to before. They need
format 1 and live in a namespaced block of `extensions`, which the freeze rules allow for tool data (an older engine
ignores it; no `requires` entry is needed because nothing about the output changes):

```json
"extensions": { "mosio.scenes": { "schema": "mosio.scene-meta/1",
  "scenes": { "hook": { "title": "Pembuka", "role": "intro" }, "p1": { "role": "explain" } } } }
```

`role` is a short free token, not an enum, so it fits teaching and storytelling as well as marketing. Only the format is
checked (`E_SCENE_ROLE`): a lowercase letter, then lowercase letters, digits, `-` or `_`, at most 32 characters. Suggested
values, which tools may offer as choices: `intro`, `question`, `explain`, `example`, `step`, `compare`, `recap`, `answer`
(teaching and stories), `hook`, `problem`, `product`, `proof`, `price`, `cta` (marketing) and `other`. An over-long or
control-character title is `E_SCENE_TITLE`. `mosio edit P scene-meta SCENE --title T --role R` writes them (an empty value
clears a field; entries of scenes that no longer exist are dropped on the next write), records one revision and needs a base like
the other scene edits. `mosio media clips` and the project snapshot report them next to each scene.

## Format 1

Everything in this section needs `"mosio": 1`; in a format-0 file it fails with `E_FORMAT_FIELD` (run `mosio migrate`).
Every field is optional, and a value this engine cannot honour fails with a typed error instead of being ignored.

**Versioning.**
- `requires` takes version constraints next to the capability names: `"engine>=1"`, `"key_schema>=1"`, `"videos>=1"`. An unknown entry
  is refused (`E_REQUIRES_UNKNOWN`); one this engine does not meet fails with `E_REQUIRES_UNSATISFIED`.
- `extensions: { "vendor.name": {...} }` holds tool data. The engine ignores it and it is never part of a cache key, so
  it can never change pixels. Keys must be namespaced (`E_EXTENSION_NAME`).
  Mosio's own tools use the `mosio.` namespace: `mosio.markers` holds timeline markers
  (`{"schema": "mosio.markers/1", "markers": [{"frame", "kind", "label", "source"}]}`, written by
  `mosio media beats --write-markers`, see [media/BEATS.md](media/BEATS.md)).
- An unknown top-level key is a warning (`W_UNKNOWN_FIELD`, reported by `check`, `plan` and `render`) and is written
  back unchanged, so a file from a newer minor version opens. Nested objects stay strict, and format 0 stays strict
  everywhere. Rule for new fields: a field that changes the output must come with a `requires` entry (for example
  `engine>=2` or `key_schema>=2`), so an older engine refuses the project instead of rendering it without the field.

**Time.**
- `fps` reads as an integer, `"N/D"` or `{num, den}`. It is reduced when read and written as an integer when it is one.
  A decimal such as `29.97` is ambiguous and refused (`E_FPS_AMBIGUOUS`).
- This engine renders integer fps only: a fractional rate is valid format and fails `check` with `E_FPS_UNSUPPORTED`.
- `time: { "mode": "cfr", "audio_rate": 48000 }` is reserved; other values fail with `E_TIME_UNSUPPORTED`.
- Rules: the scene-local frame index is an integer; seconds become frames as `floor(s * num / den + 1/2)`, except
  media sampling, which keeps its `(k + 1/2)` rule; audio is placed in samples at 48 kHz, and the frame range
  `[a, b)` covers samples `[round(a * sr * den / num), round(b * sr * den / num))` in 128-bit integers.

**Assets.** An entry is a path or an object `{ "path", "sha256", "role", "proxy": { "path", "sha256" } }`. `check`
verifies `sha256` when present (`E_ASSET_HASH`): relinking means a new `path` with the same content.

**Transitions.**
- `kind` is a built-in name (`crossfade`, `wipe-left`, `push-left`, also as `mosio.crossfade` and so on) or a namespaced
  `vendor.name`.
- `params` and `easing` are reserved. The built-in kinds take no params and are linear, so anything else fails with
  `E_TRANSITION_UNSUPPORTED`.

**Replay.** `replay` on the project and on each scene. Only `"canonical"` is accepted (one sequential run per scene);
`"random-access"` or any other value fails with `E_REPLAY_UNSUPPORTED` and is never downgraded silently.

**Seek.** `seek` on a scene (format 0 and 1): `"direct"` makes single frames (`stills`, `preview`, `frames`, `media
frame`) seek straight to the frame instead of replaying the scene from frame 0; `"replay"` is the default. It is a
promise that the scene's picture is a pure function of the frame number; a scene the runtime sees using the clock, rAF,
timers or RNG after load is replayed anyway. Renders always replay, and `seek` is never part of a cache key. Any other
value fails with `E_SEEK_MODE`.

**Params and reads.**

```jsonc
{ "params": {
    "schema": { "headline": { "type": "string", "default": "Launch" },
                "price":    { "type": "number", "default": 39, "min": 0 },
                "logo":     { "type": "image",  "default": "assets/img/logo.png" },
                "tone":     { "type": "enum", "options": ["strong", "muted"], "default": "strong" } },
    "values": { "headline": "Rp 39k" } },
  "scenes": [ { "id": "hook", "src": "scenes/01-hook.html", "frames": 150,
                "reads": { "params": ["headline", "logo"], "files": ["data/prices.json"] } } ] }
```

- Types: string, number (`min`, `max`, `step`), color (`#RRGGBB[AA]`), boolean, enum (`options`), and font, image and
  asset (a declared project file).
- `check` validates the schema, the defaults and the values (`E_PARAM_SCHEMA`, `E_PARAM_UNKNOWN`, `E_PARAM_VALUE`).
- A page reads the resolved values as `__mosio.params`, a frozen object.
- Without `reads`, a scene sees every param and every declared file. With `reads.params`, it sees only those.
- A scene's cache key covers the values it sees. Font, image and asset params are keyed by the content of the file
  they name, and `reads.files` are keyed and allowed to load.
- Lists can only be narrowed later, never widened implicitly.

**Output audio and colour.** Inside an output preset:

```jsonc
"audio": { "codec": "aac", "bitrate_kbps": 192, "sample_rate": 48000, "channels": 2,
           "loudness": { "standard": "ebu-r128", "mode": "normalize", "target_lufs": -14, "true_peak_dbtp": -1, "lra_max": 11 } },
"color": { "primaries": "bt709", "transfer": "bt709", "range": "tv", "bit_depth": 8 }
```

- Every render measures the mix and reports it as `loudness` (integrated LUFS, loudness range, true peak).
- `mode: "normalize"`, the default for every preset (the built-in `draft` too), is a two-pass loudnorm to the target
  (-14 LUFS, -1 dBTP: social and web) before the mux. `"measure"` opts out and leaves the samples unchanged (`mosio
  check` then warns `W_LOUDNESS_OFF` when the project has sound); if the measurement itself fails, the render still
  succeeds with `W_LOUDNESS_UNMEASURED`. A silent mix is never normalised.
  It is linear (gain only) when the target is reachable within the true-peak limit, otherwise loudnorm's dynamic
  mode; `loudness.normalization_type` says which. A bitrate on PCM output (MOV) is refused.
- Other sample rates, channel counts or codecs fail with `E_AUDIO_UNSUPPORTED`.
- `color` accepts only the defaults shown (`E_COLOR_UNSUPPORTED`).
- `pix_fmt` is one of `yuv420p`, `yuv422p`, `yuv444p`, `yuv420p10le`, `yuv422p10le`, `yuv444p10le`, `yuv444p12le`,
  `yuva420p`, `yuva444p10le`, `yuva444p12le`, `nv12`, and `preset` one of the x264 presets (`ultrafast` to `placebo`);
  anything else is `E_OUTPUT_FORMAT`, in `mosio check` and before any encode.

## Videos

A project can hold several videos that share its scenes, assets, libraries, seed, params schema and revision history: a
16:9 and a 9:16 cut of one story, or a 15 s and a 30 s version. The block is additive to format 1 and gated by
`requires`. Without it the project is one video, the one described by the top-level fields, and nothing changes: same
files, same commands, same output paths, same cache keys, same bytes.

```json
{
  "mosio": 1, "name": "launch", "width": 1920, "height": 1080, "fps": 30, "seed": 7,
  "scenes": [
    { "id": "hook",  "src": "scenes/01-hook.html",  "frames": 150 },
    { "id": "offer", "src": "scenes/02-offer.html", "frames": 240 },
    { "id": "cta-v", "src": "scenes/03-cta-vertical.html", "frames": 90, "primary": false }
  ],
  "requires": ["videos>=1"],
  "videos": {
    "primary": { "id": "wide", "name": "16:9" },
    "default": "wide",
    "more": [
      { "id": "vertical", "name": "9:16", "width": 1080, "height": 1920,
        "scenes": [ { "scene": "hook", "frames": 60 }, { "scene": "offer" }, { "scene": "cta-v" } ],
        "params": { "values": { "headline": "Rp 39k" } } }
    ]
  }
}
```

- **The primary video** is the top-level fields (`width`, `height`, `fps`, `background`, `scenes`, `transitions`,
  `audio`, `params`, `output`). `videos.primary` only names it (`id`, default `main`; `name`). The top-level `scenes`
  array is also the pool: a scene with `"primary": false` is in the pool but not in the primary program.
- **`videos.more[]`** lists the other videos. A video lists its program as pool scenes by id (`scene`), with an optional
  `frames` that replaces the pool length. `width`, `height`, `fps`, `background` and `output` inherit from the primary
  when absent, `params.values` merge key by key over the primary's, and `transitions` and `audio` do **not** inherit
  (absent means none: a transition between scenes that are not adjacent in a cut would be silently wrong).
  `extensions` is per-video tool data and never part of a cache key.
- **`videos.default`** is the video used when no `--video` is given and none is active.
- **Ids** are `[a-z0-9][a-z0-9-]{0,31}` (`E_VIDEO_ID`) and unique (`E_VIDEO_EXISTS`). An id is a name, never a cache
  input.
- **`requires` must list `"videos>=1"`** (`E_VIDEO_REQUIRES`), so an older engine refuses the project
  (`E_REQUIRES_UNKNOWN`) instead of rendering only the primary video. `mosio check` validates every video as the project
  it resolves to (`E_SCENE_FRAMES`, `E_TRANSITION_FRAMES`, `E_PARAM_*`, ...; a message names the video) and adds
  `E_VIDEO_SCENE_UNKNOWN`, `E_VIDEO_SCENES` (a video without scenes), `E_VIDEO_PARAMS` (values with no params schema)
  and `E_VIDEO_POOL` (`primary` on a scene of a project without a `videos` block). A project with `videos` cannot use
  native media `tracks` or `captions` yet (`E_VIDEO_UNSUPPORTED`).

**Selecting a video.** `--video ID` on `render`, `plan`, `frames` and `cache explain`; without it, the active video (the
id in the untracked file `.mosio/active-video`, written by `mosio videos P set-active`), then `videos.default`, then the
primary video. A stale active file (the video no longer exists) falls through with `W_VIDEO_ACTIVE_STALE`; an unknown id
is `E_VIDEO_UNKNOWN`. Results of those commands carry `video` (`id`, `name`, `width`, `height`, `fps`, `frames`).
Scripts and CI should pass `--video` instead of depending on the active one.

**Output and state.** A project with a `videos` block writes `out/<id>/<name>.<ext>` (including the primary video, so two
videos never overwrite each other); a project without one writes `out/<name>.<ext>` as before. `<name>` is the project
name as one file name (path separators, characters Windows refuses and leading dots become `-` or are dropped), and
`out/` must be a folder of the project, not a symlink (`E_OUTPUT`). The unit inputs of the last
render are kept per video: `.mosio/last-render.json` for the primary video and `.mosio/videos/<id>/last-render.json` for
the others, so `plan` explains a miss against that video's own last render.

**Cache.** A video is resolved to a plain single-video project before anything is keyed, so a unit's key is exactly the
key it would have in the equivalent standalone project. The video id is not part of any key, `mosio-key/1` is unchanged,
and two videos share a cache entry only when they play a scene at the same size, rate, length, params and neighbouring
seams (the pixels are then identical). The scene seed stays `BLAKE3("<project seed>/<scene id>")`, so a scene shared by two
cuts draws the same random values in both.

**Revisions.** One project, one history. `videos duplicate` is one ordinary revision; rollback restores every video.
`--base-tree` and `--base-rev` stay project-wide, so editing two videos at once conflicts like two scenes do.

**Not yet video-aware.** Every other command that reads the program (`preview`, `stills`, `review-sheet`, `inspect`,
`inspect3d`, `check` aside, `media *`, `notes *`, `edit scene-move|scene-retime`) fails with `E_VIDEO_UNSUPPORTED` on a
project with more than one video, instead of silently using the primary one. Edits of shared scene files (`edit text`,
`style`, `asset`, `write-file`) are not program edits and work. Not yet in the Core: rename, delete, notes per video,
`--all-videos`.

## Revisions

`.mosio/revs/<id>.json` holds `{"schema": "mosio.revision/2", "id", "parents", "tree", "tree_token", "author", "message",
"created_unix", "ops", "idempotency_key", "take"}`, and optionally `"prompt"` (array of strings), `"model"` (string) and `"merge"` (merge revisions).
The files are not in the record: `tree` is the id of a `mosio.tree/1` object in the blob store.

- **Trees.** `{"schema": "mosio.tree/1", "entries": [{"name", "kind": "blob" | "tree", "id"}, ...]}` in compact JSON,
  entries sorted by the bytes of their names, stored under the BLAKE3-256 of exactly those bytes in
  `.mosio/cache/cas` next to the files (a `blob` entry's id is the BLAKE3 of the file's bytes, the digest the render
  cache keys on, so cache keys do not change). One object per directory: identical directories share an object and a
  change to one file rewrites only the objects on its path. A tree that is not in this canonical form, or has a bad
  name, is refused (`E_TREE`). Empty directories are not recorded.
- The id is BLAKE3 of the schema, the root tree and the parents (16 hex digits): committing the same tree on the same
  parent gives the same revision, whatever the message, author, time, prompt, model, ops or take.
- `tree_token` is the working-tree token of the revision's files (the hash of the flat path-to-digest map). `mosio
  status` and `log` report it as `tree`/`head_tree`; the tree is clean when the token of the working tree equals it.
  Readers that do not open the blob store (the agent host) compare it.
- A rollback is a new revision: the restored tree with the old tip as its parent. History is a DAG without cycles.
- A merge (`mosio merge`, `take keep` of a diverged take) is a revision with two parents, ours first, and
  `"merge": {"base": [revision ids], "resolved": ["FILE#ID.FIELD=CHOICE", ...], "fallback": [files merged by lines]}`.
  Its tree is the merged tree; the id still depends only on the tree and the parents. Experimental.
- `ops` lists the semantic edits (`mosio edit`) that led to the tree. They are informational and not part of the id.
- `prompt` (the user requests that led to the revision, at most 20 entries of 2000 characters) and `model` (the model's id,
  no spaces, at most 128 characters) are optional and informational, written only when given (`mosio commit --prompt
  --model`), and not part of the id. Revisions without them are valid. A message, a prompt entry or a note that looks like
  a credential is refused with `E_SECRET_IN_TEXT` before anything is written. Experimental.
- Blobs and tree objects (`.mosio/cache/cas/<2 hex>/<BLAKE3>`) are kept while a revision record names them, however old; `mosio gc` only collects objects no record and no in-use cache entry refers to (and with `--prune-revisions` records nothing reaches any more), and `mosio fsck` verifies them (see CLI.md).
- The lossless frames of a hybrid render (its scene runs) have a budget: after a render they are cut back to 1 GiB, or `MOSIO_FRAME_CACHE_MB` megabytes (`0` keeps none), keeping the current render's runs first and then the newest. A dropped run is captured again when a window that shows its scene changes, or under `--fresh`. Renders hold `.mosio/cache/frames.lock` shared, so nothing is removed under a running one; the trim is skipped (and a later render does it) while a render or another command holds the frames or the project lock, or when a run or the revision records cannot be read completely. A `--cache-dir` is never trimmed.
- How a blob is stored never changes its id, which is always the BLAKE3 of the whole file (so render cache keys are unaffected). Inside `.mosio/cache/cas` a blob is one of: raw (`<2 hex>/<id>`), zstd (`<2 hex>/<id>.z`, text files from 1 KiB, written only when at least 10% smaller), chunked (`<2 hex>/<id>.m`, files of 4 MiB or more that are not text), or inside a pack (`packs/pack-<name>.pack` with its `.idx`, written by `mosio gc --pack`). Chunks are `chunks/<2 hex>/<BLAKE3 of the chunk>`. The manifest (`mosio.chunks/1`) records `algo: "fastcdc-v1"`, `min` 262144, `avg` 1048576, `max` 4194304, the file `size`, its `id` and `chunks` as `[id, length]` pairs. `fastcdc-v1` is a gear-hash chunker with normalized masks (22 bits before the average, 18 after); its gear table is derived from BLAKE3 with a fixed key, so chunk ids are identical on every machine. A change to the algorithm or parameters is a new `algo`, never new ids for old data. Pack layout: see `crates/mosio/src/pack.rs`.

**Takes, tags and the reflog (Experimental).** `.mosio/HEAD` is `ref: refs/heads/<take>` (or, detached, a bare revision id).
A take is a branch: `.mosio/refs/heads/<name>` holds its tip (16 hex), `.mosio/takes/<name>.json` (`mosio.take/1`: `name`,
`title`, `goal`, `created_unix`, `created_by`, `base` (the revision it forked from), `base_take`, `state` open or kept,
`kept_into`) the story around it. `.mosio/refs/tags/<name>` names an approved revision and never moves. Names are
lower-case letters, digits, `.`, `_` and `-`, start with a letter or digit, are at most 64 characters, and are not 16 hex
digits (`E_REF_NAME`); a take and a tag never share a name. Dropped takes move to `.mosio/takes/dropped/` and
`.mosio/logs/dropped/`. Every move of a take's tip is one line of its reflog, `.mosio/logs/refs/heads/<name>.jsonl`:
`{"old", "new", "event", "author", "at", "msg"}` with the event `commit`, `snapshot`, `rollback`, `merge`, `migrate`, `undo`,
`take-new` or `take-keep`. A move is written in this order: the revision record, the reflog line, the ref file, so a crash
leaves at most one trailing line whose `new` the ref never took (`mosio reflog` reports it as `unapplied`; `fsck` does not
call it an error). Reflog lines keep their revisions alive for `gc --prune-revisions` until `--reflog-expire` (90 days).

- **Migration.** A store in an older format is migrated once, under the project lock, the first time a command that can
  take the lock opens it: from the pre-C-04 format to `mosio.revision/1` (id = tree token) and from there to `/2`. Each
  step is crash-safe and resumable: it freezes copies of the old log and HEAD and a marker (`MIGRATING`, `MIGRATING2`)
  first, replays only those copies (so a rerun after a crash produces the same ids, records, reflog and HEAD), writes
  `revs/FORMAT` last and then removes the old records and copies. The `/2` step turns each file map into tree objects
  (blob digests do not change), computes the new ids from the root tree and the migrated parents, writes the old log as
  the reflog of `main`, points `refs/heads/main` and `HEAD` at it, and rewrites `idempotency.json` so retried requests still
  replay. A record, log line or HEAD it cannot read fails it with `E_MIGRATE` (`E_MIGRATE_RECORD` for a record) before
  anything is written; a `FORMAT` it does not know is `E_STORE_FORMAT`.
  For a bad pre-C-04 record, `mosio migrate P --quarantine ID` moves it to `.mosio/quarantine/ID.json` (kept, never
  deleted); the migration then skips the log line that names it.
  `.mosio/revs/id-map.json` maps every old id (of either earlier format) to its final one, so old ids keep working for
  `--base-rev`, `rollback` and `diff`.

**Git bridge (Experimental).** `mosio git export` writes the history as a git repository and `mosio git import` reads one back
(see CLI.md). `.mosio/git-map.json` (`mosio.git-map/1`) is written by `import` and is project-owned state: `commits` maps a git commit id to the
revision it became, `refs` maps `heads/<git name>` or `tags/<git name>` to `{name, commit}` (the take or tag it became and the commit it had at the
last import). Commits in the map are skipped by the next import. An export keeps its own map, `.git/mosio/export.json`
(`mosio.git-export/1`: the settings and revision id to commit id), inside the repository's `.git`. Placeholder files are plain text: either a git-lfs
pointer (`version https://git-lfs.github.com/spec/v1`) or `mosio-placeholder/1` followed by `digest blake3:<hex>` and `size <bytes>`; `mosio check` reports
them as `E_MEDIA_PLACEHOLDER`. The bridge is lossy for take metadata and for prompts beyond their trailer text.


Reading an older revision: `mosio show P REV` prints the revision record and its `mosio.json` as it was then, and
`mosio preview|stills P --revision REV` renders stills of it from the revision store. Both are read-only: the working tree,
HEAD and the index are not touched and nothing is restored (the revision's files are copied to a temporary directory that is
removed afterwards; stills go to `out/revisions/REV/` unless `-o` says otherwise).

## Page runtime `window.__mosio` (injected before any scene script)

| API | Meaning |
|---|---|
| `__mosio.fps`, `__mosio.frame`, `__mosio.time` | current scene-local frame and `frame / fps` |
| `__mosio.timeline(tl)` | register a paused GSAP timeline (GSAP adapter; optional) |
| `__mosio.onSeek(fn)` | `fn(t, frame)` is called synchronously on every seek; draw from `t` only |
| `__mosio.delayFrame(label)` | returns `{ done() }`; capture waits for it or fails with `E_BARRIER_TIMEOUT` naming `label` |
| `__mosio.random()` | seeded PRNG (`Math.random` is replaced by the same stream) |
| `__mosio.seed` | the scene seed: the first 4 bytes of BLAKE3(`"<project seed>/<scene id>"`) |
| `__mosio.spring(opts)` | deterministic spring, a pure function of time (see below) |
| `__mosio.at(label, seconds)` | a named time point: the override stored in `timing.json` for this scene and label, else `seconds` (see below) |

CSS animations/transitions and WAAPI animations are found automatically (`document.getAnimations()`) and seeked.
Ordinary JS that uses `requestAnimationFrame`, `performance.now()`, `Date.now()` or timers sees **virtual time**
driven by the frame number, so it renders the same frame regardless of wall-clock speed.

### Entropy and clocks

The runtime replaces these before any scene script runs, in the render and in live preview alike. Preview derives the
same scene seed as the render, so a scene shows the same values in Studio, in the Player and in the exported video.

| API | In a scene |
|---|---|
| `Math.random()` | seeded stream per scene (mulberry32) |
| `crypto.getRandomValues(a)`, `crypto.randomUUID()` | a second seeded stream per scene, so adding crypto calls does not change the `Math.random` values. Invalid arguments throw as usual |
| `Date`, `Date.now()` | `2026-01-01T00:00:00Z` plus the scene time; `new Date(x)` with arguments is unchanged |
| `performance.now()`, `performance.timeOrigin` | scene time in ms; `timeOrigin` is the same fixed epoch, so `timeOrigin + now()` equals `Date.now()` |
| `requestAnimationFrame`, `setTimeout`, `setInterval` | driven by the frame clock: one rAF round per frame, timers fire at their virtual due time |

To change every value a project draws, change `seed` in `mosio.json`. Each scene gets its own seed from the project
seed and its id, so renaming a scene changes its values too. The shims are installed on the prototypes
(`Crypto.prototype`, `Performance.prototype`), so calling the methods through the prototype gives the same values.
Workers, worklets, `document.timeline.currentTime`, performance timing entries, `Event.timeStamp` and
`crypto.subtle.generateKey` are not shimmed. Neither is the window of an `<iframe>` (`contentWindow`) in the render:
the runtime is installed in the scene document only (live preview blocks frames altogether with `frame-src 'none'`).
`mosio check` reports these as `W_NONDETERMINISTIC_API` (docs/TROUBLESHOOTING.md).

### Springs

`__mosio.spring({ stiffness = 100, damping = 10, mass = 1, from = 0, to = 1, velocity = 0 })` returns a function of
time in seconds. It is the closed-form solution of a damped spring (under-, critically and over-damped), so a value
depends only on `t`: it does not depend on the frame rate, on the frame order or on frames rendered before.

```js
const s = __mosio.spring({ stiffness: 170, damping: 12, from: 0, to: 400 });
__mosio.onSeek((t) => { box.style.transform = `translateX(${s(t)}px)`; });
s.duration;      // settling time in seconds (within 0.1 % of the distance, and nearly still); s(t) === to from here on
s.velocity(t);   // units per second
```

With GSAP, use the spring as an ease over its settling time:

```js
const s = __mosio.spring({ stiffness: 170, damping: 12 });
tl.to(".card", { x: 400, duration: s.duration, ease: s.ease }, 0.2);
```

`s.ease(p)` maps progress 0..1 to the normalised spring position (it overshoots past 1 when the spring is
under-damped) and returns exactly 0 and 1 at the ends. `restDelta` and `restSpeed` set the rest band (defaults: 0.1 %
of the distance, and ten times that per second). Invalid options throw a `TypeError`: `stiffness` and `mass` must be
greater than 0 and `damping` at least 0 (`damping: 0` throws too, because an undamped spring never settles). The
settling time is measured on a 1 ms grid up to 60 s; a spring that is still outside its rest band at 60 s (very light
damping, or extreme over-damping) throws a `RangeError` instead of jumping to `to`. Each call measures its settling
time once (up to 60 000 evaluations), so create springs once at load, not per frame.

### Named time points (`timing.json`)

A scene names a moment with `__mosio.at("title-in", 0.8)` and uses the returned seconds anywhere (a GSAP position
parameter, seek code). Overrides live in one project file, so the scene code keeps its defaults:

```json
{ "schema": "mosio.timing/1", "scenes": { "intro": { "title-in": 1.25 } } }
```

- Keys are scene ids, then labels (1-64 of letters, digits, `.`, `_`, `-`, starting with a letter or digit). Values are
  scene-local seconds ≥ 0. A malformed file is `E_TIMING_FORMAT`; no file means no overrides. Works in format 0 and 1.
- A scene's overrides are a render input: the page gets them as `__MOSIO_CFG.timing` (render and preview alike) and the
  scene's cache key gets a `timing` component when it has any. A scene without overrides keys as before.
- Written by `mosio edit P time-point SCENE LABEL VALUE` (one revision per edit; `{"op": "time-point", "scene", "label",
  "from", "to"}` in its `ops`). Read with `mosio scene times P`. An override for a label the scene does not declare is
  ignored and reported as `W_TIME_LABEL_UNKNOWN`. `mosio check` warns about overrides for unknown scenes
  (`W_TIMING_SCENE`) and past the end of a scene (`W_TIME_RANGE`).

## Camera

A scene can carry a camera: shots aimed at elements, declared as data. It lives in the scene document, next to the
animation it films, so the scene's cache key covers it and no manifest field is needed (a project without a camera
block renders and keys exactly as before). `mosio inspect`, the Studio and `mosio edit` read it from the same block.

```html
<script type="application/mosio-camera">
{ "feel": "calm",
  "shots": [
    { "shot": "earth-zoom", "to": "#jakarta", "at": 0.0, "dur": 2.4 },
    { "shot": "tour", "targets": ["#step-1", "#step-2", "#step-3"], "hold": "auto", "feel": "firm" },
    { "shot": "shake", "at": 7.2, "preset": "bump" }
  ] }
</script>
```

The block is JSON: an array of shots, or `{ "shots": [...], "feel", "stage", "confine", "damping", "seed" }`. A scene has
at most one. Times are seconds from the start of the scene. A target is the `data-mosio-id` of an element (with or
without a leading `#`; `"stage"` is the whole stage). The runtime transforms `<body>` (the stage root), so the scene's
own animations are untouched, and writes one transform per seek. Every frame is a pure function of its time, the shots
and the target boxes measured at that frame: no wall clock, no state carried between frames, noise seeded from the
scene seed. Unknown keys are refused, never ignored.

**Shots.** Main shots run one after another (an explicit `at` before the previous end is `E_CAMERA_OVERLAP`); a shot
without `at` starts when the previous one ends. The camera holds its last view between shots.

| Shot | Keys | What it does |
|---|---|---|
| `zoom-in`, `zoom-out` | `to`, framing | go to a framing of `to` (default the whole stage); log-space zoom, the pan follows the zoom so a point stays put |
| `reveal` | `from` (required), `to` | start tight on `from`, pull back to `to` (default the whole stage) |
| `earth-zoom` | `to`, `from`, `via`, `rho`, `path` | scale-aware flight to `to` (through the `via` targets): van Wijk and Nuij's smooth zoom and pan path, which pulls back over a long distance and dives in again. `"path": "linear"` for a plain blend |
| `zoom-through` | `to`, framing | dive into `to` until it fills the frame (`fit` defaults to `"cover"`, ease `power3.in`), so the next scene can start inside it |
| `tour` | `targets`, `hold`, `move`, `rho`, framing | visit the stops in order (a stop can be an array = a group), moving `move` seconds (default 0.9, or one per stop) and holding `hold` seconds (a number, an array, or `"auto"`, the default). `"auto"` holds each stop `max(0.8, characters of text in the target / 15)` seconds; the characters are the target's text content when the scene loads, whitespace collapsed. `dur` only lengthens the last hold (or, with no `hold`, is split evenly) |
| `pan` | `to` or `by: [dx, dy]`, `zoom` | slide without changing the zoom (or to `zoom`) |
| `trace` | `along` (id of an SVG path or line), `zoom`, `range`, `anchor` | follow the path at a constant zoom |
| `orbit` | `to`, `yaw: [a, b]`, `pitch`, `perspective` | 2.5D: a perspective rotation of the page about the target (degrees). The confiner is off |
| `ken-burns` | `to`, `zoom: [a, b]`, `drift: [dx, dy]` | slow zoom and drift over a still (default zoom 1.1 to 1.25, `dur` 6 s) |
| `whip` | `to` or `by`, `blur` | very fast pan with a blur peak at the middle (default `dur` 0.35 s, ease `power4.inOut`) |
| `shake` | `preset`: `bump`, `recoil`, `rumble`; or `freq`, `amp`, `rot`, `octaves`, `ampMult`, `blendIn`, `blendOut`, `dur`, `dir`, `seed` | an impact on top of the camera (it may overlap a main shot). `amp` is px and `rot` degrees; presets are scaled to the stage width (tuned at 1920 px) |
| `handheld` | `freq`, `amp`, `rot`, `octaves`, `blendIn`, `blendOut`, `dur`, `seed` | gentle continuous drift. Off unless declared (or a shot with `feel: "handheld"`); `dur` defaults to the rest of the scene |
| `parallax` | `strength` (default 0.25), `at`, `dur` | layers move at different rates: an element with `data-mosio-depth="d"` (0 = on the stage, positive = farther, negative = nearer) is shifted by `d * strength` times the camera's pan, through the CSS `translate` property, so it must not be set by the scene |

**Cut and blend.** A shot that has its own start (`reveal`, `ken-burns`, `orbit`, `trace`, or any shot with `from`)
arrives from the previous view by `blend`: `cut` (default for `reveal` and `ken-burns`), `ease-in-out`, `ease-in`,
`ease-out`, `hard-in`, `hard-out`, `linear`, over `blendDur` seconds (default 0.5; `orbit` and `trace` default to an
`ease-in-out` blend). Shots that start from the previous view just move.

**Framing** (keys on a shot that has a target): `fit` is the fraction of the frame the target fills on its limiting
axis (default 0.7 for `zoom-in` and `reveal`, 0.6 for `orbit`, 0.8 otherwise), or `"cover"`; `pad` is a padding in stage px
instead; `anchor` puts the target at `center`, `left-third`, `right-third`, `top-third`, `bottom-third`, `thirds-tl`,
`thirds-tr`, `thirds-bl`, `thirds-br` or `[x, y]` fractions of the frame, and `offset: [dx, dy]` moves it by px.
`to: ["#a", "#b"]` frames the group. `maxZoom` caps the zoom (default 24). The **confiner** (`confine`, on by default,
also a shot key) clamps the view inside the stage (`stage: [w, h]` in px, default the frame size), so no empty edge shows.
`damping` (seconds, default 0) at the top level lags and settles the camera: the view is an exponential average of the
undamped view over the last 4 time constants, still a function of the frame's time only.

**Feel.** `feel` (a shot key, or the default at the top level) is `calm` (ease `sine.inOut`), `firm` (`power3.inOut`, a
small settle overshoot), `dramatic` (`expo.inOut`) or `handheld` (`sine.inOut` plus gentle noise while the shot runs).
Any of them can be overridden by `ease`, `overshoot` (the `back.out` strength, 0 for none) and `noise` (a multiplier, or
`{ amp, rot, freq, octaves }`). `ease` is `none`/`linear`, `power1` to `power4`, `sine`, `expo` or `back` with `.in`,
`.out` or `.inOut`, the blend names above, `[x1, y1, x2, y2]` (a cubic bezier), or, in a project that loads GSAP, any
other GSAP ease string. The built-in eases are our own formulas (the same curves as GSAP), so a camera never changes
with the libraries a scene loads.

**Errors.** Checked when the scene loads, before any frame: `E_CAMERA_BAD_SHOT` (invalid JSON, unknown shot, key or
value, a missing required key, a second block), `E_CAMERA_UNKNOWN_TARGET` (an id no element has; also a target with no box
when a frame is solved) and `E_CAMERA_OVERLAP`. All three fail the render with the shot index in the message.

`mosio inspect` checks readability (reading time, text cut by the frame, move speed, motion behind text, shake, empty
edges, the 9:16 safe zone) with `W_CAMERA_*` warnings; see `docs/CLI.md`, "Camera checks". Not yet: `mosio edit` camera
ops and the Studio overlay. The runtime exposes the resolved plan (`__mosio._camera.build(...).shots`: every shot with its
`at`, `dur` and, for a tour, the `hold` and `move` of each stop) and, for inspect, `__mosio._cameraPlan()` (the shots, the
holds and the overlays as data) and `__mosio._cameraSample(sec)` (the solved camera and the measured text at a frame time). Fixed HUD layers (captions that must not move) are not exempt yet: put them in
a separate scene layer or composite them in the timeline.

## Semantic IDs

Every element that holds text, is animated, or is referenced gets `data-mosio-id="<scene>/<name>"`.
Edits, inspection findings and plans refer to these IDs.

## 3D extensions (3D renderer, optional, backwards compatible)
All fields below are optional; a project without them behaves and keys exactly as before.

```jsonc
"libraries": ["three@0.187.0", "mosio-three@0.1.0"],   // Three.js + Mosio's frame-driven adapter (docs/3d/THREE-ADAPTER.md)
"renderer": { "webgl": "swiftshader", "webgpu": "off", "canary": "auto", "adapter": "auto", "raster": "auto" },  // raster: auto|gpu|cpu, who rasterises every page (auto = the GPU when this machine has one; MOSIO_RASTER overrides; docs/3d/RENDERERS.md); canary: auto|exact|tolerance (docs/REPRODUCIBILITY.md); adapter: auto|integrated|<vendor>|<index>, the GPU of a "gpu" profile (MOSIO_GPU overrides); Chromium profile; non-default profiles join the fingerprint (docs/3d/RENDERERS.md)
"requires": ["webgl2", "blender-eevee"],                  // fail with E_CAPABILITY_UNAVAILABLE instead of degrading
"renders": [ { "id": "hero", "kind": "blender", "scene": "blender/speaker.py", "frames": 90, "engine": "eevee" } ]  // docs/3d/BLENDER.md
// or a declarative scene, JSON only, no code: "scene": "blender/hero.blender.json"  // docs/3d/BLENDER-SCENES.md
```
- A scene shows a render with `<img data-mosio-render="hero">` (frame = scene-local frame + `data-mosio-render-offset`,
  clamped; `data-mosio-render-hold="hide"` hides it outside the range). Frames are served at `/_render/<id>/NNNNNN.png`;
  the scene's key contains the render's artifact key (docs/3d/RENDER-ARTIFACTS.md).
- `window.__mosio.fail(code, detail)` lets an adapter fail the current frame with a stable `E_*` code;
  `window.__mosio.seed` exposes the scene seed.
- glTF/GLB external buffers and images are scene dependencies; project `.js`/`.mjs` modules are scanned like HTML.

### Studio transform overrides (frozen with format 1)
Reviewed at the Core format freeze and kept as they are. The block lives in the scene HTML, not in `mosio.json`, and
it changes pixels, so it cannot go under `extensions` (which must never change output). As part of the scene document
it is already in the scene's cache key and in the revision tree, so it needs no format field. Each edit is recorded
in the next revision's `ops` as `{"op": "transform3d", "scene", "id", "prop", "to"}`. Works in format 0 and 1.

A mosio-three scene may contain one block that pins local transform properties of objects by semantic object id
(the ids bound with `ctx.id` / `ctx.load.gltf({ prefix })`, e.g. `speaker/grille`):

```html
<script type="application/json" data-mosio3d-overrides>{"speaker/grille":{"position":[0,0.1,-0.02],"rotation":[0,15,0]}}</script>
```
- `position` in scene units (metres), `rotation` as intrinsic XYZ Euler in degrees, `scale` as factors. Each listed
  property replaces the object's local value after the scene's `update(t, frame)` on every frame; unlisted
  properties keep animating.
- Written by `mosio edit <dir> transform3d <scene> <object-id> position|rotation|scale x,y,z` (`reset` removes the pin;
  removing the last pin removes the block). Studio's 3D inspector uses this through the SDK `edit.transform3d`.
- The block is part of the scene HTML, so it is keyed and revisioned like any other edit; a scene without it is
  byte-identical. (The mosio-three release that reads the block changed the adapter's bytes, and embedded libraries
  are part of the renderer fingerprint, so every cache key shifted once when it landed; that is expected and never
  produces a stale hit.)
- Validated by `mosio check`: `E_OVERRIDES3D_JSON` (malformed, duplicate block, unknown field, not
  `type="application/json"`), `E_OVERRIDES3D_ID` (not a semantic id), `E_OVERRIDES3D_VALUE` (non-finite, |position| > 10⁴,
  |rotation| > 3600°, |scale| outside 10⁻⁴…10⁴, more than 256 objects), `E_OVERRIDES3D_SCENE` (scene does not load
  mosio-three). Object ids are bound by scene code at run time, so an id the scene never binds fails the frame with
  `E_OVERRIDES3D_UNKNOWN_ID` instead of being ignored.
