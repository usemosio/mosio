# From a HyperFrames project

Both engines drive HTML with a paused GSAP timeline, so most of a composition carries over. `mosio import-hyperframes`
does the mechanical part; you finish what it leaves.

## 1. Import

```sh
mosio import-hyperframes SRC DST [--fps N]      # SRC holds index.html with a data-composition-id root
```

What it does:
- reads `data-width`, `data-height`, `data-duration` from the root and writes a format 1 `mosio.json`, `frames` =
  duration × fps rounded (default 30); it stops with `E_IMPORT` when DST already exists or the root or one of those
  attributes is missing;
- splits the composition into **one scene per shot**: a cut sits where a timed top-level clip (or
  `data-composition-src` sub-composition) starts that does not span the whole video; with none of those, at a numeric
  GSAP label (`tl.addLabel("name", 3)`). Scenes go to `scenes/NN-<id>.html`, named after the clip's id or the label,
  and the JSON lists them in `scenes`. Clips that last the whole video are in every scene. With no boundary the project
  is one scene (id `main`, file `scenes/01-main.html`). Relative `src`, `href` and `url()` references become
  root-absolute (`/a.png`), so they still point at the same files from `scenes/`;
- gives text elements a `data-mosio-id` (`<scene>/<tag>-<n>`, as `mosio ids --write` does), so the Studio's inline
  text edits can address them;
- copies every other file into DST and declares it as an asset (skipping `node_modules`, `renders`, `out`, `.git`;
  links are never followed and are listed as `skipped_symlinks`);
- points the GSAP script (a CDN URL, or a local `gsap.min.js` reference) at Mosio's pinned GSAP; a vendored copy is kept
  only when the file actually exists in SRC;
- adapts `window.__timelines` and `data-start` / `data-duration` clip visibility at runtime;
- carries every `<audio>` clip (and the sound of a `<video data-has-audio="true">`) into mosio.json audio `tracks`:
  `data-start`, `data-duration`, `data-media-start` (in-point), `data-playback-rate`, `data-volume` (gain; 0 mutes) and
  `data-fade-in` / `data-fade-out`. The `<audio>` elements leave the scenes (a page's own media never reaches the
  render's sound), the output's `audio` lists each clip, and `notes` name anything that could not be carried (a URL or
  a missing file, a rate outside 0.25 to 8, volume automation, `loop`).

Its output `notes` name two limits: fonts without an `@font-face` fall back, and runtime features beyond
`__timelines` and clip visibility are not emulated. It does not move `<video>` pictures to tracks (section 2), and a
composition without clip boundaries or numeric labels arrives as one scene: split that by hand (section 2, step 4).

## 2. Make it a proper Mosio project

Work through these in order; run `mosio check DST` after each.

1. **Ground colour.** The importer writes `"background": "#000000"`. Set it to the page's ground colour, or a
   transition added later will flash black.
2. **Fonts.** Families the toolchain ships (Inter, Inter Display, DejaVu) render without a file and are not reported;
   declare them anyway (`$SK/scripts/fonts.sh DST` from the `mosio-engine` skill) so the project renders the same
   elsewhere. Any other family without a file falls back, and `mosio inspect DST` reports `E_FONT_FALLBACK`: add the
   file, an `@font-face` with the family name stored in it, and declare it.
3. **IDs.** The import already added `data-mosio-id` to text elements (`mosio ids DST --write` adds any missing), but the ids are positional
   (`main/div-1`, `main/span-2`, ...). Rename the ones a person will edit to names (`main/headline`, `main/tagline`);
   per-letter spans can keep the generated ids.
4. **Sub-compositions.** A project that mounts other compositions (`data-composition-src`) arrives as one page that
   cannot load them. Turn each mounted composition into its own scene file with its own paused timeline registered with
   `__mosio.timeline(tl)`, and list the scenes in order with their frames. One scene per shot is also what makes later
   edits re-render only the shot that changed.
5. **Media.** The import already moved the sound to audio tracks; `mosio check` reports `W_SCENE_AUDIO_NOT_MIXED` for
   any sound a scene still holds that mosio.json does not mix (it would be silent in the render). `<video>` pictures
   play outside Mosio's frame clock: move each to a clip on a video track (`mosio media import`, then a `tracks` entry
   with the same start and length); keep the HTML for what is drawn. See the `mosio-media` skill.
6. **Variables.** Values the source exposed as variables (`data-var-*`, CSS custom properties fed from outside) become
   literals in the scene or tokens in a shared CSS file.
7. **Determinism.** `mosio check` flags anything the source got away with: unseeded random (`W_GSAP_RANDOM`), endless
   repeats, timelines built late. Fix each.
8. **Style warnings.** `mosio check` also judges the imported motion (`W_MOTION_*`, for example
   `W_MOTION_SCALE_FROM_ZERO`). An import is a copy: keep them with a reason in `IMPORT.md` unless the person asked for
   improvements.

## 3. Verify against the original

Render the original with its own tool to a reference MP4 (inside SRC, with every file the page loads present; copy a
missing local GSAP in first), render the import, and compare:

```sh
npx -y hyperframes@<pinned version> render --output original.mp4     # inside SRC
mosio render DST -o out/import.mp4
replicate-video diff original.mp4 import.mp4 -o .import/diff
```

Open `worst.jpg`: the usual differences are a font that fell back, a clip that shows one frame early or late (check its
start against the frame grid), and media that was not moved to a track. Done when no cut is missing, the length matches
and the remaining differences are named in the report.
