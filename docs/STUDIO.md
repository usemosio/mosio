# Studio user guide

Studio is the application for working on a Mosio video with an agent: a Player, a project navigator, an inspector, a
timeline, a code editor and an Agent panel around one project. It runs on your machine and talks to the same Core
(`mosio`) as the command line, so every edit is a revision and every render is a normal render.

Architecture, the host API and the security model are in [`apps/studio/README.md`](../apps/studio/README.md). Limits are
in [`CAPABILITIES.md`](CAPABILITIES.md).

## Start Studio

With Mosio installed by `scripts/install.sh` (which also builds the Studio), start it for a project directory:

```sh
mosio init ./my-video --width 1080 --height 1920     # if you do not have a project yet
mosio studio ./my-video
```

It prints `{"ok": true, "url": "http://127.0.0.1:4310/?project=/abs/path/my-video", "token": "...", "project": "..."}` and
runs until Ctrl-C. Open the URL in **full Chromium** (Chrome, Chromium or Edge) with site isolation on, which is the
default. `chrome-headless-shell` has no site isolation and is not a supported browser for Studio. The host listens on
loopback only and is for one user on their own machine.

Naming the directory on the command line is the confirmation: `mosio studio` opens it and adds it to Recent before it
prints the URL, so the `?project=` link opens it without the Open dialog. `mosio studio` with no directory opens Home.
It refuses a folder without `mosio.json` (`E_NOT_A_PROJECT`), and reports `E_STUDIO_NOT_BUILT` with the fix.

Options: `--port N` (default 4310), `--workspace DIR` (where New video creates projects, default `~/Mosio Projects`),
`--kit DIR` (the Mosio checkout with the built Studio; default `$MOSIO_KIT`, else the checkout `mosio` was built in).
Any other host option goes after `--`, for example `mosio studio ./my-video -- --state DIR --agent-url URL` or the
remote-mode flags in [`studio/REMOTE.md`](studio/REMOTE.md).

### The host is in the `mosio` binary

`mosio studio` serves the Studio from the `mosio` binary itself: there is no Node host and no Studio server bundle, only
the built page in the kit (`apps/studio/dist`). It runs on Linux, macOS and Windows. The `--host rust` flag (and
`MOSIO_STUDIO_HOST=rust`) is accepted and ignored; `--host node` is an error, the Node host was removed. Node is only
needed to build the Studio page (`npm ci && npm run build:studio`), never to serve it.

Engine actions that the CLI already offers run as `mosio X` child processes (project, revisions, notes, renders, media);
the protocol, scaffolding, settings, recents, the Agent panel proxy and static serving are in Rust. Host options after
`--`: `--state DIR` (recents, settings, layouts), `--workspace DIR`, `--templates DIR`, `--token T`, `--allow-origin URL`,
`--agent-url URL`, `--agent-token-file F`, `--allow-core-override`, and the remote-mode flags of
[`studio/REMOTE.md`](studio/REMOTE.md).

## Home

With no project open, Home shows:

- **New video**: the wizard below, and a **Settings** button.
- **Open a project directory**: paste the absolute path of a directory that contains `mosio.json` and click **Open**.
- **Recent**: projects you opened before. One click reopens them.
- **New from a template**: copy one of the fixture projects into the workspace.
- **Mock runtime**: simulated projects for UI work, labelled "Mock runtime" everywhere they appear. Nothing renders.

A `?project=<dir>` link opens a project directly only if it is already in Recent. Any other path is put in the Open box
and waits for your click, so a web page cannot open or render projects on its own.

### New video

1. **New video** on Home (or in the command palette).
2. Choose **Blank**. (Looks come from the registry, not from parameterised starters.)
3. Choose the aspect ratio, fps and duration: 16:9, 9:16 or 1:1.
4. Name the video and click **Create**. The project is created in the workspace and opens at frame 0.

### Add a scene

In the navigator, the **+** on the Scenes header lists the 20 motion primitives. Picking one adds a scene (with its
element ids namespaced to the new scene) and records a revision named "Add scene <id> (<primitive>)". Roll back works
like any other revision.

## The workspace

The window is a docked layout: navigator on the left, the Player in the centre, the inspector on the right, the agent
panel beside it and the timeline below. Panels that are not in the default layout (Timeline, Code, Problems, Params, 3D
inspector) are opened from the command palette.

- **Command palette**: Ctrl K. Every command is listed with its shortcut.
- **Modes**: Direct (edit), Review (History with a side-by-side comparison of the previous revision and HEAD) and
  Storyboard (one card per scene, with stills from the Core on request). Ctrl Shift 1, 2 and 3.
- **Layouts**: toggle panels (Ctrl B navigator, Ctrl Alt I inspector, Ctrl Alt A agent), save a named layout
  (Ctrl Alt S), restore it from the palette, or reset the mode's layout.
- **Player**: Space or K plays and pauses, arrow keys step frames, V, P, B and D choose tools, L loops. Preview is live
  by default. For a project with native media, the live preview also draws each footage clip as a muted video layer, in
  track order with the scenes and synced to the playhead. It is an approximation (a proxy, CSS blends for fades and
  transitions, no audio): the Player reports what it does not draw, and exact frames and renders come from the Core. **Preview: exact frames (Core)** in the palette shows frames rendered by the Core, which are slower and
  match the export.
- **Selection**: with the select tool, click an element on the stage. The inspector shows its id, source file and text.
  Edit the text and click Apply: that is an `edit.text` through the Core, recorded as a revision.

### Inspector tabs

- **Props**: the selection, or the selected clip or 3D object.
- **History**: every revision. Review compares one with HEAD. **Restore** asks for confirmation and then creates a new
  revision that holds the old files; the revision chip in the top bar says which revision it restored.
- **Diagnostics**: **Run check** runs `mosio check` and lists findings.
- **Renders**: the render queue.

### Render

**Render MP4** (top bar, Ctrl Shift E, or the palette) commits a revision and exports through the Core. The card shows
the state (queued, running, succeeded, failed or cancelled) and the elapsed time; the local runtime reports no frame
progress, so the bar is indeterminate. **Cancel** stops the Core process and its browser. **Retry** starts a new job
linked to the cancelled or failed one. A finished job has an output link and stays in the history.

## Timeline

Open it with **Toggle timeline** if it is hidden. For a project with native media it shows the tracks and clips from the
Core: footage, graphics, 3D renders, voice-over, music and caption tracks, with filmstrips for video, waveforms for audio,
caption cues and a plan summary of what would re-render.

- Click a clip to select it. The inspector shows the Core's clip: source range, position, fit and mix.
- Drag a clip edge to trim, drag a clip to move it, and split from the clip actions. Each is one `media.edit` operation under
  the project lock and records a revision, which History lists. A tag on the timeline shows the last revision.
- **Play proxy** plays the selected footage clip as a low-resolution proxy in the Player. **Back to live preview**
  returns. Proxies are for editing only; the export always uses the source.
- Track mute and solo are on the track header.

With the mock runtime the timeline is read-only and says that native media is not simulated.

## 3D inspector

Open it with **Toggle 3D inspector** for a project that has Three.js scenes (`mosio-three`).

1. Seek to a frame and click an object on the stage with the select tool. The Player raycasts and selects the object
   with a semantic id.
2. The panel has tabs: **Object** (id, hierarchy, local and world transform, bounds), **Material**, **Camera**,
   **Lights** and **Clips**. The object tree lists every object with a semantic id.
3. Edit **position**, **rotation** or **scale** in the Object tab and press Enter. Studio runs
   `mosio edit transform3d`, which pins the value in a `data-mosio3d-overrides` block in the scene and records a revision
   named "Pin <id> position". A pinned value is marked, the Player reloads and shows it, and `mosio check` validates the
   block.
4. **Ask the agent** sends the selected object to the Agent panel as context.

Software WebGL is used by default. A project that requires a GPU profile fails with a typed error on a machine without
one; see [`3d/`](3d/README.md).

## Agent panel

The panel talks to a local `mosio-agent` host for the open project. The host is a separate process, started by you:

```sh
target/release/mosio-agent serve ~/"Mosio Projects"/hello --port 7421 --token-file ~/.config/mosio-studio/agent-token
```

The panel shows the exact command when it does not find a running host for the open project (`data-agent-host` is
`running` once it does). It needs bubblewrap (`apt install bubblewrap`) and a provider you have configured; credentials
come from the host's environment and never reach the browser. `mosio-agent providers` lists what can run on this machine.
The default URL is `http://127.0.0.1:7421`, changeable in Settings. Studio proxies the host, so the agent token stays
on the server side.

Using it:

1. Type an instruction and send it. The agent works on a copy of your project. Its turn streams in, with tool activity
   under a collapsed "steps" line.
2. The selection you made in the Player or the timeline is sent as context, and shown above the composer.
3. When the agent changes files, a **proposal card** shows the diff. Nothing is applied to your project yet.
4. **Approve** applies exactly the reviewed content as one new revision. **Open in History** jumps to it. If the apply
   fails, the project is put back as it was, or the card offers **Roll back**.
5. A proposal that no longer applies (the project changed meanwhile) is shown as a conflict and cannot be approved.
6. A proposal that adds code or remote references is flagged. Open the flagged files before approving.

## Review notes

In Review mode, pick a note tool above the Player (point, box, arrow, stroke), draw on the paused frame and write a
comment. The note is stored with the frame, the region, the element under it and a capture; it shows in the Notes
panel and as a marker on the timeline ruler. An agent's replies and its resolving revision appear there without a
reload. See [`REVIEW-NOTES.md`](REVIEW-NOTES.md).

## Pointing for your agent

Studio posts focus while a project is open (Studio builds that include the focus client): when you select an element,
move the playhead, switch scenes or open a review note (the open note's id is sent too), the host records it in
`<project>/.mosio/focus.json`; an agent CLI working in the project folder (Claude
Code, Codex, ...) reads it with `mosio focus` or the `studio_focus` MCP tool. Select, then say "make this bigger". See
[`agent/CLI-AGENTS.md`](agent/CLI-AGENTS.md).

## Code editor

Open it from the palette: **Toggle code editor**, **Toggle problems** and **Toggle params**. Studio edits code and
params, not animation visually.

- **Code**: scene files and shared CSS and JS in tabs, with HTML, CSS and JS highlighting. Ctrl S (or Save) writes the
  file through `mosio edit write-file` and records a revision. The Player hot-reloads and keeps the current frame.
- **Conflicts**: the save is based on the file as read just before. If an agent or another tool changed it in the
  meantime, the editor reports a conflict with **Reload from project** instead of overwriting.
- **Problems**: `mosio check` runs after each save. Findings (`W_GSAP_*`, `W_MOTION_*`, `E_*`) are drawn at their line
  with the fix in the tooltip, and listed in Problems. Click one to jump to it.
- **Params**: for an older project that has a `recipe.lock.json`, a typed form over the params: text,
  `#rrggbb` colours, numbers and booleans. Saving records a revision of the lock. It does not regenerate the scenes from
  the new params.

Only text files under `scenes/`, `shared/` and `assets/` with the extension `.html`, `.css`, `.js` or `.mjs` can be
saved, up to 1 MiB.

## Settings

Home, then **Settings** (or the palette). They are stored by the host in its state directory, not in the browser, so they
survive a reload.

- **Theme**: dark or light.
- **Default render preset**: the `mosio.json` output preset used by Render MP4 (`default` unless you define others).
- **Agent host URL**: a `http://` or `https://` URL of the `mosio-agent` host, which must be on loopback. Other schemes and other hosts are refused.
- **Core binary**: shows the Core's status (`mosio --version`). Overriding the binary is code execution, so it needs the
  host to be started with `--allow-core-override`, the file to be a regular file owned by you or root and not writable by
  group or others, and a confirmation that shows the canonical path. It applies to projects opened afterwards.

## Remote mode

By default the host listens on loopback only. To serve Studio on a domain behind a TLS reverse proxy, start the host with
`--public-url` and `--public-subdomain-pattern` (previews get their own host names), `--auth-secret-file` (a sign-in
secret of at least 24 characters) and, as needed, `--bind`, `--port-range` and `--trusted-proxy`. A sign-in page
(`/__studio/login`) then protects the Studio page, its API and the Agent panel, with a per-client backoff on wrong
secrets. When an IP allowlist or SSO gateway already guards every name, `--no-login` starts without the sign-in instead. Remote mode is
one shared secret and one role in one process, not a multi-user product, and an IP allowlist or SSO gateway in front of
every name is required. Setup for Caddy and nginx, the flags and what protects what are in
[`studio/REMOTE.md`](studio/REMOTE.md).

## Keyboard

| Keys | Action |
|---|---|
| Ctrl K | Command palette |
| Ctrl Shift 1, 2, 3 | Direct, Review, Storyboard |
| Ctrl O | Open a project directory |
| Ctrl Alt N | New project from a template |
| Ctrl Shift E | Render MP4 |
| Ctrl B, Ctrl Alt I, Ctrl Alt A | Toggle navigator, inspector, agent |
| Ctrl Alt S | Save the workspace layout |
| Ctrl S | Save in the code editor |
| Space or K, arrows, V P B D, L | Play, step, tools, loop (in the Player) |
