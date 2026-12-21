# ADR 0001: Core concurrency architecture (std threads vs Tokio)

- **Status:** accepted
- **Date:** 2026-11-24

### Decision summary
- Preserve the synchronous rendering core; do not migrate the complete Core to Tokio.
- Reject the fully asynchronous architecture (option C) on the current evidence.
- Tokio is the preferred asynchronous runtime for the service and infrastructure layers (`mosio-service`, ADR 0002),
  with Axum, Tower, tracing and tokio-util.
- CPU-intensive and blocking native operations stay outside async executor threads, behind bounded workers.
- No Rayon in per-frame processing without measurable justification.
- Phase 0 hardening (section 8) proceeds on the synchronous core; the baseline is preserved.

The comparison ran on one small machine. It must not be generalised to GPU-accelerated or large multicore workloads.

## 1. Context

The Core is a single-crate CLI built on std threads, `std::sync::mpsc`, `Mutex` and blocking I/O. It
does not use Tokio. The question is whether that is a limitation now that preview, an agent runtime, native media and 3D
are planned. Three options were evaluated:

| | Option | Shape |
|---|---|---|
| A | Sync std threads (today) | thread per browser/worker, blocking CDP pipe and FFmpeg pipe, `AtomicBool` abort |
| B | Tokio orchestration + dedicated sync workers | async control plane (CDP calls, timers, cancellation, events, HTTP); large pipes and CPU work on bounded dedicated threads |
| C | Fully async | every pipe and socket on Tokio readiness I/O; CPU work offloaded per call |

Rule followed throughout: **no claim that async improves performance without a measurement.** Both variants execute
the same Core operations: Chromium scene render → decode → BLAKE3 → FFmpeg segment.

## 2. Audit of the baseline

Classification: **CPU** = computation in the mosio process · **GPU** = GPU work (none in-process today) ·
**B-IO** = blocking I/O or process wait · **A-IO** = naturally readiness-driven I/O (sockets, small pipe messages,
timers, signals) · **EXT** = work done in an external process (Chromium, FFmpeg).

| # | Operation | Where (baseline) | Class | Today | Limitation |
|---|---|---|---|---|---|
| 1 | CDP command write | `cdp.rs:46-56` | A-IO (small) | `Mutex<File>` + blocking `write_all` | none measurable (one caller per browser) |
| 2 | CDP response read | `cdp.rs:195, 256-337` | B-IO, 2–4 MB per frame | one reader OS thread per browser | none; a thread is the efficient shape for large messages (§5.2) |
| 3 | CDP call wait | `cdp.rs:205-222` | wait | `mpsc::recv_timeout`, 60 s | not cancellable except by timeout; **a renderer crash does not fail the pending call**, so detection waits for the 25 s eval timeout (§5.5) |
| 4 | Browser shutdown | `cdp.rs:240-254` | B-IO | `Drop`: `Browser.close`, poll `try_wait` 40×25 ms, kill | blocks the dropping thread up to 1 s |
| 5 | Document-load wait | `render.rs:193-203` | wait | poll `eval` + `sleep(10 ms)` | polling, acceptable on a dedicated thread |
| 6 | BeginFrame retry | `render.rs:279` | wait | `sleep(20 ms)` | same |
| 7 | Seek barrier + BeginFrame | `render.rs:285-297` | EXT | two CDP round trips per frame | the serial critical path; Chromium raster dominates |
| 8 | PNG/JPEG decode | `render.rs:345-386` | CPU, 3–16 ms/frame | inline on the worker thread | not overlapped with capture |
| 9 | Frame hash (BLAKE3, 8 MB) | `export.rs:400` | CPU, ~1–2 ms | inline | — |
| 10 | Transition blend | `export.rs:272-299` | CPU | scoped threads (≤ 4) | — |
| 11 | FFmpeg segment stdin | `encode.rs:156` | B-IO, 8 MB/frame at 1080p + EXT | blocking `write_all`; the pipe is the bounded queue | correct backpressure; a dropped encoder lets FFmpeg finish encoding (slow cancel, §5.4) |
| 12 | FFmpeg/ffprobe one-shots | `encode.rs:217,257`, `oracle.rs`, `doctor.rs`, `inspect.rs` | B-IO + EXT | `Command::output()` | no timeout except `doctor::run_limited` (poll + sleep) |
| 13 | Asset HTTP origin | `server.rs:145-155` | A-IO | accept thread + **one OS thread per connection, unbounded** | thread count follows page requests; `sleep` for fault delays; stop needs a wake-up connection |
| 14 | Export scheduling | `export.rs:514-570, 645-662` | — | `thread::scope` pool, `Mutex<VecDeque>` | fine; units are coarse (one scene run) |
| 15 | Export cancellation | `export.rs:343, 522, 555` | — | `AtomicBool` checked **between segments only** | an abort waits for the running scene (seconds to minutes) |
| 16 | RSS sampler | `export.rs:633-642` | B-IO | thread polling `/proc` every 250 ms | fine |
| 17 | CAS store/verify | `cache.rs` | B-IO + CPU | inline | fine |
| 18 | Signals, long-lived sessions | — | A-IO | none | no SIGINT/SIGTERM path; no session process, so preview and export cannot share a process or a browser pool |
| 19 | GPU | — | GPU | none in-process (SwiftShader is CPU inside Chromium) | Native Media / 3D will add real GPU queues |

Mutex contention: the per-browser `Shared` maps are touched by one caller and one reader thread, and the export queue
is locked once per scene run. Nothing contended was observed.

**Where the CPU goes.** The Chromium and FFmpeg process tree dominates; the orchestrator is a minor cost, so changing
how it waits cannot speed up raster or encode.

## 3. Ecosystem notes (what each piece would be used for)

| Crate | Version resolved | Role in B | Notes that shaped the prototype |
|---|---|---|---|
| `tokio` | 1.54.1 (current LTS lines: 1.51.x until 2027-03; 1.47.x ended 2026-09) | runtime, `process`, `net`, `time`, `sync`, `select!` | `spawn_blocking` pool defaults to 512 threads: never use it unbounded. `tokio::fs` is itself `spawn_blocking`. `Child` is **not** killed on drop unless `kill_on_drop(true)`. `select!` drops the losing branch, so every awaited operation must be cancel-safe. Timer resolution is 1 ms (visible in §5.6) |
| `tokio-util` | 0.7.20 | `CancellationToken` (tree: service → session → job) | `is_cancelled()` is plain sync code, so the same token can be polled by sync workers |
| `rayon` | 1.12.0 | data-parallel CPU work | work-stealing pool; idle workers spin/yield before sleeping. No gain for sporadic per-frame offload (§5.1) |
| `tracing` | not added yet | spans per job/scene/frame, structured events | runtime-agnostic: useful in A and B; would replace the ad-hoc trace vector in `export.rs` |
| `axum` / `tower` / `hyper` | not added yet | HTTP + WebSocket/SSE API of a preview/agent service; Tower layers for timeouts, concurrency limits, load shedding | only needed once a long-lived service exists. Hyper 1 underneath Axum; Tower supplies the limits that the thread-per-connection server lacks |

## 4. The prototype

A throw-away prototype compared the three options on the same Core operations (Chromium scene render, decode,
BLAKE3, FFmpeg segment): an async CDP client with a bounded writer queue and cancel-safe pending-call guard, an
async FFmpeg encoder and asset server, bounded CPU work behind a semaphore, and a dirty-page rule that makes an
interrupted seek force a reload so canonical history survives cancellation. The prototype is not part of this
repository.

## 5. Findings

- **Determinism:** every async run produced the same per-frame hashes as the synchronous run of the same job, so
  orchestration does not affect pixels.
- **Throughput:** Chromium and FFmpeg CPU dominate every scenario. Tokio orchestration reached parity with the
  synchronous core; fully async I/O on the large frame pipes was slower.
- **Preview during export, rapid seeks:** both variants isolate the preview browser already; latest-wins seeks with
  in-flight abort help a long-lived service.
- **Cancellation and crash handling:** the large wins (crash detection in milliseconds instead of a timeout, children
  reaped on cancel) come from baseline fixes that port to the synchronous code.
- **Build cost:** the async stack adds crates, binary size and clean-build time to the crate that links it.
- **Caveat:** these findings come from one small machine with few repetitions and must not be generalised to
  GPU-accelerated or large multicore workloads.

## 6. Evaluation

| Criterion | A: sync | B: Tokio + dedicated workers | C: fully async |
|---|---|---|---|
| Throughput (batch export) | baseline | parity | worse |
| Orchestrator CPU | lowest on fast frames | higher on fast frames, lower under multi-job load | highest |
| Threads | fewest for one job; grows per connection (unbounded server) | more fixed threads (2 runtime + 1 reader + 1 writer per job), all bounded | fewest |
| Cancellation | manual flags at chosen points | any await point; token trees | same as B |
| Crash/timeout handling | as good as B once the reader fails pending calls | natural with `select!`/`timeout` | same |
| Many concurrent sessions (preview server, agent runtime, WS/SSE) | thread per session/connection | **designed for it** (Axum/Tower limits, cheap tasks) | same |
| Debuggability | plain stacks | async stacks need `tracing` | worst |
| Correctness risk | low | cancel safety must be designed (dirty-page rule) | same plus I/O tuning |
| Build/binary cost | lowest | extra crates, binary size and clean-build time | same as B |
| Ecosystem fit | std only | Tokio is the default for Rust services (Axum/Hyper/Tower, tracing) | same |
| Migration cost | none | moderate, incremental (section 8) | high, and slower |

**Answer to "is avoiding Tokio a limitation?"**
- **For the current batch CLI: no.** Measured throughput, memory and preview latency gain nothing from async.
  The two large wins seen (crash detection, process cleanup) come from fixes that port to the sync code.
- **For the planned product: yes, at the service layer.** A long-lived preview/agent process needs many sessions,
  HTTP/WebSocket/SSE streams, timeouts, signal handling and cancellation trees. Thread-per-connection does not
  scale there, and the existing server is already unbounded.

## 7. Decision

**Option B, scoped to the boundary. Option C is rejected on evidence.**

1. **Render engine (`mosio-core`) stays synchronous and runtime-free.** It keeps one dedicated thread per browser
   reader, per encoder writer and per job. It gains:
   - an explicit cancellation token, checked at every CDP call and frame;
   - crash propagation (pending calls fail on `targetCrashed`);
   - kill-on-cancel for FFmpeg;
   - bounded queues between stages.

   This keeps Native Media, 3D and SDK embedders free of a runtime. It also keeps 2–8 MB-per-frame pipes on
   blocking threads, which measured as the fastest shape (fully async was slower).
2. **Tokio enters as the orchestration and service layer (`mosio-service`)** once a long-lived process is built
   (preview server, agent runtime, event streaming):
   - Axum on Hyper for HTTP, WebSocket and SSE;
   - Tower for timeouts, concurrency limits and load shedding;
   - `CancellationToken` trees (service → session → job);
   - `tracing` spans.

   The service drives core jobs through a **bounded job interface**: an awaited bounded channel to dedicated worker
   threads. It never runs core work on executor threads.
3. **CPU work** (decode, hash, blends) uses a fixed, bounded pool. `spawn_blocking` is used only behind a semaphore
   (never unbounded). **Rayon is not adopted** for per-frame offload: it measured no gain and extra spinning.
   Revisit it for genuinely data-parallel work (full-frame blends, 3D post-processing).
4. **The CLI keeps its JSON contract.** Commands that need no service never start a runtime. Starting one costs
   0.1 ms, so it stays harmless if they do.

## 8. Migration strategy (incremental; each step is reviewed before it merges)

| Phase | Change | Depends on Tokio? | Size | Expected effect (from §5) |
|---|---|---|---|---|
| 0 | Baseline fixes: (a) CDP reader fails pending calls on `Inspector.targetCrashed`/target detach; (b) export cancel flag checked per frame + FFmpeg killed on cancel + SIGINT/SIGTERM → cancel; (c) bound the asset server (fixed pool or semaphore); (d) pin x264 threads in `gen-assets.sh`; (e) add `tracing` spans in place of the ad-hoc trace vector | no | ~150–250 lines, ~1–2 days incl. re-running acceptance + `stress-frames.sh` | crash detected immediately; children reaped promptly on cancel; no unbounded threads |
| 1 | Split the crate: `mosio-core` (project, compile, render, encode, cache, export planner) / `mosio-cli`. Define the job API: `Job { spec, cancel, events: bounded Sender<Event> } → Result<Report>` | no | mostly moves; ~1 week | removes the incremental-build penalty of a single crate; gives SDK/Native/3D a stable embedding surface |
| 2 | `mosio-service` crate: Tokio + Axum + Tower + tracing. Preview sessions with latest-wins seeks (abort in-flight), export jobs, event stream (SSE/WS) with bounded per-subscriber buffers; core jobs on dedicated worker threads | **yes, only this crate** | new code (~1.5–3 k lines) | concurrent sessions without thread-per-connection; cancellation trees |
| 3 | Optional: replace polling waits inside core (document-load poll, `doctor::run_limited`) with event-driven waits where Chromium exposes events | no | small | latency polish only |

The prototype's CDP client (bounded writer, cancel-safe pending guard, crash fan-out), dirty-page rule and bounded
compute are the reference for phase 2.

**Compatibility impact:**
- No change to CLI commands or JSON output.
- One new error code, `E_CANCELLED`.
- No change to cache keys or the renderer fingerprint (orchestration does not affect pixels; verified by identical
  digests).
- Binary +~1.5 MB stripped when the service is linked.
- The baseline determinism flags and canonical-history rules are untouched.

## 9. Required changes in the other components

| Component | Required change |
|---|---|
| **SDK / Player** | Talks to `mosio-service` over HTTP + SSE/WebSocket, never to Rust internals. Event protocol: progress is lossy and latest-wins with a bounded buffer per subscriber; errors, completion and cancel acks are lossless. Seek requests carry a sequence number, and the service answers only the newest (abort in-flight). Cancellation is an explicit request mapped to the job's token. A Rust SDK embeds `mosio-core` synchronously and needs no runtime. |
| **Native Media** (decoders/encoders, libav, hardware codecs) | Implements core job interfaces on **dedicated threads** with bounded input/output queues and the same cancel token. No native call runs on a Tokio executor thread, and no `spawn_blocking` without a semaphore. Child processes are always killed on cancel/drop. Frame buffers move by ownership (no copies) between stages. |
| **3D renderer** | Owns its GPU device/queue on its own thread. Device polling and buffer mapping are driven there, not by an async executor. Frames leave through a bounded channel. It must honour the cancel token between frames and support a dirty-state reset equivalent to the page rule. Rayon is acceptable only for data-parallel CPU passes. |
| **Agent Runtime** | The primary Tokio consumer. Each agent session is a task with a child `CancellationToken`; tool calls that render go through the bounded job interface. Tower timeouts and concurrency limits sit at the API edge; `tracing` spans join agent steps to render jobs. It must not hold `std::sync::Mutex` guards across awaits (lint `await_holding_lock`). |
