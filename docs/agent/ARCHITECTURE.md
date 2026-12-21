# Mosio Agent Runtime — architecture

Status: implemented. Code: `crates/mosio-agent` (Rust host),
`packages/agent-protocol` and `packages/agent-react` (TypeScript), `apps/agent-playground`, `apps/agent-showcase`.
Provider and protocol research with versions and licences: [`PROVIDERS.md`](PROVIDERS.md). Embedding in Studio:
[`STUDIO-INTEGRATION.md`](STUDIO-INTEGRATION.md).

## 1. Principles
- **The agent is the primary interface, the Core stays authoritative.** Agents never get a second project model:
  every project operation is a Core CLI command (`mosio check|ids|preview|inspect|plan|edit|commit|diff|log|rollback|render`).
- **ACP for client ↔ agent, MCP for agent ↔ Mosio tools.** One wire protocol for every agent (Claude, Codex,
  OpenCode, Goose, …), Mosio capabilities exposed once as MCP tools.
- **Proposals, not writes.** Agents work in a per-session copy of the project. Their changes reach the project only
  as a Core revision after explicit human approval, with per-file conflict checks against the agent's base. A file the project changed since that base is merged with the Core (`mosio merge-file`: base = the agent's base, ours = the project now, theirs = the proposal); only a file that does not merge cleanly keeps the proposal in `conflict` (`E_REVISION_CONFLICT`). Merged files are listed in the proposal's `merged` map.
- **Untrusted input everywhere.** Model text, tool arguments, tool results and UI payloads are validated and
  bounded; paths are confined; nothing an agent sends is executed as code or rendered as markup.
- **Capabilities, never names.** Behaviour depends on what the agent advertises in `initialize`.

## 2. Components

```text
 Studio / Agent UI (React)                    @mosio/agent-react  ── PlayerContextSource ◄── SDK/Player
        │ HTTP + WebSocket (host token, Origin check, replay by seq)
        ▼
 ┌──────────────────────────── mosio-agent serve <project>  (127.0.0.1 only) ───────────────────────────┐
 │ api.rs      Host API: sessions, prompt, cancel, permissions, proposals, artifacts, files, stream     │
 │ host.rs     Agent Host: session lifecycle, turns, cancellation, timeouts, crash recovery, decide()   │
 │ store.rs    Session Store + Event Journal (.mosio/agent/sessions/<id>/{meta.json,events.jsonl,…})   │
 │ context.rs  Context Manager: mosio.selection/1, budgets, preamble, resource links                    │
 │ permission.rs Permission Engine: classes, policy, approvals with expiry, path confinement            │
 │ tools.rs    Project Tool Registry (mosio.tool.<name>/1) ──► core.rs ──► `mosio` Core CLI (argv)      │
 │ mcp.rs      MCP via rmcp 3.11 at /mcp/<session> (per-session bearer, both revisions) + stdio proxy   │
 │ artifacts.rs Artifact Registry (typed, versioned, approval)                                          │
 │ proposals.rs Revision Integration (workspace → proposal → conflict check → Core commit / rollback)   │
 │ provider.rs Agent Provider Adapter (spawn spec, env allowlist, discovery)   redact.rs, log.rs         │
 │ acp.rs + jsonrpc.rs  ACP v1 client over newline-delimited JSON-RPC                                   │
 └───────────────┬─────────────────────────────────────────────────────────────────────┬──────────────┘
                 │ stdio (ACP v1)                                                        ▲ HTTP MCP
                 ▼                                                                       │
     agent process (cwd = session workspace)  ── Mosio MCP tools ───────────────────────┘
     claude-agent-acp · codex-acp · opencode acp · mosio-agent mock-agent (deterministic)
```

Separation required by the brief, and where it lives:

| Concern | Module | Notes |
|---|---|---|
| Agent Host | `host.rs` | owns sessions/turns; one provider process per active session |
| Agent Provider Adapter | `provider.rs` | providers are data (command, env allowlist, licence/auth notes); no per-provider protocol code |
| ACP transport | `jsonrpc.rs`, `acp.rs` | stdio NDJSON; `Transport::Remote` reserved (ACP remote transport is a Draft RFD) |
| MCP tool infrastructure | `mcp.rs` | official Rust SDK `rmcp` 3.11, Streamable HTTP; stdio proxy for stdio-only agents |
| Session Store / Event Journal | `store.rs` | append-only JSONL, atomic meta, torn-line tolerant |
| Context Manager | `context.rs` | consumes `mosio.selection/1`; no Player here |
| Permission Engine | `permission.rs` + `Host::decide` | policy + human approval + audit |
| Project Tool Registry | `tools.rs` | maps to real Core commands only |
| Artifact Registry | `artifacts.rs` | schema-validated data, versions, approval |
| Revision Integration | `proposals.rs` | Core revisions are the source of truth |
| Agent UI | `packages/agent-react` | trusted components on the Wonder design |

## 3. Protocols

### ACP (client side)
- Pinned to `protocolVersion: 1` (spec release v1.22.0 / schema v1 1.35.0). The host rejects other versions with
  `E_PROTOCOL_VERSION`. Methods used: `initialize`, `session/new`, `session/resume` (if `sessionCapabilities.resume`),
  `session/load` (if `loadSession`), `session/prompt`, `session/cancel`, `session/close` (if advertised).
  `session/fork` is unstable in v1 and not used (Mosio forks at its own level, §5).
- Client capabilities advertised: `fs.readTextFile`, `fs.writeTextFile` (served from the session workspace only),
  `terminal: false` (Mosio never runs commands for an agent).
- Agent → client requests handled: `session/request_permission`, `fs/read_text_file`, `fs/write_text_file`.
  Everything else gets "method not found".
- ACP v2 (Preview since 2026-11-20) drops client `fs/*` and changes turn completion; not adopted.
- The Rust ACP SDK (`agent-client-protocol` 5.x) was not used: four major versions in five months and a large
  builder surface for ~10 methods. The client is ~500 lines against the schema; conformance tests replay the
  spec's JSON examples (`acp.rs` tests).

### MCP (server side)
- Built on the official Rust SDK **`rmcp` 3.11** (modelcontextprotocol/rust-sdk), `StreamableHttpService` mounted at
  `/mcp/<session>`. The axum layer in front of it checks the per-session bearer token (injected through
  `session/new.mcpServers`), refuses requests with an `Origin` header (DNS rebinding), limits bodies to 1 MiB, and
  tags the request with its session (`McpScope`), which the handler reads from the request parts.
- **Both protocol generations** are served by `rmcp`'s negotiation:
  - initialize-based revisions 2024-11-05 … 2025-11-25 — what Claude Agent SDK (TS SDK 1.x, max 2025-11-25) and
    Codex in its default `Legacy` mode (2025-06-18) speak;
  - the stateless **2026-07-28** revision (`server/discover`, `_meta["io.modelcontextprotocol/protocolVersion"]`,
    `MCP-Protocol-Version`/`Mcp-Method`/`Mcp-Name` headers) — Codex `V20260728` mode and newer clients.
  Legacy session mode is off and JSON responses are preferred, so every request is self-contained (a host restart
  does not strand an agent's MCP connection).
- Agents without HTTP MCP get a stdio entry running `mosio-agent mcp-stdio` (token in `env`, never argv), which
  forwards each message and adds the stateless headers derived from the message body.
- Tools carry `readOnlyHint`/`destructiveHint` annotations and return `structuredContent`; tool errors are results
  (`isError: true`) so the model can react.
- Results stay small and carry no host paths. Files are named relative to the tree they are in (`out/…`,
  `.mosio/previews/…`). `render_preview`, `inspect_frame` (contact sheet) and `get_frame` (the still) return the image
  as MCP `image` content, up to 4 MiB. Element boxes (`include_boxes`) and the semantic diff of a proposal
  (`include_diff`) are opt-in. `list_proposals` and `list_artifacts` return summaries.
- Review notes: `list_review_notes`, `get_review_note` (the capture comes back as image content) are reads; `reply_review_note` and
  `resolve_review_note` write the real project's history and need approval per call. One implementation
  (`notes_tools.rs`), reusable by another host; see [`../REVIEW-NOTES.md`](../REVIEW-NOTES.md).
- `create_artifact` and `update_artifact` carry the JSON Schema of every artifact kind in `data.anyOf` (entry title =
  kind). The schemas mirror the validator, and a unit test keeps the two in step.
- Authoring without the agent's own file tools: `create_project` (an empty workspace → `mosio.json`, `shared/base.css`
  and one stub per scene, recipe `title_cards` or `blank`), `list_files`, `read_file`, `write_file` and `edit_file`
  (exact-text replacements, all or nothing). Writes reach only the workspace, through the same confined fd walk as ACP
  `fs/write_text_file`, and never `.mosio/`, `out/`, agent configuration or names the tree ignores (`*~`,
  `node_modules`, swap files). They reach the project only in a proposal. Workspace writers (these tools and ACP
  writes) are serialized per workspace. What the agent adds beyond the project files the session started from is
  limited to 4 000 files / 2 GiB (rewrites of project files are bounded per file). `create_project` only
  starts a project in an empty workspace and writes `mosio.json` last. Results and errors never contain a host path
  (workspace, project, state dir); `read_file` content is returned unchanged, and the journal, the audit log and
  permission cards record file content and edit text by length and digest only.

### Host API (UI ↔ host)
`/api/health · providers · tools · sessions[/:id[/events|stream|protocol|prompt|cancel|close|fork|rebase|context|permissions/:rid]] · proposals[/:id[/approve|reject|revert]] · artifacts[/:id[/approve|reject|select]] · files`.
Loopback only; host token (Bearer, or `?token=` for the WebSocket and media); allowed Origins only.

## 4. Event schema `mosio.agent.event/1`

```json
{ "schema": "mosio.agent.event/1", "seq": 42, "id": "uuid", "session_id": "ses_…", "ts_ms": 1764000000000,
  "turn_id": "turn_…", "kind": "tool.call", "data": { … } }
```
`turn.ended` is the last event of its turn: the host journals every `session/update` the agent sent before its prompt
response first (a bounded wait of 2 s), so a client can stop reading at `turn.ended`.
- `seq`: per-session, gapless, strictly increasing (ordering and replay: `GET …/events?since=N`, WebSocket
  `…/stream?since=N`, which replays from the journal and then tails live without gap or duplicate).
- `id`: unique; the journal drops duplicates (forked histories get derived ids).
- `data` is redacted before it is written or sent.

| kind | data (main fields) | source |
|---|---|---|
| `session.created` / `session.state` / `session.attached` / `session.rebased` / `session.info` | provider, title, base_revision / state, reason / strategy (new·resume·load), agent_session, fallback_from / … | host / ACP |
| `provider.ready` / `provider.exited` / `provider.update` | negotiated capabilities / reason, exit_code, stderr_tail (redacted) / raw unknown update | host / ACP |
| `turn.started` / `turn.ended` | text, context chips, client_msg_id / stop_reason (`end_turn`·`cancelled`·`max_tokens`·`refusal`·`error`), usage only if the provider sent it | host |
| `message.chunk` | role `agent`·`thought`·`user`, text | ACP `*_message_chunk` |
| `tool.call` / `tool.update` | toolCallId, title, kind, status, content, locations, rawInput | ACP |
| `plan` | entries[{content, priority, status}] | ACP |
| `usage` | used, size, cost (only when the provider reports it) | ACP `usage_update` |
| `permission.requested` / `permission.resolved` | request_id, source (`acp`·`mosio`·`fs`), class, key, details, options, expires_at_ms / outcome (`allowed`·`denied`·`expired`·`cancelled`), by (`user`·`policy`·`expiry`·`cancel`) | host |
| `mosio.tool.started` / `mosio.tool.finished` | call_id, tool, contract, class, args / ok, ms, error | MCP |
| `proposal.created` / `proposal.updated` | full proposal | host |
| `artifact.created` / `artifact.updated` | artifact summary (latest version) | host |
| `workspace.changed` / `context.updated` / `notice` / `error` | path / chips / level, text / `{code, message, retryable, fix, details}` | host |

TypeScript mirror and reducer: `packages/agent-protocol` (`parseEvent`, `reduce`, `statusOf`, `stepsSummary`).

## 5. Session lifecycle

```text
 create ──► idle ──prompt──► starting ──initialize/attach──► running ◄──► awaiting_permission
              ▲                                   │             │
              │                                   │ cancel      ├──► cancelling ──► ready
              │   host restart during a turn      │             │
              └──── interrupted ◄─────────────────┴─────────────┘ provider crash / timeout
 ready ──prompt──► running …        close ──► closed (process stopped; history kept)
```
- **Attach on (re)start:** resume if `sessionCapabilities.resume`, else load if `loadSession` (replayed updates
  are not journaled again), else new. A failed resume/load falls back to a new agent session primed with a bounded
  transcript of the Mosio journal ("Earlier conversation…", ≤ 6000 chars).
- **Mosio persistence ≠ provider persistence.** The journal is always complete; provider-side history is used only
  as an accelerator when advertised.
- **Fork:** Mosio-level: history up to `at_seq` and the workspace (with its revisions) are copied; the new agent
  session is primed with the transcript.
- **Cancel:** `session/cancel` notification, open approvals resolved as cancelled, then the turn must end within
  `cancel_grace` (15 s) or the process group is killed.
- **Timeouts:** `initialize`/attach 180 s (npx first run), turn 30 min (`--turn-timeout-s`), Core commands per
  tool (5 s … 1 h).
- **Crash recovery:** stdout EOF → `provider.exited` (+ stderr tail) and `E_PROVIDER_EXITED` (retryable); the next
  prompt respawns and resumes. Host restart: sessions found in a running state become `interrupted`.
- **Idempotency:** prompts carry `client_msg_id` (duplicate → `E_ALREADY_RESOLVED`); permission answers and
  proposal decisions are idempotent; events are deduplicated by `seq` (client) and `id` (journal).

## 6. Security model

**Scope: local, single-user containment.** Mosio runs agents on the user's own machine. The boundary below keeps an
agent inside its session workspace there. It is **not** a hosted multi-tenant sandbox: no cgroup quotas, no seccomp
profile, no protection against kernel exploits. Hosted or multi-user operation needs a separate design.

### Boundary
- **State outside the project.** Journals, proposals, the content store, artifacts and audit live in
  `$XDG_STATE_HOME/mosio/agent/projects/<id>/` (or `$MOSIO_AGENT_STATE`), created `0700`. The project tree contains
  nothing the agent host writes except Core revisions and the files of approved proposals.
- **Providers run in bubblewrap** (`--sandbox bwrap`, the default; the host refuses to start without it unless
  `--sandbox none` is given explicitly):
  - read-write: the session workspace, a private HOME (`homes/<sid>`, so no user or project agent config is
    loaded) and the session's socket dir; read-only: `/usr`, `/etc`, the mosio binaries;
  - not visible to the jailed process: the project, other sessions' workspaces and journals, the host state dir,
    the user's HOME. The jail alone does not stop the agent from making the **unjailed host** act on a path it
    controls (symlinks, directory swaps, FIFOs in its workspace); that is handled by the host-side rules below;
  - `--unshare-all` (no network, own PID/IPC/UTS namespaces), `--die-with-parent`, `--new-session`, empty env plus
    an allowlist;
  - two exits, bridged by `mosio-agent jail-run` over bind-mounted unix sockets: the host's MCP endpoint (same port
    on the jail's loopback) and an HTTP CONNECT proxy that tunnels only the provider's API hosts
    (`ProviderSpec.egress_allow`, plus `MOSIO_AGENT_EGRESS_ALLOW_EXTRA`). Every egress decision is journaled
    (`egress` event) and audited.
- **Core over agent data runs jailed too**: edits, previews, inspection, plans and renders of the
  workspace, and the proposal diff, run in the same kind of jail with only that directory (and, for previews, a
  host-owned output dir) writable and no network. The host never runs `rollback` (or any revision operation) on
  agent-controlled revision data.
- **The host never follows the agent's paths**. Every host read, listing,
  write or removal inside a workspace (manifest, `HEAD`, tree hashing, ACP `fs/*`, snapshots, copies) walks from a
  directory fd one component at a time with `O_NOFOLLOW` (`crates/mosio-agent/src/fsat.rs`), so a symlinked or
  swapped-in component fails instead of redirecting the host. Files are read only when regular, opened
  `O_NONBLOCK` (a FIFO cannot pin a host thread). Writes create a `.tmp*` file `O_EXCL|O_NOFOLLOW` in the verified
  parent and `renameat` it within that directory fd. Preview tools write to `previews/<sid>/` in the host state dir
  (never a workspace path, because `target: "project"` runs the Core unjailed) and the files are then copied into
  the workspace the same way. Workspace files with several hard links are not read: the manifest, the file tools,
  proposals and ACP reads all refuse them (relevant only with `--sandbox none`; under bubblewrap a link to a host
  file cannot be made). `get_project` hashes workspace files for the tree id, which reveals digests, never content,
  and reads `.mosio/HEAD` only as a revision id or as `ref: refs/heads/NAME` (then that take's ref file, which must hold an id). Agent-supplied paths are checked
  lexically (`permission::confine_lexical`), so the answer never reveals which host paths exist.
- **Guard rail**: `crates/mosio-agent/clippy.toml` disallows every path-based `std::fs`/`tokio::fs`/`Path`
  file access in the crate; the few remaining uses (host-owned state, the user's project, the jail setup) carry an
  `#[expect(clippy::disallowed_methods, reason = …)]` naming why the path is trusted, and clippy runs with
  `-D warnings`.

### Proposals
- The host reads the workspace itself, never following symlinks (directory-fd walk, above), and stores the bytes in
  its content store (BLAKE3-addressed, verified on read).
- A proposal's `digest` binds the base tree and every `(path, kind, base, new)`. The UI shows it; approval must quote
  it (`POST /api/proposals/<id>/approve {proposal_digest}`), and an agent's `apply_project_patch` is approved for
  the digest shown on the permission card. A modified record or blob fails verification.
- Apply confines every path (relative, normal components, not `.mosio`/`out`/agent configuration, no symlinked
  component) and runs as one transaction under the Core's project lock: **lock** (`flock` on
  `<project>/.mosio/lock`) → compute the tree token and check each file against its base *under the lock* → commit
  the current state as a Core revision → write (directory-fd walk, same-directory `.tmp*` file, fsync, `renameat`,
  mode kept) → commit → **release**. The locked fd is handed only to the Core calls that write revisions under the
  lock (`commit`, and `rollback` on a failed write or a revert) as `MOSIO_LOCK_FD` (`FD_CLOEXEC` cleared in that child
  only), so a locking Core commits without re-locking and verifies `--base-tree`; `status` and tree-token reads run
  without it; an older Core takes no lock and is not given the fd.
  The mode comes from `mosio status` → `features`: `lock_fd_handoff` → hand-off; no `status` → legacy (host lock
  only); `status` without `lock_fd_handoff` (interim builds) → apply is refused (`E_UNSUPPORTED`).
  Revert is a Core rollback of the project, under the same lock, to the pre-apply revision id the host recorded.
- Apply and revert run as **detached host tasks**: the approving caller (the UI request, or the
  agent's `apply_project_patch` call) only awaits the result. If it goes away (an MCP client timeout, a closed
  request), the transaction still runs to its end under the lock, and the result reaches the session as
  `proposal.updated`. A graceful shutdown (Ctrl-C, SIGTERM) waits for running transactions.
- **Failure and crash handling**. Before the first write the proposal is saved as
  `applying` with the pre-apply revision and the pre-apply digests of the changed files (an intent record). A write
  error or a failed final commit rolls the project back to that revision only when nothing but the apply's own
  writes changed it. After a write error the current state is committed first and the rollback is bound to it
  (`--base-tree`), so an editor save made meanwhile is never lost. Either way the proposal becomes `apply_failed`
  (with `failure.rolled_back`) and is never approved again. If the host stops during an apply, the next start
  resolves every `applying` proposal under the lock. Startup waits for it up to 60 s; after that the API serves and,
  until recovery ends, refuses (retryably) only session creation, fork, rebase and proposal decisions: nothing written → `pending`;
  every changed file has the proposal's content and nothing else changed → committed (`applied`, roll forward);
  anything else (part of it, a record that no longer matches its digest, or edits made while the host was down) →
  `apply_failed`. Nobody's edits are committed under the agent's name. The human can roll back to the pre-apply
  revision (the current state is committed first, so nothing is lost from the history); that also undoes every
  later change, which the proposal card says next to the button.
- **Large files**. Hashes are streamed from the opened fd with no size limit. Files up to 8 MiB are
  kept in the content store; larger ones (media) are copied fd to fd into the workspace and stored only when a
  proposal changes them, and are applied by streaming, verified against their digest before they are put in place.
- The approval card lists every changed file with a `code` marker when the file changed beyond element text and flags
  for scripts, links, imports, URLs and event handlers, with the residual lines expandable.

### Permissions
| Rule | Detail |
|---|---|
| Out-of-workspace or unlocated reads/edits by an agent's own tools | class `escape`: denied by default, never grantable "always" |
| Policy "allow" | only ever answers with the provider's `allow_once` option; never a provider-side "always" |
| "Always" grants | per session, per class, kind and exact locations; never for `write_project`, `execute`, `escape` |
| Project writes | `apply_project_patch` and `render_export target=project` are `write_project`: asked every time |
| Session binding | a session can only apply its own proposals; the applied proposal advances its own session's base |
| Approval windows | 300 s for agent requests; 45 s for Mosio tool calls (shorter than common MCP client tool timeouts); a dropped or cancelled tool call withdraws its card (`by: client_gone`) |

### Other controls
| Threat | Control |
|---|---|
| Command injection | no shell anywhere; Core runs with argv and `--` before user values; ids, props and values validated |
| Cross-session access | per-session MCP token (constant-time compare), tools scoped to their session, proposals and artifacts checked by session |
| Browser attacks on the host | loopback bind, host token, Origin allowlist, MCP refuses Origin, media endpoint serves images/video only with `nosniff` + `default-src 'none'`, built UI served with a strict CSP |
| Untrusted agent output in the UI | no `dangerouslySetInnerHTML`; markdown without raw HTML + rehype-sanitize; links https/mailto only; no remote images; artifacts are schema-validated data with project-relative media only |
| Secret leakage | credentials passed by name from the host environment, never stored; redaction on journal, protocol log, stderr, audit and logs |
| Process leaks | providers: SIGTERM to the process group → grace → SIGKILL → reap; jailed providers die with their PID namespace; Core: SIGTERM, wait for the cooperative exit (130), SIGKILL only after the grace period; `PR_SET_PDEATHSIG` on every child; at most 2 render jobs |
| Authentication | `session/new` failing with `-32000` is retried once after ACP `authenticate` with the advertised API-key method, when the provider's key is set in the host environment |

Known gaps (tracked):
- No cgroup limits, no seccomp profile, no explicit `--cap-drop ALL`; the session keyring is inherited.
- The egress allowlist is by host name (DNS is resolved by the host) and includes exfiltration-capable hosts
  (`registry.npmjs.org` for `npx`-started adapters until they are vendored).
- The MCP bridge exposes the host's API port to the jail (authenticated by the per-session token).
- With a Core without the project lock (legacy): project render commits outside the host lock, and a writer that
  ignores the project lock (an editor saving a file) can still race an apply between the conflict check and the write.
- Agent configuration: a provider's private HOME persists across restarts of the same session, and nested config
  names (`scenes/CLAUDE.md`, `sub/.envrc`) pass the first-component filter.
- Lock detection treats any `status` failure as legacy and caches it; SIGTERM to a jailed run reaches only
  the outer `bwrap`, so the jailed Core is stopped by `--die-with-parent` without its cooperative exit.
- `analyse` compares line sets: reordering or removing duplicate lines is not flagged as a code change.

## 7. Revision-aware editing

1. Session start: the host snapshots the project (path → BLAKE3, bytes in its content store) as the session base and
   writes a fresh workspace from it, leaving out agent configuration files. The host also starts on an empty (or
   missing) directory, a project not created yet. It refuses a non-empty directory without `mosio.json`, so it never
   copies an arbitrary folder into a workspace.
2. The agent edits the workspace: `create_project` for a new project, `write_file` / `edit_file`,
   `propose_project_patch` ops (jailed `mosio edit … -- id value`), or its own tools.
3. Proposal: the host snapshots the workspace, computes changes against the base, analyses each file (code change,
   flags, residual lines), runs the Core semantic diff in a jailed shadow tree, and records the digest.
4. Approve (UI, or the agent's `apply_project_patch` after a human approval of the same digest): see §6 Proposals.
5. Reject: status only. Revert: Core rollback to the recorded pre-apply revision, only when HEAD and tree are still the
   applied revision. Rebase: the agent process is stopped and the workspace is recreated from the project (the old
   one is kept as `<sid>.prev`).

## 8. Decisions
| # | Decision | Why |
|---|---|---|
| A1 | ACP-first, stable v1 only; capability-gated optional features | one integration for all agents; v2 is Preview |
| A2 | Hand-written ACP client, no ACP SDK dependency | SDK churn (4 majors in 5 months), small surface needed |
| A3 | MCP via the official `rmcp` 3.11 (not the `warpdotdev/rmcp` fork: 344 commits behind, no 2026-07-28), behind an axum auth layer | one SDK serves the initialize-based revisions current agents speak (verified in their sources) and the stateless 2026-07-28 revision; session/permission context stays in the host |
| A4 | Core via CLI subprocess (argv), not linking the Core crate | the Core is a binary crate; CLI JSON is its agent contract; avoids touching Core sources other components edit |
| A5 | Workspace + proposals instead of direct agent writes, enforced by a bubblewrap jail | agents' own tools write files; OS containment is the only provider-independent guarantee |
| A6 | Journal in JSONL in the host state dir, outside the project (not SQLite) | no new native dependency; unreachable from the jail; append + replay is all that is needed |
| A7 | First real providers: codex-acp and claude-agent-acp (API key only); mock agent for tests | verified ACP handshake in the sandbox; licences/terms in PROVIDERS.md |
| A8 | UI: own components on Wonder tokens + react-markdown/rehype-sanitize; no assistant-ui / AI SDK / CopilotKit / AG-UI | those assume client-owned history or a second protocol; ACP owns history |
| A9 | Usage only as reported (`usage_update`, `PromptResponse.usage`); never estimated | brief: no fabricated metrics |
