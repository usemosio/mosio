# External renderer output contract `mosio.render-artifact/2`

Schema (the source of truth): [`schemas/mosio.render-artifact-2.schema.json`](../../schemas/mosio.render-artifact-2.schema.json).
Implementation: `crates/mosio/src/artifact.rs` (reader, validator, `--seal`, `--upgrade`), TS types in
`packages/media/src/artifact.ts`. Rust and TS are both tested against the schema file.

A renderer that is not Chromium (a Blender Eevee/Cycles or Three.js worker) delivers frames by writing a directory.
Mosio composites them as a clip layer (`"src": "…/artifact.json"`). Mosio does not run these renderers.

## Directory and publishing

```text
<input_key[..16]>/        one directory per render; a `complete` directory is immutable
  artifact.json           published atomically (artifact.json.tmp → rename)
  frames/00000.png …      image_sequence: rgba8 PNG, or rgb8 PNG with alpha "opaque"
  frames/00000.meta.json  optional per-frame metadata (camera, object boxes, timing), hash-verified, not keyed
```

## Two keys, two meanings

| Key | Computed by | From | Used for |
|---|---|---|---|
| `content_key` | **Mosio** (`--seal`, re-checked by every validation) | ordered `files[].{index, pts, blake3}`, timebase, size, pixel format, alpha, colour | the **only** cache and window identity |
| `input_key` | the producer (Mosio computes a fallback when it is empty) | producer, config, inputs, settings, geometry, format, colour | staleness only: "inputs changed, re-render needed" |

Neither key includes `revision_id`. Producer job ids (for example 3D `job_key`) go in `producer.config.job_key`.

## Consumer rules (enforced; each one a typed error)

| Rule | Error |
|---|---|
| `schema` is `mosio.render-artifact/2`; unknown fields rejected (extensions only under `extensions`) | `E_ARTIFACT_SCHEMA` |
| `timebase`/`rate`: `den ≥ 1`, parts ≤ 2³¹−1; `abs(pts) ≤ 2³⁰` | `E_ARTIFACT_SCHEMA` (`E_RATIONAL`), `E_ARTIFACT_LIMIT` |
| Only `status.state = complete` is composited. `partial` (contiguous from `frames.start` up to `frames_done`) is valid on disk for resume and preview | `E_ARTIFACT_INCOMPLETE`, `E_ARTIFACT_FAILED` |
| `quality = proxy` is never exported | `E_ARTIFACT_PROXY` |
| Paths are relative, normal components only, inside the directory (also through symlinked parents) | `E_PATH` |
| Every file is a regular file: `lstat`, opened with `O_NOFOLLOW`; symlinks refused | `E_ARTIFACT_PATH` |
| Limits: width·height ≤ 2²⁶, frames ≤ 10⁶, ≤ 256 MiB per file, ≤ 64 GiB in total; the PNG header must match before decode | `E_ARTIFACT_LIMIT`, `E_ARTIFACT_SIZE`, `E_ARTIFACT_FORMAT` |
| Every frame and metadata file matches its BLAKE3, **also when it is read for compositing** (a file changed after the plan is caught) | `E_ARTIFACT_HASH` |
| A v2 manifest's `content_key` equals the one computed from its frames | `E_ARTIFACT_CONTENT_KEY` |
| Display-referred 8-bit sRGB/BT.709 only; `scene_linear`, `linear`, `rgba16`, `rgba_f16` are valid in the schema but refused by the compositor until a linear-light path exists | `E_COLOR_UNSUPPORTED` |
| `output.kind = media` is validated but not composited yet | `E_ARTIFACT_MEDIA_UNSUPPORTED` |

**Placement:** file *i* is shown at `pts_i · timebase`, relative to the first frame. A clip's frame *k* samples
`source_in + (k+½)·speed/fps` and shows the last artifact frame at or before it. A 23.976 fps render
(`timebase 1001/24000`) is placed exactly. Frames are never interpolated.

## v1 compatibility (permanent read support, warning `W_ARTIFACT_V1`)

| v1 layout | Detected by | Mapping highlights |
|---|---|---|
| NM `artifact.json` | `schema …/1` with `output` | `cache_key` → `input_key`; `renderer{id,…}` → `producer{kind,…}`; `rate` → `timebase = 1/rate`, `pts = index − start`; `dependencies` → `inputs`; `alpha_mode` → `alpha`; `color.space` srgb/bt709 → `encoding: display`; `quality: final` |
| 3D `manifest.json` | `schema …/1` with `key` and `complete`, no `output` | `key` → `input_key`; `timebase`/`fps` → `timebase`, `rate`; `frames[].pts[0]` → `pts`; `file`/`bytes` → `path`/`bytes`; `complete` and all frames present → `complete`, otherwise `partial`; `quality` kept; `transfer: linear` → `scene_linear` (refused); renderer fields → `producer.config` |

`content_key` is always computed from the frames, never taken from a v1 manifest. Writers emit v2 only:
`mosio media artifact <dir>/artifact.json --seal` (hash, size, `content_key`, atomic publish) and
`mosio media artifact <v1 manifest> --upgrade` (writes v2 `artifact.json` next to it; an NM v1 file is kept as
`artifact.v1.json`).

## Worker lifecycle

1. Mosio places the job directory by `producer.config.job_key` (resume and job lock), then the worker renders into it.
2. While rendering: `status.state = partial`, with `progress` updated and frames listed as they land (resume trusts a
   frame only if its hash still matches).
3. Cancel: SIGTERM, then `cancelled`, with the finished frames kept. On failure: `failed` with `error {code, message,
   frame, retryable}`.
4. Done: `complete`, then the **host** runs `mosio media artifact artifact.json --seal`, on a directory the renderer can
   no longer write (a host-owned job directory, or after the worker has exited). `--seal`/`--upgrade` never write
   through links: the directory is opened `O_NOFOLLOW`, the temp file is `artifact.json.tmp-<random>` created with
   `O_EXCL|O_NOFOLLOW`, an existing non-regular `artifact.json`/`artifact.v1.json` is refused (`E_ARTIFACT_PATH`),
   and the rename is relative to the directory descriptor. The directory is immutable from then on; a new
   render goes to a new `<input_key[..16]>/` directory.
5. The host (Mosio) only **reads** renderer output. It never trusts frame paths printed by a renderer outside the
   manifest, and never writes into a directory an untrusted renderer can write to.
