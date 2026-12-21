# Mosio documentation

Start with the [user guide](guide/README.md) if you want to make a video; the rest is reference for people who build
with, extend or contribute to Mosio. Contributor setup is in [`../CONTRIBUTING.md`](../CONTRIBUTING.md).

## Getting started

| Doc | What it covers |
|---|---|
| [guide/README.md](guide/README.md) | The user guide: what Mosio is, install, first video, registry, Cloud |
| [INSTALL.md](INSTALL.md) | Installing the CLI and its pinned toolchain on each platform |
| [TROUBLESHOOTING.md](TROUBLESHOOTING.md) | Common failures and what to do about them |
| [CAPABILITIES.md](CAPABILITIES.md) | What Mosio does and does not do today |

## CLI

| Doc | What it covers |
|---|---|
| [CLI.md](CLI.md) | Every `mosio` command and flag |
| [ERROR-CODES.md](ERROR-CODES.md) | Error and warning codes, with causes and fixes |
| [TELEMETRY.md](TELEMETRY.md) | The opt-in error reporting and how to turn it off |

## Project format

| Doc | What it covers |
|---|---|
| [PROJECT-FORMAT.md](PROJECT-FORMAT.md) | The project directory, `mosio.json`, scenes, revisions |
| [KIT-FORMAT.md](KIT-FORMAT.md) | Kits (`mosio.kit@1`): brand, voices, characters |
| [REGISTRY.md](REGISTRY.md) | Registries, items and `mosio add` |
| [PARTICLES.md](PARTICLES.md) | Particle effects |
| [media/BEATS.md](media/BEATS.md), [CUTOUT](media/CUTOUT.md), [SFX](media/SFX.md), [WORD-CAPTIONS](media/WORD-CAPTIONS.md), [PROJECT-FORMAT-MEDIA](media/PROJECT-FORMAT-MEDIA.md) | Media: beats, cutout, sound effects, word captions, media in the project format |
| [3d/README.md](3d/README.md) | 3D: Three.js, Blender, kit, previews, licences |

## Rendering

| Doc | What it covers |
|---|---|
| [RENDER.md](RENDER.md) | How a render works, quality levels, capture modes |
| [REPRODUCIBILITY.md](REPRODUCIBILITY.md) | The determinism guarantees and how they are tested |
| [../deploy/hub/README.md](../deploy/hub/README.md) | Running your own Hub (`mosio remote serve --hub`) |

## Studio

| Doc | What it covers |
|---|---|
| [STUDIO.md](STUDIO.md) | Studio, the browser editor |
| [studio/REMOTE.md](studio/REMOTE.md) | Studio remote mode behind a TLS reverse proxy |
| [REVIEW-NOTES.md](REVIEW-NOTES.md) | Review notes (`mosio.notes/1`) |

## Agents and MCP

| Doc | What it covers |
|---|---|
| [MCP.md](MCP.md) | The local MCP server and the Cloud MCP connection |
| [agent/CLI-AGENTS.md](agent/CLI-AGENTS.md) | Using Mosio with Claude Code, Codex and other agent CLIs |
| [agent/ARCHITECTURE.md](agent/ARCHITECTURE.md) | The Agent Host: sessions, permissions, proposals |
| [agent/PROVIDERS.md](agent/PROVIDERS.md) | Agent providers and protocols |
| [agent/STUDIO-INTEGRATION.md](agent/STUDIO-INTEGRATION.md) | Embedding the Agent panel in Studio |

## Cloud

| Doc | What it covers |
|---|---|
| [QUICKSTART-CLOUD.md](QUICKSTART-CLOUD.md) | A local video with your own agent, then Mosio Cloud |
| [guide/cloud-dashboard.md](guide/cloud-dashboard.md), [guide/cloud-mcp.md](guide/cloud-mcp.md) | The dashboard and the Cloud MCP connector |
| [guide/plans-and-storage.md](guide/plans-and-storage.md) | Plans and storage |

## Reference

| Doc | What it covers |
|---|---|
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the engine is built |
| [STABILITY.md](STABILITY.md) | What is stable, experimental and internal; the deprecation policy |
| [SECURITY.md](SECURITY.md) | Threat model and containment (to report a vulnerability, see [`../SECURITY.md`](../SECURITY.md)) |
| [DEPENDENCIES.md](DEPENDENCIES.md) | Third-party components, versions and licences |
| [SDK-INTEGRATION.md](SDK-INTEGRATION.md) | SDK and Player requirements on the Core |
| [sdk/PROTOCOL-SPEC.md](sdk/PROTOCOL-SPEC.md), [sdk/PLAYER-API.md](sdk/PLAYER-API.md), [sdk/RUNTIME-ADAPTERS.md](sdk/RUNTIME-ADAPTERS.md), [sdk/SDK-PLAYER-ARCHITECTURE.md](sdk/SDK-PLAYER-ARCHITECTURE.md) | The protocol, the Player and the SDK |
| [sdk/CORE-INTEGRATION-REQUIREMENTS.md](sdk/CORE-INTEGRATION-REQUIREMENTS.md), [sdk/DEPENDENCY-LICENSE-AUDIT.md](sdk/DEPENDENCY-LICENSE-AUDIT.md) | Core requests from the SDK; npm licence audit |
| [media/EXTERNAL-RENDERER-CONTRACT.md](media/EXTERNAL-RENDERER-CONTRACT.md), [LICENSING](media/LICENSING.md), [NATIVE-MEDIA-ARCHITECTURE](media/NATIVE-MEDIA-ARCHITECTURE.md), [INTEGRATION](media/INTEGRATION.md), [DEPENDENCY-EVALUATION](media/DEPENDENCY-EVALUATION.md) | Native media: contracts, architecture, licensing, dependency evaluation |

## Design notes and decisions

Records of why things are the way they are.

| Doc | What it covers |
|---|---|
| [adr/0001-core-concurrency.md](adr/0001-core-concurrency.md), [adr/0002-mosio-service.md](adr/0002-mosio-service.md) | Architecture decision records |
