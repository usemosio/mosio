---
name: mosio-studio
description: Work with a person who is looking at a Mosio project in Studio - open it for them, act on what they point at ("make this bigger", "fix this note"), answer and resolve their review notes, and avoid clashing with edits they make in Studio. Use it when the person mentions Studio, says "this", "here" or "the selected one" about a video, or asks to see or review a Mosio project.
---

# Mosio Studio

Studio is the local app where a person watches the video, scrubs, selects elements, draws review notes and edits code,
on the same project you edit. You keep working in the project folder through the CLI or MCP; Studio shows every change
as a revision. The `mosio-engine` skill owns the project rules and the loop.

## Open it for them

```sh
mosio studio ./my-video
```

It prints `{"ok": true, "url": "...?project=...", "token": "...", "project": "..."}` and keeps running. Give the person the
URL; it opens in full Chrome, Chromium or Edge on the same machine. Run it in the background and leave it running.
Errors and their fixes: `E_NOT_A_PROJECT` (no `mosio.json`; `mosio init` first), `E_STUDIO_NOT_BUILT`, `E_NODE_MISSING`
(Node 22.12 or newer).

## "This", "here", "the selected one"

When the person points instead of naming, read what Studio is showing them:

```sh
mosio focus . --json            # or the studio_focus MCP tool
```

| `status` | Do |
|---|---|
| `fresh` | act on `focus.selection` (an `element_id` when Studio knows the element, otherwise a box in composition pixels and a frame), `playhead` and `scene_id` |
| `no_selection` | Studio is open but nothing is selected: use `scene_id` and `playhead` if they settle it, otherwise ask |
| `stale` | the selection is old: confirm before acting |
| `not_open` | Studio is closed: ask what they mean |

Then edit, `mosio check`, and look before you answer at the frame they pointed at. Focus frames are global (the whole
film), while `mosio stills --at` counts frames inside a scene: use the selection's `scene_frame` with
`mosio stills . --scene <scene_id> --at <scene_frame>`. When `scene_frame` is null, subtract the scene's start (from
`mosio media clips .`, `scenes[].start`) from the global frame. In a project with footage or captions, `mosio media frame
. --frame N -o f.png` takes the global frame directly.
Say what changed in one line; the revision appears in Studio's History.

## Review notes

A note is a comment pinned to a frame and a region (point, box, arrow or stroke), with the element under it and a
capture. When Studio has a note open, `focus.note_id` names it, so "fix this note" works.

1. `mosio notes list .` for the open notes, `mosio notes show . ID` for one (its capture, element and source line).
   A note made in Studio returns at once and its capture follows in the background: while `capture_status` is
   `pending` the picture is not there yet (wait and read it again); `failed` (with `capture_error`) means it could not
   be taken, and `mosio notes capture . ID` tries again. The note's frame, region and text are usable either way.
2. Fix it, check it, take a still of that frame.
3. `mosio notes reply . ID --text "…"` to say what you did, then
   `mosio notes resolve . ID --revision REV` with the revision that holds the fix. A note you will not act on still gets a
   reply and `--status wont-fix`.

Replies and resolutions appear in Studio's Notes panel without a reload. For a full review of a render, use the
`mosio-review` skill.

## Sharing the project with a person

- They may edit in Studio at the same time: text in the inspector, code in the code editor, clips on the timeline.
  Before an edit, `mosio log .` shows their newest revisions; build on them, never restore an older file over them.
- Studio's code editor refuses to save over a file you changed in the meantime and offers a reload, and the CLI's
  `--base-rev` / `--base-tree` refuse an edit based on an old state. When either refuses, read the current files and
  redo the change on top.
- Their preview in Studio is live and approximate for footage; exact frames and the export come from the Core. When a
  frame must be exact, show them a still from `mosio stills` or `mosio media frame`.
- A render started in Studio shows in its Renders tab; ask before starting another long render while one is running
  there.

## Helping a person who is new to Studio

Point them to what they need, in a sentence each:

| They want to | In Studio |
|---|---|
| play, pause, step | Space or K; arrow keys step a frame |
| point at something for you | click it with the select tool (V), or scrub to the frame |
| leave feedback that is kept | Review mode (Ctrl Shift 2), pick a note tool, draw on the paused frame, write the comment |
| see what changed | History tab in the inspector; Review compares a revision with the current one |
| export | Render MP4 (Ctrl Shift E) |
| find any command | Ctrl K |

Every option and shortcut: `docs/STUDIO.md` in the Mosio repo.
