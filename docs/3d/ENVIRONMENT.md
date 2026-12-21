# Tested environment

Measured with `mosio caps --blender-render-test` .

| Item | Value |
|---|---|
| Host | Daytona sandbox (CPU only), AMD EPYC, 4 vCPU, 8 GiB, Debian 13 (trixie), x86_64 |
| GPU | none: no `/dev/dri`, no NVIDIA device |
| Chromium | chrome-headless-shell 158.0.8127.88 (pinned, SHA-256 verified) |
| WebGL 1/2 | ANGLE → Vulkan 1.3 → SwiftShader (Subzero); max texture/renderbuffer 8192, MSAA 4, float render targets, ASTC/ETC/S3TC formats |
| WebGPU, baseline | `navigator.gpu` present, no adapter |
| WebGPU, profile `webgpu: swiftshader` | adapter `google / swiftshader`, `isFallbackAdapter: true`, device creation OK |
| three.js | 0.187.0 (MIT) |
| Blender | 5.2.5 LTS, official Linux tarball (SHA-256 verified) |
| EEVEE headless | works without a display: background mode falls back to an EGL context on Mesa llvmpipe (OpenGL 4.5 core, Mesa 25.0.7). Also works with `--gpu-backend vulkan` (lavapipe, Vulkan 1.4.305) and under Xvfb (faster first frame) |
| Cycles devices | CPU only (CUDA/OptiX/HIP/oneAPI libraries absent) |
| Sandbox | bubblewrap 0.11 works as root and as the unprivileged user, with `--unshare-all --unshare-user --disable-userns --cap-drop ALL` |

## What a Blender sandbox image needs (for the E2B template)
Packages: `xz-utils`, `libegl1`, `libgl1-mesa-dri`, `libglx-mesa0`, `mesa-vulkan-drivers`, `libvulkan1`,
`libxi6`, `libxxf86vm1`, `libxfixes3`, `libxrender1`, `libsm6`, `libice6`, `libxkbcommon0`, `libx11-6`,
`libxext6`, `libwayland-client0`, `libdecor-0-0`, `bubblewrap` (optional: `xvfb`, `xauth`, `vulkan-tools`,
`mesa-utils`). The Blender tarball (≈ 350 MB unpacked) from `toolchain.lock.json`, installed by
`scripts/bootstrap-3d.sh`. User namespaces must be allowed for bubblewrap (unprivileged). No GPU needed for EEVEE/Cycles
on CPU; for GPU Cycles add the NVIDIA driver ≥ 575 (OptiX) and pass the device into the sandbox.

## Cross-platform notes
macOS/Windows: not tested. Chromium flags and EGL/llvmpipe behaviour are Linux-specific; Blender's Metal (macOS) and
D3D/Vulkan (Windows) backends would need their own capability probes and keys.
