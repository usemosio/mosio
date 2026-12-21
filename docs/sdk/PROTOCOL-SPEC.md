# Mosio protocol v2

Package `@mosio/protocol` (source of truth: `packages/protocol/src/*.ts`, zod 4). Machine-readable:
`packages/protocol/schema/mosio-protocol.schema.json` (JSON Schema 2020-12, `$id …/protocol/v2.json`; regenerate with
`npm run schema`, CI checks it with `npm run schema:check`). The file is emitted in *input* mode: it describes what a
reader must ACCEPT, so every received shape is open (no `additionalProperties: false`) and only request shapes are
closed. Wire names are snake_case, matching the Core's JSON.

v2 is the first forward-compatible baseline. v1 peers are refused with
`E_PROTOCOL_VERSION`, because a v1 client validates responses strictly and would break on any additive change.

## 1. Principles
1. The Rust Core is authoritative. The protocol carries snapshots and projections; clients never become a second
   project store.
2. Time is an integer frame plus a reduced rational rate. Seconds never cross the wire as authoritative positions.
3. Every message is validated at both ends, asymmetrically (§13): what we SEND (requests) is strict, what we RECEIVE
   (responses, data, events) is tolerant at every depth.
4. Unsupported means refused (`E_UNSUPPORTED`), never a fabricated success. Capabilities are negotiated up front.
5. Mutations carry the revision the client's view was based on. Conflicts are explicit.

## 2. Why schema-first in TypeScript
- **Rust→TS generation (ts-rs, specta).** Rejected for now: the Core prints `serde_json::json!` literals, not structs
  (main.rs), so generation would need a Core rewrite this component must not do.
- **Protobuf/gRPC.** Rejected: browser/WebSocket friction, a new toolchain, and binary payloads that agents and CLIs
  can't read.
- **JSON Schema by hand.** Rejected: no TS types or validators without extra tooling.
- **zod 4 → JSON Schema (chosen).** One definition gives TS types, runtime validation at every boundary (adapter,
  server, Player payloads), and an emitted JSON Schema the Core can validate against or generate Rust types from
  (`typify`). Contract tests validate real Core output against the same schemas (`tests/sdk/local-core.test.ts`).

## 3. Time and layout (`time.ts`, `timeline.ts`)
- `Rational {num, den}`: positive safe integers, always reduced (`rational(60000, 2002) → 30000/1001`). Core v0 fps
  maps to `{num: fps, den: 1}`.
- `Frame`: a non-negative safe integer in the project rate. `FrameRange [start, end)` is half-open.
- `frameToSeconds(f, r) = f·den/num` (one division, no accumulation). `frameToMicros` uses BigInt.
- `secondsToFrame(s, r) = floor(s·num/den + 1e-7)`. The epsilon absorbs binary-float error from media clocks;
  round-trips are exact for 10 h at 30000/1001 (tested).
- `mediaSeekSeconds(f, r) = (2f+1)·den/(2·num)`: the middle of the frame interval, the same rule as `runtime.js`.
- Timecode is `HH:MM:SS:FF` non-drop with the nominal integer fps (`ceil(num/den)`). The compact form is `SS:FF`.
  Drop-frame is not supported (Core v0 has integer fps only).
- Layout mirrors `export.rs`. Scenes play in array order, and transition A→B overlaps A's last *n* frames with B's first
  *n*, so total = Σ scene frames − Σ transition frames. At transition frame *k*, A shows `A.frames − n + k` and B shows
  `k`, with progress `(k+1)/(n+1)`. `resolveFrame()` returns 1–2 layers with roles `solo|outgoing|incoming`.

## 4. Envelopes (`envelope.ts`)
```jsonc
// request
{ "v": 2, "id": "c42-1a2b", "method": "edit.style", "params": { … },
  "base_revision": "9f3c…", "base_tree": "t1:…", "idempotency_key": "idk-…", "timeout_ms": 120000 }
// response
{ "v": 2, "id": "c42-1a2b", "ok": true, "result": { …, "tree": "t1:…" } }
{ "v": 2, "id": "c42-1a2b", "ok": false, "error": { "code": "E_REVISION_CONFLICT", "message": "…", "fix": "…", "retryable": false,
  "details": { "kind": "tree", "base": "t1:…", "current": "t1:…" } } }
// cancel (fire-and-forget; the server aborts the handler's AbortSignal, the client rejects with E_CANCELLED)
{ "v": 2, "cancel": "c42-1a2b" }
// event (monotonic seq per server process)
{ "v": 2, "seq": 17, "event": { "type": "project.changed", "project_id": "…", "files": ["scenes/01-hook.html"], "revision_id": null } }
```
- **Correlation.** Client-generated `id` (`c<n>-<instance>`), unique per connection. A second request reusing an id
  that is still in flight is refused with `E_DUPLICATE_REQUEST` (the first one completes). Late responses for cancelled
  or timed-out ids are ignored.
- **Idempotency.** Mutations carry `idempotency_key` (the client generates one per logical mutation). The server keeps
  the outcome of the FIRST execution for at least 10 minutes, server-wide (it survives a new session): a retry with the
  same key returns that outcome even if the first request timed out, was cancelled or lost its connection, and the
  mutation is never applied twice. Reusing a key with different params is refused (`E_BAD_REQUEST`).
- **Unknown outcome.** A mutation that times out or loses its transport rejects with
  `{code: E_TIMEOUT|E_TRANSPORT, retryable: true, details: {outcome: "unknown", idempotency_key}}`; retry with that key.
- **Deadlines.** `timeout_ms` is enforced on both sides. The client rejects with `E_TIMEOUT` (retryable) and sends a
  cancel; the server aborts the handler. For local Core calls that kills the CLI process group.
- **Validation.** The client validates params before sending (`E_BAD_REQUEST`) and results after receiving
  (`E_BAD_RESPONSE`). The server validates params again.

## 5. Session, negotiation, reconnect
1. The first request must be `session.hello {protocol: {min, max}, client, resume?}`. Hello is the one request parsed
   tolerantly, so any version can read any version's hello and negotiate.
2. The server answers `{protocol, session_id, resumed, last_seq, capabilities}`. Version = `min(client.max,
   server.max)` if it is ≥ both mins, otherwise `E_PROTOCOL_VERSION`.
3. **Reconnect.** The client re-opens the channel and sends `resume {session_id, last_seq}`. If the server's replay
   buffer still covers `last_seq+1…`, it replays the missed events (`resumed: true`). Otherwise `resumed: false`, and
   the client emits a local `session.resynced` event so consumers **refetch snapshots** instead of trusting incremental
   state. Duplicate events (`seq ≤ last_seq`) are discarded.
4. The default buffer is 512 events per server process. Exponential backoff runs 250 ms × 2ⁿ, 6 attempts.

## 6. Capabilities
`Capabilities {protocol_version, runtime {kind: mock|local|cloud|desktop|<newer → "unknown">, name, version, core_commit},
features}`, where `features` is an OPEN record of `{supported, level?: none|limited|full, note?, provisional}`. A
feature the client does not know is ignored; a feature the server does not list is unsupported. Features: `project.snapshot`, `project.check`, `timeline.get`,
`assets.list`, `preview.live|frame|stills|media_proxy|final_export`, `inspection.run`,
`revisions.log|diff|commit|rollback|status`, `edit.text|style|asset`, `render.plan|start|cancel|progress`,
`events.project_changed|resume`, `mutations.conflict_detection`. Every method maps to a feature, and `preview.media`
maps by its `role` parameter (`featureOf()`). Clients and servers both refuse unsupported features.

## 7. Methods

| Method | Params (besides `project_id`) | Result | Mutating | Cancellable |
|---|---|---|---|---|
| `session.hello` | protocol, client, resume? | HelloResult | | |
| `capabilities.get` | — | Capabilities | | |
| `project.list` | — | `[{project_id, name}]` | | |
| `project.snapshot` | video_id? | ProjectSnapshot | | |
| `project.check` | — | `{ok, findings[]}` | | |
| `timeline.get` | video_id? | Timeline (`derived: true`) | | |
| `assets.list` | — | AssetRef[] | | |
| `preview.live` | scene_id, revision_id, video_id? | LiveDocument (URL on an isolated origin, or `srcdoc` for the mock) | | |
| `preview.frame` | scene_id, frame (scene-local), revision_id, width? | PreviewFrame (`exact`, boxes, image_url) | | ✓ |
| `preview.stills` | scene_id, frames[≤64], revision_id | `{stills[], contact_sheet_url}` | | ✓ |
| `preview.board` | shots[≤32] of `{scene_id, frames[≤8]}` (≤64 stills in all), revision_id, request_id? | `{stills[]}` (PreviewFrame each); streams `preview.still` events | | ✓ |
| `preview.media` | role (proxy, export), revision_id | MediaSource | | |
| `inspection.run` | scene_id? | InspectionReport | | ✓ |
| `revisions.log` | — | RevisionInfo[], **newest first, unique ids** | | |
| `revisions.diff` | from, to | ChangeSet (+ affected_scenes, changed_ranges, whole_project) | | |
| `revisions.commit` | message | RevisionInfo | ✓ | |
| `revisions.rollback` | revision_id | RevisionInfo | ✓ | |
| `revisions.set_status` | revision_id, status | RevisionInfo | ✓ | |
| `edit.text` | element_id, and exactly one of `text` or `runs` (string[]) | `{files, element_id, affected_scenes, tree?}` | ✓ | an element with inline children keeps them: `runs` is one string per run (direct text nodes and inline children's text, in order); a plain `text` is accepted when each child's unchanged text occurs once, in order. `E_EDIT_TEXT` (cannot map: the message lists the runs), `E_EDIT_TEXT_STRUCTURE` (wrong run count, or block, nested, void or commented content) |
| `edit.text_runs` | element_id | `{element_id, has_children, editable, runs[{kind: text\|child, text, tag?, id?, class?}], text, reason?}` | | read-only preflight for `edit.text`; `editable: false` with a `reason` when the children cannot be edited in place |
| `edit.style` | element_id, prop, value | same | ✓ | |
| `edit.transform3d` | scene_id, object_id, prop (position/rotation/scale), value (x,y,z or null) | same | ✓ | pins a mosio-three object's local transform (PROJECT-FORMAT.md, "Studio transform overrides") |
| `times.list` | scene_id? | `{scenes[{scene, frames, duration_s, points[{label, default, value, overridden}], unknown[], warnings[]}], tree}`: the named time points each scene's runtime declared at frame 0 | | ✓ |
| `times.set` | scene_id, label, seconds (number, or null to clear) | `{edited{op, scene, label, from, to, changed}, revision{id, created} \| null, tree}`: stores the override in `timing.json` and records a revision; base required (`E_BAD_REQUEST` without one), `E_TIME_RANGE` outside the scene | ✓ | named time points: [PROJECT-FORMAT.md](../PROJECT-FORMAT.md) |
| `files.list` | — | `{files[{path,size,role}], tree}`: editable scene HTML, shared CSS/JS and the recipe params file | | |
| `files.read` | path | `{path, content, size, tree}` (UTF-8, at most 1 MiB) | | |
| `files.write` | path, content, message? | `{path, changed, revision, tree}`: writes the file and records a revision in one transaction under the write lock (base revision and tree checked first; a failed commit restores the file) | ✓ | paths are confined, see below |
| `render.plan` | preset | RenderPlan | | ✓ |
| `render.start` | preset, message | RenderJob (`progress: null` when unobservable) | ✓ (commits first) | |
| `render.get` / `render.cancel` | job_id | RenderJob | | |

### File access (`files.*`)
Only `.html .css .js .mjs` files below `scenes/`, `shared/` or `assets/`, and an existing `recipe.lock.json`, can be read or
written. A path is relative with normal components: no `..`, no absolute path, no hidden file or directory, and no name the
Core's revision store ignores (`node_modules` at any depth, swap files), since a change there would not be recorded. The client
and the runtime check it lexically (`pathProblem`, the same rules as the Core's `write-file`); reads then walk every component
with `lstat` and `O_NOFOLLOW` and refuse a symlink, a hard-linked file, a non-regular file or an oversize file.
`files.write` **requires `base_tree`** (`E_BAD_REQUEST` without one). The bridge verifies it, then runs
`mosio edit P write-file` (lock, verify the Core's own base, atomic write, commit, release): the write is done by the Core
under its project lock. Errors carry the project-relative path and a code only.

### Media and scene program (`media.*`)
`media.cutout {path, as?, model?, feather?, erode?, clamp?, smooth?, keep?, drop?, keep_all?, decontaminate?, skip_empty?}` (feature `media.cutout`) starts a person cutout of a declared video as a **job** (the same shape as `render.start`): it returns a job document immediately (`job_id`, `kind`, `state` `queued|running|succeeded|failed|cancelled`, `progress` `{frames_done, frames_total}`, `output`, `revision_id`, `error`, `report`), holds the project write lock for its whole run, and emits `media.job` events (at most 10 per second). On success the WebM with alpha is a declared project asset at `output` (default `assets/cutouts/<name>-cutout.webm`) and `report` is the Core's `mosio.cutout/1` document. `media.cutout_get {job_id}` reads a job, `media.cutout_cancel {job_id}` aborts it (the Core child gets SIGTERM, no partial output is left; the state becomes `cancelled`). SDK: `project.media.cutout(path, opts)`, `cutoutWait(job_id, {onProgress})`, `cutoutGet`, `cutoutCancel`. The Core's `E_CUTOUT_*` codes (`PARAM`, `MODEL_MISSING`, `MODEL_HASH`, `RUNTIME`, `OFFLINE`, `INFER`, `MEMORY`, `FORMAT`) pass through unchanged in `error.code`. See [../media/CUTOUT.md](../media/CUTOUT.md).

`media.edit {edit}` carries one Core media op (scene ops **require** `base_tree` or `base_revision`, `E_BAD_REQUEST` without one; the bridge reads the Core's token before checking the client's base and hands it to the Core, so a write by another process in between is a conflict) and returns `{revision, tree, …}` (a mutation: base revision and tree are
checked under the runtime's write lock, and the tree after the write is the client's next base). Two ops edit the HTML
scene program, so a timeline can let scene blocks be dragged (feature `media.scene_edit`):

| `edit` | Meaning |
|---|---|
| `{op: "scene-move", scene, index}` | scene goes to zero-based position `index`; its entry transition travels with it; later scenes ripple |
| `{op: "scene-retime", scene, duration}` | `duration` is frames (`90`, `"90f"`) or seconds (`"3s"`, `"1.5s"`, `"3/2s"`), rounded to whole frames; later scenes ripple |

The local runtime runs `mosio edit P scene-move|scene-retime` (lock, Core-side base check, `mosio.json` rewrite, one
revision), the mock runtime applies the same rules in memory (`sceneBlocks`, `moveScene`, `retimeScene` in
`@mosio/protocol`). The result adds `scenes[]` (the program after the edit) and `edited` (`index: [from, to]` or
`frames: [old, new]`, `retargeted_transitions: [{from: [old, new], to, kind, frames}]`, `dropped_transitions: [{from, to, kind, frames}]`, `moved_clips: [{id, track, scene, from, to}]` and `unmoved_clips: [{id, track, start, scene, reason}]` for audio clips that ripple with their scene (Core only), `moved_notes: [{id, scene, from, to}]` and `orphaned_notes: [{id, scene}]` for notes anchored to a scene (Core only), the same in the mocks); a no-op has `revision: null`. Errors: `E_UNKNOWN_SCENE`,
`E_SCENE_INDEX`, `E_DURATION`, `E_TRANSITION_FRAMES`, `E_SCENE_FRAMES` (the format refuses the result; nothing written),
`E_REVISION_CONFLICT` (stale base). The model is in PROJECT-FORMAT.md, "Scene order and duration".

**Scene title and role** (feature `scene.meta`). `{op: "scene-meta", scene, title?, role?}`: `title` is free text of 1 to 80
characters, `role` a lowercase token of at most 32 characters (suggested: `intro`, `question`, `explain`, `example`, `step`,
`compare`, `recap`, `answer`, `hook`, `problem`, `product`, `proof`, `price`, `cta`, `other`; `SUGGESTED_SCENE_ROLES`); `null` clears a field,
an absent field is kept, at least one is required. Same base rules and one revision like the other scene ops; the labels never change a
render or a cache key. `project.snapshot` `scenes[]` and `media.clips` `scenes[]` carry `title` and `role` when set. The SDK has
`media.setSceneMeta(scene, {title, role})`. Errors: `E_SCENE_TITLE`, `E_SCENE_ROLE`, `E_UNKNOWN_SCENE`.

**Reading an older revision** (feature `project.snapshot_at`). `project.snapshot {revision_id}` returns a read-only snapshot of
that revision: its `revision_id` is the one asked for, `dirty` is `null` and there is no `tree` (use a snapshot of the working
tree as the base for a mutation); `video_id` is not accepted with it. A project with a `videos` block is refused with `E_VIDEO_UNSUPPORTED` (the Core refuses it the same way for `mosio show` and `mosio preview|stills --revision`). `preview.frame` and `preview.stills` already take
`revision_id` and render from a copy of the revision (an LRU of recent copies bounds the disk use; previews share the one-per-project
Chromium lock). None of these touches the working tree or HEAD. SDK: `snapshotAt(revisionId)` (does not replace the client's cached base).
Client calls for a compare view: `project.snapshot {}` and `project.snapshot {revision_id: R}`, then `preview.frame {scene_id, frame}` and
`preview.frame {revision_id: R, scene_id, frame}`.

`media.clips` returns the Core's resolved layout plus `scenes[]`, one block per HTML scene: `id`, `src`, `index`, `start`
(derived), `frames`, `end`, `transition_in`, `transition_out`, `min_frames` (the shortest it can be retimed to), `movable`,
`retimable`. `sceneDropIndex(blocks, id, centreFrame)` turns a drop position into the `index` to send.

```ts
await mosio.project(id).media.moveScene("demo", 0);       // → media.edit {edit: {op: "scene-move", scene: "demo", index: 0}}
await mosio.project(id).media.retimeScene("hook", "2.5s"); // → media.edit {edit: {op: "scene-retime", scene: "hook", duration: "2.5s"}}
```

## 8. Events
`project.changed {files, revision_id, tree?}`, `revision.created {revision}`, `revision.head_moved {revision_id}`, `notes.capture {note_id, capture, note}`,
`render.progress {job}`, `preview.still {request_id, still, done, total}`, `diagnostics {findings}`, `agent.activity {state, agent, files?, element?, summary?, revision_id?, error?, job_id?}` (an agent's MCP calls on the project, from a host that sees them), and `session.resynced {reason}` (client-local).
- Events of an unknown type are skipped (the sequence still advances; `unknownEvents` counts them).
- Known events with added fields are delivered (fields stripped).
- A known event whose payload cannot be read raises `session.resynced`, so consumers refetch; it is never dropped
  silently.
- A sequence gap also raises `session.resynced`.

## 9. Revision-aware mutations
- A mutating request carries `base_revision` (the HEAD the client last saw) and `base_tree` (the working-tree token
  from its snapshot, `ProjectSnapshot.tree`). Either differing gives
  `E_REVISION_CONFLICT {details: {kind: "revision"|"tree", base, current}}`.
- Mutations that complete a write return `tree`, the token right after the write, taken under the runtime's write
  lock. The SDK advances its base to it, plus the returned revision for commit and rollback, and never re-snapshots to
  find its next base, which could silently absorb a concurrent write. `ProjectHandle.stale` says a content refresh is
  advisable.
- **Strength is reported, not assumed:** `features["mutations.conflict_detection"]`.
  - The local CLI bridge checks and writes under one in-process lock: `{supported: false, level: "limited",
    provisional: true}`. It is correct between clients of one bridge, but another process (a direct `mosio` CLI call,
    a second bridge) can write between the check and the write.
  - It becomes `full` when the Core checks and writes atomically.
  - The mock reports `full`.
- Revision status (`working|proposed|approved|historical`) carries `status_source` (`core|runtime|client`). Core v0
  has no review state, so the local runtime reports HEAD as `working` and the rest as `historical`.

## 10. Agent context selection (`mosio.selection/1`)
```jsonc
{
  "schema": "mosio.selection/1",
  "project_id": "/abs/project/dir",          // local: project directory; mock: "mock:<name>"
  "revision_id": "v13",                      // null = working tree
  "composition_id": "kompresor",             // scene id, or "timeline"
  "element_id": "kompresor/caption-02",      // null unless mapping is "element"
  "frame": 282, "scene_frame": 162,          // global / scene-local
  "time_range": { "start": 237, "end": 327 },// [start, end) or null
  "bounding_box": { "x": 96, "y": 1480, "width": 720, "height": 160 }, // composition px
  "viewport_transform": { "scale": 0.29, "offset_x": 470, "offset_y": 24, "device_pixel_ratio": 2, "fit": "fit", … },
  "source_reference": { "file": "scenes/kompresor.html", "element_id": "…", "selector": "…", "confidence": "attribute" },
  "annotation": { "id": "…", "shape": { "kind": "rect", "rect": { … } }, "frame": 282, "note": "…", "author": { "kind": "user" }, … },
  "user_instruction": "Naikkan caption ke dalam safe zone",
  "preview": { "provider": "live-html", "exact": false },
  "mapping": "element"                       // or "coordinates" (canvas/WebGL/video/opaque)
}
```
- All geometry is in **composition pixels** with the origin at the composition's top-left, independent of zoom, pan,
  DPR and container size. `viewport_transform` only records how the user saw it.
- `mapping: "element"` requires a non-null `element_id` (schema refinement). Opaque media and unmapped points must use
  `"coordinates"`.
- `preview.exact` is true only when the pixels came from the Core renderer.

## 11. Error codes
Protocol: `E_PROTOCOL_VERSION`, `E_BAD_REQUEST`, `E_BAD_RESPONSE`, `E_UNKNOWN_METHOD`, `E_UNSUPPORTED`, `E_CANCELLED`,
`E_TIMEOUT`, `E_REVISION_CONFLICT`, `E_RESYNC_REQUIRED`, `E_TRANSPORT`, `E_UNAUTHORIZED`, `E_NOT_FOUND`,
`E_PREVIEW_UNAVAILABLE`, `E_INTERNAL`, `E_DUPLICATE_REQUEST`.

Retryable (`RETRYABLE_CODES`): `E_TIMEOUT`, `E_TRANSPORT`, `E_RENDERER_CRASHED`, `E_TARGET_CLOSED`,
`E_BROWSER_CRASHED`, `E_BUSY {queue, limit}`. For mutations, retry only with the same `idempotency_key`.

Bridge: `E_CORE`, `E_CORE_SPAWN`, `E_CORE_OUTPUT_TOO_LARGE`, `E_BRIDGE` (the media bridge could not run or parse a Core command), `E_METHOD`, `E_HOST`, `E_ORIGIN`, `E_CONTENT_TYPE` (the media bridge refused the HTTP request); warnings `W_WATCH_*`.

Player/preview:
- `E_PREVIEW_ISOLATION`, `E_PREVIEW_TIMEOUT`, `E_PREVIEW_AGENT`;
- `E_PREVIEW_HUNG` (the watchdog: a ping outstanding > 4 s while the host is healthy);
- `E_PREVIEW_RELOADED` (the document was moved in the DOM; retried once);
- `E_PREVIEW_LIMIT` (a preview reply, e.g. `inspect3d`, exceeds its size budget: refused before it is posted or rebuilt);
- `E_SCENE_SCRIPT_ERROR`, `E_SEEK`, `E_MEDIA_SEEK_TIMEOUT`, `E_NOT_LOADED`, `E_ASSET_DECODE`;
- `E_CANCELLED {details.reason: "superseded"}` (a newer request replaced this one: not an error);
- `W_AUDIO_BLOCKED` (the autoplay policy holds the sound; the picture plays).
- `W_MEDIA_PROXY` (live preview: no proxy for a footage asset, the declared original plays instead), `W_MEDIA_LAYER` (live preview: a footage layer cannot be loaded or the media manifest cannot be read; the HTML layers still show). `W_WEBGL_UNAVAILABLE` (live preview: the browser cannot create a WebGL context, its GPU off or blocklisted; a scene's WebGL request gets a context that draws nothing, so the rest of the scene runs, and its canvas says the 3D is not shown; renders are unaffected).

Core codes pass through unchanged (`E_BARRIER_TIMEOUT`, `E_UNKNOWN_ID`, `E_EDIT_TEXT`, `E_EDIT_TEXT_STRUCTURE`, `E_FRAME_RANGE`,
`E_UNDECLARED_READ`, `E_UNKNOWN_SCENE`, `E_SCENE_INDEX`, `E_DURATION`, `E_BASE_REQUIRED`, …). All errors carry `{code, message, fix?, retryable, details?}`.

## 12. Live-preview agent protocol (iframe ↔ Player)
1. The agent posts `{mosio:"preview-hello", v:1, nonce}` to its parent.
2. The host checks `event.source === iframe.contentWindow`, `event.origin`, and the nonce, then transfers `port2` of
   a new `MessageChannel` with `{mosio:"preview-port", nonce}`.
3. Over the port, requests are `{id, op: ready|seek|pick|boxes|pick3d|inspect3d|ping, …}` and replies are `{id, ok, result|error}`.
   Unsolicited messages are `{event:"error", message, source?, line?}` and `{event:"attached"}`.
4. `seek` maps to `__mosio._seek(frame)` and returns the Core runtime's result (`ok`, `code`, `pending`, `errors`,
   `stateful`). `pick(x, y)` takes composition pixels. Results are clamped and type-checked by the host.
   `pick3d(x, y)` and `inspect3d` read mosio-three's `window.__mosio3d` (null / `[]` without a 3D stage); the host
   rebuilds the replies with bounded sizes, finite numbers and validated object ids (`@mosio/player` three-d.ts).
5. **Live video seek** (feature `preview.live_video_seek`). `seek` accepts `live: true` (strictly a boolean), which maps
   to `__mosio._seek(frame, { live: true })`. The Core runtime then does not wait for `seeked` on inline `<video>`:
   it sets `currentTime` only if the element drifted and no seek on it is in flight (and plays it natively while
   frames are consecutive, see below), so a 1080p VP9 scene no longer costs a full decode per played frame. The video shows the latest decoded frame, not the
   exact one. Use it for interactive playback only; scrubbing a paused frame, stills, `preview.frame`/`board` and
   render keep the exact awaited seek. `__mosio._seek(frame, replay)` with a boolean stays valid; `_seek(frame, {replay?, live?})`
   is the options form (`replay` wins over `live`). Hosts check `capabilities.features["preview.live_video_seek"].supported`
   first (the mock runtime reports it unsupported).
   Playback detail: on consecutive live frames (f = last+1 or last+2) a video is seeked once, then plays natively
   (muted, rate 1) and is hard-seeked again only when it drifts more than 0.25 s from the virtual clock, on a jump, or
   after it ended. Any non-live `_seek` pauses videos first. A video shorter than the scene stays on its last frame.
6. **Inline media proxy** (feature `preview.inline_media_proxy`). The preview origin serves a lighter proxy of a declared
   video or audio file at the SAME URL as the original, once the proxy exists (until then the original, never waited
   for; the next load gets the proxy). Video: H.264 yuv420p +faststart, at most 720p, the original frame rate and frame
   timestamps; with alpha, VP9 WebM with alpha. Audio: AAC 128 kbps. A small h264/vp9 file at 720p or less is served
   as it is. Proxies are content-keyed under `.mosio/cache/preview-proxy/` (size-capped, LRU, two ffmpeg jobs at a time).
   Proxy responses carry `X-Mosio-Preview-Proxy: 1`, a validator of their own, and the same no-cache/ETag/304/Range
   behaviour as other files; an open-ended `Range: bytes=N-` is answered with at most 4 MiB (proxies and originals).
   Renders, exports, stills and the board never go through the preview origin and keep the original bytes.

### Videos (`videos.*`)
Feature `videos`. A project without a `videos` block has one video, `main`; the Core owns the manifest layout and clients
pass `video_id`. `videos.list` returns `{videos[], active, default, selected, tree}`. `videos.duplicate {video_id, new_id,
name?, ratio?, size?}` is a mutation that **requires** `base_tree` or `base_revision` (`E_BASE_REQUIRED`; the bridge reads
the Core's token before checking the client's base, as for scene ops) and returns `{video, files, revision, tree}` (`revision` is the id of the one
revision it records); `ratio` (`"9:16"`, keeps the source's pixel count) and `size` are exclusive. `videos.set_active
{video_id, expect?}` records the active video (not content: no revision, no base) and returns `{active, previous}`;
`expect` is a compare-and-set (`E_REVISION_CONFLICT`). `render.plan` and `render.start` take an optional `video_id`, and
`project.snapshot`, `timeline.get` and `preview.live` take an optional `video_id` (default: the active video, else `videos.default`,
else the primary). With a `videos` block the snapshot adds `videos[]`, `active_video` and `video_id` (the video it
describes); its `scenes`, `transitions`, `audio` and `composition` (size, rate, length) are that video's, and `timeline.get` and
`preview.live` serve the same video (the live URL carries `mosio_video` so the page gets that video's size and rate). A project
without a block is unchanged (no `video_id` in the snapshot). Other methods that read one video's program (`preview.frame|stills`, `inspection.run`, `revisions.diff`, `media.*`) fail with `E_VIDEO_UNSUPPORTED` on a
project with more than one video until they take a `video_id`. `assets.list` and `files.*` are project-wide and video-independent and keep working. Errors: `E_VIDEO_UNKNOWN`, `E_VIDEO_EXISTS`,
`E_VIDEO_ID`, `E_VIDEO_UNSUPPORTED`, `E_BASE_REQUIRED`, `E_REVISION_CONFLICT`. The mock runtime does not implement the feature.

## 13. Versioning and additive-change rules
- **Received shapes are tolerant at every depth.** This covers responses, results, nested objects (ranges, boxes,
  progress, list items), errors, envelopes and known event payloads.
  - Unknown fields are stripped.
  - Unknown values of result enums (runtime kind, track kind, asset kind, job state, revision status, severity,
    feature level, …) read as `"unknown"`.
  - Unknown tagged-union variants (clip sources) read as `{kind: "unknown", raw_kind}`.
  - Compat fixtures in `tests/sdk/compat.test.ts` add a field or value at each depth.
- **Requests are strict.** Unknown params are `E_BAD_REQUEST` and unknown methods `E_UNKNOWN_METHOD`; hello is the
  exception (§5).
- **What a minor change may do:** add optional fields, add enum values (old clients see `"unknown"`), add methods (gate
  them behind a feature) and add event types. These keep v2.
- **What needs a new major:** new required request fields, semantic changes or removals. Negotiate it with
  `min`/`max`, so a v3 server can keep a v2 reader for a release.
- `schema` strings inside payloads (e.g. `mosio.selection/1`) version independently.
