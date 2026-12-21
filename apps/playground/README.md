# @mosio/playground

Try Mosio in the browser, with nothing to install. A static, client-side app (Vite + React):

- **Playground** (`#/play/<example>`): a code editor for one project file at a time on the left, a live preview on the right
  (the Mosio Player with play/pause, a scrubber, frame stepping and a timecode). The preview hot-reloads about 300 ms after you
  stop typing. **Download project** gives a `.zip` of the current files to continue with the CLI (`mosio check`, `mosio render`).
- **Gallery** (`#/gallery`): one card per example with a still from the in-browser player (hover or focus to play it as a loop),
  the description, **Open in playground** and the command to get the source.

Everything runs in the page. There is no server, no account and no upload. The only network use is the build (see below).

## How the preview works

The preview is the same code path the Studio and the CLI use, not a re-implementation:

- `@mosio/player` shows the project; `@mosio/runtime`'s functional runtime (the real protocol server and client, in-process)
  serves it. The playground replaces one method, `preview.live`, so it returns the project's **real scene HTML**.
- Each scene document gets the unchanged page runtime (`crates/mosio/src/runtime.js`) and the same `__mosio.timeline(tl)` /
  `__mosio.onSeek` contract that `mosio render` uses, so what you see is driven by the same frame clock.
- The CLI serves `/shared/..`, `/assets/..` and `/_lib/gsap@3.15.1/..` over HTTP. The browser has no server, so
  `src/lib/srcdoc.ts` inlines the project's own `shared/` files and the pinned GSAP, and the document runs under a CSP with no
  network access. A reference that cannot be resolved is dropped and reported under the editor, never fetched.
- The preview is **live**, not an exact frame. `preview.frame` (a pixel-exact still) is reported as unsupported; exact frames come
  from `mosio render`. Audio is not played yet.

## Examples

`scripts/bundle-examples.mjs` runs before `dev` and `build` and writes `src/generated/` (gitignored):

| Example | Source |
|---|---|
| Product launch (6 scenes, crossfades) | `showcase/product-launch`, as it is in the repo |
| Kinetic text, Caption word by word, Iris transition, Count-up | one scene each, cut from `primitives/` (core + that primitive + tokens) |
| Speaker QRIS teardown | listed in the gallery as **CLI only**: it needs a Blender (EEVEE) render, Three.js with WebGL and a `.glb` that are not in the repo |

To add an example, add an entry to the script (a project is just `{ path: text }`).

### Libraries and fonts

- **GSAP** is not stored in the repo. The build downloads the version pinned in `toolchain.lock.json` (tarball and file sha256
  both verified, cached in `apps/playground/.cache/`). Offline: set `MOSIO_GSAP_FILE=/path/to/gsap.min.js` (same sha256).
  GSAP's licence (Standard "no charge" licence, see `toolchain.lock.json`) is flagged there for review before distribution; the
  built `dist/` contains the minified file, so review that before deploying publicly.
- **Inter** is not stored in the repo either. By default no font is embedded: scenes fall back to the browser's sans-serif and
  the editor says so (text widths differ slightly from a render). To embed Inter, set `MOSIO_FONT_DIR` to a folder with
  `Inter-Regular.otf`, `Inter-Bold.otf` and `Inter-ExtraBold.otf` before building (Inter is OFL-1.1; the bundle grows by the three font files, base64-encoded).
- Three.js and `mosio-three` are not bundled, so scenes that use them show a warning instead of loading.

## Run

```sh
npm ci                                  # at the repo root
npm run play                            # dev server on http://127.0.0.1:5190
npm run build:play                      # static dist/ in apps/playground/dist
npm run preview -w @mosio/playground    # serve dist/ on http://127.0.0.1:4190
```

## Deploy

`dist/` is plain static files with relative URLs (`base: "./"`) and hash routing, so it works from any path with no rewrite
rules, for example `mosio.me/play/`:

```sh
npm run build:play
rsync -a --delete apps/playground/dist/ <host>:/path/to/mosio.me/play/
```

Any static host works (object storage plus CDN, Pages, nginx). No headers are required; the preview documents bring their own CSP.

## Tests

- `npx vitest run tests/playground`: unit tests (document inlining, zip writer, the runtime's `preview.live`/hot-reload). These
  need no browser and no network and run with the rest of `npx vitest run`.
- `npm run build:play && npm run test:playground-browser`: Playwright smoke test against the built app (loads, an example renders a
  frame in the player, play/pause and the scrubber, editing text updates the preview, example switching, the gallery, the zip).
  It is not wired into CI: it needs Chromium and the build needs the GSAP download. Use `MOSIO_CHROME=/path/to/chrome` to
  point it at an installed browser instead of Playwright's own.

## Notes for later

- The editor is a plain `<textarea>` (the Studio's editor is not a package). Swap it in `Editor` in `src/Playground.tsx`.
- Styling is token-based (`@mosio/ui` light theme, Tailwind classes over its variables), so a restyle is a token change.
