# Error codes

Every failure Mosio reports starts with a stable `E_` code. This page lists every code the source emits. It is
generated from the source by `scripts/check-error-codes.py --write`, and CI runs `scripts/check-error-codes.py` so
the list cannot drift. For causes and fixes see [TROUBLESHOOTING.md](TROUBLESHOOTING.md).

"Message" is the start of the text that follows the code where the source gives one; many messages are built at run
time and name the field or file involved.

<!-- codes:begin -->
| Code | Raised by | Message |
|---|---|---|
| `E_ABORTED` | `crates/mosio/src/hybrid/exec.rs` | a scene run failed |
| `E_ADAPTER` | `crates/mosio/src/runtime.js` |  |
| `E_AGENTS_MD` | `crates/mosio/src/agents_md.rs` | the |
| `E_AGENT_AUTH` | `apps/studio/src/slots/agent-logic.ts` |  |
| `E_AGENT_NOT_RUNNING` | `apps/studio/src/state/agent-api.ts` |  |
| `E_AGENT_STATUS` | `apps/studio/src/state/agent-api.ts` |  |
| `E_AGENT_WRONG_PROJECT` | `apps/studio/src/slots/agent-logic.ts` |  |
| `E_ALIGN_INFER` | `crates/mosio/src/align.rs` | the model has |
| `E_ALIGN_RUNTIME` | `crates/mosio/src/align.rs` | no toolchain.lock.json found, so the ONNX Runtime library cannot be located |
| `E_ALPHA_FORMAT` | `crates/mosio/src/project/check.rs` |  |
| `E_ALPHA_MODE` | `crates/mosio/src/project/check.rs` |  |
| `E_ALREADY_RESOLVED` | `crates/mosio-agent/src/artifacts.rs` |  |
| `E_ANCHOR` | `crates/mosio/src/inspect.rs` | none of the anchors ( |
| `E_ARG` | `crates/mosio/src/media.rs` | count must be 1..=200 |
| `E_ARGS` | `crates/mosio/src/beats.rs` | --beats-per-bar must be 1..=16 |
| `E_ARTIFACT` | `crates/mosio/src/hybrid/timeline.rs` |  |
| `E_ARTIFACT_ALPHA` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_CONTENT_KEY` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_FAILED` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_FORMAT` | `crates/mosio/src/artifact.rs` | not a PNG |
| `E_ARTIFACT_FRAMES` | `crates/mosio/src/artifact.rs` | index out of range |
| `E_ARTIFACT_HASH` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_INCOMPLETE` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_LIMIT` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_MEDIA_UNSUPPORTED` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_MISSING` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_PATH` | `crates/mosio/src/artifact.rs` | publishing |
| `E_ARTIFACT_PROXY` | `crates/mosio/src/artifact.rs` |  |
| `E_ARTIFACT_RATE` | `crates/mosio/src/artifact.rs` | v1 rate |
| `E_ARTIFACT_SCHEMA` | `crates/mosio/src/artifact.rs` | v1 rate |
| `E_ARTIFACT_SIZE` | `crates/mosio/src/artifact.rs` |  |
| `E_ASSET_DECODE` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_ASSET_HASH` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_ASSET_MISSING` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_AUDIO` | `crates/mosio/src/encode.rs` | decode for hashing failed |
| `E_AUDIO_MEMORY` | `crates/mosio/src/hybrid/mix.rs` | the audio mix needs about |
| `E_AUDIO_TOO_LONG` | `crates/mosio/src/audio.rs` |  |
| `E_AUDIO_UNSUPPORTED` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_AUTHOR` | `crates/mosio/src/revision/model.rs` | ' |
| `E_AUTH_REQUIRED` | `crates/mosio-agent/src/error.rs` |  |
| `E_BACKEND_UNAVAILABLE` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_BACKEND_UNKNOWN` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_BACKGROUND` | `crates/mosio/src/hybrid/planning.rs` | ' |
| `E_BAD` | `scripts/gen-proto-goldens.mjs` |  |
| `E_BAD_ARGS` | `crates/mosio/src/cloudrun/mod.rs` | unknown cloudrun mode |
| `E_BAD_FOCUS` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_BAD_NAME` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_BAD_PROJECT` | `crates/mosio/src/studio_host/scaffold.rs` |  |
| `E_BAD_REQUEST` | `crates/mosio-agent/src/api.rs` | invalid preview nonce |
| `E_BAD_RESPONSE` | `crates/mosio/src/studio_host/proto.rs` |  |
| `E_BAD_SETTINGS` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_BARRIER_TIMEOUT` | `crates/mosio/src/inspect.rs` |  |
| `E_BASE_REQUIRED` | `crates/mosio/src/cli/run.rs` | write-file needs --base-tree or --base-rev (read the file and its tree token, then retry) |
| `E_BLENDER_CAMERA` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BLENDER_CRASHED` | `crates/mosio/src/blender/run.rs` | render ' |
| `E_BLENDER_GPU_UNAVAILABLE` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BLENDER_INCOMPLETE` | `crates/mosio/src/blender/run.rs` | render ' |
| `E_BLENDER_LAUNCH` | `crates/mosio/src/blender/mod.rs` |  |
| `E_BLENDER_MISSING` | `crates/mosio-telemetry/src/allow.rs` | no Blender found (MOSIO_BLENDER, $MOSIO_HOME/blender, PATH); run scripts/bootstrap-3d.sh |
| `E_BLENDER_OUTPUT` | `crates/mosio/src/blender/artifact.rs` | not a PNG |
| `E_BLENDER_PATH` | `crates/mosio/src/blender/frames.rs` | scene |
| `E_BLENDER_PROBE` | `crates/mosio/src/blender/mod.rs` | no probe output; stderr: |
| `E_BLENDER_PROTOCOL` | `crates/mosio/src/blender/frames.rs` | renderer reported frame |
| `E_BLENDER_RENDER` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BLENDER_SCENE_LOAD` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BLENDER_SCENE_SCRIPT` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BLENDER_TIMEOUT` | `apps/3d-playground/src/showcase.tsx` | render ' |
| `E_BLENDER_UNTRUSTED` | `crates/mosio/src/blender/run.rs` | render ' |
| `E_BLENDER_VERSION` | `crates/mosio-telemetry/src/allow.rs` |  |
| `E_BLENDER_VIEW` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BRIDGE` | `crates/mosio/src/studio_host/bridge.rs` |  |
| `E_BRIDGE_CLOSED` | `packages/player-react/src/components/stage.tsx` |  |
| `E_BROWSER_CRASHED` | `apps/studio/src/state/errors.ts` | browser connection closed (before |
| `E_BROWSER_LIBS` | `crates/mosio/src/chrome_libs.rs` |  |
| `E_BROWSER_MISMATCH` | `crates/mosio/src/main.rs` |  |
| `E_BROWSER_MISSING` | `crates/mosio/src/main.rs` |  |
| `E_BROWSER_SANDBOX_USERNS` | `apps/studio/src/state/errors.ts` |  |
| `E_BSCENE_BUILD` | `crates/mosio/src/adapters/blender_driver.py` |  |
| `E_BSCENE_LIMIT` | `crates/mosio/src/bscene/load.rs` |  |
| `E_BSCENE_MATERIAL` | `crates/mosio/src/bscene/load.rs` |  |
| `E_BSCENE_MODEL` | `crates/mosio/src/blender/run.rs` | model |
| `E_BSCENE_PARSE` | `crates/mosio/src/bscene/load.rs` |  |
| `E_BSCENE_READ` | `crates/mosio/src/bscene/load.rs` |  |
| `E_BSCENE_REF` | `crates/mosio/src/bscene/tests/mod.rs` |  |
| `E_BSCENE_RENDER` | `crates/mosio/src/bscene/tests/mod.rs` |  |
| `E_BSCENE_TIME` | `crates/mosio/src/bscene/tests/mod.rs` |  |
| `E_BSCENE_VALUE` | `crates/mosio/src/bscene/tests/load.rs` |  |
| `E_BSCENE_VERSION` | `crates/mosio/src/bscene/load.rs` |  |
| `E_BUSY` | `crates/mosio/src/studio_host/agent.rs` |  |
| `E_CACHE` | `crates/mosio/src/cache.rs` | bad digest |
| `E_CAMERA_BAD_SHOT` | `crates/mosio/src/runtime.js` |  |
| `E_CAMERA_OVERLAP` | `crates/mosio/src/runtime.js` |  |
| `E_CAMERA_UNKNOWN_TARGET` | `crates/mosio/src/runtime.js` |  |
| `E_CANCELLED` | `crates/mosio-agent/src/core.rs` | render ' |
| `E_CAPABILITY_UNAVAILABLE` | `crates/mosio/src/caps.rs` | the project needs a GPU (requires/renderer profile) but no GPU was found (no nvidia-smi de |
| `E_CAPABILITY_UNKNOWN` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_CAPTION_FONT` | `crates/mosio/src/captions.rs` | font name ' |
| `E_CAPTION_FORMAT` | `crates/mosio/src/project/check.rs` |  |
| `E_CAPTION_INDEX` | `crates/mosio/src/media_edit.rs` | no cue |
| `E_CAPTION_PARSE` | `crates/mosio/src/captions.rs` | timestamp |
| `E_CAPTION_PRESET` | `crates/mosio/src/captions.rs` |  |
| `E_CAPTION_RENDER` | `crates/mosio/src/captions.rs` |  |
| `E_CAPTION_STYLE` | `crates/mosio/src/captions.rs` |  |
| `E_CAPTION_TEXT` | `crates/mosio/src/media_edit.rs` | cue text is empty |
| `E_CAPTION_WORD` | `crates/mosio/src/adapters/mosio.js` |  |
| `E_CAPTION_WORDS` | `crates/mosio/src/captions.rs` | the word captions would generate a |
| `E_CAPTURE` | `crates/mosio/src/export/slice_enc.rs` | captured |
| `E_CAPTURE_MODE` | `crates/mosio/src/cli/render_cmds.rs` | canvas capture is experimental and lives on the canvas-experimental branch; use --capture  |
| `E_CDP` | `crates/mosio/src/cdp.rs` | no browserContextId |
| `E_CDP_TIMEOUT` | `crates/mosio-telemetry/src/allow.rs` |  |
| `E_CLIP_FRAMES` | `crates/mosio/src/media_edit.rs` | freeze needs frames > 0 |
| `E_CLIP_LABEL` | `crates/mosio/src/project/check.rs` |  |
| `E_CLIP_MISSING` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_CLIP_RANGE` | `crates/mosio/src/media_edit.rs` | trim would move ' |
| `E_CLONE_TARGET` | `crates/mosio/src/sync/fetch.rs` |  |
| `E_CLOUD` | `crates/mosio-agent/src/error.rs` |  |
| `E_CLOUD_BAD_ANSWER` | `crates/mosio/src/kit_cmd/remote.rs` | the cloud's answer has no document |
| `E_CLOUD_DOWNLOAD` | `crates/mosio/src/share.rs` | downloading the video answered HTTP |
| `E_CLOUD_MEDIA_FAILED` | `crates/mosio/src/media_upload.rs` | Mosio Cloud could not prepare |
| `E_CLOUD_NETWORK` | `crates/mosio/src/login.rs` | downloading a file failed: |
| `E_CLOUD_NO_OUTPUT` | `crates/mosio/src/share.rs` | the render finished but Mosio Cloud gave no download link; open the Studio link to get the |
| `E_CLOUD_RENDER_CANCELED` | `crates/mosio/src/share.rs` | the render |
| `E_CLOUD_RENDER_FAILED` | `crates/mosio/src/share.rs` |  |
| `E_CLOUD_TIMEOUT` | `crates/mosio/src/share.rs` | the render |
| `E_CLOUD_UPLOAD` | `crates/mosio/src/login.rs` | sending the file to the storage failed: |
| `E_COLOR_UNSUPPORTED` | `crates/mosio/src/artifact.rs` |  |
| `E_CONFIRM_REQUIRED` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_CONTENT_TYPE` | `packages/protocol/src/schema.ts` |  |
| `E_CORE` | `crates/mosio-agent/src/core.rs` |  |
| `E_CORE_OUTPUT_TOO_LARGE` | `crates/mosio/src/studio_host/core.rs` |  |
| `E_CORE_OVERRIDE_DISABLED` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_CORE_SPAWN` | `crates/mosio/src/studio_host/core.rs` |  |
| `E_COVERED_TEXT` | `crates/mosio/src/inspect/inspector.js` |  |
| `E_CROSS_ORIGIN` | `crates/mosio/src/studio_host/preview.rs` |  |
| `E_CUTOUT_FORMAT` | `crates/mosio/src/cutout/helper.rs` | this FFmpeg build has no libvpx-vp9 encoder, so a WebM with alpha cannot be written (use - |
| `E_CUTOUT_INFER` | `crates/mosio/src/cutout/helper.rs` | cannot locate the running mosio executable |
| `E_CUTOUT_MEMORY` | `crates/mosio/src/cutout/run.rs` | model |
| `E_CUTOUT_MODEL_HASH` | `crates/mosio/src/cutout/toolchain.rs` |  |
| `E_CUTOUT_MODEL_MISSING` | `crates/mosio/src/cutout/toolchain.rs` | cannot write |
| `E_CUTOUT_OFFLINE` | `crates/mosio/src/cutout/toolchain.rs` | cannot run curl: |
| `E_CUTOUT_PARAM` | `crates/mosio/src/cutout/helper.rs` | --feather must be 0..=32 |
| `E_CUTOUT_RUNTIME` | `crates/mosio/src/cutout/toolchain.rs` | toolchain.lock.json cutout entry is missing |
| `E_DAEMON` | `crates/mosio/src/daemon.rs` | no identity |
| `E_DISK_FULL` | `crates/mosio/src/media_edit.rs` | importing |
| `E_DUPLICATE_CLIP` | `crates/mosio/src/project/check.rs` |  |
| `E_DUPLICATE_ID` | `crates/mosio/src/compile.rs` |  |
| `E_DUPLICATE_REQUEST` | `crates/mosio/src/studio_host/rpc.rs` |  |
| `E_DUPLICATE_SCENE` | `crates/mosio/src/project/check.rs` |  |
| `E_DURATION` | `crates/mosio/src/scene_edit.rs` | ' |
| `E_EDIT_STYLE` | `crates/mosio/src/revision/edit.rs` | invalid property or value |
| `E_EDIT_TEXT` | `apps/studio/src/state/errors.ts` | --runs must be a JSON array of strings |
| `E_EDIT_TEXT_STRUCTURE` | `apps/studio/src/state/errors.ts` | element |
| `E_ENCODE` | `crates/mosio-telemetry/src/allow.rs` | the VP9 encoder stopped: |
| `E_ENCODER` | `crates/mosio/src/encode.rs` | --encoder is libx264, auto, nvenc, vaapi, qsv or videotoolbox, not |
| `E_ENCODING` | `crates/mosio/src/editfile.rs` |  |
| `E_ENGINE` | `crates/mosio/src/cli/engine.rs` | $MOSIO_ENGINE must be chromium, mnext or auto, not |
| `E_ENGINE_FAILED` | `crates/mosio/src/cli/engine.rs` |  |
| `E_ENGINE_MISSING` | `crates/mosio/src/cli/engine.rs` | --engine mnext needs the mnext program: name it in $MOSIO_MNEXT or put it next to the mosi |
| `E_ENGINE_REFUSED` | `crates/mosio/src/cli/engine.rs` |  |
| `E_EXISTS` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_EXTENSION_NAME` | `crates/mosio/src/project/check.rs` |  |
| `E_FADE` | `crates/mosio/src/project/check.rs` |  |
| `E_FETCH` | `crates/mosio/src/normalize/fetch.rs` | could not download |
| `E_FFMPEG_MISSING` | `crates/mosio/src/captions.rs` | ffmpeg not runnable |
| `E_FIT` | `crates/mosio/src/project/check.rs` |  |
| `E_FOCUS_INVALID` | `crates/mosio/src/focus.rs` |  |
| `E_FOCUS_WRITE` | `crates/mosio/src/studio_host/hostfs.rs` |  |
| `E_FONT_FALLBACK` | `crates/mosio/src/hyperframes.rs` |  |
| `E_FONT_LOAD` | `crates/mosio/src/runtime.js` |  |
| `E_FORBIDDEN` | `crates/mosio-agent/src/api.rs` |  |
| `E_FORMAT_FIELD` | `crates/mosio/src/project/check.rs` |  |
| `E_FORMAT_VERSION` | `crates/mosio/src/project/check.rs` | mosio.json is format |
| `E_FPS` | `crates/mosio/src/project/check.rs` | the fps denominator must be > 0 |
| `E_FPS_AMBIGUOUS` | `crates/mosio/src/project/mod.rs` | fps |
| `E_FPS_UNSUPPORTED` | `crates/mosio/src/project/check.rs` |  |
| `E_FRAME` | `packages/protocol/src/time.ts` |  |
| `E_FRAMES_LIMIT` | `crates/mosio/src/project/check.rs` |  |
| `E_FRAME_RANGE` | `crates/mosio/src/cli/frame_spec.rs` | empty range |
| `E_FSCK_BLOB_CORRUPT` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_BLOB_MISSING` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_CHUNK_CORRUPT` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_CHUNK_MISSING` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_HEAD` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_LOG` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_MIGRATION` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_PACK_CORRUPT` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_PACK_MISSING` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_PARENT_MISSING` | `crates/mosio/src/fsck/records.rs` |  |
| `E_FSCK_REF` | `crates/mosio/src/fsck/scan.rs` |  |
| `E_FSCK_REMOTE_BLOB_CORRUPT` | `crates/mosio/src/sync/fsck.rs` |  |
| `E_FSCK_REMOTE_BLOB_MISSING` | `crates/mosio/src/sync/fsck.rs` |  |
| `E_FSCK_REMOTE_CHUNK_CORRUPT` | `crates/mosio/src/sync/fsck.rs` |  |
| `E_FSCK_REMOTE_CHUNK_MISSING` | `crates/mosio/src/sync/fsck.rs` |  |
| `E_FSCK_REMOTE_REV` | `crates/mosio/src/sync/fsck.rs` |  |
| `E_FSCK_REMOTE_TREE` | `crates/mosio/src/sync/fsck.rs` |  |
| `E_FSCK_REV_ID` | `crates/mosio/src/fsck/records.rs` |  |
| `E_FSCK_REV_PATH` | `crates/mosio/src/fsck/records.rs` |  |
| `E_FSCK_REV_TREE` | `crates/mosio/src/fsck/records.rs` |  |
| `E_FSCK_REV_UNREADABLE` | `crates/mosio/src/fsck/records.rs` |  |
| `E_FSCK_TREE` | `crates/mosio/src/fsck/records.rs` |  |
| `E_GC_DAMAGED` | `crates/mosio/src/fsck/gc.rs` | the store has |
| `E_GIT_AUTHOR_MAP` | `crates/mosio/src/git_bridge/exporter.rs` | cannot read |
| `E_GIT_BLOB_TOO_LARGE` | `crates/mosio/src/git_bridge/git.rs` | object |
| `E_GIT_DISABLED` | `crates/mosio/src/main.rs` | this mosio was built without the git-bridge cargo feature |
| `E_GIT_EXPORT_BLOB` | `crates/mosio/src/git_bridge/exporter.rs` |  |
| `E_GIT_EXPORT_DIR` | `crates/mosio/src/git_bridge/exporter.rs` | .git/mosio/export.json is damaged |
| `E_GIT_EXPORT_PATH` | `crates/mosio/src/git_bridge/exporter.rs` | the project has a file named |
| `E_GIT_EXPORT_REVISION` | `crates/mosio/src/git_bridge/exporter.rs` | revision |
| `E_GIT_EXPORT_SETTINGS` | `crates/mosio/src/git_bridge/to_git.rs` | this repository was exported with |
| `E_GIT_FAILED` | `crates/mosio/src/git_bridge/exporter.rs` | cannot write |
| `E_GIT_IMPORT_BLOB` | `crates/mosio/src/git_bridge/importer.rs` |  |
| `E_GIT_INLINE_CAP` | `crates/mosio/src/git_bridge/exporter.rs` |  |
| `E_GIT_MAP` | `crates/mosio/src/git_bridge/importer.rs` | .mosio/git-map.json is not a git map |
| `E_GIT_MEDIA` | `crates/mosio/src/git_bridge/mod.rs` | --media is lfs, exclude or inline (got |
| `E_GIT_MISSING` | `crates/mosio/src/git_bridge/from_git.rs` | cannot run git |
| `E_GIT_NOT_A_REPO` | `crates/mosio/src/git_bridge/from_git.rs` |  |
| `E_GIT_REF_UNKNOWN` | `crates/mosio/src/git_bridge/to_git.rs` | there is no take or tag named |
| `E_GLTF_EXTENSION_UNSUPPORTED` | `crates/mosio/src/gltf.rs` |  |
| `E_GLTF_PARSE` | `crates/mosio/src/cli/commands.rs` | GLB version |
| `E_GLTF_PATH` | `crates/mosio/src/gltf.rs` |  |
| `E_GL_ADAPTER` | `crates/mosio/src/cli/engine.rs` | MNEXT_GL_ADAPTER is set and mnext did not say which card it would use: |
| `E_GPU_CONTEXT_LOST` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_GPU_FALLBACK` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_GRADE` | `crates/mosio/src/project/check.rs` |  |
| `E_HOST` | `crates/mosio/src/studio_host/agent.rs` |  |
| `E_HTTP_404` | `apps/studio/src/state/controller.ts` |  |
| `E_HUB_CONFIG` | `crates/mosio/src/hub_cloud.rs` | invalid Cloud issuer |
| `E_HUB_FORBIDDEN` | `crates/mosio/src/hub_render.rs` |  |
| `E_HUB_INVALID` | `crates/mosio/src/hub_review.rs` |  |
| `E_HUB_NOT_FOUND` | `crates/mosio/src/hub_projects.rs` |  |
| `E_HUB_QUOTA` | `crates/mosio/src/hub_presign.rs` | this video already has |
| `E_HUB_RATE` | `crates/mosio/src/hub_review.rs` |  |
| `E_IDEMPOTENCY_CONFLICT` | `crates/mosio/src/revision/store.rs` | key ' |
| `E_IDEMPOTENCY_KEY` | `crates/mosio/src/revision/model.rs` | the key must be 8 to 128 characters of letters, digits, '.', '_', ':' or '-' |
| `E_IMPORT` | `crates/mosio/src/hyperframes.rs` | cannot open |
| `E_INIT` | `crates/mosio/src/cli/commands.rs` | the generated manifest is invalid (check width, height and fps) |
| `E_INTERNAL` | `apps/studio/src/code/session.ts` | no random bytes |
| `E_INVALID_ARGUMENT` | `crates/mosio-agent/src/api.rs` | --args is not JSON: |
| `E_IO` | `crates/mosio-agent/src/error.rs` | keeping an early frame |
| `E_JAIL_UNSUPPORTED` | `crates/mosio-agent/src/jail.rs` | the jail bridges are Linux-only |
| `E_KIT` | `crates/mosio-agent/src/direct.rs` |  |
| `E_KIT3D` | `scripts/kit3d.mjs` |  |
| `E_KIT_CONFLICT` | `crates/mosio/src/kit_cmd/remote.rs` | the Kit is at |
| `E_KIT_DASHBOARD_ONLY` | `crates/mosio/src/kit_cmd/mod.rs` | duplicating a Kit is a person's action in the dashboard; open |
| `E_KIT_EASE` | `primitives/3d/shared/mosio-kit-3d.js` |  |
| `E_KIT_EXISTS` | `crates/mosio/src/kit_cmd/init.rs` |  |
| `E_KIT_FILE` | `crates/mosio/src/kit_cmd/library.rs` | the files of this Kit are too many or too large to copy (at most |
| `E_KIT_FILE_HASH` | `crates/mosio/src/kit_cmd/remote.rs` |  |
| `E_KIT_FONT` | `crates/mosio/src/kit_cmd/fonts.rs` | Google Fonts has no usable |
| `E_KIT_INVALID` | `crates/mosio/src/kit_cmd/library.rs` | the cloud refused the document: |
| `E_KIT_LIBRARY` | `crates/mosio/src/kit_cmd/init.rs` | cannot create |
| `E_KIT_LOCAL_CHANGES` | `crates/mosio/src/kit_cmd/remote.rs` | kit/kit.md was not pulled from the cloud, so there is nothing to merge it with; move it aw |
| `E_KIT_LOCK` | `crates/mosio/src/kit_cmd/local.rs` |  |
| `E_KIT_LOGIN` | `crates/mosio/src/kit_cmd/remote.rs` | `mosio kit |
| `E_KIT_MERGE_CONFLICT` | `crates/mosio/src/kit_cmd/remote.rs` | your edits and r |
| `E_KIT_NAME` | `crates/mosio/src/kit_cmd/init.rs` | a Kit name is 1 to 80 characters on one line |
| `E_KIT_NONE_NAMED` | `crates/mosio/src/kit_cmd/mod.rs` | name a Kit to use: `mosio kit use NAME` (`mosio kit list` shows your Kits) or a path; `mos |
| `E_KIT_NOT_A_PROJECT` | `crates/mosio/src/kit_cmd/local.rs` | mosio.json is missing |
| `E_KIT_NOT_FOUND` | `crates/mosio/src/kit_cmd/library.rs` | no Kit |
| `E_KIT_NOT_PULLED` | `crates/mosio/src/kit_cmd/remote.rs` | this Kit is not linked to Mosio Cloud (no kit/kit.lock.json); `mosio kit push` creates it  |
| `E_KIT_NO_BASE` | `crates/mosio/src/kit_cmd/remote.rs` |  |
| `E_KIT_NO_COLORS` | `crates/mosio/src/kit_cmd/mod.rs` | kit/kit.md has no colors.primary, so there is no theme to write |
| `E_KIT_OPTION` | `primitives/3d/shared/mosio-kit-3d.js` |  |
| `E_KIT_OVERLAP` | `primitives/3d/shared/mosio-kit-3d.js` |  |
| `E_KIT_PART` | `primitives/3d/shared/mosio-kit-3d.js` |  |
| `E_KIT_TEMPLATE` | `crates/mosio/src/kit_cmd/init.rs` | no template |
| `E_KIT_TOKEN` | `primitives/3d/shared/mosio-kit-3d.js` |  |
| `E_LIBRARY_MISSING` | `crates/mosio/src/libstore.rs` |  |
| `E_LIBRARY_PIN` | `crates/mosio/src/project/check.rs` |  |
| `E_LOCKED` | `crates/mosio/src/revision/migrate.rs` | another mosio process holds the project lock; try again |
| `E_LOCK_NOT_FOUND` | `crates/mosio/src/doctor.rs` | cannot locate the running mosio executable (pass --lock) |
| `E_LOCK_PATH` | `crates/mosio/src/cutout/toolchain.rs` | the cutout runtime name and version must be plain names |
| `E_LOGIN_DENIED` | `crates/mosio/src/login.rs` | the sign-in was denied on the approval page |
| `E_LOGIN_DEVICE` | `crates/mosio/src/login.rs` | the device authorization request was refused (HTTP |
| `E_LOGIN_EXPIRED` | `crates/mosio/src/login.rs` | the code expired before it was approved; run `mosio login` again |
| `E_LOGIN_INSECURE` | `crates/mosio/src/login.rs` |  |
| `E_LOGIN_METADATA` | `crates/mosio/src/hub_cloud.rs` | --hub must be an HTTPS origin |
| `E_LOGIN_NETWORK` | `crates/mosio/src/login.rs` |  |
| `E_LOGIN_STORE` | `crates/mosio/src/login.rs` | no HOME or XDG_CONFIG_HOME to keep the credentials in |
| `E_LOGIN_TOKEN` | `crates/mosio/src/login.rs` | the token response has no access_token |
| `E_LOGIN_UNSUPPORTED` | `crates/mosio/src/login.rs` |  |
| `E_MANIFEST` | `crates/mosio/src/cli/commands.rs` | parsing |
| `E_MARKERS_INVALID` | `crates/mosio/src/beats.rs` | extensions. |
| `E_MCP_AGENT_MISSING` | `crates/mosio/src/mcp/commands.rs` | `mosio-agent` was not found next to mosio or in $MOSIO_AGENT_BIN; build it with `cargo bui |
| `E_MCP_AGENT_START` | `crates/mosio-telemetry/src/allow.rs` | cannot start mosio-agent |
| `E_MCP_BACKUP` | `crates/mosio/src/mcp/skills.rs` | cannot back up |
| `E_MCP_CONFIG` | `crates/mosio/src/mcp/config.rs` | `mcpServers` in |
| `E_MCP_CONFLICT` | `crates/mosio/src/mcp/skills.rs` |  |
| `E_MCP_ROOT` | `crates/mosio-agent/src/direct.rs` | refusing |
| `E_MCP_SKILL` | `crates/mosio/src/mcp/skills.rs` |  |
| `E_MCP_SKILL_LOCKED` | `crates/mosio/src/mcp/skills.rs` | another mosio mcp install or uninstall is changing |
| `E_MEDIA` | `crates/mosio/src/studio_host/engine/media.rs` |  |
| `E_MEDIA_CORRUPT` | `crates/mosio/src/cutout/run.rs` | no frame index for |
| `E_MEDIA_DECODE` | `crates/mosio/src/audio.rs` | footage ended early in the fast path ( |
| `E_MEDIA_HDR_UNSUPPORTED` | `crates/mosio/src/hybrid/timeline.rs` | clip ' |
| `E_MEDIA_MISSING` | `crates/mosio/src/media.rs` |  |
| `E_MEDIA_NO_AUDIO` | `crates/mosio-tools/src/direct.rs` | no audio stream |
| `E_MEDIA_NO_STREAMS` | `crates/mosio/src/media.rs` |  |
| `E_MEDIA_NO_VIDEO` | `crates/mosio/src/cutout/run.rs` | clip ' |
| `E_MEDIA_OUT` | `crates/mosio/src/media.rs` | cannot create |
| `E_MEDIA_PLACEHOLDER` | `crates/mosio/src/placeholder.rs` |  |
| `E_MEDIA_SEEK` | `crates/mosio/src/media.rs` | expected source frame |
| `E_MEDIA_SEEK_TIMEOUT` | `packages/player/src/providers/media.ts` |  |
| `E_MEDIA_TIMEOUT` | `crates/mosio-telemetry/src/allow.rs` |  |
| `E_MEDIA_TIMESTAMP` | `crates/mosio/src/media.rs` | decoded pts |
| `E_MEDIA_TOO_LARGE` | `crates/mosio/src/media_edit.rs` | the file is |
| `E_MEDIA_UNSUPPORTED` | `crates/mosio/src/audio.rs` | video is |
| `E_MERGE_CONFLICT` | `crates/mosio/src/merge/mod.rs` |  |
| `E_MERGE_NO_REVISION` | `crates/mosio/src/merge/mod.rs` | the project has no revision yet; commit first (mosio commit) |
| `E_MERGE_RESOLVE` | `crates/mosio/src/merge/mod.rs` | --resolve |
| `E_MERGE_TOO_BIG` | `crates/mosio/src/main.rs` |  |
| `E_MERGE_UNRELATED` | `crates/mosio/src/merge/mod.rs` |  |
| `E_METHOD` | `crates/mosio/src/studio_host/agent.rs` |  |
| `E_MIGRATE` | `crates/mosio/src/cli/commands.rs` | the migrated manifest is not valid format 1 |
| `E_MIGRATE_RECORD` | `crates/mosio/src/migrate2.rs` | revision record(s) |
| `E_MODEL` | `crates/mosio/src/revision/model.rs` | the model id must be 1 to |
| `E_MODEL_DIR` | `crates/mosio/src/models.rs` | cannot find a cache directory; set MOSIO_MODELS_DIR |
| `E_MODEL_DOWNLOAD` | `crates/mosio/src/models.rs` | MOSIO_OFFLINE is set, so |
| `E_MODEL_HASH` | `crates/mosio/src/models.rs` | the downloaded file has sha256 |
| `E_MODEL_MISSING` | `crates/mosio/src/models.rs` | speech model |
| `E_MODEL_UNKNOWN` | `crates/mosio/src/models.rs` | no model named |
| `E_MOSIO_COUNTER` | `crates/mosio/src/adapters/mosio.js` |  |
| `E_MOSIO_GSAP` | `crates/mosio/src/adapters/mosio.js` |  |
| `E_MOSIO_TARGET` | `crates/mosio/src/adapters/mosio.js` |  |
| `E_MOSIO_TOO_OLD` | `crates/mosio/src/project/mod.rs` | this project needs mosio >= |
| `E_MOTION_BLUR` | `crates/mosio/src/motion_blur.rs` | bad motion blur settings |
| `E_MUX` | `crates/mosio/src/encode.rs` |  |
| `E_NESTED` | `scripts/gen-proto-goldens.mjs` |  |
| `E_NONDETERMINISTIC` | `crates/mosio/src/canary.rs` |  |
| `E_NOTES` | `crates/mosio/src/studio_host/engine/notes.rs` |  |
| `E_NOTES_DIRTY` | `apps/studio/src/notes/store.ts` | the project has uncommitted changes outside the notes; commit them first (mosio commit), s |
| `E_NOTES_FORMAT` | `crates/mosio/src/notes/mod.rs` |  |
| `E_NOTES_LIMIT` | `crates/mosio/src/notes/mod.rs` | the notes document would be |
| `E_NOTES_NO_REVISION` | `apps/studio/src/state/errors.ts` | the project has no revision yet; make a first commit (mosio commit) before adding notes, s |
| `E_NOTES_READ` | `crates/mosio/src/notes/mod.rs` |  |
| `E_NOTES_SCHEMA` | `crates/mosio/src/notes/mod.rs` |  |
| `E_NOTE_CAPTURE` | `crates/mosio/src/notes/cli.rs` | no staged capture |
| `E_NOTE_CAPTURE_STATE` | `crates/mosio/src/notes/cli.rs` | note |
| `E_NOTE_CLOSED` | `crates/mosio/src/notes/ops.rs` | note |
| `E_NOTE_DELETE` | `crates/mosio/src/notes/ops.rs` | note |
| `E_NOTE_DRAWING` | `crates/mosio/src/notes/cli.rs` | --drawings is not JSON: |
| `E_NOTE_EXISTS` | `crates/mosio/src/notes/ops.rs` | there is already a note |
| `E_NOTE_KIND` | `crates/mosio/src/notes/ops.rs` | a kind is one of |
| `E_NOTE_LABEL` | `crates/mosio/src/notes/ops.rs` | a label is 1 to |
| `E_NOTE_NOT_FOUND` | `crates/mosio/src/notes/mod.rs` | no note |
| `E_NOTE_OPEN` | `crates/mosio/src/notes/ops.rs` | note |
| `E_NOTE_RESTORE` | `crates/mosio/src/notes/cli.rs` | --note is not JSON: |
| `E_NOTE_REVISION` | `crates/mosio/src/notes/ops.rs` |  |
| `E_NOTE_SHAPE` | `crates/mosio/src/notes/cli.rs` | --shape is not a point, box, arrow or stroke: |
| `E_NOTE_STATUS` | `crates/mosio/src/notes/mod.rs` | status must be open, resolved or wont-fix (got |
| `E_NOTE_TEXT` | `crates/mosio/src/notes/ops.rs` | the text is empty |
| `E_NOTE_TIME` | `crates/mosio/src/notes/cli.rs` | give --frame or --time |
| `E_NOT_A_PROJECT` | `crates/mosio-agent/src/direct.rs` | mosio.json is missing or invalid |
| `E_NOT_FOUND` | `apps/playground/src/lib/engine.ts` |  |
| `E_NOT_HYBRID` | `crates/mosio/src/media_cli.rs` | project has no media tracks or captions (use mosio preview) |
| `E_NOT_LOADED` | `packages/player/src/interaction/controller.ts` |  |
| `E_NOT_LOGGED_IN` | `crates/mosio-agent/src/error.rs` | not signed in to Mosio Cloud; run `mosio login` first, or set MOSIO_API_KEY (agents/CI) |
| `E_NOT_OPEN` | `crates/mosio/src/studio_host/hosterr.rs` |  |
| `E_NO_3D_STAGE` | `crates/mosio/src/inspect3d.rs` | scene ' |
| `E_NO_INDEX` | `crates/mosio/src/cloudrun/project.rs` |  |
| `E_NO_PORT` | `crates/mosio/src/studio_host/bridge.rs` | no free port in |
| `E_NO_PROJECT` | `crates/mosio/src/normalize/mod.rs` |  |
| `E_NO_SCENES` | `crates/mosio/src/project/check.rs` |  |
| `E_OFF_CANVAS` | `crates/mosio/src/inspect.rs` |  |
| `E_OPACITY` | `crates/mosio/src/project/check.rs` |  |
| `E_OPEN` | `crates/mosio/src/studio_host/mod.rs` |  |
| `E_ORIGIN` | `crates/mosio/src/studio_host/agent.rs` |  |
| `E_OTHER` | `scripts/gen-proto-goldens.mjs` |  |
| `E_OUTPUT` | `crates/mosio/src/cli/engine.rs` | cannot create the output directory |
| `E_OUTPUT_FORMAT` | `crates/mosio/src/encode.rs` | output preset ' |
| `E_OUTSIDE_WORKSPACE` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_OVERRIDES3D_ID` | `crates/mosio/src/overrides3d.rs` |  |
| `E_OVERRIDES3D_JSON` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_OVERRIDES3D_SCENE` | `crates/mosio/src/overrides3d.rs` | scene |
| `E_OVERRIDES3D_UNKNOWN_ID` | `crates/mosio/src/adapters/mosio-three.js` |  |
| `E_OVERRIDES3D_VALUE` | `crates/mosio/src/overrides3d.rs` |  |
| `E_PANIC` | `crates/mosio-telemetry/src/allow.rs` | mnext stdout reader |
| `E_PARAMS` | `crates/mosio/src/editfile.rs` |  |
| `E_PARAM_SCHEMA` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_PARAM_UNKNOWN` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_PARAM_VALUE` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_PATH` | `crates/mosio/src/artifact.rs` | ' |
| `E_PATH_DENIED` | `crates/mosio-agent/src/core.rs` |  |
| `E_PATH_TOO_LONG` | `crates/mosio/src/lifecycle.rs` |  |
| `E_PERMISSION_DENIED` | `crates/mosio-agent/src/error.rs` |  |
| `E_PORT_BUSY` | `crates/mosio/src/studio_host/mod.rs` |  |
| `E_PRESET` | `crates/mosio/src/encode.rs` | output preset ' |
| `E_PREVIEW` | `packages/player/src/player.ts` |  |
| `E_PREVIEW_AGENT` | `apps/studio/src/host/browser-check-driver.ts` |  |
| `E_PREVIEW_CAPTURE` | `crates/mosio/src/studio_host/preview/agent.js` |  |
| `E_PREVIEW_GONE` | `apps/studio/src/host/cloud-lifecycle.ts` |  |
| `E_PREVIEW_HUNG` | `packages/player-react/src/components/stage.tsx` |  |
| `E_PREVIEW_ISOLATION` | `apps/studio/src/host/browser-check-driver.ts` |  |
| `E_PREVIEW_LIMIT` | `crates/mosio/src/studio_host/preview/agent.js` |  |
| `E_PREVIEW_RELOADED` | `packages/player-react/src/components/stage.tsx` |  |
| `E_PREVIEW_RUNTIME` | `crates/mosio/src/studio_host/preview/agent.js` |  |
| `E_PREVIEW_TIMEOUT` | `apps/studio/src/host/browser-check-driver.ts` |  |
| `E_PREVIEW_UNAVAILABLE` | `apps/studio/src/host/browser-check-driver.ts` |  |
| `E_PREVIEW_UNSUPPORTED` | `crates/mosio/src/studio_host/preview/agent.js` |  |
| `E_PRIM` | `scripts/prim.mjs` |  |
| `E_PRIM_ITEM` | `primitives/animated-gradient-text/animated-gradient-text.js` |  |
| `E_PRIM_MOUNT` | `primitives/animated-gradient-text/animated-gradient-text.js` |  |
| `E_PRIM_PART` | `primitives/animated-gradient-text/animated-gradient-text.js` |  |
| `E_PRIM_SPLIT` | `primitives/example/shared/mosio-prims.js` |  |
| `E_PRIM_TARGET` | `primitives/animated-gradient-text/animated-gradient-text.js` |  |
| `E_PRIM_TIMELINE` | `primitives/example/shared/mosio-prims.js` |  |
| `E_PRIM_VAR` | `primitives/arrow-draw/arrow-draw.js` |  |
| `E_PROJECT` | `crates/mosio/src/blender/mod.rs` |  |
| `E_PROJECT_EXISTS` | `crates/mosio/src/cli/commands.rs` |  |
| `E_PROJECT_LOCKED` | `crates/mosio-agent/src/core.rs` | another mosio process has held |
| `E_PROMPT` | `crates/mosio/src/revision/model.rs` | at most |
| `E_PROTOCOL_VERSION` | `crates/mosio-agent/src/acp.rs` |  |
| `E_PROVIDER_ERROR` | `crates/mosio-agent/src/error.rs` |  |
| `E_PROVIDER_EXITED` | `crates/mosio-agent/src/error.rs` |  |
| `E_PROVIDER_PROTOCOL` | `crates/mosio-agent/src/error.rs` |  |
| `E_PROVIDER_SPAWN` | `crates/mosio-agent/src/error.rs` |  |
| `E_PROVIDER_UNAVAILABLE` | `crates/mosio-agent/src/error.rs` |  |
| `E_PROXY_EXPORT` | `crates/mosio/src/cli/render_cmds.rs` | --render-quality proxy is for previews; export always uses final render artifacts |
| `E_PUBLISH` | `crates/mosio/src/lifecycle.rs` |  |
| `E_PULL_MEDIA` | `crates/mosio/src/share.rs` | downloading |
| `E_PULL_NO_LINK` | `crates/mosio/src/share.rs` | this project is not linked to a video in Mosio Cloud ( |
| `E_PULL_WRITE` | `crates/mosio/src/share.rs` | cannot create |
| `E_QUALITY` | `crates/mosio/src/cli/render_quality.rs` | --quality (or $MOSIO_QUALITY) must be fast or high, not |
| `E_QUARANTINE` | `crates/mosio/src/revision/migrate.rs` | a migration is in progress (.mosio/revs/MIGRATING); run any mosio command to finish it fir |
| `E_RANGE` | `crates/mosio/src/cli/render_cmds.rs` | --start and --end are seconds from the start of the video (0 or more) |
| `E_RANGE_UNSUPPORTED` | `crates/mosio/src/cli/render_cmds.rs` | --start/--end render Chromium scenes with audio (the audio list or audio tracks); this pro |
| `E_RATE` | `crates/mosio/src/studio_host/preview.rs` |  |
| `E_RATIONAL` | `crates/mosio/src/media.rs` | denominator |
| `E_REFLOG_SELECTOR` | `crates/mosio/src/refs.rs` |  |
| `E_REF_NAME` | `crates/mosio/src/refs.rs` |  |
| `E_REGISTRY_ADD` | `crates/mosio/src/registry.rs` | the project would no longer be valid |
| `E_REGISTRY_ARGS` | `crates/mosio/src/cli/commands.rs` | --dry-run and --weights are available for fonts only |
| `E_REGISTRY_BACKGROUND` | `crates/mosio/src/registry.rs` |  |
| `E_REGISTRY_BUILD_AUTHOR` | `crates/mosio/src/regbuild/mod.rs` |  |
| `E_REGISTRY_BUILD_DEPENDENCY` | `crates/mosio/src/regbuild/mod.rs` |  |
| `E_REGISTRY_BUILD_DUPLICATE` | `crates/mosio/src/regbuild/build.rs` |  |
| `E_REGISTRY_BUILD_LICENSE` | `crates/mosio/src/regbuild/mod.rs` |  |
| `E_REGISTRY_BUILD_NAME` | `crates/mosio/src/regbuild/build.rs` |  |
| `E_REGISTRY_BUILD_NAMESPACE` | `crates/mosio/src/regbuild/source.rs` |  |
| `E_REGISTRY_BUILD_NETWORK` | `crates/mosio/src/regbuild/mod.rs` |  |
| `E_REGISTRY_BUILD_PATH` | `crates/mosio/src/regbuild/source.rs` | cannot read |
| `E_REGISTRY_BUILD_SIZE` | `crates/mosio/src/regbuild/build.rs` |  |
| `E_REGISTRY_BUILD_SOURCE` | `crates/mosio/src/regbuild/build.rs` |  |
| `E_REGISTRY_CATEGORY` | `crates/mosio/src/registry.rs` | no category |
| `E_REGISTRY_CONFIG` | `crates/mosio/src/regbuild/validate.rs` | only https:// registries are read; |
| `E_REGISTRY_CONFIRM` | `crates/mosio/src/regpublish.rs` | check the file list above and publish with --yes (or answer yes at a terminal); nothing wa |
| `E_REGISTRY_DEPENDENCY` | `crates/mosio/src/regns/font.rs` | two font items ship different bytes for |
| `E_REGISTRY_ENV` | `crates/mosio/src/regns/mod.rs` | a header of |
| `E_REGISTRY_EXTERNAL` | `crates/mosio/src/hyperframes.rs` | the item loads scripts from the network ( |
| `E_REGISTRY_FETCH` | `crates/mosio/src/registry.rs` | cannot run |
| `E_REGISTRY_FILETYPE` | `crates/mosio/src/regbuild/publish.rs` |  |
| `E_REGISTRY_FORMAT` | `crates/mosio/src/regbuild/build.rs` | registry.json is not JSON ( |
| `E_REGISTRY_HANDLE` | `crates/mosio/src/regpublish.rs` | you already have the handle @ |
| `E_REGISTRY_HANDLE_REQUIRED` | `crates/mosio/src/regpublish.rs` | you have no handle yet; run again with --handle NAME to claim one (lowercase letters, digi |
| `E_REGISTRY_HASH` | `crates/mosio/src/regbuild/validate.rs` | the installed pack does not match the lock; remove |
| `E_REGISTRY_HOME` | `crates/mosio/src/regskill.rs` | no home directory (HOME / USERPROFILE); cannot find the global skills folder |
| `E_REGISTRY_ID` | `crates/mosio/src/regns/get.rs` | --as is @yourhandle/new-name |
| `E_REGISTRY_ITEM` | `crates/mosio/src/hyperframes.rs` | the item has no <template> sub-composition |
| `E_REGISTRY_LICENSE` | `crates/mosio/src/regbuild/validate.rs` | a skill needs a licence: add `license: MIT` (an SPDX id) to the SKILL.md front matter or p |
| `E_REGISTRY_LINEAGE` | `crates/mosio/src/regpublish.rs` |  |
| `E_REGISTRY_LOCK` | `crates/mosio/src/registry.rs` | toolchain.lock.json has no registry block |
| `E_REGISTRY_NAME` | `crates/mosio/src/regbuild/publish.rs` |  |
| `E_REGISTRY_NAMESPACE` | `crates/mosio/src/regns/mod.rs` | no namespace |
| `E_REGISTRY_NOT_A_PROJECT` | `crates/mosio/src/regns/add.rs` | cannot read the current directory |
| `E_REGISTRY_NOT_FOUND` | `crates/mosio/src/cli/commands.rs` | the older pack is not available ( |
| `E_REGISTRY_NOT_INSTALLED` | `crates/mosio/src/registry.rs` | the registry pack is not installed and MOSIO_NO_FETCH=1 turns the automatic download off;  |
| `E_REGISTRY_OFFLINE` | `crates/mosio/src/registry.rs` | downloading |
| `E_REGISTRY_PAGE` | `crates/mosio/src/registry.rs` | page |
| `E_REGISTRY_PATH` | `crates/mosio/src/regns/item.rs` |  |
| `E_REGISTRY_PUBLISH_TARGET` | `crates/mosio/src/regpublish.rs` | the source has no item named |
| `E_REGISTRY_QUERY` | `crates/mosio/src/registry.rs` | give some words to search for (e.g. 'glitch text'); `registry list` pages the whole catalo |
| `E_REGISTRY_REVOKED` | `crates/mosio/src/regns/directory.rs` | revoked in the community directory; not searched |
| `E_REGISTRY_SCENE` | `crates/mosio/src/registry.rs` | scene ids use a-z, 0-9, - and _ (got |
| `E_REGISTRY_SIZE` | `crates/mosio/src/regbuild/publish.rs` | the item is |
| `E_REGISTRY_SNAPSHOT` | `crates/mosio/src/regns/get.rs` |  |
| `E_REGISTRY_SOURCE` | `crates/mosio/src/regpublish.rs` | say where the skill comes from: --source https://... (or `source:` in the SKILL.md front m |
| `E_REGISTRY_STATUS` | `crates/mosio/src/regpublish.rs` | @ |
| `E_REGISTRY_TARGET_EXISTS` | `crates/mosio/src/regns/add.rs` |  |
| `E_REGISTRY_TRUST` | `crates/mosio/src/regbuild/publish.rs` |  |
| `E_REGISTRY_TYPE` | `crates/mosio/src/regbuild/publish.rs` | only a recipe is pinned in a project; read |
| `E_REGISTRY_UNSAFE_FILE` | `crates/mosio/src/regns/net.rs` |  |
| `E_REGISTRY_UPLOAD` | `crates/mosio/src/login.rs` | uploading to the storage failed: |
| `E_REGISTRY_VALIDATE` | `crates/mosio/src/regbuild/validate.rs` |  |
| `E_REGISTRY_VAR` | `crates/mosio/src/registry.rs` |  |
| `E_REGISTRY_VERSION` | `crates/mosio/src/regbuild/publish.rs` |  |
| `E_REMOTE_AUTH` | `crates/mosio/src/hub_client.rs` | run mosio login with --hub, or set a Hub token |
| `E_REMOTE_CONFIG` | `crates/mosio/src/remote/config.rs` | .mosio/remotes.json is not JSON |
| `E_REMOTE_CORRUPT` | `crates/mosio/src/remote/mod.rs` |  |
| `E_REMOTE_EXISTS` | `crates/mosio/src/remote/config.rs` |  |
| `E_REMOTE_NAME` | `crates/mosio/src/remote/config.rs` |  |
| `E_REMOTE_STORE` | `crates/mosio/src/hub_presign.rs` | creating |
| `E_REMOTE_UNKNOWN` | `crates/mosio/src/main.rs` |  |
| `E_REMOTE_UNREACHABLE` | `crates/mosio/src/hub_cloud.rs` | accepting a connection: |
| `E_REMOTE_URL` | `crates/mosio/src/compile.rs` | --hub is the Hub's base URL (http:// or https://), got |
| `E_RENDER` | `crates/mosio-telemetry/src/allow.rs` | a scene worker panicked |
| `E_RENDERER_CRASHED` | `crates/mosio/src/cdp.rs` | renderer process crashed |
| `E_RENDERER_PROFILE` | `crates/mosio-telemetry/src/allow.rs` |  |
| `E_RENDER_CRASH` | `scripts/gen-external-render.py` |  |
| `E_RENDER_DEVICE` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_ENGINE` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_FAILED` | `crates/mosio/src/hub_render.rs` | cannot start mosio |
| `E_RENDER_FORMAT` | `crates/mosio/src/compile.rs` |  |
| `E_RENDER_FRAMES` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_ID` | `crates/mosio/src/hub_review.rs` | a render id is the hex id from the render job |
| `E_RENDER_KIND` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_LIMIT` | `crates/mosio/src/hub_render.rs` |  |
| `E_RENDER_NOT_AVAILABLE` | `crates/mosio/src/inspect3d.rs` | render ' |
| `E_RENDER_OUTPUT` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_QUALITY` | `crates/mosio/src/blender/mod.rs` | use final or proxy |
| `E_RENDER_REVISION` | `crates/mosio/src/hub_render.rs` | the project has no revision |
| `E_RENDER_SCENE` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_STATE` | `crates/mosio/src/hub_render.rs` |  |
| `E_RENDER_TRUST` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RENDER_UNSUPPORTED` | `crates/mosio/src/hub_render.rs` | MOSIO_HUB_RENDER_EXECUTOR is empty |
| `E_RENDER_VIEW` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_REPLAY_UNSUPPORTED` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_REQUIRES_UNKNOWN` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_REQUIRES_UNSATISFIED` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_RESTORE_BLOB_CORRUPT` | `crates/mosio/src/revision/checkout.rs` | the revision lists |
| `E_RESTORE_BLOB_MISSING` | `crates/mosio/src/revision/checkout.rs` | blob |
| `E_RESTORE_LINK` | `crates/mosio/src/revision/model.rs` |  |
| `E_RESTORE_PATH` | `crates/mosio/src/revision/model.rs` | cannot inspect |
| `E_RESYNC_REQUIRED` | `packages/protocol/src/envelope.ts` |  |
| `E_RETIME` | `crates/mosio/src/project/check.rs` |  |
| `E_REVIEW_SHEET` | `crates/mosio/src/review_sheet.rs` | the project has no frame to show |
| `E_REVISION` | `crates/mosio/src/cli/render_cmds.rs` | snapshot has no mosio.json |
| `E_REVISION_CONFLICT` | `apps/studio/src/code/session.ts` | mosio.json changed while migrating; run migrate again |
| `E_REVISION_IDMAP` | `crates/mosio/src/media_edit.rs` | .mosio/revs/id-map.json is not a JSON object of revision ids |
| `E_REVISION_UNAVAILABLE` | `apps/studio/src/host/cloud.ts` |  |
| `E_ROOT_SANDBOX` | `crates/mosio/src/sandbox.rs` | MOSIO_SANDBOX=1 needs Chromium's sandbox, and Chromium cannot run it as root. Run as a nor |
| `E_RUNTIME` | `crates/mosio/src/inspect3d.rs` |  |
| `E_SANDBOX_UNAVAILABLE` | `crates/mosio-agent/src/jail.rs` |  |
| `E_SCENE` | `crates/mosio/src/cli/run.rs` | no scene ' |
| `E_SCENE_EXISTS` | `crates/mosio/src/registry.rs` | the project already has a scene |
| `E_SCENE_FRAMES` | `crates/mosio/src/export/plan.rs` | scene ' |
| `E_SCENE_ID` | `crates/mosio/src/project/check.rs` |  |
| `E_SCENE_INDEX` | `crates/mosio/src/scene_edit.rs` | index |
| `E_SCENE_LOAD` | `crates/mosio/src/render.rs` |  |
| `E_SCENE_READ` | `crates/mosio/src/cli/commands.rs` |  |
| `E_SCENE_REQUIRED` | `crates/mosio/src/cli/render_cmds.rs` | the project has several scenes; pass --scene |
| `E_SCENE_ROLE` | `crates/mosio/src/scene_edit.rs` | ' |
| `E_SCENE_SCRIPT_ERROR` | `apps/studio/src/host/browser-checks.ts` |  |
| `E_SCENE_TITLE` | `crates/mosio/src/scene_edit.rs` | the title is empty (pass an empty string to clear it) |
| `E_SCRIPT_LOAD` | `crates/mosio/src/inspect.rs` |  |
| `E_SECRET_IN_TEXT` | `crates/mosio-agent/src/proposals.rs` |  |
| `E_SEEK` | `packages/player/src/providers/live-html.ts` |  |
| `E_SEEK_MODE` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_SETUP` | `crates/mosio/src/setup/mod.rs` | cannot tell where to install: set MOSIO_HOME |
| `E_SFX_AT` | `crates/mosio/src/sfx.rs` | --at |
| `E_SFX_CATALOGUE` | `crates/mosio/src/sfx.rs` | parsing the sound catalogue |
| `E_SFX_HASH` | `crates/mosio/src/sfx.rs` | the SFX pack downloaded with sha256 |
| `E_SFX_LOCK` | `crates/mosio/src/sfx.rs` | toolchain.lock.json has no `sfx` entry |
| `E_SFX_MISSING` | `crates/mosio/src/sfx.rs` | the SFX pack is not installed and downloads are off; run `mosio media sfx fetch` once whil |
| `E_SFX_OFFLINE` | `crates/mosio/src/sfx.rs` | cannot run curl: |
| `E_SFX_PACK` | `crates/mosio/src/sfx.rs` | cannot write |
| `E_SFX_ROLE` | `crates/mosio/src/sfx.rs` | role must be one of |
| `E_SFX_SCENE` | `crates/mosio/src/sfx.rs` | no scene ' |
| `E_SFX_TAKE` | `crates/mosio/src/sfx.rs` | sound ' |
| `E_SFX_TRACK` | `crates/mosio/src/sfx.rs` | track ' |
| `E_SFX_UNKNOWN` | `crates/mosio/src/sfx.rs` | no sound ' |
| `E_SHARE_LINK` | `crates/mosio/src/share.rs` | cannot create .mosio |
| `E_SHARE_NO_OUTPUT` | `crates/mosio/src/share.rs` | the render has no video file to share |
| `E_SHARE_PATH` | `crates/mosio/src/share.rs` | Mosio Cloud cannot take these file names: |
| `E_SHARE_READ` | `crates/mosio/src/share.rs` | cannot read |
| `E_SHARE_STUDIO_NEWER` | `crates/mosio/src/share.rs` | the cloud video |
| `E_SHARE_TOO_LARGE` | `crates/mosio/src/share.rs` | the project files add up to |
| `E_SILENCE_ARGS` | `crates/mosio-tools/src/direct.rs` | --threshold-db must be between -90 and -1 (got |
| `E_SIZE` | `crates/mosio/src/project/check.rs` | size |
| `E_SIZE_LIMIT` | `crates/mosio/src/project/check.rs` |  |
| `E_SOURCE_IN` | `crates/mosio/src/media_edit.rs` | trim would start ' |
| `E_SPEED` | `crates/mosio/src/audio.rs` | audio speed |
| `E_SPLIT_ARGS` | `crates/mosio/src/cli/render_cmds.rs` | --start/--end render one range of the video; leave out --plan and --part |
| `E_SPLIT_MISMATCH` | `crates/mosio/src/cli/render_cmds.rs` | the plan was made for preset ' |
| `E_SPLIT_PART` | `crates/mosio/src/parts.rs` | part |
| `E_SPLIT_PLAN` | `crates/mosio/src/parts.rs` | cannot read the plan |
| `E_SPLIT_UNSUPPORTED` | `crates/mosio/src/cli/render_cmds.rs` | split render covers Chromium scene projects without external render artifacts (Blender) or |
| `E_STALE_VERSION` | `crates/mosio-agent/src/artifacts.rs` |  |
| `E_STATEFUL_SLICE` | `crates/mosio/src/export/work.rs` |  |
| `E_STICKER` | `crates/mosio/src/render/sticker.rs` |  |
| `E_STILLS_LIMIT` | `crates/mosio/src/inspect.rs` | more than |
| `E_STORE_FORMAT` | `crates/mosio/src/migrate2.rs` | .mosio/revs/FORMAT says |
| `E_STREAM_COPY` | `crates/mosio/src/hybrid/exec.rs` | no video in copied segment |
| `E_STUDIO_NOT_BUILT` | `crates/mosio/src/studio.rs` | no built Studio in |
| `E_STUDIO_START` | `crates/mosio-telemetry/src/allow.rs` |  |
| `E_STYLESHEET_LOAD` | `crates/mosio/src/inspect.rs` |  |
| `E_SUPERSEDED` | `packages/player/src/providers/live-html.ts` |  |
| `E_SYMLINK` | `crates/mosio/src/project/check_outputs.rs` |  |
| `E_SYNC_DIVERGED` | `crates/mosio/src/main.rs` | the ref is at |
| `E_SYNC_EMPTY` | `crates/mosio/src/sync/fetch.rs` |  |
| `E_SYNC_FORMAT` | `crates/mosio/src/sync/push.rs` |  |
| `E_SYNC_HASH` | `crates/mosio/src/remote/file.rs` |  |
| `E_SYNC_LIMIT` | `crates/mosio/src/remote/file_remote.rs` | the body is over the limit |
| `E_SYNC_MISSING` | `crates/mosio/src/hub_presign.rs` |  |
| `E_SYNC_NO_REF` | `crates/mosio/src/sync/fetch.rs` | the remote |
| `E_SYNC_OFFSET` | `crates/mosio/src/hub_render.rs` | the blob has |
| `E_SYNC_PENDING` | `crates/mosio/src/hub_presign.rs` | the Hub restarted while it checked this upload; upload the file again |
| `E_SYNC_PROTOCOL` | `crates/mosio/src/hub_presign.rs` | not a Mosio remote path |
| `E_SYNC_TAG_EXISTS` | `crates/mosio/src/remote/mod.rs` |  |
| `E_TAG_EXISTS` | `crates/mosio/src/takes.rs` | there is already a tag or take named |
| `E_TAG_NOT_FOUND` | `crates/mosio/src/takes.rs` | there is no tag |
| `E_TAKE_CURRENT` | `crates/mosio/src/takes.rs` |  |
| `E_TAKE_DIRTY` | `crates/mosio/src/studio_host/host.rs` | the working tree has uncommitted changes; commit them (or mosio take switch --snapshot to  |
| `E_TAKE_EXISTS` | `crates/mosio/src/takes.rs` | there is already a take or tag named |
| `E_TAKE_NOT_FOUND` | `crates/mosio/src/revision/checkout.rs` | there is no take |
| `E_TAKE_NO_REVISION` | `crates/mosio/src/takes.rs` | the project has no revision yet; commit first (mosio commit) |
| `E_TARGET_CLOSED` | `crates/mosio/src/cdp.rs` | page target detached |
| `E_TEXT_CLIPPED` | `crates/mosio/src/inspect/inspector.js` |  |
| `E_TEXT_OUTSIDE_CARD` | `crates/mosio/src/inspect/inspector.js` |  |
| `E_TEXT_OVERFLOW` | `crates/mosio/src/inspect.rs` |  |
| `E_TIGHTEN_ARGS` | `crates/mosio/src/media_cli.rs` | give --fps or --project |
| `E_TIGHTEN_EMPTY` | `crates/mosio/src/tighten.rs` | no speech is left after the drops (check --from/--to and --max-s) |
| `E_TIGHTEN_WORDS` | `crates/mosio/src/tighten.rs` | no word list (expected `words`, or Deepgram `results.channels[0].alternatives[0].words`) |
| `E_TIMECODE` | `packages/protocol/src/time.ts` |  |
| `E_TIMEOUT` | `crates/mosio-agent/src/core.rs` |  |
| `E_TIME_DEFAULT` | `crates/mosio/src/runtime.js` |  |
| `E_TIME_LABEL` | `crates/mosio/src/runtime.js` | time point label |
| `E_TIME_LABEL_DUPLICATE` | `crates/mosio/src/runtime.js` |  |
| `E_TIME_RANGE` | `crates/mosio/src/timing.rs` |  |
| `E_TIME_UNSUPPORTED` | `crates/mosio/src/project/check.rs` |  |
| `E_TIME_VALUE` | `crates/mosio/src/timing.rs` |  |
| `E_TIMING_FORMAT` | `crates/mosio/src/studio_host/preview/timing.rs` | scene |
| `E_TMP_SPACE` | `crates/mosio/src/tmpspace.rs` |  |
| `E_TOO_LARGE` | `crates/mosio/src/editfile.rs` | the content is larger than |
| `E_TRACK_ARGS` | `crates/mosio/src/media_cli.rs` | --anchor fractions are 0..1 |
| `E_TRACK_DECODE` | `crates/mosio/src/track.rs` |  |
| `E_TRACK_DUCK` | `crates/mosio/src/project/check.rs` |  |
| `E_TRACK_KIND` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSCRIBE_ARGS` | `crates/mosio/src/transcript.rs` | --language must be `auto` or a lowercase language code such as `id` or `en` (got |
| `E_TRANSCRIBE_FAILED` | `crates/mosio/src/transcript.rs` |  |
| `E_TRANSCRIBE_MODEL` | `crates/mosio/src/transcript.rs` | cannot load |
| `E_TRANSCRIBE_UNAVAILABLE` | `crates/mosio/src/transcript.rs` | this build of mosio does not include the speech engine (cargo feature `transcribe`); use t |
| `E_TRANSFORM_KEYS` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSITION_FRAMES` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSITION_KIND` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSITION_ORDER` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSITION_SCENE` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSITION_UNSUPPORTED` | `crates/mosio/src/project/check.rs` |  |
| `E_TRANSPORT` | `crates/mosio/src/studio_host/proto.rs` |  |
| `E_TREE` | `crates/mosio/src/tree.rs` | empty path |
| `E_TREE_CHANGED` | `crates/mosio/src/cli/render_cmds.rs` | the project changed while its scenes were loading; read the times again |
| `E_TURN_ACTIVE` | `crates/mosio-agent/src/error.rs` |  |
| `E_UNAUTHORIZED` | `apps/studio/src/host/cloud-lifecycle.ts` |  |
| `E_UNDECLARED_ASSET` | `crates/mosio/src/project/check.rs` |  |
| `E_UNDECLARED_LIBRARY` | `crates/mosio/src/compile.rs` |  |
| `E_UNDECLARED_READ` | `crates/mosio/src/inspect.rs` |  |
| `E_UNDO_NOTHING` | `crates/mosio/src/takes.rs` | take |
| `E_UNKNOWN` | `crates/mosio/src/task/engine.rs` |  |
| `E_UNKNOWN_CAPTIONS` | `crates/mosio/src/media_edit.rs` | ' |
| `E_UNKNOWN_CLIP` | `crates/mosio/src/media_edit.rs` | no clip ' |
| `E_UNKNOWN_ID` | `crates/mosio/src/revision/edit.rs` | no element with data-mosio-id= |
| `E_UNKNOWN_METHOD` | `crates/mosio/src/studio_host/rpc.rs` |  |
| `E_UNKNOWN_PRIMITIVE` | `crates/mosio/src/studio_host/scaffold.rs` |  |
| `E_UNKNOWN_PROVIDER` | `crates/mosio-agent/src/error.rs` |  |
| `E_UNKNOWN_RENDER` | `crates/mosio/src/cli/commands.rs` |  |
| `E_UNKNOWN_SCENE` | `apps/playground/src/lib/engine.ts` | no scene |
| `E_UNKNOWN_SESSION` | `crates/mosio-agent/src/error.rs` |  |
| `E_UNKNOWN_TEMPLATE` | `crates/mosio/src/studio_host/host.rs` |  |
| `E_UNKNOWN_TRACK` | `crates/mosio/src/media_edit.rs` | no track ' |
| `E_UNSUPPORTED` | `apps/playground/src/lib/engine.ts` | cache explain covers Chromium scene projects; use mosio media plan for media projects |
| `E_USAGE` | `crates/mosio/src/cli/run.rs` | cannot find the home directory (set HOME or pass --home) |
| `E_VIDEO` | `crates/mosio/src/project/load.rs` |  |
| `E_VIDEO_EXISTS` | `crates/mosio/src/project/load.rs` | a video ' |
| `E_VIDEO_ID` | `crates/mosio/src/project/load.rs` | video id ' |
| `E_VIDEO_PARAMS` | `crates/mosio/src/project/load.rs` | video ' |
| `E_VIDEO_POOL` | `crates/mosio/src/project/check.rs` |  |
| `E_VIDEO_REQUIRES` | `crates/mosio/src/project/load.rs` |  |
| `E_VIDEO_SCENES` | `crates/mosio/src/project/load.rs` |  |
| `E_VIDEO_SCENE_UNKNOWN` | `crates/mosio/src/project/load.rs` | video ' |
| `E_VIDEO_SIZE` | `crates/mosio/src/project/load.rs` | ' |
| `E_VIDEO_UNKNOWN` | `crates/mosio/src/project/load.rs` | no video ' |
| `E_VIDEO_UNSUPPORTED` | `crates/mosio/src/project/load.rs` | this command does not support projects with more than one video yet |
| `E_X` | `apps/studio/src/state/preview-errors.ts` |  |
| `E_Z` | `scripts/gen-proto-goldens.mjs` |  |
<!-- codes:end -->

## Warnings

Warnings start with a stable `W_` code, appear in a result's `warnings` array (and as `warning` events with
`--progress`), and never fail the command. Most are listed with their fix in [TROUBLESHOOTING.md](TROUBLESHOOTING.md).

| Code | Raised by | Message |
|---|---|---|
| `W_LOW_POWER_MODE` | `crates/mosio/src/platform/macos_power.rs` | macOS Low Power Mode is on; renders can be several times slower |
