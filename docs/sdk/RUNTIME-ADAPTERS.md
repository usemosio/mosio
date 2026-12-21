# Runtime adapters

All adapters implement `RuntimeAdapter` (`packages/runtime/src/adapter.ts`) and share one client implementation,
`ChannelAdapter`, over a `Channel` (send, onMessage, onClose). Only the transport differs, so the SDK, the Player and
the Studio code are identical for every runtime.

| Adapter | Factory | Transport | Status |
|---|---|---|---|
| Mock | `createMockRuntime({runtimeJs, exactLatencyMs?, media?, projects?})` (`@mosio/runtime/mock`) | in-process loopback (structured-cloned) → `RuntimeServer` → `MockEngine` | **functional**; used by unit and browser tests and the playground |
| Local Core | `createWebSocketRuntime({url, token})` + the bridge of `mosio studio` (Rust) | WebSocket to a loopback Rust bridge → `mosio` CLI | **functional against the committed Core** |
| Cloud | `createWebSocketRuntime({url: "wss://…", token, kind: "cloud"})` | WebSocket (TLS required) | **interface only**: no Mosio cloud server exists; never tested against one |
| Desktop | `createDesktopRuntime(bridge: DesktopBridge)` | host IPC object (`postMessage`, `onMessage`, `onDisconnect?`) | **interface only**: tested with a fake host; no desktop shell exists |

## Running the local Core bridge
The bridge is part of `mosio studio` (`crates/mosio/src/studio_host/bridge.rs`); the old Node bridge (`@mosio/runtime/node`) was removed.
Start `mosio studio <project>`: the page asks the host for a project, and the host starts one bridge per open project.
Run it as an **unprivileged user**, because the Core keeps the Chromium sandbox on and refuses root.

### What the bridge does
- Serves the protocol on `ws://127.0.0.1:<port>/rpc`. The token travels in `Sec-WebSocket-Protocol: mosio.v1,
  mosio.token.<t>`. The bridge enforces an Origin allowlist, checks `Host`, and binds to loopback only.
- Runs every operation as a CLI invocation (table in CORE-INTEGRATION-REQUIREMENTS.md), serialised per project
  directory. Aborts kill the process group, including Chromium.
- Serves Core-produced stills and exports at `/files/<uuid>.<ext>`, with Range support and CORS for allowed origins
  only.
- Starts one **preview origin** per project tree for live HTML. It serves only declared files plus `/_lib/`, injects
  `__MOSIO_CFG` + `runtime.js` + the preview agent, sets a CSP, and rejects foreign Host headers.
- Watches project directories (recursive, debounced) and emits `project.changed`.
- Previews historical revisions by copying the project and running `mosio rollback` on the copy.

## Capability negotiation
`session.hello` returns `capabilities.features`. The client refuses unsupported methods with `E_UNSUPPORTED` before
sending, and the server refuses them too. UIs should read `sdk.capabilities.supports(feature)` to disable controls;
the playground's Diagnostics tab lists every feature with its note. Local-runtime gaps (each tied to an integration
request): `preview.media_proxy`, `revisions.status`, `render.progress`, `edit.asset`
(not exposed). `mutations.conflict_detection` is reported as `{supported: false, level: "limited", provisional: true}`. The bridge
checks base revision and working tree and writes under one in-process lock, so it is correct between clients of one
bridge. Other processes can still write between the check and the write, until the Core does both atomically. `preview.live` is flagged `provisional`.

## Writing a new adapter
1. Produce a `Channel` for your transport.
2. `new ChannelAdapter({kind, open: async () => channel, reconnect?, defaultTimeoutMs?})`.
3. Server side: implement an `Engine` (`capabilities()`, `handlers`; each mutating handler checks
   `ctx.baseRevision`/`ctx.baseTree` itself, atomically with its write, and returns the post-write `tree`), wrap it in `RuntimeServer`, and call `server.accept(channel)` per connection. `server.emit(event)`
   broadcasts with sequence numbers and replay.

## Mock runtime contents
- `mock:ac-16c` mirrors the Wonder project: 1080×1920, three scenes, 15 s. Its revisions are v12 (historical), v13
  (approved) and v14 (proposed, captions moved −80 px and shrunk 56→52).
- `mock:promo-landscape`: 1920×1080, crossfade transition.
- `mock:long-10min`: 18,000 frames.
- `mock:opaque-canvas`: a canvas composition with no IDs, exercising the coordinate fallback.
- `mock:invalid`: one scene throws at load, one never becomes ready (`E_BARRIER_TIMEOUT`).
- Scenes are one deterministic JS model rendered two ways: live (Core runtime + `onSeek`) and exact (SVG + model
  boxes, labelled `exact: false`). That makes revision differences independently verifiable.
- `preview.media` comes from configured fixture files (`scripts/sdk-gen-media.sh`); render jobs simulate progress and
  produce no media.
