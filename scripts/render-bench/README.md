# render-bench

One scene (1080x1920, 300 frames: kinetic type, shapes, a photo, a three.js cube) rendered every way Mosio can, on one machine, so CPU vs GPU and master vs the fast draft can be compared side by side.

| run | what it is |
|---|---|
| `sw-master` | CPU (SwiftShader), JPEG q95 captures piped to FFmpeg/x264 |
| `sw-fast` | CPU, the draft: JPEG q85, x264 veryfast |
| `gpu-master` | GPU profile (`renderer.webgl: gpu`), master |
| `gpu-fast` | GPU profile, the draft |

Each runs twice (the second run is warm).

## Run it (macOS, Linux, Windows Git Bash)

```bash
# with the published CLI
npm i -g @usemosio/cli && mosio setup
scripts/render-bench/run.sh /tmp/mosio-bench

# or with a build from this checkout
cargo build --release -p mosio && ./target/release/mosio setup
MOSIO=$PWD/target/release/mosio scripts/render-bench/run.sh /tmp/mosio-bench
```

Needs `node` (for the summary). `ffmpeg` with libvmaf adds a quality column (VMAF of each video against the CPU master render; ≥95 looks the same).

## Read the result

- `/tmp/mosio-bench/out/summary.tsv`: seconds, ok/error, capture mode, file size
- `/tmp/mosio-bench/out/vmaf.tsv`: quality vs the CPU master render
- `/tmp/mosio-bench/out/*-1.mp4`: the first video of every run, to look at
