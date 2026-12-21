# Review notes

A person reviewing a video in the Studio pauses on a frame (or picks a time range), draws a box, a point, an arrow or a
free stroke on it, and types a comment. Mosio stores the note with the exact frame, the region in composition pixels,
the element under the region, and a still of that frame with the region drawn on it. An agent reads the notes through
MCP or the CLI, acts on them, then replies or resolves with the revision that holds the fix. The person sees the reply
and the revision in the Studio.

Everything below is the Core's: the Studio, the SDK and the agent tools only call `mosio notes`.

## Data: `mosio.notes/1`

Notes live in the project, not in `.mosio/`:

```text
review/notes.json        the document: { "schema": "mosio.notes/1", "notes": [ ... ] }
review/captures/n1.png   the still of note n1 with the region drawn on it (at most 1280 px wide)
```

The JSON Schema is [`schemas/mosio.notes-1.schema.json`](../schemas/mosio.notes-1.schema.json). A note:

```jsonc
{
  "id": "n1",                                   // n<number>, next free number
  "created": "2026-11-25T17:23:49Z", "updated": "2026-11-25T17:30:02Z",
  "author": { "kind": "human", "id": "studio" }, // human | agent | system, as in a revision
  "revision": { "id": "78a1693c02848624", "tree": "2f27fbd931e255e7", "content": "9c1e..." }, // HEAD, working-tree token and token of the files outside review/ when the note was made
  "time": { "fps": { "num": 30, "den": 1 }, "frame": 60, "time_s": 2.0,
            "end_frame": 90, "end_time_s": 3.0 }, // end_* only for a range; end_frame is exclusive
  "scene": { "id": "hook", "frame": 60 },         // the scene the frame falls in (the incoming one in a transition)
  "shape": { "kind": "box", "rect": { "x": 140, "y": 329, "width": 1100, "height": 269.3 } },
  "element": { "id": "hook/title", "scene": "hook", "rect": { ... }, "at": "scenes/01-hook.html:27" },
  "text": "Title is too small",
  "replies": [ { "id": "r1", "created": "...", "author": { "kind": "agent", "id": "sess_1" }, "text": "..." } ],
  "status": "open",                               // open | resolved | wont-fix
  "resolution": { "revision": "45880353c61c2c5d", "by": { "kind": "agent", "id": "sess_1" }, "at": "..." },
  "capture": { "path": "review/captures/n1.png", "width": 1280, "height": 720 },
  "capture_status": "pending"                     // only while the capture is to be taken, or "failed" (with "capture_error")
}
```

- **Time** is the global frame on the project timeline, the seconds it stands for (`frame * den / num`) and the
  project's rational fps. Seconds on the command line become frames as `floor(s * num / den + 1/2)`, the rule of
  [`PROJECT-FORMAT.md`](PROJECT-FORMAT.md). A frame inside a transition overlap belongs to the incoming scene.
- **Shape** is in composition pixels (the origin is the top-left of the composition), independent of zoom and pan:
  `point {at}`, `box {rect}`, `arrow {from, to}` (the tip decides the element), `stroke {points}` (2 to 2048 points).
  A note may have no shape (a time-only note).
- **Element** is the smallest visible `data-mosio-id` element that contains the region's anchor point (the point, the
  centre of a box or stroke, the tip of an arrow); a box prefers the element it overlaps most (IoU of at least 0.25).
  It comes from the same inspector geometry as `mosio preview`/`inspect`, at that exact frame. `at` is the file and
  line of the element in the scene source when the note was made; `mosio notes show` gives the line now.
- **Capture** is a real frame from the pinned Chromium with the region drawn in red and the element outlined in blue.
- **Versioning.** A note edit is a revision. `add`, `reply` and `resolve` run under the project lock, check
  `--base-tree` / `--base-rev` when given, write `review/` atomically through `safefs` (a link in the path is refused)
  and commit with the author (`notes: add n1`, `notes: reply n1`, `notes: resolved n1`). A failed commit puts the
  files back. Notes are tracked project files, so rolling back restores them with everything else, and they never
  change a render key. The Studio's Review compares the content revisions and skips the ones that only record a note.
- A note write is refused while the project has changes outside the notes that are not in a revision (`E_NOTES_DIRTY`), and on a project with no revision yet (`E_NOTES_NO_REVISION`): commit first, so the note edit never records unrelated work.
- Unknown fields written by a newer version are kept when the document is written back.

## CLI

All commands print one JSON document. `--author KIND:ID`, `--base-tree T` and `--base-rev R` work as for `commit`
(`add`, `reply`, `resolve`); the author defaults to `human:local`.

| Command | Purpose |
|---|---|
| `mosio notes add P (--frame N \| --time S) [--end-frame N \| --end-time S] [--shape JSON \| --point X,Y \| --box X,Y,W,H \| --arrow X1,Y1,X2,Y2] --text T [--label L] [--wait-capture \| --defer-capture \| --no-capture]` | Add a note. By default (`--wait-capture`) it starts Chromium, captures the frame with the region drawn and resolves the element, under the project lock, then returns. `--defer-capture` writes the note and returns `capture: "pending"`; take the capture with `notes capture`. `--no-capture` skips both. `--element ID --element-rect X,Y,W,H` and `--capture-file PNG` (at most 1 MB, `E_NOTE_CAPTURE`) store an element and a capture image the caller made (the web Studio makes them in the person's browser) and start no browser; give either or both. `--label` (up to 24 characters, `E_NOTE_LABEL`) stores a short tag such as Teks, Musik or Visual in the note's `label` field. `--kind frame|range|transition|audio` (`E_NOTE_KIND`) and `--drawings JSON` (`E_NOTE_DRAWING`: up to 40 pen/rect/arrow drawings with a `#rrggbb` colour in a 1600x900 space) are kept in the note's `kind` and `drawings` fields; both are optional and older notes read without them. `E_NOTE_TIME`, `E_NOTE_SHAPE`, `E_NOTE_TEXT`, `E_NOTE_CAPTURE`, `E_REVISION_CONFLICT`. |
| `mosio notes capture P ID [--stage DIR \| --attach DIR \| --fail REASON]` | Take the capture of a note whose capture is `pending` or `failed` and attach it with the element. A failure is recorded on the note (`capture_status: "failed"`), not raised. `--stage` and `--attach` are the two halves for a host that must not hold its lock during the browser step. `E_NOTE_CAPTURE_STATE` when the note has nothing to capture. |
| `mosio notes delete P ID` | Delete a note a person wrote, with its capture, and record a revision. Prints the removed note (the input of `restore`). `E_NOTE_DELETE` when an agent wrote the note or has answered it. |
| `mosio notes restore P --note JSON` | Put a deleted note back from the JSON `delete` printed: same id, times and drawings; the capture is taken again (`capture_status: "pending"`). `E_NOTE_EXISTS` when the id is taken. |
| `mosio notes list P [--status open\|resolved\|wont-fix\|all] [--full]` | Summaries (whole notes with `--full`), open first, then by time, with `counts`. |
| `mosio notes show P ID` | The note, the capture file, the element's scene source line now (`source.at`) and whether the video changed since (`project.changed_since_note`). |
| `mosio notes reply P ID --text T` | Answer a note. |
| `mosio notes reopen P ID` | Open a closed note again (`E_NOTE_OPEN` when it is open). Records a revision; the note loses its `resolution`. |
| `mosio notes resolve P ID --revision REV [--status resolved\|wont-fix] [--text T]` | Close a note. `--revision` is required (HEAD, an id or a prefix) and must exist (`E_NOTE_REVISION`); an optional text is a closing reply. A closed note cannot be closed again (`E_NOTE_CLOSED`). |

### Comments from a review link

A client or a teammate with no account can comment on a render through the Hub's review page (`/review/{share}`, see
`mosio remote serve --hub` in [`CLI.md`](CLI.md)). `mosio notes pull-review P --hub URL
--render ID` turns those comments into notes of the project, in one revision (`notes: import N review comment(s) from render ID`):

- **Author** is `human:<the commenter's name>`; **time** is the comment's frame, with the project's fps at that revision; **revision**
  is the rendered revision (`revision.id`), not HEAD, so a later edit shows as `changed_since_note`. The project must have that
  revision (`E_RENDER_REVISION`: `mosio pull` first). **Scene** is filled in when HEAD is the rendered revision; for an older one
  the note is time-only. There is no shape, element or capture: a link comment is a frame and a text.
- **Source.** The note keeps `review: {comment, render, source: "review-link"}` (an extra field, kept when the document is written
  back). The comment id is what makes the import **idempotent**: a comment already there is not added again, and a run that adds
  nothing records no revision.
- **Not imported.** A comment whose frame is past the video, whose text holds a credential or has control characters, or that
  would take the project past 500 notes is listed in `skipped` with its reason; the others are still added.
- Visitors are anonymous: the name is whatever they typed. Treat link notes as input to read, not as an identity.

## Capture in the background

The capture is the slow part of adding a note: a cold Chromium takes 7 to 11 s, while writing the note and recording its
revision takes about 90 ms. The Studio therefore does not wait for it.

- **CLI.** `mosio notes add` keeps waiting for the capture by default: an agent that adds a note and reads
  `note.capture` or `note.element` right after gets them, as before. Pass `--defer-capture` to return at once.
- **Runtime and SDK.** `notes.add` returns at once with `capture: "pending"` and the note marked
  `capture_status: "pending"`; `wait_capture: true` waits instead. The runtime takes the capture in the background and
  emits a `notes.capture` event (`capture: "attached" | "failed"`, with the note after it); a client may also re-read
  with `notes.get` or `notes.list`. A pending note left by a restart is queued again when the bridge starts for the project (and by `notes.list`). The browser step times out after 3 minutes and marks the note failed.
- **Order.** Captures of one project run one at a time, in the order the notes were added. The browser step holds no
  lock, so more notes and other writes are not held up; only the short attach takes the write lock.
- **Attach, not a revision.** The attach updates `review/notes.json` and writes the capture in place and records no
  revision of its own: it is derived from the frame the note was made on, not a review edit. HEAD does not move, so a
  client's `base_revision` stays valid; only the working-tree token changes, and the runtime treats the token from
  before an attach as equal to the one after it, so a `base_tree` the client took before the attach still passes. The attach carries the Core's tree token as `--base-tree`, so an external edit that lands in between is a conflict (retried once), never folded into that equivalence. If the attach itself fails, the note is marked failed rather than left pending. The
  next notes revision records the files. Until then `mosio status` shows the tree as changed (only under `review/`).
- **Failure.** A capture that cannot be taken, or whose video changed before it was attached (it would show another
  frame), leaves the note with `capture_status: "failed"` and `capture_error`. The note, its region and its replies are
  intact; `mosio notes capture P ID` tries again.

## Agent tools (MCP)

The agent host registers four tools, defined once in `crates/mosio-agent/src/notes_tools.rs`:

| Tool | Class | What it does |
|---|---|---|
| `list_review_notes` | read | Notes, open first: id, time (frame and seconds), scene, element, text, status, reply count. `status` filters. |
| `get_review_note` | read | One note in full: the frame or range, the region, the element with its scene `file:line` now, replies, and the **capture as MCP image content**. |
| `reply_review_note` | write_project | Reply. Recorded as a revision of the real project, author `agent:<session>`. |
| `resolve_review_note` | write_project | Close a note. `revision` is required: the revision that holds the fix (for example the applied revision of an approved proposal), or HEAD to decline with `status: wont-fix`. |

Notes are in the real project, so the tools read and write the project, not the session workspace. Reads never write.
The two writes change the revision history, so each call needs the human's approval, like applying a proposal; a grant
of "always" is never honoured for them. Results carry no host paths. The usual flow: `list_review_notes` → `get_review_note` →
`propose_project_patch` → (the human approves) → `resolve_review_note` with the applied revision.

### Exposing the tools from another host (standalone `mosio mcp`)

`notes_tools` depends only on `Core` (which runs the `mosio` binary), the project directory and a few shared types
(`ToolDef`, `ToolOutput`, `Image`):

```rust
let tools = mosio_agent::notes_tools::defs();           // ToolDef: name, title, description, class, input_schema
if mosio_agent::notes_tools::is_notes_tool(name) {      // list_review_notes | get_review_note | reply_review_note | resolve_review_note
    let out = mosio_agent::notes_tools::call(&core, &project, name, &args,
        &mosio_agent::notes_tools::agent_author("my-session"), &cancel).await?;   // out.result + out.images
}
```

A server that serves `ToolDef::mcp()` for `defs()` and returns `out.result` as `structuredContent` and `out.images` as
`image` content blocks exposes the same four tools with the same arguments, checks and errors. The permission class of
each tool is in `ToolDef::class`; the host decides how to ask for the two writes.

## SDK and runtime

Protocol methods (`packages/protocol/src/notes.ts`): `notes.list`, `notes.get` (feature `notes.read`) and `notes.add`,
`notes.reply`, `notes.resolve` (feature `notes.write`, mutating). SDK: `project.notes.list(status)`, `.get(id)`,
`.add({frame, end_frame?, shape?, text, wait_capture?})`, `.reply(id, text)`, `.resolve(id, revision_id, {status?, text?})`. A write
carries the base like every mutation and returns `{note, revision, tree}`; `get` returns `capture_url`, `source`,
`changed_since_note` and `head`.

Guards of the local runtime:

- The author of a write is `human:studio`, set by the runtime. It is not a request field (requests are strict), so a
  page cannot sign a note as an agent. Agents write through the CLI or the MCP tools, as themselves.
- Requests are bounded: text 1 to 4000 characters, shapes finite within +-100000 px, strokes at most 2048 points,
  ids `n<digits>`, a range end after its start, a closed `status`, `resolve` must name a revision.
- The base (`base_tree`, `base_revision`) is checked under the runtime's write lock, and the Core checks its own token
  again under the project lock, so a writer in between is a conflict. A refused write writes nothing.
- The capture is served by URL (a copy with a 10 minute TTL, CORS for allowed origins only), never as a path. The path
  in `notes.json` is project data, so it must be exactly `review/captures/n<digits>.png`, a regular file below plain
  directories (no link anywhere), a PNG and at most 8 MiB, or no image is served.
- Errors name project-relative paths and codes only, never a host path.
- The mock runtime keeps notes in memory (no capture, no element) and says so in its capabilities.

## Studio

Review mode adds three things, all from the notes the runtime returns:

- **Overlay on the Player.** The tools above the stage (point, box, arrow, stroke) draw on the paused frame. Press and
  drag on the frame, release, type the comment and press **Add note**. **End range at playhead** turns the note into a
  time range once the playhead is after its frame. Notes near the playhead (or inside their range) are drawn on the
  frame with a numbered pin. Pointing is by composition pixel, so notes survive zoom and resize.
- **Notes panel** (below History). Open notes first; each card has the capture, the text, the element and its source
  line, the replies (an agent's are marked), the status, and the revision that resolved it. Click the time to jump.
  Reply, **Mark resolved** and **Won't fix** are there too.
- **Markers on the timeline ruler** at each note's time (a bar for a range). Click one to select the note and move the
  playhead to it.

An agent's `mosio notes resolve` (or an MCP call) changes the project's files; the Studio sees it through the runtime's
change events (and a slow poll) and shows the reply, the status and the revision without a reload. A saved Review
layout from before this release has no Notes panel until you reset the layout (palette: Reset layout).

## Limits

- Hybrid projects (clips on tracks): a note on a frame outside every HTML scene is stored without a scene, element or
  capture (`W_NOTE_NO_SCENE`).
- Inside a transition the capture shows the incoming scene alone, not the blend.
- The capture needs Chromium (the same toolchain as `preview`). The Core captures with the lock held, so a note takes a
  few seconds and other writers wait.
- Notes are not merged across branches: two copies of a project that both add `n3` conflict like any file.

## Tests

`crates/mosio/src/notes.rs` and `crates/mosio/tests/notes_cli.rs` (store, time mapping, element resolution, drawing,
conflicts, the CLI through the binary); `scripts/acceptance/notes.sh` (a real Chromium capture, `notes-1` to `notes-4`);
`crates/mosio-agent/tests/notes_tools.rs` (the four tools over the Core); `tests/protocol/notes.test.ts`,
`tests/sdk/notes.test.ts` (mock) and `tests/sdk/notes-core.test.ts` (real Core and bridge, the guards);
`apps/studio/test/notes.test.ts`; `apps/studio/e2e/notes.spec.ts` (draw a box at 2.0 s, comment, marker, an agent
resolves through the CLI, the Studio shows it resolved).
