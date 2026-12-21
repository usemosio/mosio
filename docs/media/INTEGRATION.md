# Media integration boundary (SDK/Player and Studio)

The SDK/Player owns the protocol, runtime adapters, SDK and Player. Native media owns the media pipeline in the Core
and the media UI components. This page is the contract between the two and lists what is still open.

## 1. Minimal media capabilities the Player and Studio need

All of these exist today as Core commands (one JSON document each, stable error codes) and as `MediaClient` methods in
`@mosio/media`.

| Capability | Core command | `MediaClient` | Proposed protocol method (additive to v1) | Feature flag |
|---|---|---|---|---|
| Probe media / inspect metadata | `mosio media probe FILE [--index]` | `probe`, `assets` | `media.probe {project_id, path}` → `MediaInfo` | `media.probe` |
| Thumbnails / filmstrip | `mosio media filmstrip FILE --count --height -o` | `filmstrip` | `media.filmstrip {path, count, height}` → `Filmstrip` (+ image URL) | `media.filmstrip` |
| Waveform peaks | `mosio media waveform FILE --samples-per-pixel` | `waveform` | `media.waveform {path, samples_per_pixel}` → audiowaveform v2 | `media.waveform` |
| A source frame | `mosio media still FILE --frame/--time [--width] -o` | `still` | `media.still` → `Still` (pts and RGBA hash: exact) | `media.still` |
| A composited timeline frame | `mosio media frame P --frame F -o` | `frame` | maps onto existing `preview.frame` for hybrid projects (`exact: true`) | `preview.frame` |
| Generate a proxy | `mosio media proxy FILE --height -o` | `proxy` | `preview.media {role: "proxy"}` | `preview.media_proxy` |
| Plan / cache status | `mosio plan P` (hybrid) | `plan` | `render.plan` (units gain `path`, `layers`, `requires`, `stream_copy`) | `render.plan` |
| Submit render, progress, cancel | `mosio render P --progress jsonl`, SIGTERM | `render`, `watch`, `cancel` | `render.start`, `render.progress` event, `render.cancel` | `render.progress`, `render.cancel` |
| Declared assets | `mosio media assets P` → `{assets: [{path, kind, declared_by}]}` (read-only; mosio.json `assets` is the authoritative set) | — (Core command only) | — (not in this change; the SDK media protocol is a separate change) | — |
| Media edits | `mosio media edit P <op>` | `edit(MediaEdit)` | `media.edit {op, …}` (mutating, carries `base_revision`) | `media.edit` |
| Capabilities | `mosio media capabilities` | `capabilities` | merged into `capabilities.get().features` | n/a |

Wire types are in `packages/media/src/types.ts` (snake_case, as the Core prints them). Time math is in
`packages/media/src/time.ts`, uses the same rules as the protocol's `time.ts` (`mediaSeekSeconds` mid-frame rule), and
is parity-tested against the Core (`tests/media/parity.test.ts`).

## 2. Adapter

The Rust bridge of `mosio studio` serves the `media.*` methods as RPC (`crates/mosio/src/studio_host/engine/media.rs`);
`packages/media/src/sdk-client.ts` is the client. The old HTTP adapter (`@mosio/media-bridge`) and the showcase and
playground apps were deleted.

- `MediaClient` is the seam: Studio code calls `client.filmstrip(…)`, not `fetch`. The SDK-backed implementation is a
  thin wrapper around `sdk.project(id).media.*`.

## 3. Open integration items

| Item | Blocker | Resolution |
|---|---|---|
| Render artifacts | Two v1 layouts (media, 3D) shared one schema id | Resolved by `mosio.render-artifact/2`: one schema file, Rust and TS tested against it, both v1 layouts load with `W_ARTIFACT_V1`. |
| Design tokens | `@mosio/media-react/src/styles.css` repeats the `@theme` block of `@mosio/player-react/src/styles.css` (same names, from the same Wonder file) plus status tokens (`status-success`, `status-error` and their glows) that the media UI needs | Import `@mosio/player-react/styles.css`, move the status tokens there, delete the duplicate block. |
| `ui/button.tsx`, `cn` | Same API and classes as `@mosio/player-react` | Replace with imports from `@mosio/player-react`. |
| Protocol methods | `media.*` methods are not in `@mosio/protocol` | Add the methods in §1 as zod schemas (additive v1, per PROTOCOL-SPEC §13), map them in the local runtime bridge, delete `@mosio/media-bridge`. |
| `preview.frame` for hybrid projects | The SDK's exact-frame provider calls `mosio preview` (Chromium scenes only) | For `tracks`/`captions` projects, route to `mosio media frame` (composited, exact). |
| Timeline layout in the protocol | `protocol/src/timeline.ts` derives the global layout from scenes only | Hybrid duration = max(scene program, last clip end). `mosio media clips P` returns the resolved layout; the SDK's `plan --from/--to` is answered by the hybrid plan's per-window ranges. |
| Player media playback | Player plays proxies / live HTML | Use `media.proxy` per asset for scrubbing. Exact pixels come from `preview.frame`. The Player stays the only playback engine; the media components never play video themselves. |

## 4. For the Studio: what to use

| Studio area (Wonder artboard) | Component | Data |
|---|---|---|
| Timeline (Master Direct, bottom) | `MediaTimeline` + `useMediaProject` | tracks, filmstrips, peaks, cues, cache windows, selection, trim/move/context actions → `MediaEdit` |
| Inspector › Props (clip selected) | `MediaInspector` | transform, crop/fit, opacity, speed, fades, gain, metadata |
| Navigator › Assets (Asset Library) | `AssetLibrary`, `AssetDetail` | probe results, thumbnails, unsupported state, proxy availability, import progress |
| Inspector › Renders (Render Queue) | `RenderPanel`, `CacheStrip` | jobs with live progress, window cache status, cancel, retry, compatibility warnings |

The viewer, transport, compare and selection overlays are `@mosio/player-react` and are not
duplicated here.

