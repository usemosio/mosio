<p align="center">
  <a href="https://mosio.me">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/readme/logo-dark.svg">
      <source media="(prefers-color-scheme: light)" srcset="docs/readme/logo-light.svg">
      <img alt="Mosio" src="docs/readme/logo-light.svg" width="280">
    </picture>
  </a>
</p>

<p align="center"><b>Motion for Agents.</b></p>

<p align="center">A programmatic video engine for AI agents and the people who direct them: write scenes as HTML, render deterministic MP4s, and change one scene without re-rendering the rest.</p>

<p align="center">
  <a href="https://www.npmjs.com/package/@usemosio/cli"><img src="https://img.shields.io/npm/v/@usemosio/cli.svg?style=flat" alt="npm version"></a>
  <a href="https://www.npmjs.com/package/@usemosio/cli"><img src="https://img.shields.io/npm/dm/@usemosio/cli.svg?style=flat" alt="npm downloads"></a>
  <a href="https://github.com/usemosio/mosio/actions/workflows/ci.yml?query=branch%3Amain"><img src="https://github.com/usemosio/mosio/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://github.com/usemosio/mosio/releases"><img src="https://img.shields.io/github/v/release/usemosio/mosio?include_prereleases&sort=semver" alt="GitHub release"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg" alt="License: MIT OR Apache-2.0"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/usemosio/mosio"><img src="https://api.scorecard.dev/projects/github.com/usemosio/mosio/badge" alt="OpenSSF Scorecard"></a>
  <a href="docs/INSTALL.md"><img src="https://img.shields.io/badge/node-%3E%3D22.12-brightgreen" alt="Node.js 22.12 or newer"></a>
</p>

<p align="center">
  <a href="https://mosio.me">Website</a> ·
  <a href="docs/guide/README.md">Docs</a> ·
  <a href="https://mosio.me/en/recipes/">Recipes</a> ·
  <a href="https://mosio.me/en/changelog/">Changelog</a> ·
  <a href="https://app.mosio.me">Mosio Cloud</a>
</p>

https://github.com/user-attachments/assets/ff52deaf-bc49-4738-8338-4d36501fad1f

<p align="center"><sub>Mosio's launch film, made with Mosio. Sound on.</sub></p>

```sh
curl -fsSL https://mosio.me/install | sh          # Linux x86-64, macOS 13.3+ (no Node needed)
irm https://mosio.me/install.ps1 | iex            # Windows x64, in PowerShell (no Node needed)
brew install usemosio/tap/mosio                  # macOS and Linux x86-64
npm i -g @usemosio/cli                            # any of the three, with Node 22.12 or newer
```

That installs the `mosio` command. The scripts check the download against the release's SHA-256 sums and then run `mosio setup`, which downloads a pinned Chromium, FFmpeg, fonts and scene libraries once (about 200 MB, each file checked against its SHA-256); after Homebrew or npm, run `mosio setup` yourself (the first render also does it). Then `mosio doctor` checks the machine and says how to fix anything missing, such as the one `apt-get install` line for Chromium's system libraries on a bare Linux. Details: [`docs/INSTALL.md`](docs/INSTALL.md).

Mosio is in preview (`0.1.0-next`, see [`CHANGELOG.md`](CHANGELOG.md)). It runs on Linux x86-64, macOS 13.3+ (Apple silicon or Intel) and Windows x64. What works, what is experimental and what is not supported: [`docs/CAPABILITIES.md`](docs/CAPABILITIES.md).

## Ways to use it

|  | Best for | Start |
|---|---|---|
| **Mosio Cloud in Claude or ChatGPT** | Making a video in a chat with nothing to install. Renders run in the cloud and use credits. | The Mosio plugin (Claude: Customize → Plugins; ChatGPT desktop: Plugins), or a custom connector with `https://mcp.mosio.me/mcp`. Account at [app.mosio.me](https://app.mosio.me); steps in [`docs/guide/cloud-mcp.md`](docs/guide/cloud-mcp.md) |
| **Claude Code, Codex, Cursor** | Your coding agent, rendering on your own machine for free. | `mosio mcp install` (local tools, plus the `mosio-cloud` tools unless `--no-cloud`). Cloud only, in Claude Code: `/plugin marketplace add usemosio/plugin`, then `/plugin install mosio@mosio` |
| **The CLI by hand** | Scripts, CI and automation. Every command prints one JSON document. | `mosio init ./my-video`, see [Without an agent](#without-an-agent) |
| **Studio (local)** | Watching a preview, scrubbing the timeline and leaving notes on frames. | `mosio studio ./my-video`, see [`docs/STUDIO.md`](docs/STUDIO.md) |

Mosio Cloud in Cursor, in one click (it adds `https://mcp.mosio.me/mcp`; sign in with your Mosio account when Cursor asks):

<a href="https://cursor.com/install-mcp?name=mosio&config=eyJ1cmwiOiJodHRwczovL21jcC5tb3Npby5tZS9tY3AifQ%3D%3D"><picture><source media="(prefers-color-scheme: dark)" srcset="https://cursor.com/deeplink/mcp-install-light.svg"><img alt="Add Mosio to Cursor" src="https://cursor.com/deeplink/mcp-install-dark.svg" height="32"></picture></a>

## Made with Mosio

Each preview is a recipe, a look with its own motion plan that an agent adapts to your brief. Click one to see it on mosio.me. [Browse all recipes](https://mosio.me/en/recipes/).

<table>
<tr>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/glass-product/"><img src="https://mosio.me/media/r-glass-product.jpg" width="240" alt="Glass product recipe"></a><br><b>Glass product</b></td>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/dataviz/"><img src="https://mosio.me/media/r-dataviz.jpg" width="240" alt="Data story recipe"></a><br><b>Data story</b></td>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/blueprint/"><img src="https://mosio.me/media/r-blueprint.jpg" width="240" alt="Blueprint recipe"></a><br><b>Blueprint</b></td>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/cel-anime-80s/"><img src="https://mosio.me/media/r-cel-anime-80s.jpg" width="240" alt="80s anime recipe"></a><br><b>80s anime</b></td>
</tr>
<tr>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/isometric-explainer/"><img src="https://mosio.me/media/r-isometric-explainer.jpg" width="240" alt="Isometric explainer recipe"></a><br><b>Isometric explainer</b></td>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/magazine-cover/"><img src="https://mosio.me/media/magazine-cover.16x9.jpg" width="240" alt="Magazine cover recipe"></a><br><b>Magazine cover</b></td>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/kinetic-documentary/"><img src="https://mosio.me/media/kinetic-documentary.16x9.jpg" width="240" alt="Kinetic documentary recipe"></a><br><b>Kinetic documentary</b></td>
<td align="center" valign="bottom"><a href="https://mosio.me/en/recipes/tier-list/"><img src="https://mosio.me/media/tier-list.16x9.jpg" width="240" alt="Chest tier list recipe"></a><br><b>Chest tier list</b></td>
</tr>
</table>

## What you can make

| Video | How |
|---|---|
| Promos, launch films and explainers from a brief, in 16:9 or 9:16 | Ask your agent. It proposes a storyboard and a look (a recipe), then writes the scenes |
| Data stories, charts and infographics | Recipes such as Data story and Blueprint, with the scenes in the [registry](docs/REGISTRY.md) |
| Footage edits with captions, audio and HTML on one timeline | Native media in the engine, see [`docs/media/`](docs/media/NATIVE-MEDIA-ARCHITECTURE.md) |
| 3D scenes | Three.js (WebGL), drawn through ANGLE (Metal on macOS, Direct3D 11 on Windows, on the CPU on Linux) or in the pinned Chromium, and Blender as an external renderer, see [`docs/3d/`](docs/3d/README.md) |
| Particles: confetti, sparks, snow, dust, smoke | Seekable primitives, see [`docs/PARTICLES.md`](docs/PARTICLES.md) |
| Voice-overs, music and sound effects (Mosio Cloud) | `create_voiceover` and `create_sound` in the cloud tools, see [`docs/guide/voice.md`](docs/guide/voice.md) |
| A HyperFrames project, converted | `mosio import-hyperframes SRC DST` |

## Why Mosio

- **Its own renderer.** Since 0.2 `mosio render` draws with mnext, an engine without a browser (V8, a layout engine and Skia), on Linux, macOS and Windows. A page that uses something mnext does not draw is rendered by the pinned Chromium instead, and the answer says which engine drew and why (`--engine mnext` or `--engine chromium` to choose). Details and limits: [`experiments/mnext/README.md`](experiments/mnext/README.md).
- **Only what changed is re-rendered.** A content-addressed cache is keyed on everything a scene reads. Edit one scene and the others are cache hits; `mosio plan` shows which.
- **Every change is a revision.** Edits and renders are recorded, so a human can review a diff and roll back (`mosio log`, `mosio diff`, `mosio undo`, `mosio rollback`).
- **Deterministic frames.** Time comes only from the frame number, in mnext and in the pinned, unmodified Chromium. An oracle compares frame hashes and audio PCM with a clean render. Conditions and limits: [`docs/REPRODUCIBILITY.md`](docs/REPRODUCIBILITY.md).
- **Built for agents.** Every command prints one JSON document with stable error codes and fix hints, and `mosio inspect` reports overflow, covered text, contrast and font fallback with a source position and a numeric fix.
- **Studio with notes on frames.** Pause on a frame, draw a box or arrow and type what should change. The agent reads the note through MCP or the CLI and resolves it with the revision that fixes it ([`docs/REVIEW-NOTES.md`](docs/REVIEW-NOTES.md)).
- **Open source, local first.** Dual-licensed MIT OR Apache-2.0. The engine and Studio need no account; Mosio Cloud is optional.

## Quickstart

```sh
# 1. Install and check the machine (Windows: irm https://mosio.me/install.ps1 | iex; or npm i -g @usemosio/cli, Node 22.12+)
curl -fsSL https://mosio.me/install | sh
export PATH="$HOME/.local/bin:$PATH"      # only if the script said ~/.local/bin is not on your PATH
mosio doctor

# 2. Connect your agent: Claude Code, Codex and Cursor get the Mosio tools and the mosio-* skills
mosio mcp install
```

Then open your agent in a project folder (an empty folder for a new video) and ask for a video. It gets tools to create, edit, check, look at and render a project. Details and every client: [`docs/MCP.md`](docs/MCP.md).

### Without an agent

```sh
mosio init ./my-video --width 1080 --height 1920   # one scene, scenes/main.html, first revision recorded
mosio check ./my-video                             # lint and dependency scan, no render
mosio studio ./my-video                            # prints a 127.0.0.1 URL; open it in Chrome, Chromium or Edge
mosio edit ./my-video text main/title "Hello"      # or edit scenes/main.html yourself
mosio render ./my-video -o my-video.mp4            # unchanged scenes are cache hits
```

`mosio inspect ./my-video` checks layout and contrast, and `mosio stills ./my-video --at scene.start,scene.end` writes a contact sheet at the frames you name. Every command is in [`docs/CLI.md`](docs/CLI.md); a project is `mosio.json` plus one HTML file per scene ([`docs/PROJECT-FORMAT.md`](docs/PROJECT-FORMAT.md)).

### Build from source

```sh
git clone https://github.com/usemosio/mosio && cd mosio
scripts/install.sh
```

This builds the pinned toolchain, the release binary and Studio, and asks before linking `mosio` into `~/.local/bin`. Other install paths and sandbox notes: [`docs/INSTALL.md`](docs/INSTALL.md).

## Mosio vs HyperFrames vs Remotion

HyperFrames and Remotion render web pages frame by frame in headless Chrome. Mosio draws with its own renderer where it can and with a pinned headless Chromium for the pages that renderer declines. All three encode with FFmpeg. No speed comparison is published here yet. Facts about the other two come from their own docs; check those for current details, and read — as not advertised there.

|  | **Mosio** | **HyperFrames** | **Remotion** |
|---|---|---|---|
| Authoring | HTML, CSS and JS scenes plus `mosio.json` | HTML, CSS and seekable animation | React components |
| Renderer | mnext (no browser), with pinned headless Chromium as the fallback | Headless Chrome | Headless Chrome |
| Timing model | Time from the frame number: virtual clock, seeded randomness, adapters for CSS, Web Animations, GSAP, `<video>` and canvas | Seekable animation through adapters (GSAP, CSS, Lottie, Three.js, WAAPI and others) | Components read the current frame (`useCurrentFrame`) and compute their state |
| Re-render after editing one scene | Only that scene and its transitions (content-addressed cache) | — | — |
| Agent interface | JSON CLI, MCP server, `mosio-*` skills | Skills, plugin marketplace, non-interactive CLI | Agent skills |
| Hosted | Mosio Cloud: connector or plugin for Claude and ChatGPT, web Studio, cloud renders | HyperFrames Studio in browser and app, connector for Claude and ChatGPT (beta), cloud render from the CLI | Render on Lambda or Vercel Sandbox |
| License | MIT OR Apache-2.0 | Apache-2.0 | Remotion License; some companies need a license |

Where the others lead: Remotion has a mature Lambda renderer and over 1,200 pages of documentation, and HyperFrames has a larger skills and block catalog. Mosio is in preview. If you have a HyperFrames project, `mosio import-hyperframes` converts it.

## Documentation

- **All docs, by purpose:** [`docs/README.md`](docs/README.md)
- **Start:** [user guide](docs/guide/README.md) · [install](docs/INSTALL.md) · [first video](docs/guide/first-video.md) · [Cloud quickstart](docs/QUICKSTART-CLOUD.md) · [troubleshooting](docs/TROUBLESHOOTING.md)
- **Use:** [CLI reference](docs/CLI.md) · [MCP and agent clients](docs/MCP.md) · [Studio](docs/STUDIO.md) · [review notes](docs/REVIEW-NOTES.md) · [Kits](docs/KIT-FORMAT.md) · [registry](docs/REGISTRY.md) · [error codes](docs/ERROR-CODES.md)
- **Formats and engine:** [project format](docs/PROJECT-FORMAT.md) · [architecture](docs/ARCHITECTURE.md) · [reproducibility](docs/REPRODUCIBILITY.md) · [native media](docs/media/NATIVE-MEDIA-ARCHITECTURE.md) · [3D](docs/3d/README.md) · [particles](docs/PARTICLES.md) · [SDK and Player](docs/sdk/SDK-PLAYER-ARCHITECTURE.md) · [agent host](docs/agent/ARCHITECTURE.md) · [decisions](docs/adr/0001-core-concurrency.md)
- **Operate:** [capabilities](docs/CAPABILITIES.md) · [stability and deprecation](docs/STABILITY.md) · [security](docs/SECURITY.md) · [telemetry](docs/TELEMETRY.md) · [Studio remote mode](docs/studio/REMOTE.md) · [dependencies](docs/DEPENDENCIES.md)
- **Agent skills** (installed by `mosio mcp install`): [`skills/`](skills/mosio-engine/SKILL.md) holds `mosio-engine` (authoring and rendering), `mosio-brief`, `mosio-media`, `mosio-3d`, `mosio-review`, `mosio-studio`, `mosio-collab`, `mosio-import` and `mosio-replicate`.

<details>
<summary>Repository layout</summary>

```text
crates/mosio/        the CLI (Core)
crates/mosio-agent/  Agent Host: ACP client, sessions, permissions, MCP tools, proposals
packages/            protocol, runtime, SDK, Player, media, agent, 3D and shared UI packages (npm workspaces)
apps/                Studio, plus playgrounds and showcases for the packages
fixtures/            test projects, fault cases, revision suite; assets.lock pins generated assets
scripts/             bootstrap, asset generation, acceptance suites, CI stage runner, sandbox helper
docs/                documentation
skills/mosio-*/      agent skills (installed by mosio mcp install)
toolchain.lock.json  pinned Chromium, FFmpeg, fonts, Blender and optional libraries
```

</details>

## Contributing

Issues and pull requests are welcome: see [`CONTRIBUTING.md`](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately, as described in [`SECURITY.md`](SECURITY.md).

## Credits

Part of the motion primitives were converted from permissively licensed projects. They keep their upstream notices; the list is in [`CREDITS.md`](CREDITS.md) and the license texts are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).

## License

Mosio is dual-licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE))
- MIT license ([`LICENSE-MIT`](LICENSE-MIT))

at your option. Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Mosio by you, as defined in the Apache-2.0 license, is dual licensed as above, without any additional terms or conditions.

Third-party software keeps its own license and is not relicensed by this one:

- **FFmpeg** (GPL) is not bundled in any Mosio package or tarball. `mosio setup` downloads a pinned static build on your machine at first run and runs it as a separate process.
- **Chromium** (chrome-headless-shell, BSD-3-Clause plus its bundled notices) is likewise downloaded on demand, unmodified.
- **GSAP** and **Three.js** are optional libraries fetched from npm when a project uses them, under their own licenses (GSAP Standard "no charge" license, MIT).
- **Registry items** (`mosio registry`) carry their own per-item licenses; read the item's header before you reuse it.

Details and pinned versions: [`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md) and [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
