# Mosio Studio (`@mosio/studio`)

The human–agent production workspace: one application that hosts the production components (Player, media Timeline,
3D inspector, Agent panel and code editor) around one state model, on the SDK `local` runtime (bridge → Core CLI). A task-oriented
guide is in [`docs/STUDIO.md`](../../docs/STUDIO.md); this file describes how it is built.

## Browser requirement: full Chromium with site isolation

Compositions are untrusted HTML. The Player isolates them on per-project, per-document sites
(`p<hash>-<n>.localhost`); that isolation is only a security boundary when the browser runs each site in its own
process. **Open the Studio in full Chromium (Chrome, Chromium, Edge, or an Electron/Chromium shell) with site
isolation on (the default).** `chrome-headless-shell` has no site isolation (a
composition's infinite loop freezes the host page there), and WebKit/Firefox are unverified. The Player cannot
detect the browser mode, so this is a deployment rule: the Playwright suite uses `channel: "chromium"` (full
Chromium), never the headless shell.

## Run

Third-party code (npm, Vite, Playwright) runs in a sandbox or container, never on a developer host.

```sh
npm ci && cargo build --release && scripts/gen-assets.sh
npm run build:studio                       # client (dist/); the host is part of the mosio binary
target/release/mosio studio -- --workspace ~/Mosio\ Projects   # prints {"url": "http://127.0.0.1:4310", ...}; open it in Chromium
npm run test:studio                        # unit tests (state model, layouts, shortcuts, host, token generator)
MOSIO_BIN=target/release/mosio npm run test:studio-browser   # Playwright against the real Core
```

Behind a TLS reverse proxy on a domain (login, per-origin preview subdomains): see [docs/studio/REMOTE.md](../../docs/studio/REMOTE.md).

Dev loop: start the host with `--allow-origin http://127.0.0.1:5174`, then
`STUDIO_TOKEN=<token from the host> npm run dev -w @mosio/studio` (Vite proxies `/__studio` to the host).

## Architecture

```
browser (Studio page)                                  Studio host (one Node process, loopback)
  React shell ─ Dockview workspace                       /__studio/api   info · open · create · primitives · create-video · add-scene · settings
                                                          (token + Host + Origin + Sec-Fetch-Site checked, JSON-only POST)
  StudioController ── @mosio/sdk ── RuntimeAdapter ──ws──▶ one SDK bridge per opened project ──▶ mosio CLI (Core)
  the ONE Player (@mosio/player) ─ live previews ─────────▶ isolated preview sites (*.localhost)
```

- **Host** (`crates/mosio/src/studio_host/`, in the `mosio` binary): serves the built page with a per-process token, starts an SDK bridge
  for each opened directory, copies fixture templates for "New from template",
  keeps recents in `<state>/recents.json`. It never edits a project; every edit and render is a Core CLI call made by
  the bridge. One bridge per project because the bridge registers projects at start (see "Studio asks").
- **Opening from a link**: `?project=<dir>` opens a project directly only if it is already in recents. Any other path is
  prefilled in the Open dialog and needs a click, because any website can navigate a browser to the Studio URL
  (a cross-site link must not start a bridge or run Core commands).
- **Runtime**: the SDK `local` runtime (`createWebSocketRuntime`). The mock runtime is available from the dashboard for
  UI work and is labelled "Mock runtime · simulated" in the top bar, the viewer and the render queue.

## Security model and the interim host

- **The host is an interim dev host.** It exists only because `mosio serve` does not yet. Its API is `info`, `open`,
  `create` and the New video set (`primitives`, `create-video`, `add-scene`, `settings`; see "New video");
  it holds no Core state. When `mosio serve` lands, the
  Studio talks to it directly and this host shrinks to static file serving or disappears.
- **It proxies the local agent host** under `/__studio/agent` (loopback, token, Host, Origin and `Sec-Fetch-Site` checks, JSON-only state changes, body and time limits). The agent token stays server-side. The host never starts the agent host.
- **Local single-user boundary (accepted risk).** The host listens on 127.0.0.1 only, checks Host (DNS rebinding) and
  Origin, and requires its token on every API call, so other *websites* cannot use it. But the token is written into
  `index.html`, which any local process or local OS user can fetch: on a shared machine they get the full API
  (open a project, then render, edit and roll back through its bridge). The host also prints the token on stdout.
  This is accepted for a local single-user tool and is **not acceptable for hosted or multi-user use**.
- Compositions cannot reach the host: they run on separate `*.localhost` sites (no CORS, wrong Host, no token).

## One state model (no second store of project data)

`src/state/controller.ts` is the only writer of one store (`src/state/model.ts`, the Player's own `Store` class; no
extra state library). React reads slices with `useSyncExternalStore` (`src/state/react.ts`).

- `project.snapshot` **is** the SDK `ProjectHandle.last` object, `project.revisions` the last `revisions.log`
  result, `project.check` the last `project.check`. They are replaced by new runtime results only (after
  `project.changed`, `revision.*`, `session.resynced` events or the Studio's own SDK calls) and never patched locally.
- Render jobs are the runtime's `render.start` / `render.progress` / `render.get` results merged monotonically
  (a job never moves back from a terminal state), plus one UI link: `retryOf`.
- Selection is the Player's selection with its validated `mosio.selection/1` payload (the same context an agent gets).
- Direct / Review / Storyboard change only UI state: the layout, the viewer content and the default inspector tab.
  Unit tests assert that the project projection keeps its identity across mode switches.

## Layout and re-parenting

Dockview (`dockview-react` 8.9.1). Each mode has a preset from the Wonder masters (navigator 208 · agent 336 ·
inspector 296 · timeline 308; Review/Storyboard use 44 px rails) and the user's arrangement per mode is saved in
browser storage, plus named layouts (Ctrl Alt S, then "Restore layout" in Ctrl K). Panels draw their own Wonder
headers; "Customize layout" shows Dockview's tab bars for dragging.

The Player is created once by the shell (`src/main.tsx`) and passed to `<MosioPlayer player={…} runtime={null}>`, so a
panel move, a mode switch or a remount only re-parents its root; the controller loads it once per project. The SDK
supports re-parenting and recommends `renderer: "always"` for the Player panel, which
the presets use.

## Panels and slots

| Panel | Data | Status |
|---|---|---|
| Navigator | snapshot scenes/assets/audio/project, host recents | real |
| Viewer | `<MosioPlayer>` (Direct), `ComparePlayer` previous revision vs HEAD (Review) | real |
| Storyboard | one beat per snapshot scene; Core stills via `preview.frame` on request | real; decisions are a labelled placeholder (workflow service) |
| Inspector | Props (selection), History (log, diff, rollback), Diagnostics (`project.check`), Renders | real |
| Timeline | `@mosio/media-react` MediaTimeline over the SDK `media.*` methods: tracks, filmstrips, waveforms, captions, trim/move/split and clip actions via `media.edit` (write lock, new revision), track mute/solo, cache lane, proxy playback of the selected footage clip; the clip inspector in Props | real (local Core); a runtime without `media.*` (the mock) shows the read-only Core layout, labelled |
| Agent | `@mosio/agent-react` over the host's `/__studio/agent` proxy to a running `mosio-agent` | real (needs `mosio-agent serve` for the open project) |
| 3D inspector | `@mosio/ui-3d` over the Player's `inspect3d` and `pick3d`; transform edits through `mosio edit transform3d` | real (open from Ctrl K) |

Slots are typed in `src/slots/types.ts` and registered in `src/slots/registry.ts`; an empty slot renders a
"Placeholder slot" tag naming the package and component that fills it. Nothing in a placeholder is invented data.

## Render panel

`Render MP4` (top bar, Ctrl Shift E, palette, Renders tab) calls `render.start`, which commits a revision and exports
through the Core. The card shows state transitions from `render.progress` events, elapsed time and, when the runtime
reports it, frame progress. The local bridge reports **no frame progress** (`render.progress` unsupported until the Core reports it); the card says so and shows an indeterminate bar. Cancel → `render.cancel`: SIGTERM to the Core process,
then the process group after a grace period if it is still alive;
Retry → a new `render.start` with the same preset, linked to the failed/cancelled job; history lists every job.

## Keyboard

Ctrl K palette · Ctrl Shift 1/2/3 modes · Ctrl O open · Ctrl Alt N new · Ctrl Shift E render · Ctrl B navigator ·
Ctrl Alt A agent · Ctrl Alt I inspector · Ctrl Alt S save layout. The Player keeps its keys (Space/K, arrows,
V/P/B/D tools, L loop). Browser-reserved chords (Ctrl 1…8, Ctrl Shift R/N/I/J) are avoided.

## Libraries

React 19, Dockview 8.9.1 (layout), Base UI 1.9.0 and cmdk 1.1.1 through `@mosio/ui` (cmdk brings a few Radix
internals as transitive dependencies; they are not used directly), Tailwind 4. No state library beyond React's
`useSyncExternalStore` and the Player's `Store`.

## What is verified where

| Feature | Real Core (Playwright, `apps/studio/e2e`) | Mock / unit only |
|---|---|---|
| Open directory, recents, new from template, `?project=` gate (cross-site link refused) | yes | |
| Play, element selection → inspector, Review compare, Storyboard, palette, mode switches, Player re-parent | yes | |
| Diagnostics (`project.check`), Restore (`revisions.rollback` via confirm dialog), inspector text edit (`edit.text`) | yes | |
| Render: start (Ctrl Shift E), cancel (no Core process or Core browser survives), retry, history | yes | |
| Layout toggles, named layouts, Storyboard Core stills | yes | |
| Render frame progress | no (the local bridge reports none) | mock (`test/controller.test.ts`) |
| Agent proposal → approve → revision visible | yes (`e2e-agent`, with the deterministic mock agent) | |
| Timeline trim → revision, 3D transform edit → revision, code save and conflict, New video, Add scene, Settings | yes | |

## New video, Add scene and Settings

- **New video** (Home card, project menu, palette): blank (16:9, 9:16 or 1:1, fps, duration). The host creates the
  project in the workspace as an empty `mosio.json` plus one title scene installed by `scripts/prim.mjs`; the browser
  never writes files. There are no parameterised starters (a recipe is a look from the registry, used by the agent).
- **Add scene** (Navigator, Scenes header "+"): `POST add-scene` installs the primitive bundle (union with the ones
  the project has), copies its scene with the semantic ids namespaced to the new scene id and appends it to
  `mosio.json`; the Studio then commits through the SDK (`revisions.commit`, "Add scene <id> (<primitive>)"), so it is
  an ordinary revision and rollback works. Only projects this host has open are accepted.
- **Settings**: `<state>/settings.json` (theme, default render preset, agent host URL, Core binary override). The Core
  override and its status (`mosio --version`) apply to projects opened afterwards. The light theme is
  `packages/ui/src/light.css` (hand-written overrides of the Wonder tokens).
- A Core override is code execution, so it is opt-in (`--allow-core-override`), must be a canonical regular file owned by you or root and not group/world-writable (same for its folder), is confirmed in the UI (which shows the canonical path) and is never run by the save. `open` outside the workspace, the templates and recents needs the Open dialog's confirmation. Add scene refuses symlinked `scenes/`, `shared/`, `assets/` and `mosio.json`.
- Every POST must be `application/json` and, from a browser, `Sec-Fetch-Site: same-origin`.

## Code editor (scene source and params)

The Studio edits code and params, not animation visually. Open it from the command palette: **Toggle code editor**
(**Toggle problems**, **Toggle params**).

- **Code**: scenes and shared CSS/JS in tabs, CodeMirror 6 (MIT) with HTML, CSS and JS highlighting. `Mod-S` or Save writes the
  file with `files.write` (SDK `project.files.write`), which records a revision; the browser never writes files. The save is based on the
  file as read just before it, so a change made outside the editor (an agent, another tool) is reported as a conflict with a
  "Reload from project" action instead of being overwritten.
- **Live preview**: after a save the Player hot-reloads and keeps the current frame.
- **Problems**: `mosio check` runs after every save. Findings (`W_GSAP_*`, `W_MOTION_*`, `E_*`) are drawn in the editor at their line
  with the computed fix in the tooltip, and listed in Problems (click to jump).

Code lives in `src/code/` (pure `diagnostics.ts`; `session.ts`; the CodeMirror wrapper) and `src/panels/{Code,Problems}Panel.tsx`.
