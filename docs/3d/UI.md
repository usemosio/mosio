# 3D production UI components

Package `packages/ui-3d` (`@mosio/ui-3d`, React 19 + TypeScript, no other runtime dependency). Design source: Wonder
file **Penguin**, artboards *Studio Master Direct / Review / Storyboard* (the brief calls them "Final"; the file names
them "Master"). Reused as-is:
- the file's design tokens by name, now supplied by **`@mosio/ui`** (`@mosio/ui/styles.css`, Wonder variable names:
  `--surface-*`, `--border-*`, `--text-*`, `--accent-*`, `--status-*`, `--scene-*`, fonts). `ui-3d` defines no tokens;
  consumers must load `@mosio/ui/styles.css` alongside `@mosio/ui-3d/styles.css`. Icons come from `@mosio/ui/icons`
  and the dashed Locked Field is `@mosio/ui` `LockedField` (CI: `check:ui-duplicates`, no allowlist entry);
- the **Inspector Panel** pattern from Direct (296 px, `surface/raised`, 44 px tabs with a 2 px `accent/blue`
  underline, 14 px body padding, 16 px field gap, 12 px secondary labels, 13 px values, 8 px-radius `surface/card`
  inputs, axis inputs, slider, highlight chip, dashed **Locked Field** "computed in code · Ask the agent");
- the **Player/StatusOverlay** component shell for preview availability (kicker dot + tone, title, body, actions).
The file has one published component (StatusOverlay); everything else in it is screens, so the components below
follow those screens' layer code (read with Wonder MCP), not invented styles.

| Component | Data source |
|---|---|
| `ObjectTree` | `inspect3d` objects (parent links, visibility, triangles); filter; collapses; read-only rows for cached renders |
| `TransformInspector` | object local/world TRS (quaternion → XYZ Euler), bounds in cm, screen rect, visibility, locked "computed in code" |
| `CameraInspector` | camera fov / lens (36×24 mm), near/far, position, rotation, direction, aspect |
| `MaterialInspector` | colour, emissive, metalness/roughness/opacity sliders, transparency/transmission, texture slots |
| `LightingInspector` | lights (type, colour, intensity, shadow), IBL/background |
| `ClipList` | clip schedule and evaluated time/weight at the frame |
| `RendererSelector` + `rendererOptions(caps)` | `mosio caps`; unavailable renderers are disabled with the reason |
| `RenderQualityControls` | proxy/final, resolution scale, samples |
| `GpuCapabilityIndicator` | `mosio caps` host + Chromium + Blender (card and compact chip) |
| `AssetCard3D` | `mosio assets3d` report (size, triangles, ids, clips, bounds, identity, diagnostics) |
| `BlenderRenderProgress` | render progress events / artifact manifest (frame map with reused frames, s/frame, ETA, error, cancel) |
| `PreviewAvailability` | live / exact / cached / proxy / unavailable |
| `Inspector3DPanel`, `RenderSnapshotPanel` | the Inspector Panel body for live stages and for cached Blender renders |

**Editable transform.** `TransformInspector` takes an optional `onEdit(prop, [x, y, z])` (`prop`: `position` metres,
`rotation` XYZ Euler degrees, `scale`); `Inspector3DPanel` forwards it as `onEdit(objectId, prop, value)`. With it, the
local rows are numeric inputs (`data-testid="m3d-edit-<prop>-<x|y|z>"`, labels "Position X"...): Enter or blur commits
a finite, changed value, Escape reverts, inputs are disabled while the returned promise is pending. `Object3D.pinned`
marks props Studio holds fixed ("Pinned by Studio"). Without `onEdit` the rows stay read-only. Tabs carry
`data-testid="m3d-tab-<key>"`; the selected object's id is `data-testid="m3d-object-id"`.

Types in `src/types.ts` mirror the CLI JSON field for field (the 3D inspection contract).

## Playground and showcase
`apps/3d-playground`, built by `scripts/build-3d-ui.sh` with **real Mosio output** (inspect3d of `t4-html`, exact
frames, caps, assets3d, Blender snapshot and manifests) plus a live mosio-three scene:
- `index.html` — engineering playground: object tree, viewer with *Exact frames* / *Live 3D* / *Blender render*
  modes, picking (exact mode: projected boxes; live mode: raycast via `postMessage`), selection overlay, Inspector
  panel, renderer/quality controls, Blender progress. Its scrubber is an engineering control, not a Player.
- `showcase.html` — every component with real data, plus labelled state examples (rendering/failed/complete).

## Player extension contract (provisional, for the SDK/Player)
- Live provider: load the scene URL in an iframe; drive with `mosio:seek|play|pause`; listen to `mosio:ready|frame|error`.
- 3D: send `mosio3d:pick {x, y}` (composition CSS px) → `mosio3d:picked {hit:{id,…}|null}`; send `mosio3d:inspect` →
  `mosio3d:inspection {stages}` (same shape as `inspect3d` stages). Selection ids are semantic ids, shared with
  `data-mosio-id` of HTML elements.
- Exact provider: frames from Core; 3D selection boxes from `inspect3d` `objects[].screen`.
- The Studio shell places `Inspector3DPanel` in its Inspector Panel and `ObjectTree` in its left column.
