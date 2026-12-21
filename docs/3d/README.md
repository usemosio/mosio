# Mosio 3D

Browser-native 3D (Three.js inside Mosio's pinned Chromium) and offline-quality 3D (Blender as a process-isolated
external renderer) in the same programmatic video pipeline. Core stays authoritative: one timeline, one project
format, one cache, one export.

| Doc | |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | how the pieces fit; why Blender frames go through Chromium |
| [THREE-ADAPTER.md](THREE-ADAPTER.md) | `mosio-three`: deterministic, seek-safe Three.js |
| [KIT.md](KIT.md) | authoring kit: camera moves, lighting rigs, product presentation, materials, 3D text |
| [RENDERERS.md](RENDERERS.md) | renderer profiles, WebGL/WebGPU, capability negotiation, no silent fallback |
| [ASSETS.md](ASSETS.md) | glTF/GLB analysis, dependencies, ids, compression |
| [BLENDER.md](BLENDER.md) | render sources, process model, security |
| [BLENDER-SCENES.md](BLENDER-SCENES.md) | declarative Blender scenes: JSON instead of bpy, no project code |
| [RENDER-ARTIFACTS.md](RENDER-ARTIFACTS.md) | Blender writer of `mosio.render-artifact/2` |
| [INSPECTION.md](INSPECTION.md) | live vs cached 3D inspection |
| [PREVIEW.md](PREVIEW.md) | preview strategy per renderer |
| [UI.md](UI.md) | `@mosio/ui-3d` components, playground, Player extension contract |
| [ENVIRONMENT.md](ENVIRONMENT.md) | tested hardware/software |
| [LICENSES.md](LICENSES.md) | licensing audit |
| [INTEGRATION.md](INTEGRATION.md) | Core changes, cross-component dependencies, open items |

## Quick start (Debian 13, as root)
```sh
scripts/bootstrap.sh && scripts/bootstrap-3d.sh   # pinned Chromium, three 0.187.0, Blender 5.2.5 LTS, Mesa, Xvfb, bubblewrap
cargo build --release && scripts/gen-assets.sh && scripts/gen-3d-assets.sh
scripts/as-user.sh "mosio caps --blender-render-test"
scripts/3d-acceptance.sh          # 3D acceptance suite
scripts/as-user.sh "mosio render /path/to/showcase/speaker-qris"   # primary showcase (copy to a writable dir)
scripts/build-3d-ui.sh            # playground + showcase with real data, screenshots
scripts/3d-benchmark.sh
```
