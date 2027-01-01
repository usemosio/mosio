# The Linux driver

mnext draws WebGL on Linux with ANGLE on SwiftShader, built by `.github/workflows/mnext-angle.yml` from the sources
Chromium pins. These two patches, and the build argument `use_swiftshader_with_subzero=false`, make that build differ
from Chromium's:

- **It starts no threads.** A process with threads cannot be copied with `fork()`. Upstream SwiftShader starts one thread for
  the queue and up to 16 that draw, and ANGLE one that cleans up and as many as there are processors to compile shaders.
  Here whoever submits work does it: `vkQueueSubmit` comes back when everything is drawn.
- **LLVM compiles the shaders**, in place of Subzero, whose
  coroutines (compute shaders with barriers) need a scheduler with eight threads of their own.
- **A picture is meant to have the same bytes on every processor** (checked on one Intel and one AMD). LLVM may not join a multiplication and an addition into one FMA,
  which rounds once where two operations round twice, and the approximate `rcpps` and `rsqrtps` instructions are not used:
  Intel and AMD give other bits.

`MNEXT_GL_THREADS=<n>` in the environment gives the driver its threads back, `n` of them (at most 16) to draw. mnext sets it
where one process draws (`src/main.rs`).

| File | Patches |
|---|---|
| `angle.patch` | `WorkerThread` (the pool that compiles), `CommandQueue` and `vk_renderer` (the thread that cleans up; without `asyncGarbageCleanup`, a feature ANGLE has, it does that where commands are submitted) |
| `swiftshader.patch` | `SwiftConfig` (the number of threads), `VkQueue`, `Renderer` and `ComputeProgram` (work is done at once), `LLVMJIT` and `LLVMReactor` (the arithmetic) |

`tests/driver.py <dir>` checks a build without mnext: one thread after the context is made, after shaders are compiled and
after pictures are drawn; a copy of the process that draws the same; and the hash of the pictures. The workflow runs it.

To change a patch: check out ANGLE at `ANGLE_REVISION` of the workflow as the workflow does, apply the patches, edit, and
write them again with `git diff -- src` in ANGLE and in `third_party/SwiftShader`. The same sources give the same files, so after a run
of the workflow `packaging/mnext-gl.sha256` is its `SHA256SUMS`.
