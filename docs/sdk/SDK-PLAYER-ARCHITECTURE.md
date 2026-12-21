# SDK / Player architecture

The Rust Core stays the only authority for
project, timeline, revision and rendering state; everything here is a client, a transport, or a projection.

## Layers

```text
 Studio (Web / Local / Desktop) ─┐        third-party page ─┐
                                 ▼                           ▼
 @mosio/player-react  (React 19 + Tailwind 4 + Base UI, Wonder design)    <mosio-player> (Web Component)
          │ hooks over signals/stores (useSyncExternalStore)                   │
          ▼                                                                    ▼
 @mosio/player  ── framework-independent core ─────────────────────────────────────────────────────────
   Player: Store (per instance) · FrameSignal ×2 · PlaybackClock · Viewport · AudioEngine · Interaction
   PreviewProvider: LiveHtml │ ExactFrame │ Media(proxy) │ Media(export)          ComparePlayer (shared clock)
          │ PlayerRuntime (structural subset of RuntimeAdapter)
          ▼
 @mosio/sdk  (MosioClient → ProjectHandle: project · composition · timeline · assets · preview · inspection ·
              revisions · edit · render · events · capabilities)
          │
          ▼
 @mosio/runtime  RuntimeAdapter = ChannelAdapter(Channel)       server side: RuntimeServer(Engine)
   mock:    loopback Channel  ⇄ RuntimeServer ⇄ MockEngine (deterministic scene model)
   local:   WebSocket Channel ⇄ the Rust bridge of `mosio studio` ⇄ LocalCoreEngine ⇄ `mosio` CLI (Rust Core, unchanged)
   cloud:   WebSocket (wss) Channel ⇄ (no server exists yet — interface only)
   desktop: host IPC Channel  ⇄ (no shell exists yet — interface only, tested with a fake host)
          │
          ▼
 @mosio/protocol  zod contracts → JSON Schema · rational time · timeline layout · Core-JSON derivers
```

Dependency direction is strictly downward. `@mosio/player` depends only on `@mosio/protocol` (+ types); it talks to any
runtime through the structural `PlayerRuntime` interface, so it never imports `@mosio/runtime` or the SDK.

## Key decisions

| Decision | Choice | Why |
|---|---|---|
| Contract source of truth | **zod 4 schemas in TS → emitted JSON Schema 2020-12** (`packages/protocol/schema/mosio-protocol.schema.json`) | Core JSON today is ad-hoc `serde_json::json!` in `main.rs`, not typed structs, so Rust→TS generation (ts-rs/specta) would require Core rewrites. Zod gives TS types + runtime validation at every boundary; the JSON Schema lets the Rust side validate or generate types (`typify`) later. Contract tests validate real Core outputs against the same schemas. |
| Project format | **None new.** `mosio.json` v0 is read with the Core's rules; snapshots are projections | No second project engine or format. |
| Wire | JSON envelopes `{v,id,method,params,base_revision?,timeout_ms?}` / `{v,id,ok,result|error}` / `{v,seq,event}` / `{v,cancel}` | Transport-agnostic (WS, MessagePort, IPC); correlation, cancellation, deadlines, resume. |
| Time | integer frame + reduced rational rate; seconds derived in one division; mid-frame media seek | Exactness; matches `runtime.js` and ADR §3.2. |
| Timeline | pure projection (`layoutTimeline`, `resolveFrame`) mirroring `export.rs` | Live preview, comparison ranges and agent payloads need global↔scene mapping; parity is unit-tested on every committed fixture. |
| Live preview runtime | **inject the Core's own `runtime.js` unchanged** + a 2 KB preview agent | Same virtual clock, adapters (GSAP/WAAPI/CSS/video/onSeek/HyperFrames) and frame-ready barrier as the renderer; no second animation engine to drift. |
| Isolation | separate origin per project tree, sandboxed iframes, CSP, declared-files-only, Host check, token-gated RPC | Generated compositions are untrusted; the Player does not widen exposure, and the local environment is not a production sandbox. |
| Clock | one `PlaybackClock` per player (or shared for comparison); `clock: player|media` per provider | One time model; media providers follow rVFC; looping/ranges in one place. |
| UI binding | signals + `useSyncExternalStore` selectors; per-frame state outside the store | Playback never re-renders the Studio. |
| Styling | Tailwind 4 `@theme` tokens transcribed from Wonder; shadcn-style components on Base UI 1.9 | Same stack as the future Studio; components exported individually for recomposition. |

## Preview providers

| Capability | Live HTML | Exact frame | Media proxy | Final export |
|---|---|---|---|---|
| Pixels from Core renderer | no (interactive browser) | **yes** (local); mock labels `exact:false` | no | yes (encoded) |
| Frame-accurate seek | yes (Core `_seek` + barrier) | yes | yes (measured, barcode) | yes (measured on Core MP4) |
| Real-time playback | yes (drops frames when barrier > frame interval) | no | yes | yes |
| Audio | project audio slaved to clock | project audio slaved | native | native |
| Element picking / boxes | yes (in-page) | yes (Core boxes) | no → coordinates | no → coordinates |
| Source mapping | `attribute` (data-mosio-id → scene file) | `attribute` | none | none |
| Screenshot / contact sheet | via runtime stills | yes | yes | yes |
| Transitions | approximate (CSS, Core progress formula) | Core integer blend client-side (parity unverified) | as encoded | as encoded |
| Hot reload | double-buffered generation swap | cache flush + re-present | — | — |

Capabilities are declared in code (`ProviderCapabilities`) and surfaced in the playground's Diagnostics tab; runtime
features (`capabilities.features`) disable unsupported calls before they are sent (`E_UNSUPPORTED`).

## Data flow for one frame (live HTML)

1. `PlaybackClock.tick()` computes the integer frame from its anchor (rAF-driven) → `Player.frame` signal.
2. `Player.schedule()` → if the provider is busy, the newest frame replaces the pending one (drop, counted).
3. `LiveHtmlProvider.present(f)` → `resolveFrame(layout, f)` → 1 or 2 scene layers → warm `SceneSlot` per scene
   (creates the iframe via `preview.live` if needed) → `port.postMessage({op:"seek", frame: local})` → inside the iframe
   `__mosio._seek(local)` runs the Core adapters and barrier → reply.
4. Compose: z-order, transition opacity/clip/translate from the Core progress `(k+1)/(n+1)`.
5. `Player.presented.set(f)`; per-frame counters update plain fields (no store write unless a state changes).

## Security model (preview)

- **Browser requirement.** Composition isolation depends on Chromium **site isolation**, i.e.
  out-of-process iframes.
  - The Studio and the desktop host MUST render previews in full Chromium (Chrome, Electron, or Playwright channel
    `chromium`) with site isolation on.
  - **chrome-headless-shell does not isolate:** measured, a composition's infinite loop freezes the host page there.
  - The Player cannot detect the browser mode, so the host must assert it.
  - `*.localhost` subdomains resolve natively in Chromium and Firefox. WebKit/WKWebView shells are unverified.
- **Origins (sites).** Each is a distinct *site*, not only a distinct port, because a port does not change the site:
  - the Studio, e.g. `http://127.0.0.1:5173`;
  - the bridge API, `127.0.0.1:<p>`;
  - one preview server per project tree, `http://p<16hex>.localhost:<port>`;
  - every scene document gets its own site, `p<16hex>-<n>.localhost`, so a hung document's replacement never shares
    its renderer process.
  - The preview server accepts only these Host names (DNS rebinding).
  - Mock compositions run as opaque-origin `srcdoc` in the host's process, with a CSP but without process isolation.
- **Watchdog.** The Player pings each live document every second. If a ping is outstanding for more than 4 s while
  the host itself ran on schedule, the document is marked hung:
  - outstanding calls fail with `E_PREVIEW_HUNG`;
  - the slot is rebuilt on a fresh site;
  - a second hang within 30 s is a hard error.
  - A host stall (GC, breakpoint, background-tab throttling) does not count. Detection takes about 4–5 s.
- **iframe.** `sandbox="allow-scripts"` (srcdoc) or `"allow-scripts allow-same-origin"` (own origin, never the host's),
  `allow=""` (no camera, mic, geolocation, fullscreen or payment), `referrerpolicy=no-referrer`, `credentialless`.
- **CSP** on scene documents: `default-src 'self'`, `connect-src 'self'`, `frame-src 'none'`, `object-src 'none'`,
  `form-action 'none'`, `base-uri 'self'` (inline scripts allowed because compositions are inline-script HTML).
- **Files.** The preview origin serves only declared files plus pinned `/_lib/` libraries (`E_UNDECLARED_READ` otherwise),
  sends no CORS headers, and rejects foreign `Host` headers (DNS rebinding, tested).
- **RPC.** The bridge listens on loopback only, requires a per-process random token in `Sec-WebSocket-Protocol`, enforces
  an Origin allowlist, and checks `Host`. Stills and exports are served under unguessable ids, with CORS only for allowed
  origins.
- **Messages.** The MessagePort is accepted once per document (first `preview-hello` with the nonce wins). Composition
  code shares the agent's realm, though, so it can post on the port: everything received over it is **untrusted
  data**.
  - Messages are type-checked, clamped and length-limited.
  - Picks and boxes are accepted only for element ids of the current scene.
  - A composition can still misreport its own elements' ids or geometry. Selections are hints for the agent, never
    authority.
- **Limits.** These are PoC protections, not a hardened sandbox. A malicious composition can still burn CPU, open
  `window.open` popups (blocked by sandbox only for srcdoc), or exfiltrate through allowed same-origin requests to its
  own preview origin. Do not run untrusted third-party compositions in this environment.

## What is real vs mock

| Area | Mock runtime | Local Core runtime |
|---|---|---|
| Snapshot, timeline, assets | yes (built-in projects) | **real** (`mosio.json` + `mosio log`) |
| Live preview | yes (Core runtime.js + mock scenes) | **real** (Core runtime.js + real fixtures, isolated origin) |
| Exact frames | deterministic SVG (`exact:false`) | **real Core renders** (`mosio preview`) |
| Revisions log/diff/commit/rollback | in-memory | **real** (`mosio log/diff/commit/rollback`) |
| Revision status (proposed/approved) | yes (in-memory) | **unsupported** (Core has none) |
| Edits | caption params | **real** (`mosio edit text/style`) |
| Inspection | synthetic unsafe-zone check | **real** (`mosio inspect`) |
| Render | simulated progress, no media | **real** (`mosio render`), no progress, real cancel |
| Final export playback | fixture file | **real Core MP4** |
| Proxy media | fixture file | unsupported (Core produces none) |
| Events | in-memory | **real** `fs.watch` + mutation events |
| Cloud / desktop | — | interfaces only, not integrated |
