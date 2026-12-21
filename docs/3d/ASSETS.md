# 3D asset pipeline

`mosio assets3d P [--asset path] [--prefix id-prefix]` analyses every declared `.glb`/`.gltf` statically (JSON part
only, no GPU): container, generator, **identity hash** (BLAKE3 of the file + every external buffer/image),
dependencies, extensions used/required, node hierarchy with TRS, **semantic ids** (`extras.mosioId`, else
`<prefix>/<node name>`; Blender custom property `mosioId` exports to extras), per-node and subtree **world AABBs**
(accessor min/max through node matrices), mesh/triangle counts, materials (PBR factors, textures, alpha mode,
extensions), textures with PNG/JPEG dimensions, **animation clips** (duration = max sampler input, targets), cameras,
lights.

Diagnostics:
| Code | When |
|---|---|
| `E_GLTF_PARSE` | not GLB/glTF, truncated GLB (header length > file), missing JSON chunk, buffer without uri and no BIN |
| `E_ASSET_MISSING` | an external buffer/image does not exist (also at render time, via the adapter) |
| `E_GLTF_EXTENSION_UNSUPPORTED` | a required extension the pinned loader cannot decode |
| `W_GLTF_EXTENSION_IGNORED`, `W_GLTF_DECODER_FLAG` | optional extension ignored; Draco/KTX2 need `load.gltf(url, {draco/ktx2: true})` |
| `W_GLTF_DATA_URI`, `W_GLTF_NO_NAMES`, `W_DUPLICATE_ID`, `W_TEXTURE_SIZE` | base64 buffers, mesh nodes without ids, duplicate ids, textures > 4096 |

## Dependency tracking (Core)
The scene dependency scanner (`compile.rs`) now follows glTF external URIs, so a scene that loads a `.gltf` depends on
its `.bin` and textures (undeclared ones fail `mosio check` with `E_UNDECLARED_READ`; at render time the page cannot
read them). It also scans project `.js`/`.mjs` modules and finds `/_lib/<name>@<version>/` references anywhere
(import maps, module imports).

## Compression
| Format | Status |
|---|---|
| Meshopt (`EXT_meshopt_compression`) | supported by default: decoder WASM is inline in `meshopt_decoder.module.js` (no worker, no fetch) |
| Draco (`KHR_draco_mesh_compression`) | `load.gltf(url, {draco: true})`: decoder JS/WASM fetched from the pinned `/_lib/three@0.187.0/examples/jsm/libs/draco/gltf/` on the main thread (policy-checked), decoding in a blob Worker. Not exercised by a fixture yet (UNTESTED) |
| KTX2 / Basis (`KHR_texture_basisu`) | `load.gltf(url, {ktx2: true})`: transcoder from `/libs/basis/`, Worker + WASM. UNTESTED; SwiftShader exposes ASTC/ETC/S3TC compressed formats (caps.json) |

Workers and async WASM complete outside the virtual clock; the adapter awaits all of it inside `setup()` (under the
frame handle) before frame 0.

## Fixture model
`fixtures/3d/_shared/speaker.py` builds an original procedural Speaker QRIS (fictional brand RIUH; decorative QR
pattern, not a payment code) and exports `speaker.glb`: 31 semantic ids, 3 clips (`explode` 2 s, `spin` 4 s,
`button_press` 0.5 s; one NLA track per clip merged across objects by the exporter), ~15k triangles.
Finding (RUN VERIFIED): Blender 5.2.5's glTF export is **not byte-reproducible** (26 bytes of BIN differed between two
runs of the same script), so `fixtures/3d/assets3d.lock.json` pins the structure (ids, clips, triangles, bounds), and
Mosio's content keys simply follow the bytes actually used.
Not built: a 3D asset management platform.
