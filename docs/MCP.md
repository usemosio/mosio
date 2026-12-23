# Use Mosio from an agent CLI (MCP)

`mosio mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server on stdio. Claude Code, Codex, Cursor
and any other MCP client can create, edit, check, look at and render a Mosio project through it, working directly in
the project directory. `mosio mcp install` wires it into those clients.

This is a different surface from the [Agent Host](agent/ARCHITECTURE.md) (`mosio-agent serve`), which runs an agent
*inside* Studio and turns its edits into proposals a human approves. Here the person running the agent CLI is the
approver, so writes are direct revisions (see [Safety model](#safety-model)). Both use the same confined file tools
and the same Core revision path.

## Install

Install the `mosio` command on Linux x86-64, macOS 13.3+ or Windows x64 with `curl -fsSL https://mosio.me/install | sh`
(Windows PowerShell: `irm https://mosio.me/install.ps1 | iex`) or `npm i -g @usemosio/cli`, then run `mosio mcp install`; or from source on
Linux x86-64, Debian 13 (see [`INSTALL.md`](INSTALL.md)). `mosio mcp install` also installs the `mosio-*` agent skills
for Claude Code.

```sh
scripts/install.sh            # toolchain, build, link into ~/.local/bin, then wire the agent CLIs (asks first)
scripts/install.sh --yes      # the same without the question
```

Piped (the repository to clone is named by you; there is no default):

```sh
curl -fsSL <url-of-install.sh> | MOSIO_REPO=<git-url> bash -s -- --yes
```

Read the script before piping it. Nothing runs until the whole file has arrived, and it asks (on the terminal, so it works piped; `--yes` skips the questions) before the privileged toolchain step and again before changing agent configs. It runs `scripts/bootstrap.sh` (needs root or sudo for apt), builds `mosio` and
`mosio-agent`, links them, runs `mosio mcp install --client all --dry-run`, shows the result and asks before applying.
Options: `--client claude|codex|cursor|antigravity|all`, `--scope user|project`, `--skip-toolchain`, `--no-mcp`, `--no-recipes`, `--prefix DIR`,
and `--download URL --sha256 HEX` for a prebuilt archive (`bin/mosio`, `bin/mosio-agent`, `toolchain.lock.json` and
the kit directories; the SHA-256 is mandatory).

If you already have the binaries, skip the script:

```sh
mosio mcp install --dry-run                 # what would change, for the clients found on this machine
mosio mcp install                           # apply (user scope)
mosio mcp install --client codex --scope project   # one client, this project only
mosio mcp uninstall                         # remove what install added
```

`mosio-agent` must sit next to `mosio` (or be named by `MOSIO_AGENT_BIN`; there is no `PATH` search): `mosio mcp` replaces itself with
`mosio-agent mcp-direct`. Restart the client afterwards (in Claude Code, `/mcp` shows the server).

### What `install` writes

| Client | `--scope user` | `--scope project` | Entry |
|---|---|---|---|
| Claude Code | `~/.claude.json`, key `mcpServers` | `.mcp.json` in the project | `{"type":"stdio","command":"<mosio>","args":["mcp"]}` |
| Codex | `~/.codex/config.toml` | `.codex/config.toml` (trusted projects) | `[mcp_servers.mosio]` with `command`, `args`, `startup_timeout_sec = 30`, `tool_timeout_sec = 900` |
| Cursor | `~/.cursor/mcp.json` | `.cursor/mcp.json` in the project | `{"type":"stdio","command":"<mosio>","args":["mcp"]}` |
| Antigravity (App, IDE, `agy`) | `~/.gemini/config/mcp_config.json` | `.agents/mcp_config.json` in the project | `{"command":"<mosio>","args":["mcp"],"timeoutSeconds":900}` (no `type`) |

Next to `mosio`, `install` adds **`mosio-cloud`**, Mosio Cloud's own MCP server (voices and voice-overs, brands,
production plans, social, cloud renders). The local `mosio` server does not repeat any of its tools: everything that
needs Mosio Cloud is there. It is remote: Claude Code gets `{"type":"http","url":"<cloud>/mcp"}`, Codex
`[mcp_servers.mosio-cloud]` with `url`, Cursor `{"url":"<cloud>/mcp"}`, Antigravity `{"serverUrl":"<cloud>/mcp"}`. The client signs in to it itself with OAuth on
first use (`/mcp` in Claude Code, `codex mcp login mosio-cloud` in Codex); no token is written into the config. The URL
is `/mcp` on the origin of `$MOSIO_ISSUER`, else Mosio Cloud's `https://mcp.mosio.me/mcp`; `--cloud-url URL` names another, `--no-cloud` leaves
it out (and `uninstall --no-cloud` leaves it in place). `uninstall` removes it with `mosio`. Claude.ai, ChatGPT and the
Mosio plugin (the same server plus skills, for Claude Code too) are in [`guide/cloud-mcp.md`](guide/cloud-mcp.md).

`command` is the absolute path of the `mosio` that ran `install`. At project scope the entry also names the project
(`mcp --project <dir>`). Both scopes add `--allow-new` (turn that off with `--no-allow-new`, see Safety model).
`MOSIO_HOME`, `MOSIO_LOCK`, `MOSIO_NODE` (the `node` found at install time) and `MOSIO_ISSUER` (a self-hosted or test
Cloud, for `mosio cloud` commands the agent runs) are added as `env` only when known. Codex and Antigravity get a 900 s
tool timeout because their defaults (60 s, 180 s) are shorter than a render can take (`render` also returns a job id after `wait_s`, so a short timeout is survivable).

With `--client all` only clients that are found are touched: their CLI is on `PATH`, or `~/.claude`, `~/.claude.json`,
`~/.codex`, `~/.cursor`, `~/.gemini/antigravity` or `~/.gemini/config/mcp_config.json` exists (Antigravity: `antigravity` or `agy` on `PATH`). Naming a client (`--client codex`) always installs for it.

**Agent skills.** `install` also copies every skill the kit ships, that is each
`skills/mosio-*` directory with a `SKILL.md`: the core `mosio-engine` and its companions (`mosio-media`, `mosio-3d`,
`mosio-review` and so on as they ship; recipes are covered by `mosio-engine` itself). For Claude Code (and Cursor, which
reads it too) each goes to `~/.claude/skills/<name>` (`--scope project`: `.claude/skills/<name>`); for Codex and
Antigravity to the shared `~/.agents/skills/<name>` (`--scope project`: `.agents/skills/<name>`). Each copy has its own `.mosio-skill.json` marker (skill name, mosio version,
source, content digest). A skill whose `SKILL.md` frontmatter `name` differs from its folder name is skipped with a
warning. `--link` makes symlinks instead; `--no-recipes` is a deprecated no-op (it prints a notice) and `--no-skill`
installs and removes no skill at all. Re-running updates a stale copy, and removes a skill this tool installed that the
kit no longer ships, such as a `mosio-recipes` copy left by an earlier release. A `mosio-*` directory is ours only when its marker says `installed_by: mosio mcp install`, holds a
digest, and names that folder (markers from before 1.0.0 have no name and are accepted). Any other directory,
including one with a `{}` or foreign marker, is never touched, and the report carries a warning. The digest covers
every file (path and bytes, length-prefixed), nested files included; only the top-level marker is left out. While it
changes skills, `install` and `uninstall` hold a lock on `.mosio-install.lock` in each skills directory. A second run
waits up to 30 s, then stops with `E_MCP_SKILL_LOCKED`. An update builds the new copy first and swaps it in, so a
failure leaves the previous copy in place. `uninstall` removes every marked copy
and every link into the kit's `skills/` .

**Skill edits.** A copy you edited (its files no longer match the digest in the marker) is left alone by `install` and
`uninstall`, with a note. `--force` replaces or removes it and keeps yours as `<skill>.mosio-bak` (for example `mosio-engine.mosio-bak`). The copy is built
next to the destination and renamed into place, so a failure never leaves half a skill.

**Guarantees.** Idempotent (a second run changes nothing and makes no backup). Before changing an existing file it is
copied to `<file>.mosio-bak` (`.mosio-bak.2`, ... if that exists). Other servers' entries, and in TOML comments and
table order, are kept; in JSON files key order may be normalised. A file that does not parse is refused, not
overwritten. A live config (Claude Code and Codex rewrite theirs) is read again right before the rename; if it changed
meanwhile the change is recomputed from the new content, and after three tries the install stops with `E_MCP_CONFLICT`
(close the client and retry). A dangling symlink is refused. New project files are `0644`, new user files `0600`. Files
are changed one after the other; a failure on a later one leaves the earlier ones written (each has its `.mosio-bak`).
Project-scope files hold absolute paths of this machine: review them before committing. A symlinked config (dotfile managers) stays a symlink. `uninstall` removes only the `mosio` entry, and a
file that held nothing else is deleted (its backup stays).

Equivalents by hand: Claude Code `claude mcp add --transport stdio --scope user mosio -- /path/to/mosio mcp`; Codex
`codex mcp add mosio -- /path/to/mosio mcp`; Cursor, add the entry to `mcp.json`.

Config formats (public documentation, checked 2026-11):
- Claude Code: <https://code.claude.com/docs/en/mcp> (scopes, `claude mcp add`, `.mcp.json` `mcpServers`; skills live in `~/.claude/skills/<name>/SKILL.md` or `.claude/skills/`).
- Codex: <https://developers.openai.com/codex/mcp> (`~/.codex/config.toml`, project `.codex/config.toml`, `[mcp_servers.<name>]`, `startup_timeout_sec`, `tool_timeout_sec`); skills in `~/.agents/skills` or `.agents/skills` (<https://developers.openai.com/codex/skills>).
- Cursor: <https://cursor.com/docs/context/mcp> (`~/.cursor/mcp.json`, `.cursor/mcp.json`, `mcpServers`).
- Antigravity: <https://antigravity.google/docs/mcp/> (`~/.gemini/config/mcp_config.json`, `.agents/mcp_config.json`, `mcpServers`; remote servers by `serverUrl`; `timeoutSeconds`, default 180; skills in `~/.agents/skills` or `.agents/skills`; checked 2026-12).

## Run it yourself

```sh
cd my-video && mosio mcp                  # stdio server for the current directory (an existing project)
mosio mcp --project ~/videos/promo        # or name the project directory
mosio mcp --project ~/videos/new --allow-new   # an empty directory may become a project
```

The project root must be deliberate. The server works on no directory in `/`, in your home directory or a parent of it,
in a directory that is neither a Mosio project (`mosio.json`) nor empty, and in an empty directory unless `--allow-new`
was given (then `get_project` says there is no project and `create_project` starts one). In those it still starts, so a
client configured for every directory connects instead of showing "Failed to connect", but it lists only `get_project`,
which answers `{"has_project": false, "usable": false, "reason": ..., "next": ...}`; any other tool name is
`E_NOT_A_PROJECT` with the fix, and nothing is written there (no presence file either). Primitives need Node 22 or newer and the Mosio kit
(a checkout, or `<prefix>/share/mosio`; `MOSIO_KIT` overrides); without them those two tools report `E_UNSUPPORTED`
with the fix and everything else works.

## Tools

Descriptions are written for the agent: when to use the tool and the next step. Every result is a JSON object (also as
`structuredContent`); errors are results with `isError` and a stable `code` and `fix`, as in the CLI.

| Tool | Purpose | Core |
|---|---|---|
| `get_project` | Start here: manifest, timeline, head revision, `tree` token, uncommitted work. | `status` |
| `create_project` | New project in an empty directory from a `starter` (`blank` or `title_cards`; the earlier argument name `recipe` is still accepted for one release, the result says `starter`), first revision. A registry recipe is a different thing: `registry_search` then `registry_add`. | commit |
| `list_files`, `read_file` | Confined listing and UTF-8 reads (2 MiB). | none |
| `write_file`, `edit_file` | Create/replace a file, or exact-text replacements (each `old_text` must be unique). One revision each; optional `message`, `base_tree`, `prompt` (the user requests behind the change, array of strings) and `model` (your model id), kept with the revision and shown by `mosio log`. A credential-shaped string in any of them is refused with `E_SECRET_IN_TEXT`. | commit |
| `ids` | Semantic ids and text without one. | `ids` |
| `check` | Lint and dependency scan, no rendering. Run after every edit. | `check` |
| `inspect` | Visual QA with actionable findings (`at`, `fix`, `fix_options`); `motion`, `crops`, `include_images`. | `inspect` |
| `stills` | Frames at anchors (`scene.start`, `scene.end`, `transition.end`, `N`, `1.5s`); returns the contact sheet (and up to 6 stills with `images: "all"`) as MCP image content. | `stills` |
| `media_probe`, `media_silences`, `media_waveform`, `media_stills` | Let an agent see footage in the project (Experimental). `media_probe`: duration, streams, frame rate, size. `media_silences`: measured silent and speech spans with defaults for a talking head (`threshold_db` -35, `min_ms` 350, `pad_ms` 80; failures are `E_CORE` with `details.core_code` `E_MEDIA_NO_AUDIO` or `E_SILENCE_ARGS`). `media_waveform`: at most `buckets` (default 200, max 1000) min/max peaks. `media_stills`: PNG frames at `times_s` (1 to 8) under `out/stills`, returned as paths and as images. `path` is project-relative and follows the confinement rules below, with `.mosio/` and `out/` also refused for reading; a file outside the project is not reachable, so import or copy footage into `assets/` first (`mosio media import`). | `media probe`, `media silences`, `media waveform`, `media still` |
| `plan` | Dry run: what a render would reuse or redo. | `plan` |
| `render` | MP4 export as a background job; waits `wait_s` (default 45, max 600), returns the result with `output` or a `job_id`. `start_s` and `end_s` render only that time range (see [CLI: Time ranges](CLI.md#time-ranges)). | `render` |
| `job` | Poll or cancel a render job. | none |
| `history`, `diff` | Revision log; semantic diff (default: the last change). | `log`, `diff` |
| `rollback` | Restore a revision as a new revision; uncommitted work is snapshotted first. | `rollback` |
| `primitives_list`, `primitives_install` | The motion primitives kit; install copies it into `shared/` and declares it (one revision). | `scripts/prim.mjs` |
| `registry_search`, `registry_get`, `registry_show`, `registry_add` | The registry ([`REGISTRY.md`](REGISTRY.md)), as `mosio search` and `mosio add`: search recipes, ready-made scenes, guides and fonts of @mosio and any registry the user added (paged: `limit`, `page`; `type`, `ratio`, `ns` narrow it; `category` only for the older scene pack after `mosio registry fetch`). `registry_get` returns a recipe or guide as a text style guide, `registry_show` an item's licence, source and files, and `registry_add` adds a scene or font by the id search printed (`@mosio/rgb-glitch-text`) or a bare name, with optional `variables` (one revision). | `registry search`, `registry get`, `registry show`, `registry add` |
| `list_review_notes`, `get_review_note`, `reply_review_note`, `resolve_review_note` | Review notes (`mosio.notes/1`, see [`REVIEW-NOTES.md`](REVIEW-NOTES.md)): list them open first, read one with its capture image, element and scene `file:line`, reply, and resolve (a revision is required). The same module as the Agent Host's tools; here the person running the agent is the approver, so the two writes are direct (each is a revision). A write is refused while the project has uncommitted changes outside the notes (`E_NOTES_DIRTY`). The earlier names `notes_list`, `note_get`, `note_reply` and `note_resolve` still work for one release but are no longer listed. | none |
| `studio_focus` | What the person has selected in Studio right now (`mosio.focus/1`, the same JSON as `mosio focus P --json`): selection, playhead, scene, open note, `status` (`fresh`, `no_selection`, `stale`, `not_open`) and `age_s`. Optional `stale_after_s`. See [`agent/CLI-AGENTS.md`](agent/CLI-AGENTS.md). | `focus` |

A typical pass: `get_project`, `create_project`, `write_file`/`edit_file` per scene, `check`,
`stills` (look at it), `inspect`, fix with `edit_file`, `render`.

## Safety model

The server acts for the user who started it, inside one project directory, with the user's own permissions.

- **Confinement.** Every path goes through the same rules as the Agent Host's file tools: plain relative paths only; a
  directory-fd walk that never follows a symlink and refuses hard-linked files; never `.mosio/`, `out/`, `.tmp*`,
  editor backups, `node_modules`, or agent configuration (`.env`, `.codex/`, ...). Text files up to 2 MiB.
- **Revisions, not blind writes.** Each write is one Core transaction: take the project lock, check `base_tree` if the
  agent gave one (`E_REVISION_CONFLICT` if the project moved), snapshot uncommitted work as its own revision
  (`before agent edit`), write, commit exactly the tree that was written. Nothing is lost; `history` and `rollback` undo
  anything, including edits you made in an editor in between.
- **Project root guard.** See Run it yourself: `/`, `$HOME`, non-project directories and (without `--allow-new`) empty
  ones are refused at start. A snapshot of uncommitted work is bounded (4000 files, 2 GiB).
- **Path writes.** `primitives_install`, `inspect` and `stills` write by path, so they refuse a project whose `shared`,
  `assets`, `scenes`, `out` or `mosio.json` is a symlink or hard link.
- **No host paths.** Results name files relative to the project; absolute paths are rewritten.
- **Bounded.** Arguments up to 512 KiB; at most two Core processes (check, inspect, stills, render, ...) at once and one
  kit script; every Core call has a timeout; kit scripts are killed after 120 s and their output is capped at 4 MiB; a
  client cancel stops the running Core process, and closing the connection cancels renders it started.
- **What it does not do.** It does not sandbox the project's own code: scene HTML and scripts run in the pinned
  Chromium when you render, exactly as with the CLI. For projects you do not trust use Studio's Agent panel, whose host
  runs the Core in a bubblewrap jail (see [`SECURITY.md`](SECURITY.md)). `primitives_install` runs the
  kit's own Node scripts (not project code) as you. The client decides whether a tool call needs your approval; most
  clients ask before the first call of each tool.

## Troubleshooting

| Symptom | Fix |
|---|---|
| `get_project` says `usable: false` (`E_MCP_ROOT`, `E_NOT_A_PROJECT`) | The agent started outside a project (`/`, your home directory, a folder that is not a Mosio project): start it in a project directory, or pass `--project DIR`. |
| `E_MCP_AGENT_MISSING` | Build `mosio-agent` (`cargo build --release -p mosio-agent`) and keep it next to `mosio`, or set `MOSIO_AGENT_BIN`. |
| `E_MCP_CONFIG` on install | The client's config file is not valid JSON/TOML. Fix or move it; nothing was changed. |
| Server not listed in the client | Restart the client; check scope (a project-scope entry only loads in that project, and Claude Code asks you to approve `.mcp.json` servers). |
| Core errors such as `E_LOCK_NOT_FOUND`, Chromium refuses to start | Run `mosio doctor`; set `MOSIO_HOME` / `MOSIO_LOCK` before `install` so they are recorded; do not run the agent CLI as root (`E_ROOT_SANDBOX`). |
| `primitives_*` returns `E_UNSUPPORTED` | Install Node 22+ (`scripts/bootstrap-node.sh`) or set `MOSIO_NODE`; point `MOSIO_KIT` at a checkout. |
| Codex or Antigravity times out on `render` | Re-run `mosio mcp install` (it writes `tool_timeout_sec = 900` / `"timeoutSeconds": 900`), or raise it by hand. |
