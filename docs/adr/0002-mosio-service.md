# ADR 0002: `mosio-service`, the persistent Mosio process (proposal)

- **Status:** proposed. Nothing here is implemented yet.
- **Builds on:** ADR 0001 (sync core, Tokio for service/infrastructure); SDK/Player protocol v1 (`packages/protocol`,
  `docs/sdk/PROTOCOL-SPEC.md`, `docs/sdk/CORE-INTEGRATION-REQUIREMENTS.md`).
- **Requirements addressed:**
  - persistent `mosio serve`;
  - atomic revision validation and commit;
  - render progress and cancellation;
  - persistent Chromium sessions, preview, request cancellation, rapid-seek supersession, structured events,
    bounded admission, resource allocation, graceful shutdown, local authentication.

## 1. Constraints
- **The synchronous core stays authoritative** for project state, revision integrity, timing, rendering and cache
  identity. The service adds no second project model, scheduler, playback engine or revision implementation. Every
  operation is a call into core functions that the CLI uses too.
- **Tokio, Axum, Tower, tracing and tokio-util** only in the `mosio-service` crate. No core work on executor
  threads, no unbounded `spawn_blocking`, and bounded workers with explicit execution boundaries.
- **Same wire protocol as the SDK** (protocol v1 envelope, methods, errors, events). Rust types are checked against
  `packages/protocol/schema/mosio-protocol.schema.json` in CI.

## 2. Why
- An exact frame through the CLI costs a Chromium launch plus a replay from frame 0.
- A warm page parked at its last frame makes `f+1` cost one frame .
- Superseding stale seeks shortens settle time (ADR 0001 §5).
- Crash detection is now immediate (Phase 0) and cancellation reaches every CDP wait, so long-lived
  workers are safe to keep.

## 3. Shape

```text
            stdio JSON-RPC (desktop / Node bridge)        HTTP + WebSocket on 127.0.0.1 (Studio in a browser)
                         \                                  /
                    ┌──────────── mosio-service (Tokio, 2 worker threads) ─────────────┐
                    │ transport → session (hello, capabilities, resume) → router        │
                    │ Tower: timeout · concurrency limit · load shed · auth · tracing   │
                    │ job registry: id → {CancellationToken, state, progress}           │
                    │ event hub: seq + replay buffer (512) → per-subscriber bounded tx   │
                    └───────────────┬──────────────────────────────┬──────────────────┘
                     bounded mpsc (cap 1–2 per lane)   bounded admission queue (exports)
                                    │                              │
        ┌──────── preview lanes (dedicated OS threads) ────┐  ┌── export lanes (dedicated OS threads) ──┐
        │ each owns one Chromium (PDEATHSIG: never moves)   │  │ each runs core export::export(job)      │
        │ warm ScenePages keyed (tree token, scene), LRU    │  │ with a child CancelToken + progress cb  │
        └───────────────────────────────────────────────────┘  └──────────────────────────────────────────┘
                                    \                              /
                              mosio-core (sync; project, compile, render, encode, cache, revision, export)
```

- **Crates (Phase 1 of ADR 0001):**
  - `mosio-core`: library, runtime-free;
  - `mosio`: CLI binary;
  - `mosio-service`: library plus the `mosio serve` subcommand, behind a cargo feature so a CLI-only build stays
    small (+~1.6 MB stripped measured).
- **Execution boundary:**
  - the async side sends a `Job` with a reply `oneshot` and a core `CancelToken` over a bounded channel to a lane
    thread;
  - the lane runs core code synchronously;
  - cancelling the request's `CancellationToken` cancels the core job token (one bridge task per job). Every CDP
    wait, child wait and encoder write observes that token. CDP waits poll it every 50 ms; the
    measured latency while blocked in a long wait is reported by `hardening.sh` H8.
- **CPU work** (decode, hash) stays on the lane thread that produced it, as in the CLI. No compute pool until
  profiling shows the lane saturating; then a semaphore-bounded pool (ADR 0001 §5.1: Rayon not adopted).

## 4. Features

| Requirement | Design | Core change needed |
|---|---|---|
| **persistent serve** | `mosio serve --stdio` (newline-delimited protocol v1 envelopes) first; `--listen 127.0.0.1:0` second | crate split; `ScenePage` usable across calls (it already is) |
| **Warm Chromium sessions** | `P` preview lanes (default 1–2), each one browser; pages keyed by `(working-tree token, scene id)` parked at their last frame; LRU at `K` pages per lane (default 4, ~150–300 MB each at 1080p); evicted pages closed; lane restarts its browser after a crash (Phase 0 typed errors) | none beyond Phase 0 |
| **Preview requests** | `preview.frame` / `preview.stills` → lane with a warm page for that scene, else the least-loaded lane; forward seeks step, backward seeks reload + replay (canonical history is not negotiable) | expose `ScenePage::frame` + box extraction as library calls (today in `inspect`/`preview` command code) |
| **Rapid-seek supersession** | per `(session, scene)` only the newest `preview.frame` runs; an older in-flight one is cancelled through its token and answered `E_CANCELLED {reason: "superseded"}`; the page is marked dirty and reloads on next use (rule proven in the prototype) | `ScenePage` dirty flag (port from prototype, ~15 lines) |
| **Request cancellation** | protocol `{"cancel": id}` → job token; Tower timeout from `timeout_ms` cancels the same token | per-job token tree threaded through `export`, encoders, one-shot FFmpeg and CDP waits; the service only bridges `CancellationToken` → job token |
| **render progress** | `render.start` admits an export job; the lane calls `export::export` with a progress callback; the hub emits `render.progress {job}`, coalesced to ≤ 10/s per job (lossy, latest wins); `render.completed/failed/cancelled` are lossless. CLI gets the same via `--progress jsonl` on stderr | progress callback in `export` (per segment start/end + frame counter); `render` reports the revision it commits **before** starting |
| **atomic revisions** | every mutating method carries `base_tree` (working-tree token) and/or `base_revision`; the core checks and writes under one project lock with temp + rename; `E_REVISION_CONFLICT {base, current}` | working-tree token (hash of tracked files, no commit), project lock (`fd-lock` on `.mosio/lock`), atomic writes in `revision.rs` (`tempfile`), `--base-tree/--base-rev` flags on the CLI too, `mosio status` without side effects |
| **Structured events** | `seq`-numbered envelopes; replay buffer 512; per subscriber a bounded channel (256). On overflow the subscriber gets `E_RESYNC_REQUIRED` and must refetch, never silent loss; `project.changed` from a file watcher (`notify`, debounced) plus own mutations | none |
| **Bounded job admission** | exports: `E` lanes (default 1), queue depth 2 per project and 8 total, else `E_BUSY` (retryable); previews: per-session in-flight ≤ 4 plus supersession; Tower `ConcurrencyLimit` + `LoadShed` at the edge | none |
| **Resource allocation** | lanes sized like `choose_workers` (CPU − 1, ~900 MB per browser lane, cap 4): reserve ≥ 1 preview lane so preview stays responsive during export (ADR 0001 §5.3: preview latency +15–19 % under 3 exports, isolated lanes kept it bounded); RSS watchdog evicts warm pages first | none |
| **Graceful shutdown** | SIGTERM/`session.shutdown` → stop admitting; cancel all job tokens; wait ≤ 5 s for lanes; close browsers; kill stragglers; PDEATHSIG covers a hard kill | token tree + `harden`; the shutdown sequence itself is service code |
| **Observability** | `tracing` spans `session → request → job → segment/frame`; JSON logs to stderr; `/health` on HTTP | adopt `tracing` in core (instead of the ad-hoc trace vector) |

## 5. Security boundaries (local)
- **stdio:** the parent process is the only client. There is no network surface.
- **HTTP/WebSocket:**
  - bind `127.0.0.1` only, on a random port;
  - a per-launch 256-bit bearer token, printed once on stdout in the handshake (or written to a `0600` file) and
    required on every request and WebSocket upgrade;
  - Host and Origin allow-list (blocks DNS rebinding and cross-site requests); no CORS by default.
- **Origins:** the API origin and the composition asset origin are different origins, and compositions never get
  the token.
- **Paths:** projects come from an explicit registry (`project_id` → canonical path). No method accepts a raw path,
  and asset paths go through the existing traversal check.
- **Renderer:**
  - Chromium sandbox on; refuse root;
  - `--enable-unsafe-swiftshader` stays a *trusted content* setting;
  - third-party compositions still need an isolated environment (unchanged; a composition can freeze a same-process Studio).
- **Limits:** request size limit (Tower), time limits per method, and the job admission caps above.

## 6. Implementation plan

Each step is a focused commit series with tests; every step is reviewed before it merges.

| Step | Content | Tests / acceptance | Estimate |
|---|---|---|---|
| S1 | Crate split (`mosio-core` / `mosio`), typed `CoreError` (`thiserror`), typed JSON outputs | all existing suites unchanged; schema-conformance test vs `mosio-protocol.schema.json` | 4–6 days |
| S2 | core: working-tree token, project lock, atomic writes, `--base-tree/--base-rev`, `mosio status` | concurrent edit-vs-edit test, crash-during-write test | 3–4 days |
| S3 | core: progress callback, `--progress jsonl`, revision reported before render | progress monotonicity; cancel at each stage (Phase 0 suite) | 2 days |
| S4 | `mosio-service` skeleton: stdio transport, hello/capabilities/resume, router, event hub, tracing | protocol contract tests from `packages/protocol` (run against the Rust server) | 4–5 days |
| S5 | Preview lanes: warm pages, LRU, supersession, crash restart | exact-frame cold/warm latency; 40-seek supersession; renderer-kill recovery; pixel equality vs CLI `frames` | 5–7 days |
| S6 | Export lanes + admission + render.* methods | 3 exports + preview: preview p95 bound; cancel latency; `E_BUSY` | 3–4 days |
| S7 | HTTP/WS transport + auth + Origin checks; graceful shutdown | auth negative tests, DNS-rebinding Host test, shutdown under load | 3 days |
| S8 | Soak + chaos (kill renderers, SIGKILL service, disk full) and Phase 3 benchmarks | 24 h soak without fd/thread/RSS growth | 3 days |

Total ≈ 6–7 engineer-weeks; S1–S3 are core work that also benefits the CLI.

## 7. Open decisions
1. Transport order: stdio first (desktop + Node bridge), HTTP/WS second (Studio in a plain browser). Proposed:
   both, stdio first.
2. Whether `mosio serve` ships inside the main binary (feature-gated) or as a separate binary.
3. Revision approval location. The recommendation is a workflow service bound to revision content
   hashes, with the Core recording author metadata only.
4. Default lane counts per machine class. To be set from the benchmarks on the target machines.
