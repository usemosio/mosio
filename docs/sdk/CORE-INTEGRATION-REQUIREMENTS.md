# Core integration requirements

The SDK/Player did **not** modify the Rust Core. Everything below is a request, with the bridge workaround
used today. Priorities: **P0** blocks a good Studio
experience; **P1** removes a workaround; **P2** nice to have.

## Verified interfaces (used as-is, contract-tested)

| CLI | Used for | Notes |
|---|---|---|
| `mosio check P` | `project.check`, per-scene `deps.reads` for changed ranges | JSON `{ok, reports[{errors[], warnings[], deps[]}]}` |
| `mosio log P` | `revisions.log`, HEAD | append-only, **oldest first**, rollback re-appends an id; normalised to newest-first unique |
| `mosio diff P a b` | `revisions.diff` | `{from,to,changes[{file,kind,id?,pointer?,before?,after?}]}` |
| `mosio commit P -m` / `rollback P rev` | mutations | `{revision, created}` / `{restored, head}` |
| `mosio edit P text|style …` | `edit.text`, `edit.style` | `edited {file, ids, scenes}` |
| `mosio preview P --scene s --frames … -o dir` | exact frames, stills, boxes | one Chromium launch per call |
| `mosio inspect P [--scene] -o dir` | `inspection.run` | findings + stills + contact sheet |
| `mosio plan P` / `render P` | render plan / job | render prints one JSON document at exit |
| `crates/mosio/src/runtime.js` | injected verbatim into live previews | same seek semantics as the renderer |
| exit codes 0/1/2 + `{ok:false, code, error}` | structured errors | codes passed through unchanged |

## Requests

### Long-lived preview service: `mosio serve` (stdio JSON-RPC speaking this protocol)
- **Today.** Each exact frame is a CLI process: Chromium launch, asset server, and a replay from frame 0 (canonical
  history, ARCHITECTURE.md §Determinism 1).
- **Need.** A persistent process with a warm browser/page pool per scene, sequential-run caching (keep the page at the
  last replayed frame so f+1 costs one frame), and streaming `preview.frame`/`stills` responses with cancellation. With
  stdio framing the Node bridge becomes a thin proxy (or disappears for desktop).
- **Why.** Exact mode and contact sheets are the Studio's verification path. Live HTML covers interactivity but is not
  Core pixels.

### Atomic optimistic concurrency: `--base-rev <id>` on `edit`, `commit`, `rollback`
- **Today.** The bridge compares `base_revision` with `mosio log` HEAD and then runs the mutation. There is a race
  window, and the feature is flagged `provisional`.
- **Need.** The Core checks HEAD under its own lock and exits with `E_REVISION_CONFLICT {base, head}`.

### Render progress and cancellation contract
- **Today.** `mosio render` prints one JSON document at the end. `RenderJob.progress` is `null` and the
  `render.progress` capability is false. Cancellation kills the process group, and cache/segment cleanup is then up to
  the Core (atomic writes per cache.rs).
- **Need.** `--progress jsonl` on stderr (`{stage, frames_done, frames_total, segment}`) and a documented SIGTERM
  behaviour (partial output removed, cache consistent).

### Revision metadata: author kind and review status
- **Today.** `log` entries carry `{id, parent, message, created_unix}`. The protocol needs `author.kind`
  (user/agent/system) and `status` (working/proposed/approved/historical) for the Studio review flow. Local reports
  `status_source: "runtime"` and `revisions.status` unsupported.
- **Need.** Either the Core records `author` and `status` (with `mosio approve <rev>`), or approval
  lives in a workflow service. The protocol supports both through `status_source`.

### Read a revision without touching the working tree
- **Today.** Previews and diffs of historical revisions copy the project to a temp dir and run `mosio rollback` there.
  That's correct but costs a full copy per revision (`local-engine.ts revisionTree`).
- **Need.** `mosio preview --rev <id>` and `mosio show <rev> <path>` (or `mosio export-tree <rev> <dir>`).

### Source mapping
- **Today.** Source references come from `data-mosio-id`, resolved to the scene file (`confidence: "attribute"`), with
  no line or column.
- **Need.** `mosio ids --json` returning `{id, file, line, column, byte_range}`, and boxes in `preview`/`inspect`
  carrying the same. That would enable byte-range edits from the Studio.

### Side-effect-free status
- **Today.** `mosio diff P` with no revisions **commits a "diff snapshot"** (main.rs `Cmd::Diff`), so the bridge never
  calls it, and `snapshot.dirty` is `null`.
- **Need.** `mosio status P` → `{head, dirty, changed_files}` without creating a revision.

### Typed outputs and schema conformance
- **Today.** Outputs are `serde_json::json!` literals. Some fields vary: box `rect` field names were not pinned (the
  deriver accepts both `{x,y,width,height}` and `{x,y,w,h}`), and `preview` stills use `scene`/`frame`/`image`.
- **Need.** serde structs for the JSON outputs plus a CI check validating sample outputs against
  `packages/protocol/schema/mosio-protocol.schema.json`, or generate Rust types from it with `typify`. Any rename then
  fails CI on both sides.

### Proxy media
- **Today.** There is no proxy output, so `preview.media_proxy` is unsupported locally (the mock uses a fixture file).
- **Need.** A fast low-resolution preset (e.g. 540p VP9 or H.264, all-intra or short GOP), keyed by revision.

### Planner-backed changed ranges
- **Today.** Changed ranges come from scenes affected by the diff (`changeSetFromCoreDiff` + `check` deps). That's
  conservative for `mosio.json`/shared edits.
- **Need.** `mosio plan --from <rev> --to <rev>` returning dirty scene and transition spans in global frames (the
  planner already knows them).

### One policy for "what a page may read"
- **Today.** The bridge preview origin mirrors the Core's CDP Fetch policy (declared files + `/_lib/`), but as a
  separate implementation.
- **Need.** The Core exposes the allowlist (`mosio check` already lists reads), or `mosio serve` hosts the preview origin
  itself.

### Small items
- `mosio log` creates `.mosio/` directories as a side effect of reading (Store::open). Harmless, but surprising for a
  read.
- Document the `log.jsonl` ordering and duplicate-on-rollback semantics in PROJECT-FORMAT.md.
- `preview` always writes a contact sheet, even for one frame. A flag to skip it would save time per exact frame.

## Assumptions marked provisional in code
- `mutations.conflict_detection`, `preview.live` for historical revisions.
- The global timeline layout is re-derived client-side from `mosio.json` (parity unit-tested against `export.rs` rules
  on every committed fixture). If the Core changes transition semantics, `protocol/src/timeline.ts` must follow;
  the planner-backed changed ranges above would remove the duplication.
