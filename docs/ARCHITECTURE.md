# Architecture

One Rust crate, `crates/mosio`. Mosio drives pinned, unmodified Chromium over the Chrome DevTools Protocol, encodes
with FFmpeg as a separate process, and caches render results by content.

```text
mosio CLI (JSON in/out)
  ├─ project.rs   manifest (mosio.json) + static validation
  ├─ compile.rs   per-scene dependency scan, opaque detection, semantic IDs, HyperFrames import
  ├─ export.rs    planner (keys, hit/miss, reasons) → scene runs → transitions → concat + mux
  │    ├─ render.rs   ScenePage: one scene document per page, seek → barrier → capture
  │    │    ├─ cdp.rs      CDP over --remote-debugging-pipe, per-page network policy
  │    │    ├─ server.rs   127.0.0.1 asset origin (project files + pinned libraries, HTTP Range)
  │    │    └─ runtime.js  window.__mosio, injected before any scene script
  │    ├─ encode.rs   FFmpeg: closed-GOP segments, audio mix, concat/mux
  │    └─ cache.rs    action cache + content-addressed store (BLAKE3), key schema mosio-key/1
  ├─ revision.rs  revisions, rollback, semantic diff, structured edits
  ├─ inspect.rs   inspection + preview
  ├─ oracle.rs    frame/PCM hashing, comparison, container timing
  ├─ doctor.rs    toolchain verification
  └─ media.rs, audio.rs, composite.rs, captions.rs, media_edit.rs, hybrid.rs, artifact.rs, media_cli.rs
                  native media: decoded footage, audio mix, CPU compositing, captions, clip edits, hybrid
                  windows with stream copy, external-renderer artifacts (docs/media/NATIVE-MEDIA-ARCHITECTURE.md);
                  projects with tracks/captions take this path, all others are unchanged
```

There is one rendering backend, so there is no backend trait. The seam is `ScenePage::frame(f) -> Frame { rgba, png }`.

## Page runtime (`runtime.js`)
- Time is `frame / fps` only. `performance.now`, `performance.timeOrigin`, `Date`, `requestAnimationFrame` and
  timers are virtual, and `Math.random`, `crypto.getRandomValues` and `crypto.randomUUID` are seeded per scene. Live
  preview injects the same runtime with the same scene seed (`packages/runtime/src/scene-seed.ts` mirrors
  `render::scene_seed`). `__mosio.spring` is a closed-form spring, a pure function of time.
- Adapters: paused GSAP timelines (`__mosio.timeline`), CSS/WAAPI animations via `document.getAnimations()`,
  frame-exact `<video>` seeks, explicit `__mosio.onSeek`, HyperFrames `window.__timelines` and clip visibility.
- Camera: a scene's `<script type="application/mosio-camera">` block is solved in the runtime (`__mosio._camera`) and
  written to `<body>` as one CSS transform after every seek, from the frame's time and the measured target boxes only.
  See [PROJECT-FORMAT.md](PROJECT-FORMAT.md#camera).
- Frame-ready barrier: `delayFrame` handles, declared fonts, full decode of every image (`<img>`, CSS backgrounds and
  masks), and videos presented. A timeout is a typed error (`E_BARRIER_TIMEOUT` with the pending items) and never
  produces a frame.

## Units, keys and the timeline
- A **scene run** renders a whole scene sequentially from frame 0 on a fresh page. Body frames stream into a
  closed-GOP segment, and the frames under neighbouring transitions are stored as image blobs (edges).
  The key covers: the renderer fingerprint, the scene document and every file it reads (all project inputs if the
  scene is opaque), libraries, per-scene seed, fps, size, scale, background, capture mode, scene length, body range,
  encoder config and FFmpeg build ID.
- A **transition** is a pure function of the stored tail of scene A and head of scene B (integer blend), keyed on both
  scene-run keys. It never needs a browser.
- Time is scene-local, so changing an earlier scene's length or reordering scenes reuses later scenes.
- Audio is mixed every time (cheap, sample-exact). Its PCM hash is part of the oracle.
- Cache entries are verified on every read. A corrupt blob is a miss, and storing the same content again repairs it.

## Determinism
Bit-identical output is what makes the cache safe. Chromium does not provide it by default. These measures are
required and are part of the renderer fingerprint:

1. **Canonical history.** Compositor output depends on which frames a page rendered before (raster-scale
   heuristics), so a frame is defined as "frame *f* of a sequential run from frame 0 on a fresh page".
   Out-of-order requests reload and replay. Replay reproduces sequential output bit for bit.
   A scene run longer than one GOP is split into slices of one GOP (`export::slice_frames`), so several pages can
   render one scene at once: a page that starts a slice past frame 0 replays the frames before it without
   screenshots, then renders the slice; each slice is a closed-GOP piece and the pieces are joined by stream copy. The
   slice length depends only on the encoder preset, so the bytes do not depend on `--workers`. A page continues into
   the next slice of its run when nobody has taken it (no replay); a free page takes the middle of the longest
   stretch nobody has taken, at most `cpus / 2` pages per run (`export::pages_per_run`).
2. **BeginFrame control.** Frames are produced only by `HeadlessExperimental.beginFrame` with a synthetic frame
   clock. Capture and replay both go through it, and every BeginFrame requests a screenshot (replayed frames before
   a slice composite and present the same way but skip the read-back).
3. **Deterministic compositor configuration** (flags in `cdp.rs`, each with its reason):
   - all stages finished before draw;
   - no low-res tiles;
   - no partial raster;
   - one raster thread;
   - one 4096×4096 tile per layer (this removes seam differences under CPU load);
   - synchronous image decode;
   - no threaded animation.
4. **Readiness before capture.** Every declared font face loads before frame 0, and pending `delayFrame` handles are
   awaited before time is applied to a frame. Images are fully decoded from their bytes (a truncated PNG renders
   partially and still reports `complete`).
5. **Determinism canary.** Each scene run re-renders one frame on a fresh page; a sliced run instead compares the
   first frame of every slice that started on a replayed page with the same frame rendered sequentially by the page
   of the slice before it. A mismatch is
   `E_NONDETERMINISTIC` (with the measured numbers and the frames, a diff image and hashes written next to the output),
   and the scene is not cached. The comparison is exact unless a GPU project opts into a tolerance
   (`docs/REPRODUCIBILITY.md`).

`scripts/stress-frames.sh` renders the same frames in several parallel sequential runs and lists any frame that differs.

## Capture modes
- `png` (default): lossless, the reference.
- `jpeg:Q`: explicitly lossy and labelled as such in the execution report. Much faster for raster-heavy frames
  (large blurs), where PNG encoding dominates.

The capture mode is part of every key, so modes never mix in the cache.

## Process lifecycle and failure handling
The Core is synchronous (std threads, blocking pipes); ADR 0001 records why and where Tokio is used instead.
- **Cancellation.** A tree of tokens (`lifecycle::CancelToken`): SIGINT/SIGTERM cancel the process root; a
  service would add session and job tokens below it. Exports take their token in `Opts::cancel` and check it at every
  frame, decode, encoder write and finalization step; every CDP wait, child-process wait and encoder write observes
  it (CDP waits every 50 ms). A cancel always reports `{ok:false, code:"E_CANCELLED"}` and exit 130, even when a child
  died from the same signal first. Each export has a child token that the first failing worker cancels, so the other
  workers stop promptly. Children run in their own process group, so a terminal Ctrl-C reaches only mosio.
- **Renderer crash.** `Inspector.targetCrashed` fails every CDP call pending on that page with
  `E_RENDERER_CRASHED`, and a detached target fails with `E_TARGET_CLOSED`; later calls on that page fail at once
  with the same code. A closed browser pipe fails all calls
  with `E_BROWSER_CRASHED`. Nothing waits for a timeout. Request ids are never reused, so a late reply to a
  timed-out or failed call is dropped. Export closes the crashed browser, relaunches, and retries the unit once.
- **Child processes.** Chromium and FFmpeg start with `PR_SET_PDEATHSIG=SIGKILL`, so they die with mosio even after
  SIGKILL. A browser must stay on the thread that launched it, which is always the case here. An unfinished segment
  encoder kills FFmpeg and deletes its partial file. One-shot FFmpeg runs are cancellable.
- **Outputs.** Cache writes are temp + rename, and committed units stay valid after a cancel or crash. The frame
  manifest, trace and video are staged as hidden siblings with unique names and published (fsync + rename) only
  after the whole export succeeded, the video last. A failed or cancelled export never leaves a new partial output, and an older output is not touched.
- **Temporary files.** Work, profile and clean-cache directories are private mkdtemp directories (0700) holding an
  `flock` while in use. They are removed on every exit path; directories and staged outputs left by a killed mosio
  are swept at the next export (by lock, so a live job in another PID namespace is never touched).
- **Asset origin.** A fixed pool of 32 threads with a queue of 256 serves requests; a full queue answers 503. Only
  GET/HEAD are accepted, the request head is capped at 16 KiB and 64 headers, and reads and writes time out
  (10 s / 30 s). The persistent service replaces this server with tower-http (ADR 0002).
- **Fault injection (tests).** `MOSIO_FAULT=cancel@<stage>:<n>` raises SIGTERM at the n-th checkpoint of a stage
  (prepare, frame, decode, encode, transition, finalize). `MOSIO_FAULT=crash@frame:<n>` kills the page's renderer.
  Both are inert unless set. They are used by `scripts/acceptance/hardening.sh`.

## Revisions and concurrent writers
- **Revision records.** A revision is `mosio.revision/2`: `{id, parents, tree, tree_token, author, message, ops,
  idempotency_key, take}`. `tree` is the root `mosio.tree/1` object (one object per directory, in the same blob store as
  the files); the id is BLAKE3 of the schema, that tree and the parents, so it is content-derived and independent of
  message, author, time, prompt and model. A rollback is a new revision with the old tip as its parent, so history is a
  DAG. HEAD names a take (`ref: refs/heads/NAME`), the tip of each take is a ref file and every move of it is a line in
  its reflog (`.mosio/logs`). A store from an older format is migrated once under the lock; `.mosio/revs/id-map.json`
  keeps old ids usable.
- **Working-tree token.** The token is the tree a commit of the current tree would record (not its id, which also
  covers the parents), computed without committing. The tree is clean exactly when `tree == head_tree` (the token of the tip's files, `tree_token` in the record). `mosio status`
  (no side effects), `log`, `edit`, `commit` and `rollback` all report it.
- **Idempotency and authors.** `commit --idempotency-key K`: a retry gets the revision the first attempt made, checked
  before the base check. `--author kind:id` is recorded in the revision; `mosio edit` notes its op for the next one.
- **Project lock.** Every mutation (`edit`, `commit`, `rollback`, `ids --write`, the snapshot taken by `render`
  and `diff`) runs under an exclusive project lock (`.mosio/lock`, `flock`). The kernel releases the lock when the
  process dies. A writer waits up to 60 s, then fails with `E_PROJECT_LOCKED`.
- **Preconditions.** `--base-tree <token>` and `--base-rev <id>` are checked under that lock, so check-and-write is
  atomic across processes. A mismatch fails with `E_REVISION_CONFLICT` and `details {kind: tree|revision, base,
  current}`. An external edit (an editor, a git checkout) changes the token, so it is caught as well.
- **Atomic writes.** Scene, asset and revision files are written as temp + rename in the same directory, with the
  file's mode kept and file and directory fsynced. A process crash never leaves a truncated file, stray `.tmp*` files
  are not project files, and ones older than 10 minutes are swept.
- **Token cost.** A stat cache (`.mosio/index.json`) reuses digests of unchanged files (dev, inode, size, mtime,
  ctime; racy-clean margin 2 s), so a mutation on a project with large media costs stat calls, not re-hashing.
- **Ignored names.** At any depth: `.tmp*`, `.git`, `node_modules`, editor swap and backup files, and OS metadata. Symlinks are not tracked.
- **Lock hand-off.** A process that holds the lock can run mosio with `MOSIO_LOCK_FD=<fd>`. mosio then uses that lock
  instead of waiting for it, so "write, then commit" is one transaction for non-CLI writers.
- **Rollback.** Rolling back a dirty tree first commits it as a "pre-rollback snapshot" (reported as `snapshot`), so
  no uncommitted work is lost.
- **Render.** `render` takes its snapshot under the lock and renders the manifest *of that snapshot*, so the output
  always matches the reported revision. It does not hold the lock while rendering. If the tree
  changed during the render, the report carries `W_TREE_CHANGED_DURING_RENDER`.

## Security posture
- The Chromium sandbox is on (Mosio refuses to run as root).
- Network is denied except the asset origin, and pages see only declared files.
- FFmpeg is called with an explicit argv.
- No credentials in the renderer environment.

The determinism flags include `--enable-unsafe-swiftshader` for WebGL, which Chromium documents as acceptable for
trusted content only. Treat compositions from third parties as untrusted and run them in an isolated environment.

## Trust boundaries of a project

A project directory is untrusted input: its manifest, scenes, media, `.mosio/` state and symlinks all come from whoever made it.

- **Toolchain.** The toolchain lock (browser and FFmpeg pins, binary hashes) is never read from the project or the current
  directory. It comes from `--lock`, `MOSIO_LOCK`, the tree above the running `mosio` executable, or `MOSIO_HOME`. A binary path
  named in the lock must be relative and stay inside the toolchain home.
- **Blender scene code.** `"trust": "trusted"` in `mosio.json` is only a request. The sandbox stays on unless the operator also passes
  `--trust-blender` (or sets `MOSIO_TRUST_BLENDER=1`). Without bubblewrap the render fails with `E_BLENDER_UNTRUSTED`, which names the opt-in.
- **Files below the project.** Writes under the project and `.mosio/` (revisions, HEAD, log, cache, `last-render.json`, edits, imports,
  lock files) walk from a directory descriptor with `O_NOFOLLOW` per component, so a planted symlink is refused, not followed.
  Paths read from revision files are validated before a rollback writes anything.
- **FFmpeg.** Project audio, probed media and cached segments are opened only through the local-file protocol and a format allowlist;
  a text playlist or manifest in place of media is refused.
- **Pages.** Chromium may reach only the asset server. Per-request policy covers HTTP fetches; WebSocket and WebRTC traffic is held back by
  running the browser behind a dead proxy that only the asset server's loopback port bypasses.

## Cache keys (key schema 1)
Every cache entry is keyed by BLAKE3 over a closed list of components and carries a header `{schema: "mosio-key/1",
engine_version}`. Changing the list is a key-schema bump, which invalidates every entry by construction.
- **Scene run:** the renderer fingerprint (Chromium build, flags, renderer profile, page runtime), the scene id and
  seed, fps, size, device scale, background, capture mode, libraries, the content of every file the scene reads (all
  project inputs for an opaque scene), the params it sees (file params by content), `replay`, the colour pipeline,
  render artifacts shown, the scene length and body range, and the encoder configuration with the FFmpeg build id.
- **Transition:** the effect, its length and the two scene-run keys.
- Never in a key: revision ids, tree tokens, absolute paths, mtimes, wall-clock time, host names, `extensions`.
- `mosio cache explain P [--scene S]` prints each unit's key with the digest of every component.
