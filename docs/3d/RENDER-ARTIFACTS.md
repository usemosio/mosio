# Blender render artifacts — `mosio.render-artifact/2` producer

The contract is `mosio.render-artifact/2`. Its JSON Schema, `schemas/mosio.render-artifact-2.schema.json`, and
the reader/sealer live with Native Media (`docs/media/EXTERNAL-RENDERER-CONTRACT.md`). This page describes what the
Blender writer emits and the guarantees it adds.

## Layout
```text
<project>/.mosio/renders/<render-id>/<input_key[0..16]>/   host-owned: only mosio writes here
  artifact.json      v2 manifest, written atomically (tmp + rename) when a run ends
  frames.jsonl       one record per verified frame, appended as frames finish (resume source of truth)
  frames/000000.png  verified copies, 6-digit index, .png or .exr (served to scenes at /_render/<id>/)
  scene.json         scene snapshot (first/middle/last frame), re-serialised by mosio; provenance, never keyed
  proxy.glb          optional GLB proxy, validated by mosio; provenance, never keyed
  job.json, driver.py  the exact job and driver (provenance)
```
The renderer's writable `out/` is a per-launch temp directory outside the project, deleted after the launch.

## Field mapping
| v2 field | Blender writer |
|---|---|
| `artifact_id`, `revision_id` | render id; Mosio revision current at run time (may be null) |
| `producer` | `{kind: "blender", version: "5.2.5 LTS", capability: "blender-eevee" \| "blender-cycles", config}`; `config` = resolved settings + `job_key`, `driver_blake3`, `gpu_backend`, `sandbox`, `host` (Blender binary hash, CPU ISA, Mesa build, GPU identity) |
| `quality` | `final` \| `proxy` (proxies never exported: `mosio render --render-quality proxy` is `E_PROXY_EXPORT`) |
| `timebase`, `rate`, `frames` | `{1, fps}`, `{fps, 1}`, `{start: 0, count}`; `files[].pts` = index (timebase units) |
| `pixel_format`, `alpha` | `rgb8`/`opaque`, `rgba8`/`straight` (PNG), `rgba16`, `rgba_f16`/`premultiplied` (EXR) |
| `color` | PNG: `srgb`, `display`, with `view_transform` (standard/agx/filmic); EXR: `linear`, `scene_linear` (the compositor refuses EXR today: `E_COLOR_UNSUPPORTED`; scenes refuse it too: `E_RENDER_FORMAT`) |
| `output.files[]` | contiguous prefix from frame 0: `{index, pts, path: "frames/NNNNNN.ext", blake3, bytes}` |
| `inputs[]` | scene file (`role: scene`) + declared assets in the scene's directory (`role: input`) |
| `input_key` | the job key (staleness); `content_key` is left empty for `mosio media artifact … --seal` |
| `status` | `complete`, or `partial` with `frames_done` = contiguous prefix; frames rendered out of order (selected-frame previews) are listed in `extensions.mosio3d.frames_out_of_order` only |
| `provenance` | settings, `scene_snapshot`, `glb_proxy` (`{path, blake3}`), `live: false` |

## Guarantees beyond the schema
- The renderer never writes host state; each frame is read with `O_NOFOLLOW | O_NONBLOCK` as a single-link regular
  file, size-checked, header-checked, then copied (BLENDER.md, "Trust boundary").
- Resume trusts a record only if its path is exactly `frames/NNNNNN.ext` for its index, its pts uses the current fps,
  and the file still hashes to the record.
- Job keys change with inputs, settings, Blender version/binary, driver, trust and host identity; a directory is never
  reused for different content.

## End-to-end check
`scripts/3d-acceptance.sh c07` renders `b3-alpha` (EEVEE, straight alpha) and asserts the whole path:
- the written manifest fails validation with `E_ARTIFACT_CONTENT_KEY` until it is sealed;
- `mosio media artifact <job>/artifact.json --seal` fills in `content_key` on the host-owned job directory, and the sealed manifest validates;
- the sealed directory, copied into a Native Media project as a clip (`"src": "assets/speaker/artifact.json"`), composites over a solid background: the corners keep the background colour and the speaker shows in the centre.
