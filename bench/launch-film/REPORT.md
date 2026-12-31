# Mosio and Hyperframes, the same film

Mosio's launch film, made once and rendered by both tools. This file is written by `tools/report.py` from [`results.json`](results.json); how to repeat it is in the [README](README.md).

Mosio is in preview, and this benchmark was made by the people who make Mosio.

## In short

On Intel(R) Xeon(R) Processor @ 2.10GHz with 4 cores, medians of 5 runs:

|  | Mosio (s) | Hyperframes (s) |
|---|---:|---:|
| Whole film with sound | **31.24** | **68.05** |
| Whole film without sound | 24.94 | 53.92 |
| After one word changed | **9.95** (scene cache, Chromium engine), 33.55 (own engine) | **69.86** |
| Converted Hyperframes project, after changes by hand | 5.88 | 19.60 |
| Hard case, full-screen blur | 8.89 | 13.03 |

The two videos match: SSIM 0.9952 on average, 0.9856 in the lowest frame.

## How it was measured

- A run is one process from start to exit, by the wall clock. One cold run first, with the caches of both tools and the file cache of the system emptied, then five warm runs. The tools take turns, and nothing else runs.
- Same output: H.264, yuv420p, x264 preset `fast`, CRF 18, 30 fps, AAC sound. Each tool brings its own remaining x264 settings, which we did not change: Mosio writes B-frames and a keyframe every 60 frames, Hyperframes no B-frames, a keyframe every 250 frames and another adaptive quantisation.
- Every Mosio run had to report its own engine, `mnext`, and no fallback to a browser. The script stops otherwise. The runs that use Chromium on purpose are marked.
- The film was timed with placeholder figures in its Speed and Edit scenes, because the real ones did not exist yet. The final cut differs from the timed film in those figures, in the counters and bars that follow them, and in when two sounds play.
- After the timing, one command and one note in the Edit scene were given shorter words. The pictures were compared again (section 6); the times are those of the film as it stands in commit `70d3efc`.
- Particles are part of Mosio. Hyperframes has nothing like them, so its project loads the same particle script and draws on a plain canvas.

## Intel(R) Xeon(R) Processor @ 2.10GHz, 4 cores

Ubuntu 24.04.5 LTS, kernel 6.18.44-fc-v5796, 15.7 GiB of memory, graphics card: none, a rented server (docker) that shares its processor with others.

| Program | Version |
|---|---:|
| Mosio | 0.2.1 |
| Hyperframes | 0.10.82 |
| Chrome of Hyperframes | Google Chrome for Testing 158.0.8127.107 (chrome-headless-shell) |
| Chromium of Mosio (third column only) | Google Chrome for Testing 158.0.8127.88 |
| ffmpeg of Mosio | ffmpeg version 7.0.2-static |
| ffmpeg of Hyperframes | ffmpeg version 6.1.1-3ubuntu5 |
| Node | v22.24.0 |
| GSAP | 3.15.1 |

### 1. The whole film

1,800 frames, 1920 x 1080, 30 fps, with music and effects. Mosio is faster: 31.24 s against 68.05 s, 2.18 times the speed of Hyperframes.

|  | Cold run (s) | Median of 5 (s) | Lowest to highest (s) | Frames per second | File (MiB) |
|---|---:|---:|---:|---:|---:|
| Mosio | 31.22 | **31.24** | 28.88 to 34.16 | 57.6 | 8.60 |
| Hyperframes | 62.11 | **68.05** | 57.07 to 70.68 | 26.5 | 9.81 |

The sound is 50 clips. Mixing it takes Mosio 6.1 s and Hyperframes 18.8 s (medians of their own reports). Mosio also measures and normalises the loudness; Hyperframes does not have that step. So the film was timed without sound too:

|  | Cold run (s) | Median of 5 (s) | Lowest to highest (s) | Frames per second | File (MiB) |
|---|---:|---:|---:|---:|---:|
| Mosio | not run | **24.94** | 22.05 to 26.45 | 72.2 | 7.07 |
| Hyperframes | not run | **53.92** | 51.44 to 55.64 | 33.4 | 8.28 |

Mosio is faster: 24.94 s against 53.92 s, 2.16 times the speed of Hyperframes.

**How steady the machine was.** Other users of the server took part of the processor while the film rendered: 0.4% during a typical run of Mosio, 0.8% during one of Hyperframes. Hyperframes varied more. By the fastest run of each, the least disturbed one, the difference is 1.98 times in place of 2.18.

**Mosio with a browser.** The same Mosio project, one run, drawn by Chromium in place of Mosio's own engine: 56.39 s, 31.9 frames per second.

| Peak memory (MiB) | Largest process, Mosio | Largest process, Hyperframes | All processes, Mosio | All processes, Hyperframes |
|---|---:|---:|---:|---:|
| Whole film | 441 | 387 | 2567 | 1878 |
| Hard case | 361 | 381 | 1570 | 1448 |
| Converted example | 368 | 389 | 1358 | 1414 |

### 2. One word changes

One word of one line in the third scene is changed and the film is rendered again. Five different words, so no run finds its own result.

|  | Median of 5 (s) | Lowest to highest (s) | Frames drawn | Frames reused |
|---|---:|---:|---:|---:|
| Mosio, scene cache (`--engine chromium`) | **9.95** | 9.12 to 11.27 | 300 | 1500 |
| Mosio, own engine (the default) | **33.55** | 31.15 to 38.08 | 1800 | 0 |
| Hyperframes | **69.86** | 59.15 to 74.89 | 1800 | 0 |

- **Mosio keeps finished scenes.** A film is a list of scenes and transitions, and each one is stored under a hash of everything it was made from. After the edit it drew `transition:speed>edit`, `body:edit`, `transition:edit>agents` again and took the rest from the store. The first render with this engine, which fills the store, took 53.86 s.
- **This store works with Mosio's Chromium engine only.** Mosio's own engine, the one that is measured everywhere else in this report, does not read or write it in version 0.2.1: after an edit it draws the whole film again. No single run was both without a browser and incremental. The film shows the command as `mosio render`, which does the same once `MOSIO_ENGINE=chromium` is set; without it, expect the time in the second row.
- **Hyperframes draws the whole film again**, too. It can store finished segments (`HF_SEGMENTED_CAPTURE=true` with `--keep-segments` and `--resume`), made to continue a render that was stopped. We tried whether that helps after an edit, with 6 segments of 300 frames, one run each: first render 64.57 s, the unchanged film again 21.79 s, the film with one word changed 63.88 s, for which it drew 6 of 6 segments. All stored segments belong to one exact version of the whole composition, so an edit anywhere makes every one of them useless.

### 3. Each scene by itself

Every scene as a project of its own, without sound, five runs each.

| Scene | Frames | Mosio (s) | Lowest to highest | fps | Hyperframes (s) | Lowest to highest | fps |
|---|---:|---:|---:|---:|---:|---:|---:|
| Title | 195 | **3.48** | 3.23 to 4.02 | 56.0 | **9.42** | 8.91 to 9.61 | 20.7 |
| Speed | 300 | **3.42** | 3.29 to 3.78 | 87.7 | **9.96** | 9.42 to 10.60 | 30.1 |
| Edit | 300 | **3.42** | 2.96 to 3.63 | 87.7 | **10.54** | 9.67 to 11.49 | 28.5 |
| Agents | 450 | **4.90** | 4.46 to 5.49 | 91.8 | **14.45** | 13.40 to 16.05 | 31.1 |
| Engine | 330 | **8.01** | 7.41 to 8.31 | 41.2 | **14.85** | 14.19 to 16.11 | 22.2 |
| Outro | 300 | **4.56** | 4.26 to 4.67 | 65.8 | **12.59** | 12.27 to 13.24 | 23.8 |

Mosio is faster in every scene. Short projects include the start of each tool, which weighs less in the whole film.

This test was run twice. The first time, other users of the server took 3.3% of the processor during a typical run of Hyperframes and 1.0% during one of Mosio, which is unfair to Hyperframes. The second time it was 1.2% and 0.4%. The table shows the second pass. The first one is in `results.json` under `earlier`:

| First pass, median (s) | Title | Speed | Edit | Agents | Engine | Outro |
|---|---:|---:|---:|---:|---:|---:|
| Mosio | 4.26 | 5.03 | 4.03 | 5.41 | 7.98 | 4.39 |
| Hyperframes | 11.00 | 13.64 | 12.93 | 16.43 | 14.85 | 12.14 |

### 4. A Hyperframes project, converted

`product-promo` from the Hyperframes registry (20 seconds, 600 frames), chosen before anything was timed. The Hyperframes side is the original, changed only to work offline: GSAP and the Inter font are local files.

**Straight out of `mosio import-hyperframes` it does not work.** The command reports success and the project renders in 3.50 s, but the picture is empty except for the captions (SSIM 0.771 against the original). That time means nothing and is not used. Two faults of the converter cause it:

1. Parts that the page loads from separate files (`data-composition-src`) stay empty. Mosio's own import guide lists this as a step to do by hand.
2. Every timeline is moved by the start of its scene, also those that already count from there. The captions came 1.5 s early.

`tools/example.mjs` repairs both: it puts the three separate files into their places and moves only the timeline that needs it. With these changes by hand:

|  | Cold run (s) | Median of 5 (s) | Lowest to highest (s) | Frames per second | File (MiB) |
|---|---:|---:|---:|---:|---:|
| Mosio | 6.01 | **5.88** | 5.56 to 6.33 | 102.0 | 1.05 |
| Hyperframes | 20.27 | **19.60** | 19.37 to 20.25 | 30.6 | 0.91 |

Mosio is faster: 5.88 s against 19.60 s, 3.33 times the speed of Hyperframes. SSIM 0.9975, lowest frame 0.9864. The two sides do not run the same GSAP: before it renders, Mosio replaces the project's own copy (3.14.2) by the version it ships (3.15.1) and writes that into the project files, so `git` shows them as changed after a run. Hyperframes keeps 3.14.2. One fault is left, and it is in Mosio's own engine: for a few frames a ring in an SVG that grows around its own centre is drawn in the wrong place. Mosio with Chromium draws it where Hyperframes does.

Of nine projects of the registry that were tried, five were converted without an error message. Four stopped with `E_IMPORT`, because they hold a placeholder (`__VIDEO_DURATION__`) in place of a length: play-mode, swiss-grid, vignelli and warm-grain.

### 5. The hard case

Five seconds of what the film leaves out: a large moving element under `filter: blur()` and a panel with `backdrop-filter`, over the full screen. We expected Mosio to do worse here than in the film.

|  | Cold run (s) | Median of 5 (s) | Lowest to highest (s) | Frames per second | File (MiB) |
|---|---:|---:|---:|---:|---:|
| Mosio | 9.48 | **8.89** | 8.01 to 9.14 | 16.9 | 1.11 |
| Hyperframes | 14.04 | **13.03** | 12.36 to 13.90 | 11.5 | 1.31 |

Mosio is faster: 8.89 s against 13.03 s, 1.47 times the speed of Hyperframes. In the film the same comparison gives 2.18, here 1.47, so the lead is smaller, as expected. SSIM 0.9921, lowest frame 0.9908.

### 6. Is it the same video?

SSIM of every frame, Mosio against Hyperframes, 1 is identical. Three moments of every scene are side by side in [`report/side-by-side`](report/side-by-side).

| Part of the film | Mean | Lowest frame | Mean, Mosio with Chromium |
|---|---:|---:|---:|
| Title | 0.9920 | 0.9870 (frame 128) | 0.9917 |
| Title to Speed | 0.9995 | 0.9982 (frame 194) | 0.9995 |
| Speed | 0.9881 | 0.9856 (frame 435) | 0.9879 |
| Speed to Edit | 0.9991 | 0.9985 (frame 479) | 0.9997 |
| Edit | 0.9970 | 0.9944 (frame 657) | 0.9967 |
| Edit to Agents | 0.9989 | 0.9976 (frame 764) | 0.9986 |
| Agents | 0.9976 | 0.9947 (frame 1154) | 0.9973 |
| Agents to Engine | 0.9987 | 0.9982 (frame 1199) | 0.9989 |
| Engine | 0.9956 | 0.9926 (frame 1395) | 0.9963 |
| Engine to Outro | 0.9998 | 0.9996 (frame 1514) | 0.9999 |
| Outro | 0.9974 | 0.9930 (frame 1647) | 0.9974 |
| **Whole film** | **0.9952** | 0.9856 (frame 435) | 0.9952 |

What is left are soft edges of letters and shapes, and flat colours that differ by about 2 of 255 because the two tools hand their pictures to the encoder differently (Hyperframes takes them from the browser as JPEG). In the side by side frames nothing sits in another place.

**Still frames.** 120 of the 1,800 frames (7%) show the same picture as the frame before. Both tools save work on such frames. We made the pauses in the film truly still on purpose, for both. A film that never rests will show other numbers.

### 7. How many workers

Both tools were tried with different numbers of parallel workers on the film without sound, two runs each, and then ran with their own best one everywhere above.

| Workers | Mosio (s) | Hyperframes (s) |
|---|---:|---:|
| tool decides | 25.56 | 84.33 |
| 2 | 26.34 | 50.42 |
| 3 | **24.58** | 47.44 |
| 4 | 26.55 | **46.37** |
| 5 | 25.43 | 47.05 |
| 6 | 25.33 | 47.27 |
| tool decides, Chrome of the system |  | 143.52 |

## What this does not show

- **One machine.** The script is written for macOS as well, but was not run there: we had no Mac at hand. Nothing here says how the two compare on a Mac or with a graphics card.
- **One design.** Flat shapes, large type, short pauses. Another film can come out differently, in both directions; the scenes above already differ.
- **No video footage.** Decoding clips is not measured.
- **2D only.** 3D is not measured.
- **Two tools.** It says nothing about other renderers.
- **Time, not quality of life.** Writing, previewing and fixing a film take longer than rendering it, and are not measured.
