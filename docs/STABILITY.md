# Stability promise

What you can build on, what may still move, and what is ours to change. Every user-facing surface is in one of three
tiers. [`CAPABILITIES.md`](CAPABILITIES.md) says what works today; this page says how long it will keep working that way.

| Tier | Promise |
|---|---|
| **Stable** | Kept compatible. A breaking change needs a new major version and a migration path (`mosio migrate` where a file is affected). |
| **Experimental** | Works, but may change in a minor version. Every change is named in the [CHANGELOG](../CHANGELOG.md). Do not build unattended automation on it. |
| **Internal** | No promise. It can change or disappear in any release, without a note. |

Mosio follows [semantic versioning](https://semver.org/). The promise starts with 1.0.0, which is not released yet. Until
then everything is subject to change, and the CHANGELOG lists what is already frozen (project format 1, revision format 1).
When a surface is not listed here, treat it as Experimental.

## Tiers

| Surface | Tier | What is covered |
|---|---|---|
| CLI commands and flags: render, preview, check, inspect, plan, revisions (`commit`, `log`, `status`, `diff`, `rollback`, `edit`), `migrate`, `cache`, `registry`, `doctor` | Stable | Command names, documented flags and exit codes. One JSON document on stdout. |
| CLI: `mosio take`, `mosio tag`, `mosio undo`, `mosio reflog`, `mosio gc --prune-revisions`; the on-disk layout `.mosio/refs`, `.mosio/logs`, `.mosio/takes` and `mosio.tree/1`, `mosio.take/1` | Experimental | Implemented and tested; command names, JSON fields, the `E_TAKE_*`, `E_TAG_*`, `E_UNDO_NOTHING`, `E_REF_NAME`, `E_REFLOG_SELECTOR`, `E_TREE` codes and the file layout can still change (revisions v2 plan). `mosio.revision/2` itself, its id rule and the id-map are as stable as the revision record was. |
| CLI: `mosio merge`, `take keep` of a diverged take (merge), the `merge` field of a revision record, the conflict document (`conflicts[]`, `clean[]`, `--resolve` keys), `E_MERGE_*` | Experimental | Implemented and tested; the merge rules, the conflict kinds and fields, the resolve syntax and the JSON layout can still change while Studio's conflict view and the sync protocol settle (revisions v2 plan). Agent proposals applied onto a project that moved use the same merge and are Experimental with it. |
| CLI: `mosio fsck`, `mosio gc` | Experimental | Implemented and tested; the flags, the finding set (`E_FSCK_*`, `W_FSCK_*`, `I_FSCK_*`) and the gc expiry rules can still change while the store grows (see the revisions v2 plan). The `E_` codes they emit keep their meaning like any other. |
| CLI: `mosio git export`, `mosio git import`, `.mosio/git-map.json` (`mosio.git-map/1`), `.git/mosio/export.json`, the commit trailers (`Mosio-Revision`, `Mosio-Author`, `Mosio-Prompt`, ...), `media.manifest.json` (`mosio.media-manifest/1`), `mosio-placeholder/1` | Experimental | Implemented and tested; flags, JSON fields, the trailer set, the generated file blocks and the `E_GIT_*`, `E_MEDIA_PLACEHOLDER` codes can still change. Needs `git` on PATH and the `git-bridge` cargo feature (on by default). The bridge is lossy for take metadata and for prompts beyond their trailers. |
| CLI: `mosio remote add\|list\|rm\|serve`, `push`, `fetch`, `pull`, `clone`, `fsck --remote`, the sync protocol (`/v1/` paths of `remote serve`), `.mosio/remotes.json` (`mosio.remotes/1`), `.mosio/lazy.json` (`mosio.lazy/1`), the bare store layout (`MOSIO-REMOTE`, `mosio.remote/1`), `refs/remotes/` | Experimental | Implemented and tested against two kinds of remote (a directory and the reference server). Flags, JSON fields, the wire protocol and the `E_SYNC_*`, `E_REMOTE_*`, `E_FSCK_REMOTE_*` codes can still change; a hosted service is not part of this repository. Pull is fast-forward only. |
| CLI JSON output fields | Stable | Fields documented in [`CLI.md`](CLI.md) are never removed or retyped within a major version. New fields may be added at any time, so readers must ignore fields they do not know. |
| CLI: native media (`media probe`, `edit`, `captions`, `cutout`, `sfx`, `artifact`, `silences`) | Experimental | Implemented and tested, but the edit operations and options are still growing. |
| CLI: `mosio studio`, `mosio focus`, `mosio-agent` | Experimental | See Studio and Agent host below. |
| Error codes (`E_*`) | Stable | A code keeps its meaning. Codes are added, and a code is never reused for a different failure. The list is [`ERROR-CODES.md`](ERROR-CODES.md). The message text after the code is not stable. |
| Warning codes (`W_*`) | Experimental | New warnings can appear in `check`, `inspect` and `render`. A warning never fails a command that passed before, so scripts must not treat one as an error. |
| `mosio.json` format 1 | Stable | Documented fields and their meaning. An unknown key is a warning (`W_UNKNOWN_FIELD`), so newer files stay readable. Format 0 keeps rendering, and `mosio migrate` upgrades it. |
| Revision store (`mosio.revision/1`, `.mosio/`) | Stable | A format change migrates the store on first use, under the project lock. |
| Revision `prompt` and `model` fields, `commit --prompt/--model`, the MCP `prompt` and `model` arguments | Experimental | Optional and additive: absent on older revisions, not part of the revision id, and readers ignore what they do not know. Limits (20 entries, 2000 characters each) and what the Agent host records as the model can change. |
| Secret refusal (`E_SECRET_IN_TEXT`) | Experimental | The code is Stable like every code. The patterns behind it are tuned over time, so a text refused today may pass later and the reverse. |
| The `AGENTS.md` block written by `mosio init` | Experimental | Its wording changes between releases; only the text between the markers is ever rewritten. |
| Page runtime: `data-mosio-id`, virtual clock, seeded randomness, `window.__mosio` core calls | Stable | Scenes written against the documented runtime keep rendering to the same pixels in the same environment (see [`REPRODUCIBILITY.md`](REPRODUCIBILITY.md)). A runtime change that alters pixels changes the renderer fingerprint, and the CHANGELOG says so. |
| Page runtime adapters: GSAP, CSS and WAAPI, `<video>`, `onSeek` | Stable | The adapters that exist today. |
| Camera: the `application/mosio-camera` scene block, its shots and `E_CAMERA_*` codes | Experimental | New shots and keys are still being added; The `inspect` readability checks (`W_CAMERA_*`) are new and their speed caps are provisional; `edit` ops and a Studio overlay are not built yet. |
| Page runtime adapters: Three.js (`mosio-three`), HyperFrames import, particles | Experimental | Pinned versions can move, and WebGL runs on a software backend only. |
| MCP server: `mosio mcp`, and the documented tools, their inputs and outputs (including the new `media_probe`, `media_silences`, `media_waveform`, `media_stills`) | Experimental | The tool set is still growing. A tool is not removed or renamed without a deprecation (below). |
| Registry item format (`registry.json`, `<name>.json`, `sha256`, item types `mosio:recipe`, `mosio:guide`, `mosio:scene`, `mosio:font`) | Stable | Field names, the hash rule and the licence requirement. Reserved types (`mosio:sfx`, `3d`, `theme`) are not promised. |
| Registry contents (individual recipes, guides, scenes, fonts) | Experimental | Items are versioned on their own, can change look, and can be replaced. Pin a version if you need the same one. |
| SDK and Player packages (`@mosio/protocol`, `@mosio/runtime`, `@mosio/sdk`, `@mosio/player`, `@mosio/player-react`) | Experimental | Local runtime and mock runtime. The cloud and desktop runtimes are interface only. |
| Studio (`apps/studio`) | Experimental | Screens, panels, shortcuts and the look. Your projects are safe: Studio writes the same Stable `mosio.json` and revisions. |
| Agent host and providers (Claude, Codex, OpenCode) | Experimental | See CAPABILITIES. |
| Rust crates, the Core's internal modules, helper processes, cache layout, `.mosio/` files other than the revision store, toolchain lock file layout | Internal | Not an API. Use the CLI. |
| Studio bridge endpoints and the wire messages of the local runtime | Internal | They serve our own Studio. Use the SDK. |
| Scripts in `scripts/` and acceptance suites | Internal | |

## Compatibility rules

- A new minor or patch version reads every project and revision store that an earlier version in the same major wrote.
- A Stable surface changes in a breaking way only in a major version. The release notes then list the change under
  "Breaking changes" with the steps to follow. When a file is affected, a `mosio migrate` step does the change, offers
  `--dry-run`, and records the result as a revision.
- Adding a field, a command, a flag, an error code or a warning code is not a breaking change.
- Bug fixes are not breaking changes, even when output changes: for example a wrong error code is corrected, or a
  render that was wrong becomes right. The CHANGELOG names them under "Fixed".
- A fix for a security problem can break a Stable surface in any release. It is announced in the CHANGELOG.

## Deprecation policy

1. **Announced.** A deprecated item is named in the CHANGELOG under "Deprecated" in the release that deprecates it, and
   the page that documents it says so and names the replacement. Where the item has an error code, the entry in
   [`ERROR-CODES.md`](ERROR-CODES.md) or [`TROUBLESHOOTING.md`](TROUBLESHOOTING.md) carries the same note.
2. **Visible when used.** The command still works and says so. Today a deprecated flag prints a notice in the JSON it
   already returns (for example `--no-recipes` on `mosio mcp install`); a `warnings` entry is used where the output has
   one. Output that has neither does not get a new field just for this, so read the CHANGELOG at each release.
3. **Kept for a period.** A deprecated Stable item keeps working for at least two minor versions after the release that
   deprecates it, and is removed only in the next major version. A deprecated Experimental item keeps working for at
   least one minor version.
4. **Removed with a note.** The removal is listed under "Removed" in the CHANGELOG, and the replacement or migration is
   named there.

An Internal surface has no deprecation period.

## Changing a tier

An Experimental surface moves to Stable when it has tests or an acceptance suite, its limits are written in
CAPABILITIES, and it has gone through a release without breaking changes. The move is named in the CHANGELOG. A Stable
surface is never moved down to Experimental.
