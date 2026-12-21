# Using Mosio with Claude Code, Codex and other agent CLIs

Point in Studio, ask your agent.

You run the agent CLI you already use (Claude Code, Codex, Cursor's agent, ...)
in the project folder, with the `mosio` MCP server installed (`mosio mcp install`, see [`../MCP.md`](../MCP.md)).
Studio is where you look and point. The agent edits files, and each edit is recorded as a revision.

## The loop

1. Open the project in Studio (see [`../STUDIO.md`](../STUDIO.md)) and start your agent in the same
   folder: `cd my-video && claude` (or `codex`).
2. In Studio, select the thing you mean: click an element in the Player, draw a box, scrub to a frame, or open a review
   note.
3. In the terminal, say what you want: "make this title bigger", "this transition is too slow", "fix the note I have
   open".
4. The agent calls `studio_focus` (or runs `mosio focus . --json`), reads what you selected, edits the scene and
   checks the result with `check` and `stills`.
5. The change is a revision, listed in Studio's History. Look at it, then point at the next thing.

Add a line to your project's `CLAUDE.md` or `AGENTS.md` so the agent does step 4 without being told:

```text
When I say "this", "here" or "the selected one", call the mosio studio_focus tool first and act on focus.selection.
If its status is stale or not_open, ask me what I mean.
```

## What focus holds

Studio posts focus while a project is open (Studio builds that include the focus client): the selection, the playhead,
the active scene and the id of the open review note, at most once per 250 ms. The Studio host writes it to
`<project>/.mosio/focus.json` (`mosio.focus/1`). Any tool can read the file. Nothing needs to talk to Studio.

```json
{
  "schema": "mosio.focus/1",
  "updated_at": "2026-11-26T10:15:02.114Z",
  "updated_unix_ms": 1795688102114,
  "host_pid": 41873,
  "selection": { "schema": "mosio.selection/1", "composition_id": "hook", "element_id": "hook/title", "frame": 42,
                 "bounding_box": { "x": 120, "y": 300, "width": 840, "height": 160 }, "mapping": "element", "...": "..." },
  "playhead": { "frame": 42, "time_s": 1.4 },
  "scene_id": "hook",
  "note_id": "n3"
}
```

- `selection` is the Player's `mosio.selection/1` payload (see the SDK protocol spec, section 10): the element id when
  the element is known (`mapping: "element"`), otherwise only the region (`mapping: "coordinates"`). Boxes are in
  composition pixels, frames are global. `null` when nothing is selected.
- `playhead` is the frame under the playhead and the same position in seconds.
- `scene_id` is the active scene's id from `mosio.json`.
- `note_id` is the review note open in Studio, or `null`.

`.mosio/` is the Core's state directory. It is never part of a revision, so focus never makes the project dirty and
never shows up in `diff`. When Studio closes, the host removes the file.

## Reading it

`mosio focus P --json` and the `studio_focus` MCP tool return the same document. The `focus` field holds the file
above. The other fields are for deciding whether to trust it:

| Field | Meaning |
|---|---|
| `status` | `fresh`: a current selection, act on it. `no_selection`: Studio is open and nothing is selected; `playhead` and `scene_id` may still help. `stale`: no change for longer than `stale_after_s`, so confirm before acting. `not_open`: there is no focus file, or the Studio host that wrote it has exited; `focus` is then the last known state or `null`. |
| `studio_open` | `false` only for `not_open`. |
| `age_s` | Seconds since the last change in Studio. |
| `stale_after_s` | The threshold that was applied (default 1800; `--stale-after S` or `stale_after_s`). |
| `message`, `next` | One line each, for the agent. |

Without `--json`, `mosio focus P` prints a short summary for people:

```text
the person's current selection in Studio (fresh), updated 4 s ago
  scene:     hook
  playhead:  frame 42 (1.40 s)
  selection: hook/title at frame 42 box 120,300 840x160
  note:      n3 (mosio notes show <project> n3)
```

Focus needs a Studio build that includes the focus client. With a build that does not, `mosio focus` reports
`not_open`.

## Focus, notes and stills

These three cover different needs. Use them together:

| | Focus | Review notes | Stills |
|---|---|---|---|
| What it is | What you are pointing at right now | A comment pinned to a frame and region | Rendered frames the agent can look at |
| Lifetime | Replaced on every change, removed when Studio closes | Kept in the project and versioned until resolved | Written on request |
| Who writes it | Studio | You (Studio, `mosio notes add`), the agent replies | The agent (`stills`) |
| Agent tools | `studio_focus`, `mosio focus` | `list_review_notes`, `get_review_note`, `reply_review_note`, `resolve_review_note` | `stills`, `inspect` |

- For a quick, live request, select something and ask. Focus is enough.
- For anything you want kept, write a note: several fixes in one pass, feedback for later, or a request someone else
  will pick up. With a note open in Studio, focus carries its `note_id`, so "fix this note" works. The agent reads it
  with `get_review_note` (capture included), fixes it, then calls `resolve_review_note` with the revision.
- Before the agent says it is done, it should look at the result: `stills` on the focused scene at its scene-local
  frame (`scene: "hook"`, `at` = the selection's `scene_frame`; focus frames are global, `at` counts inside a scene) or
  at the scene's beats. Focus says where to look. Stills show what is there.

## Connected indicator

Studio can show whether an agent is connected to the open project. Connect it with the `mosio` MCP server:

```sh
claude mcp add mosio -- mosio mcp      # Claude Code
codex mcp add mosio -- mosio mcp       # Codex
```

(`mosio mcp install` does the same for Claude Code, Codex and Cursor; see [`../MCP.md`](../MCP.md).)

While `mosio mcp` runs it keeps `<project>/.mosio/agents/<pid>.json` (`mosio.agent/1`) fresh: every 10 seconds and on each
tool call. It holds the client name from the MCP handshake, so Studio can say "Claude Code connected".

```json
{ "schema": "mosio.agent/1", "client": "claude-code", "client_version": "2.1.0", "pid": 4242,
  "started": 1790000000, "last_seen": 1790000123, "last_tool": "stills" }
```

- One file per server process, so several agents on one project do not overwrite each other.
- The file is removed on a clean exit. After a crash it stays, and readers treat a `last_seen` older than 30 seconds as
  not connected. Files stale for an hour are removed when the next server starts.
- It is Core state under `.mosio/`: never part of a revision or a cache key, so it never makes the project dirty.
- Written atomically and without following links; a `.mosio` that is a link is left alone.

Read it with `mosio agent status P [--json]`, or from the Studio host: `GET /__studio/api/agent?project=<projectId>`
(same guards as the focus endpoint, and the project must be open in that Studio) returns

```json
{ "ok": true, "schema": "mosio.agent/1", "connected": true, "count": 1, "stale_after_s": 30,
  "client": "claude-code", "last_seen": 1790000123, "last_tool": "stills", "agents": [ ... ] }
```

A Studio page polls it about every 5 seconds (`AGENT_POLL_MS` in `@mosio/protocol`) while a project is open and shows
the indicator from `connected` and `client`.

## Security

The page sends focus to its own Studio host. That endpoint has the same guards as every other host API: the
per-process token header, an allowed `Origin`, no cross-site Fetch-Metadata, a JSON content type, a 256 KiB body cap
and a strict schema. Only projects this host has open are accepted. The host writes the file with a temp file and an
atomic rename, mode 0600, and refuses a `.mosio` that is not a real directory. `mosio focus` reads it without following
links.
