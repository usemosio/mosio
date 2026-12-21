/**
 * Studio focus (`mosio.focus/1`): what the person is looking at in the Studio right now, for an external agent CLI
 * (Claude Code, Codex, ...) working in the same project folder. The Studio page posts a `FocusUpdate` to its host
 * (`POST /__studio/api/focus`); the host validates it, stamps it and writes `<project>/.mosio/focus.json` atomically.
 * Agents read that file through `mosio focus` or the `studio_focus` MCP tool; nothing has to talk to the host.
 *
 * `.mosio/` is the Core's state directory: it is never part of a revision tree, so writing focus never makes the
 * project dirty. The selection is the Player's `mosio.selection/1` payload unchanged.
 */
import { z } from "zod";
import { AgentContextSelection, Frame } from "./schema.ts";
import { NoteId } from "./notes.ts";

export const FOCUS_SCHEMA = "mosio.focus/1";
/** largest request body the host accepts for a focus update (a freehand annotation is the big case) */
export const FOCUS_MAX_BYTES = 256 * 1024;
/** after this many seconds without an update, readers report the focus as stale */
export const FOCUS_STALE_AFTER_S = 1800;
/** the page should post at most this often (trailing debounce), and once more when the selection is cleared */
export const FOCUS_DEBOUNCE_MS = 250;

export const FocusPlayhead = z.strictObject({
  frame: Frame.describe("global frame under the playhead"),
  time_s: z.number().finite().nonnegative().describe("the same position in seconds"),
});

/** what the page sends: strict, bounded; the host adds the schema, project and timestamps */
export const FocusUpdate = z.strictObject({
  projectId: z.string().min(1).max(4096).describe("the opened project's id (its absolute directory), as the host returned it"),
  selection: AgentContextSelection.nullable().describe("the current selection, or null when nothing is selected"),
  playhead: FocusPlayhead.nullable(),
  scene_id: z.string().min(1).max(64).nullable().describe("the active scene (mosio.json scene id)"),
  note_id: NoteId.nullable().optional().describe("the review note open in the Studio, if any"),
});
export type FocusUpdateData = z.infer<typeof FocusUpdate>;

/** what `.mosio/focus.json` holds */
export const StudioFocus = z.strictObject({
  schema: z.literal(FOCUS_SCHEMA),
  updated_at: z.string().describe("ISO-8601, host clock"),
  updated_unix_ms: z.int().nonnegative(),
  host_pid: z.int().positive().describe("the Studio host process that wrote it"),
  selection: AgentContextSelection.nullable(),
  playhead: FocusPlayhead.nullable(),
  scene_id: z.string().nullable(),
  note_id: NoteId.nullable(),
});
export type StudioFocusData = z.infer<typeof StudioFocus>;
