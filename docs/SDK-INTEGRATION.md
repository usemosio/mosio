# SDK integration requirements (Core and SDK/Player)

These are the shared interface changes between the Core (ADR 0002) and the SDK/Player (protocol v1).

## What the Core now guarantees (Phase 0, available to the local bridge today)

| Behaviour | Contract |
|---|---|
| Cancellation (part) | SIGTERM or SIGINT to a `mosio` process cancels cleanly. It exits **130** with `{ok:false, code:"E_CANCELLED"}`, Chromium and FFmpeg are gone, temp dirs are removed, there is no partial output, an older output stays untouched, and committed cache units stay valid. A second signal exits at once. A signal to the whole process group (Ctrl-C, cgroup kill) also yields `E_CANCELLED`, never a crash code (children run in their own process group). Scope: `render` and `frames`; `preview`, `inspect` and `oracle` write their outputs in place. The bridge should send SIGTERM to the pid (not SIGKILL to the group), wait up to 5 s, then SIGKILL. Never auto-retry a crash code after you cancelled. |
| Hard kill | SIGKILL of `mosio` takes Chromium and FFmpeg down with it (PDEATHSIG). The next export removes stale temp dirs. |
| Renderer crash | Fails fast with `E_RENDERER_CRASHED`, `E_TARGET_CLOSED` or `E_BROWSER_CRASHED` (no 25 s wait). `render` retries a crashed unit once and the output equals a clean render. Map these to `retryable: true`. |
| Asset origin overload | 503 instead of unbounded threads. Not visible to SDK clients. |

## Changes the SDK should plan for (with ADR 0002)

1. **Runtime `local` over `mosio serve --stdio`.** The Node bridge becomes a framing proxy: protocol v1 envelopes,
   one per line. `capabilities.runtime.core_commit` is the Core commit. Features turn on as the service lands:
   `preview.frame/stills` (warm), `render.progress`, `render.cancel`, `mutations.conflict_detection`, then
   `events.resume`.
2. **Additive protocol evolution (P0) is a prerequisite.** The Rust server will add fields
   (`details.reason`, progress fields, new error codes). Results must tolerate unknown fields, the feature record
   must allow unknown keys, and unknown events must be ignored.
3. **Working-tree token. Implemented in the CLI.**
   - `mosio status P` → `{head, tree, dirty, changed[]}`. `log` also returns `tree`, and `edit`, `commit` and
     `rollback` return the new `tree`.
   - Flags `--base-tree T` / `--base-rev R` on `edit`, `commit`, `rollback` and `render`.
   - Conflict: exit 2 + `{code: "E_REVISION_CONFLICT", details: {kind, base, current}, fix}`.
   - The bridge passes the client's last-seen `tree` as `--base-tree` and drops its own HEAD pre-check.
 Reads return `tree` (a content hash of tracked
   files). Mutations send `base_tree` (and optionally `base_revision`), and a conflict is
   `E_REVISION_CONFLICT {base, current}`. The Core checks and writes under one lock, so the bridge's HEAD pre-check
   can be dropped.
4. **Supersession.** `preview.frame` gets an optional `supersede: true` (default true for scrubbing). A newer
   request for the same `(session, scene)` cancels older in-flight ones, which reject with
   `E_CANCELLED {details: {reason: "superseded"}}`. The Player should treat that as "replaced", not as an error.
5. **Render progress events.** *CLI implemented (`mosio render P --progress jsonl`, JSON lines on stderr; stdout
   still carries the final report). Every event has `t_ms`. The sequence is:*
   - `{event:"revision", revision, tree}` first, before anything renders (`null` with `--no-cache`);
   - `{event:"plan", frames_total, frames_to_render, segments_total, segments_to_render, workers}`;
   - `{event:"segment", state:"start"|"done", segment, worker}`;
   - `{event:"progress", frames_done, frames_to_render}`: at most 10/s, monotonic, last one equals
     `frames_to_render`;
   - `{event:"finalize", stage:"audio"|"mux"|"publish"}`;
   - then exactly one of `{event:"done", output, frames_rendered}`, `{event:"failed", code}` or
     `{event:"cancelled", code:"E_CANCELLED"}`.

   The service maps these to protocol events. `render.progress {job_id, stage, frames_done, frames_total, segment}` is lossy
   (latest wins, ≤ 10/s). `render.completed | render.failed | render.cancelled` are lossless and carry the final
   report. `render.start` returns the revision it committed **before** rendering.
6. **Back-pressure.** New retryable error `E_BUSY {queue, limit}` when admission is full. A slow event subscriber
   gets `E_RESYNC_REQUIRED` and must refetch snapshots (already in the protocol).
7. **Typed outputs.** *Boxes are done:* `preview`/`inspect` boxes are serde-typed
   `{id, rect:{x, y, width, height}, visible, text?, text_overflow?}`. The rest of the outputs follow
   with the typed error work. The Core will emit serde-typed JSON checked against
   `mosio-protocol.schema.json` in CI. Box `rect` becomes the documented object shape `{x, y, width, height}`.
8. **Auth for the HTTP transport.** A bearer token from the `serve` handshake, and an Origin allow-list. Live
   preview iframes keep their separate asset origin and never receive the token.
9. **User values:** done. Text, style values and messages may start with `-` (`edit … style top
   -10px`, `text "-20% today"`), and `--` ends option parsing. The bridge should still pass user values after `--`.
10. **Log lineage:** done. Log lines carry `event: commit|revisit|rollback` and `head_before`, and `parent` is
    always the revision's identity parent, so the log-derived graph is acyclic. Revisions are immutable.
11. **Error codes to add to `errors.ts`:** `E_RENDERER_CRASHED`, `E_TARGET_CLOSED`, `E_BROWSER_CRASHED`, `E_BUSY`.
   `E_CANCELLED`, `E_TIMEOUT` and `E_RESYNC_REQUIRED` exist already.

## Coordination with the other components
- **Native Media:** implements core job interfaces on dedicated threads with the core `CancelToken`, bounded
  queues and PDEATHSIG-hardened children. It does not call into Tokio.
- **3D renderer:** owns its GPU device on its own thread, takes the same cancel token between frames, and
  produces frames through a bounded channel. GPU raster gets its own renderer fingerprint (REPRODUCIBILITY.md).
- **Agent Runtime:** the primary consumer of `mosio-service`. It uses one `CancellationToken` per agent session,
  as the parent of its render and preview jobs.
