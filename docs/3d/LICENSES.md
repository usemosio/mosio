# Licensing audit (3D)

Status: Mosio's own code and fixtures are `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`). Nothing below is bundled
in the repository or the npm packages; open distribution items are tracked in the checklist in docs/DEPENDENCIES.md.

## Used by the 3D renderer
| Component | Version | Licence | How used | Notes |
|---|---|---|---|---|
| three.js (npm `three`) | 0.187.0, tarball SHA-256 pinned | MIT | optional library served from `/_lib/three@0.187.0/` to projects that declare it; unmodified | notices needed on distribution |
| Blender | 5.2.5 LTS, tarball SHA-256 pinned | binary GPL-3.0-or-later (source GPL-2.0-or-later); Cycles Apache-2.0 | separate unmodified executable, downloaded on demand, never linked or bundled | Mosio's driver script runs inside Blender's Python; whether it is a covered work is a legal question (HYPOTHESIS: keep it small, documented, and distributable under GPL-compatible terms if ever shipped). Output frames and user .blend files are the user's. |
| Mesa (llvmpipe, lavapipe), Xvfb, bubblewrap | Debian 13 packages | MIT / X11 / LGPL-2.0+ | headless GL/Vulkan for EEVEE; sandbox | system packages |
| React, React DOM | 19.2.0 | MIT | UI package + playground | |
| Vite, @vitejs/plugin-react, TypeScript | 7.1.12, 5.1.0, 5.9.3 | MIT / MIT / Apache-2.0 | build-time only | |
| Inter fonts | Debian fonts-inter 4.1 | SIL OFL 1.1 | fixture/showcase typography | |
| Speaker model, fixtures | original (this repo) | `MIT OR Apache-2.0` (the repository's licence) | procedural geometry; fictional brand "RIUH"; decorative QR pattern | **no QRIS logo or official mark is used**; "Speaker QRIS" is used as a generic product-category name |

## Considered, not used
| Project | Licence | Decision |
|---|---|---|
| @react-three/fiber, drei, postprocessing, rapier(.js), Babylon.js, glTF-Transform | MIT / MIT / Zlib / Apache-2.0 / Apache-2.0 / MIT (npm) | Not needed for the adapter. R3F can sit on top of mosio-three later (its frameloop would be `never`, driven by `update`). glTF-Transform is a good candidate for offline asset optimisation (Meshopt/KTX2), not added. |
| blender-mcp | MIT | Not used: exposes arbitrary `exec()` over a local socket. |
| NVIDIA OptiX | NVIDIA SDK licence; Blender uses it at runtime through the driver | Only relevant with NVIDIA GPUs (driver ≥ 575 per research); no GPU used, nothing provisioned. |
