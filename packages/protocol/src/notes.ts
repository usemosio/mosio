/**
 * Review notes (`mosio.notes/1`), additive within protocol v2: `notes.list`, `notes.get`, `notes.add`, `notes.reply`,
 * `notes.resolve`. A note marks a frame or a time range of the video with a region (composition pixels) and a comment;
 * agents read it through MCP/CLI, act on it and reply or resolve; the human sees both in the Studio.
 *
 * The data model is the Core's (`schemas/mosio.notes-1.schema.json`, docs/REVIEW-NOTES.md): the runtime relays the
 * `mosio notes` CLI, so the Core owns ids, element resolution, the capture image and the revision each edit records.
 * Request params are STRICT and bounded; results are tolerant like every received shape.
 *
 * Guards (the local-server rules): the AUTHOR of a write is the runtime's (`human:studio`), never a client field, so a page cannot sign
 * a note as an agent; text is 1..4000 characters; shapes are finite and bounded; ids are `n<digits>`; a write names
 * its base through the envelope (`base_tree` / `base_revision`) like every mutation, and `notes.resolve` must name a
 * revision (the Core refuses an unknown one). The capture is served by URL (a bridge file with a TTL), never as a host
 * path.
 */
import { z } from "zod";
import { BoundingBox, Frame, RationalSchema, RevisionId, RevisionInfo, openEnum } from "./schema.ts";

export const NOTE_TEXT_MAX = 4000;
export const NOTE_STROKE_POINTS_MAX = 2000;
export const NOTE_REPLY_MAX = 2000;
const COORD = 100_000;

export const NoteId = z.string().regex(/^n[0-9]{1,9}$/, "note id must look like n3");
const Coord = z.number().finite().min(-COORD).max(COORD);
const NoteText = z.string().trim().min(1).max(NOTE_TEXT_MAX);
const ReplyText = z.string().trim().min(1).max(NOTE_REPLY_MAX);

const PtParam = z.strictObject({ x: Coord, y: Coord });
const RectParam = z.strictObject({ x: Coord, y: Coord, width: Coord.min(0), height: Coord.min(0) });
/** the marked region, in composition pixels, as a client may send it */
export const NoteShapeParam = z.discriminatedUnion("kind", [
  z.strictObject({ kind: z.literal("point"), at: PtParam }),
  z.strictObject({ kind: z.literal("box"), rect: RectParam }),
  z.strictObject({ kind: z.literal("arrow"), from: PtParam, to: PtParam }),
  z.strictObject({ kind: z.literal("stroke"), points: z.array(PtParam).min(2).max(NOTE_STROKE_POINTS_MAX) }),
]);
const PtRes = z.object({ x: z.number(), y: z.number() });
/** the same, as a runtime reports it (tolerant) */
export const NoteShape = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("point"), at: PtRes }),
  z.object({ kind: z.literal("box"), rect: BoundingBox }),
  z.object({ kind: z.literal("arrow"), from: PtRes, to: PtRes }),
  z.object({ kind: z.literal("stroke"), points: z.array(PtRes) }),
]);
export type NoteShapeData = z.infer<typeof NoteShape>;

/** what a note is on: a frame, a time range, a transition between two clips, or the audio (Studio picks it from where the note is made) */
export const NOTE_KINDS = ["frame", "range", "transition", "audio"] as const;
export const NOTE_DRAWINGS_MAX = 40;
const DRAW_SPACE = 1600;
const DrawCoord = z.number().finite().min(-DRAW_SPACE).max(2 * DRAW_SPACE);
const DrawPt = z.strictObject({ x: DrawCoord, y: DrawCoord });
const DrawColor = z.string().regex(/^#[0-9a-fA-F]{6}$/, "colour must look like #ff4d6d");
/** the drawings on a frame, in a 1600x900 space (not composition pixels): Coret (pen), Kotak (rect), Panah (arrow) */
export const NoteDrawingParam = z.discriminatedUnion("type", [
  z.strictObject({ type: z.literal("pen"), color: DrawColor, points: z.array(DrawPt).min(2).max(NOTE_STROKE_POINTS_MAX) }),
  z.strictObject({ type: z.literal("rect"), color: DrawColor, x: DrawCoord, y: DrawCoord, width: DrawCoord.min(0), height: DrawCoord.min(0) }),
  z.strictObject({ type: z.literal("arrow"), color: DrawColor, from: DrawPt, to: DrawPt }),
]);
/** the same, as a runtime reports it (tolerant) */
export const NoteDrawing = z.discriminatedUnion("type", [
  z.object({ type: z.literal("pen"), color: z.string(), points: z.array(z.object({ x: z.number(), y: z.number() })) }),
  z.object({ type: z.literal("rect"), color: z.string(), x: z.number(), y: z.number(), width: z.number(), height: z.number() }),
  z.object({ type: z.literal("arrow"), color: z.string(), from: z.object({ x: z.number(), y: z.number() }), to: z.object({ x: z.number(), y: z.number() }) }),
]);
export type NoteDrawingData = z.infer<typeof NoteDrawing>;

export const NoteAuthor = z.object({ kind: openEnum(["human", "agent", "system"]), id: z.string() });

export const NoteSchema = z.object({
  id: z.string(),
  created: z.string(),
  updated: z.string(),
  author: NoteAuthor,
  /** what the note was made on: HEAD at that moment (null before the first revision) and the working-tree token */
  revision: z.object({ id: z.string().nullable(), tree: z.string(), content: z.string().optional() }),
  time: z.object({
    fps: RationalSchema,
    /** global frame on the project timeline */
    frame: Frame,
    time_s: z.number(),
    /** a time range: the exclusive end frame */
    end_frame: Frame.optional(),
    end_time_s: z.number().optional(),
  }),
  /** the scene `time.frame` falls in (the incoming scene inside a transition) and its scene-local frame */
  scene: z.object({ id: z.string(), frame: Frame }).optional(),
  shape: NoteShape.optional(),
  /** the data-mosio-id element under the region at that frame */
  element: z.object({ id: z.string(), scene: z.string(), rect: BoundingBox, at: z.string().optional() }).optional(),
  text: z.string(),
  /** what the note is about (Studio: Teks, Musik, Visual); absent on notes made without one */
  label: z.string().optional(),
  /** what the note is on; absent on older notes (read as range with an end frame, else frame) */
  kind: openEnum(NOTE_KINDS).optional(),
  /** drawings on the frame (1600x900 space); absent when there are none */
  drawings: z.array(NoteDrawing).optional(),
  replies: z.array(z.object({ id: z.string(), created: z.string(), author: NoteAuthor, text: z.string() })),
  status: openEnum(["open", "resolved", "wont-fix"]),
  resolution: z.object({ revision: z.string(), by: NoteAuthor, at: z.string() }).optional(),
  /** the still of that frame with the region drawn on it (a project file); `notes.get` carries a URL for it */
  capture: z.object({ path: z.string(), width: Frame, height: Frame }).optional(),
  /**
   * `pending`: the note is stored and its capture (and element) are still being taken in the background; the
   * `notes.capture` event announces the result. `failed`: the capture could not be taken (`capture_error`); the note
   * stands. Absent once the capture is attached, and for a note that never had one.
   */
  capture_status: openEnum(["pending", "failed"]).optional(),
  capture_error: z.string().optional(),
});
export type NoteData = z.infer<typeof NoteSchema>;

export const NoteCounts = z.object({ open: z.number(), resolved: z.number(), "wont-fix": z.number() });

export const NoteListResult = z.object({ counts: NoteCounts, notes: z.array(NoteSchema) });
export const NoteGetResult = z.object({
  note: NoteSchema,
  /** where the element is in the scene source now (the scene may have changed since the note was made) */
  source: z.object({ file: z.string(), line: z.number(), column: z.number().optional(), at: z.string() }).nullable(),
  /** the video changed since the note was made (the working tree differs from the tree it was made on) */
  changed_since_note: z.boolean(),
  head: z.string().nullable(),
  capture_url: z.string().nullable(),
});
/** a note write: the note after it, the revision it recorded and the post-write working-tree token */
export const NoteWriteResult = z.object({
  note: NoteSchema,
  revision: RevisionInfo,
  tree: z.string(),
  /** `notes.add` only: `pending` when the capture is taken after the call returns, `attached` when it was taken (`wait_capture`) */
  capture: openEnum(["pending", "attached", "none"]).optional(),
});

const ProjectRef = z.strictObject({ project_id: z.string().min(1).max(512) });

export const NoteParams = {
  list: ProjectRef.extend({ status: z.enum(["open", "resolved", "wont-fix", "all"]).default("all") }),
  get: ProjectRef.extend({ id: NoteId }),
  add: ProjectRef.extend({
    /** global frame; `end_frame` makes it a time range (exclusive end) */
    frame: Frame,
    end_frame: Frame.optional(),
    shape: NoteShapeParam.optional(),
    text: NoteText,
    /** what the note is about (a short word: Teks, Musik, Visual) */
    label: z.string().trim().min(1).max(24).optional(),
    kind: z.enum(NOTE_KINDS).optional(),
    drawings: z.array(NoteDrawingParam).max(NOTE_DRAWINGS_MAX).optional(),
    /** the web Studio's browser made these (the Cloud host has no browser): the `data-mosio-id` under the region, and a PNG data URL (at most ~1 MB) of the frame with the region drawn on it */
    element: z.strictObject({ id: z.string().min(1).max(256), rect: z.strictObject({ x: z.number(), y: z.number(), width: z.number().min(0), height: z.number().min(0) }) }).optional(),
    capture: z.string().max(1_400_000).regex(/^data:image\/png;base64,[A-Za-z0-9+/=]+$/).optional(),
    /** wait for the capture before returning (slow: a browser starts). Default false: the note returns with `capture: "pending"` */
    wait_capture: z.boolean().optional(),
  }).refine((p) => p.end_frame === undefined || p.end_frame > p.frame, { message: "end_frame must be after frame", path: ["end_frame"] }),
  reply: ProjectRef.extend({ id: NoteId, text: ReplyText }),
  /** open a closed note again (a mutation: records a revision) */
  reopen: ProjectRef.extend({ id: NoteId }),
  /** delete a note a person wrote (and its capture); refused when an agent answered it. The result carries the removed note */
  delete: ProjectRef.extend({ id: NoteId }),
  /** put a deleted note back (undo of delete): the `note` that `delete` returned, as it was */
  restore: ProjectRef.extend({ note: NoteSchema }),
  resolve: ProjectRef.extend({
    id: NoteId,
    /** the revision that holds the fix (or HEAD); required, the Core refuses an unknown one */
    revision_id: RevisionId.regex(/^[A-Za-z0-9][A-Za-z0-9_.:-]*$/, "revision_id must be HEAD or a revision id"),
    status: z.enum(["resolved", "wont-fix"]).default("resolved"),
    text: ReplyText.optional(),
  }),
};

export const NOTES_FEATURES = ["notes.read", "notes.write"] as const;
