---
name: mosio-import
description: Move an existing video project from another code-based engine into Mosio and prove the result matches - a HyperFrames project through mosio import-hyperframes plus the finishing steps, or a Remotion project translated by hand from React to HTML with a paused GSAP timeline - then compare the Mosio render with the original frame by frame. Use when asked to port, convert, migrate or import a video project into Mosio.
---

# Import a project into Mosio

An import is done when the Mosio project renders the same video as the original, frame for frame where it can, and a
report names every place where it does not. The `mosio-engine` skill holds the project contract and the loop; this
skill covers getting there from another engine.

## Pick the path

| The source | Path | Reference |
|---|---|---|
| a HyperFrames project (`index.html` with `window.__timelines`) | `mosio import-hyperframes`, then finish by hand | `references/from-hyperframes.md` |
| a Remotion project (React compositions) | translate by hand | `references/from-remotion.md` |
| only a rendered video, or a tool without source (an editor, a motion app) | rebuild from the video | the `mosio-replicate` skill |

## The loop for every import

1. **Reference first.** Render the original with its own tool to `original.mp4` at its native size and rate. Without a
   reference there is nothing to prove the import against.
2. **Inventory.** Size, rate, length, scenes or sequences, fonts, media files, data the project loads, anything random or
   clock-driven. Write it down before converting.
3. **Convert** with the path's reference. Keep the source's structure (one Mosio scene per shot or sequence), its
   values and its eases; an import is a copy first and an improvement only when asked.
4. **Check.** `mosio check P` and `mosio inspect P`: fonts that fell back, undeclared files, non-deterministic code, text
   that overflows after a font change.
5. **Compare.** `mosio render P -o out/import.mp4`, then
   `replicate-video diff original.mp4 import.mp4 -o .import/diff` (install: `uv tool install
   git+https://github.com/usemosio/replicate`). Label each difference on `worst.jpg` and `shots.jpg` as expected (a
   font you had to substitute), acceptable, or a conversion error. Fix the conversion errors that affect timing, cuts or
   words, then render and diff a second time; what remains goes into the report.
6. **IMPORT.md**, as a fixed form:

   ```
   source: <engine>, <project>, <w>x<h>, <fps>, <frames> frames
   per scene: <id>  identical | close (why) | rebuilt
   changed in conversion: <fonts, eases, frame rate, features with no Mosio equivalent>
   diff: <cuts matched / total>, length delta <frames>, <summary numbers>
   ```

## Things that never carry over by themselves

- **Fonts.** Mosio uses only declared font files; a family that resolved by name in the source falls back
  (`E_FONT_FALLBACK`).
- **Network.** Scenes cannot fetch; data, images and fonts become project files.
- **Media playback.** Video and audio become clips on tracks (`mosio-media` skill), not elements in a page.
- **Fractional frame rates.** Mosio renders whole rates (`E_FPS_UNSUPPORTED`); re-time from frame numbers and say so.
- **Editability.** Add `data-mosio-id` to text and moving elements (`mosio ids P --write`) so the imported project can be
  revised by id, reviewed with notes and re-rendered scene by scene.
