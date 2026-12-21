# Player API

`@mosio/player` (framework-independent core), `@mosio/player/element` (`<mosio-player>`), and `@mosio/player-react`
(bindings and the Studio Viewer UI). Every example below uses only these public exports.

## Vanilla

```ts
import { Player } from "@mosio/player";
import { createMockRuntime } from "@mosio/runtime/mock";          // or createWebSocketRuntime({ url, token })
import runtimeJs from "../crates/mosio/src/runtime.js?raw";       // the Core's page runtime (mock only)

const runtime = createMockRuntime({ runtimeJs });
const player = new Player(document.getElementById("stage")!, { provider: "live-html", fit: "fit", loop: true });
await player.load({ runtime, projectId: "mock:ac-16c", revisionId: null });   // null = working tree

player.frame.subscribe((f) => (tc.textContent = player.timecode(f)));        // requested position (transport)
player.presented.subscribe((f) => {});                                       // what is actually on screen
player.events.on("error", (e) => console.warn(e.code, e.message));
await player.play();   player.pause();   player.seek(282);   player.step(-1);
```

### `new Player(container, options?)`
| Option | Default | Meaning |
|---|---|---|
| `provider` | `"live-html"` | `"live-html" \| "exact-frame" \| "media-proxy" \| "final-export"`, or a `PreviewProvider` instance |
| `fit` | `"fit"` | `"fit" \| "fill" \| "actual" \| "custom"` |
| `loop` | `false` | loop the playback range |
| `padding` | `0` (React: 24) | stage padding in CSS px for fit mode |
| `overlay` | `true` (React: false) | draw the minimal vanilla overlay (selection, annotations) |
| `autoReload` | `true` | hot-reload on `project.changed` when showing the working tree |
| `clock` / `controlsClock` | own clock | share a `PlaybackClock` (comparison); whether play/pause drive it |
| `audio` | `true` | this player owns project audio |

### Methods
- **Loading.** `load({runtime, projectId, revisionId?})`, `setProvider(kind|provider)` (keeps position, viewport and
  annotations; falls back to the previous provider on failure), `setRevision(id|null)`, `reload()` (hot reload),
  `dispose()`.
- **Transport.** `play()`, `pause()`, `toggle()`, `seek(frame)`, `step(±n)` (pauses), `setSpeed(x)`, `setLoop(b)`,
  `setRange(range|null)`, `setTimeRange(range|null)` (agent context, independent of the playback range),
  `setMuted(b)`, `setVolume(0..1)`.
- **Viewport.** `setFit(mode)`, `setZoom(z, at?)`, `zoomBy(factor, sx, sy)`, `panTo(x, y)`, `requestFullscreen()`,
  `exitFullscreen()`. Read the current transform from `player.viewport` (`{scale, offsetX, offsetY, compW, compH,
  stageW, stageH, dpr, fit}`) and convert with `toStage`/`toComposition`/`rectToStage`.
- **Inspection.** `pick(x, y)` (composition px) returns `PickResult {element_id|null, scene_id, rect, source_reference,
  mapping}`. Also `boxes()`, `capture(frame?)` (a PNG Blob; live HTML falls back to runtime stills), `contactSheet({range?,
  count?, columns?})` → `{frames, sheet}`, `setSafeArea(id|null)`, `timecode(f?)`.
- **3D (live HTML provider, mosio-three stages).** `pick3d(x, y)` → `{scene_id, id, object, distance, point} | null`
  (semantic object id, not scene-prefixed); `inspect3d()` → `inspect3d`-shaped stage inspections of the current frame.
  Both are sanitised host-side; other providers return null / `[]`.
- **State.** `player.store` (`Store<PlayerState>`: `get()`, `subscribe(fn)`, `select(sel, fn, eq?)`).
  `player.stats` (`presented`, `dropped`, `lastPresentMs`, `presentMs[]`, `lastGood`) is a plain object that is never
  published per frame. `player.audioStats` holds drift samples and resync counts.

### `PlayerState` (store)
`status` (`idle|loading|ready|error`), `playing`, `buffering`, `projectId`, `revisionId`, `totalFrames`, `width`,
`height`, `rate`, `background`, `provider`, `capabilities`, `speed`, `loop`, `range`, `timeRange`, `fit`, `zoom`,
`panX`, `panY`, `viewport`, `muted`, `volume`, `fullscreen`, `error {code, message, sceneId?, at}`, `diagnostics[]`,
`tool`, `safeArea`, `hover`, `selection`, `annotations`, `draft`, `activeAnnotation`, `reloads`, `lastReloadMs`.

### Events (`player.events.on(name, fn)`)
`ready`, `play`, `pause`, `seeked`, `ended`, `error`, `reloaded {ms}`, `selection`, `annotation`, `providerchange`.

### Interaction (`player.interaction`)
`setTool("select"|"pin"|"box"|"pen"|"pan")`, `add(shape, note?, author?)`, `updateNote(id, text)`, `remove(id)`,
`clearSelection()`, `annotationsFor(revisionId)`, and `context(instruction, {annotationId?})` →
`AgentContextSelection` (schema-validated; throws `E_BAD_REQUEST` if invalid). Pointer handling covers click-select,
pin, drag-box, freehand, alt/middle-drag pan, and ctrl/⌘+wheel zoom at the cursor. Hover inspection is throttled to
one pick per animation frame and only runs while paused.

### Comparison
```ts
const cmp = new ComparePlayer(el, { mode: "split", provider: "live-html" });
await cmp.load({ runtime, projectId, a: "v13", b: "v14" });
cmp.setMode("wipe"); cmp.setWipe(0.3); cmp.setMode("difference"); cmp.setOpacity(0.5);
cmp.play(); cmp.seek(282); cmp.nextChange();
cmp.store.get().changes   // ChangeSet from revisions.diff: affected_scenes, changed_ranges
cmp.a / cmp.b             // two full Players on one clock (A owns audio)
```

### Providers
`LiveHtmlProvider`, `ExactFrameProvider`, `MediaProvider("proxy"|"export")`, all implementing `PreviewProvider`
(`attach`, `load`, `present`, `pick?`, `boxes?`, `capture?`, `reload?`, `play?/pause?/onMediaFrame?` for media clocks,
`dispose`). `capabilities: ProviderCapabilities` declares exactness, accuracy, playback, audio, picking, source
mapping, screenshots, transitions, hot reload, the clock owner, and human-readable `limitations[]`. A custom provider
(e.g. a future native media engine) implements the same interface.

## Web Component
```html
<mosio-player project="mock:ac-16c" provider="live-html" fit="fit" loop controls></mosio-player>
<script type="module">
  import { defineMosioPlayer } from "@mosio/player/element";
  defineMosioPlayer();                               // idempotent; custom tag name optional
  document.querySelector("mosio-player").runtime = runtime;   // objects are set as properties
</script>
```
Observed attributes are `project`, `revision`, `provider`, `fit` and `loop`; `controls` shows a minimal bar. The
element emits `mosio-ready`, `mosio-frame {frame}`, `mosio-play`, `mosio-pause`, `mosio-error`, `mosio-selection` and
`mosio-annotation` (bubbling, composed), and exposes `element.player` for the full API. Each element owns its own
Player.

## React
```tsx
import { MosioPlayer, useMosioPlayer, useCurrentFrame } from "@mosio/player-react";
import "@mosio/player-react/styles.css";   // after @import "tailwindcss";

<MosioPlayer runtime={runtime} projectId="mock:ac-16c" revisionId={null} onPlayer={setPlayer} onCompare={…} />
```
- **Composition.** `MosioPlayer` = `MosioPlayerProvider` + `ViewerToolbar` (`MarkupTools`, `SafeZoneToggle`,
  `QualityToggle`, `CompareButton`) + `PlayerStage` (stage, frame chrome, overlays, frame label, status chips) +
  `TransportBar` (`TimecodeReadout`, `TransportControls`, `TransportOptions`). Every part is exported for
  recomposition. Comparison uses `CompareStage`, `CompareModeToggle` and `PendingChangesToggle`.
- **Hooks.** `useMosioPlayer()`, `usePlayerState(selector, eq?)`, `usePlaybackState()`, `useCurrentFrame()`,
  `usePresentedFrame()`, `usePreviewProvider()`, `useViewport()`, `useElementSelection()`,
  `useRevisionComparison(compare)`, `useKeyboard()`, `useThrottled()`, and `useRenderCount(name)` (diagnostics).
- **Primitives.** `Button`/`buttonVariants`, `SegmentedGroup`/`SegmentedItem`, `Tip`/`TooltipProvider`, `SelectMenu`,
  `Icons`, `cn`. They are implemented in `@mosio/ui` (one implementation per primitive, Wonder tokens) and re-exported
  here, so existing imports keep working.
- **Migration notes (`@mosio/ui`).** Some names stayed while their meaning changed:
  - **Button sizes follow the Wonder control heights:** `xs` 24 px, `sm` 28 px, `md` 30 px, `lg` 32 px, `xl` 36 px.
    Before the migration, `xs` was 30, `sm` 32 and `md` 36. A `Button` with no `size` (default `sm`) is now **28 px,
    not 32 px**; use `size="lg"` for the old default height.
  - **Button font weight follows the Wonder tones:** primary 600, outline/strong/amber 500, ghost 400 (previously 600
    for all).
  - **`Icons` members use the Wonder names:** for example `IconPlay` → `MediaPlay`, `IconPause` → `MediaPause`,
    `IconGrid` → `LayoutGrid`, `IconColumns` → `LayoutColumns`, `IconEye` → `MediaEye`, `IconJumpStart` →
    `MediaSkipBack`, `IconBack`/`IconForward` → `ArrowsChevronLeft`/`ArrowsChevronRight`. The full list is in
    `@mosio/ui/icons`.
  - **CSS variables use the Wonder names** (`--border-strong`, `--surface-card`, …); the Tailwind utilities
    (`bg-surface-card`, `text-status-error`, …) are unchanged. Import `@mosio/player-react/styles.css` (it imports
    `@mosio/ui/styles.css`).
- **Keyboard (`useKeyboard`).** Space/K play, ←/→ step (Shift ×10), Home/End, V/P/B/D tools, L loop, Esc clears the
  selection. Shortcuts are ignored inside inputs.
- **Re-render guarantee.** Per-frame state lives in signals; only components calling `useCurrentFrame()` or
  `usePresentedFrame()` re-render per frame. Asserted in
  `tests/browser/player.spec.ts`.
