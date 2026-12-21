# Preview strategy

| Renderer | Interactive | Exact frame | Final |
|---|---|---|---|
| Three.js (mosio-three) | **Live mode**: the scene in a plain browser/iframe, time from rAF or `postMessage` seeks; pick + inspect over `postMessage`. Same scene code; pixels may differ from export (GPU, DPR, no BeginFrame). | `mosio preview` / `mosio frames` / `mosio inspect3d`: pinned Chromium, canonical history — identical to export | `mosio render` |
| Blender | Not available as a live scene. Optional **GLB proxy** (`glb_proxy: true` → `proxy.glb`) viewable in Three.js live mode: geometry/transforms/basic PBR only, **not visually equivalent** (EEVEE/Cycles lighting, shadows, materials differ). | **Cached frames** from the artifact; `mosio renders --frames 0,45,89` renders selected frames only (partial manifest) | final-quality artifact; export never uses proxies |
| Blender proxy | — | `--quality proxy`: ¼ resolution (configurable `proxy.scale`), fewer samples, separate key | — |

Preview availability is a UI state, not a guess (`PreviewAvailability` component): `live`, `exact`, `cached`,
`proxy`, `unavailable` (no frames for the range yet → offer "render proxy" / "render selected frames").

Player integration: the Player owns transport and the exact/live provider switch. The 3D
pieces it needs are the live-mode message contract (THREE-ADAPTER.md) and, for Blender scenes, the render-artifact
manifest (frame list, completeness, quality). This component does not implement a Player.
