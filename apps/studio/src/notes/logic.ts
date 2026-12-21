/**
 * Review notes: the pure parts. Drag points to a note shape (composition pixels), which notes show at a frame, labels,
 * and what a runtime must offer. No DOM, no runtime: unit-tested in apps/studio/test/notes.test.ts.
 */
import type { CapabilitiesData, NoteData, NoteShapeData, RevisionInfoData } from "@mosio/protocol";
import { versionNumber, versionsOf } from "../state/model.ts";

export type NoteTool = "off" | "point" | "box" | "arrow" | "stroke";
export const NOTE_TOOLS: readonly Exclude<NoteTool, "off">[] = ["point", "box", "arrow", "stroke"];
export interface Pt {
  x: number;
  y: number;
}

/** smallest box side / arrow length that counts as a drawn shape, in composition px */
export const MIN_SHAPE = 4;
/** stroke points closer than this (composition px) to the previous one are dropped; a stroke has at most 2048 points */
const STROKE_STEP = 3;
const STROKE_MAX = 2048;

const r2 = (n: number) => Math.round(n * 100) / 100;
export const clampPt = (p: Pt, w: number, h: number): Pt => ({ x: r2(Math.min(w, Math.max(0, p.x))), y: r2(Math.min(h, Math.max(0, p.y))) });

/** the pointer path of a drag, in composition px → the shape the runtime stores (null when it is too small to be one) */
export function shapeFromDrag(tool: Exclude<NoteTool, "off">, path: Pt[], comp: { w: number; h: number }): NoteShapeData | null {
  const pts = path.map((p) => clampPt(p, comp.w, comp.h));
  const first = pts[0];
  const last = pts[pts.length - 1];
  if (!first || !last) return null;
  switch (tool) {
    case "point":
      return { kind: "point", at: first };
    case "box": {
      const x = Math.min(first.x, last.x);
      const y = Math.min(first.y, last.y);
      const width = r2(Math.abs(last.x - first.x));
      const height = r2(Math.abs(last.y - first.y));
      return width >= MIN_SHAPE && height >= MIN_SHAPE ? { kind: "box", rect: { x, y, width, height } } : null;
    }
    case "arrow":
      return Math.hypot(last.x - first.x, last.y - first.y) >= MIN_SHAPE ? { kind: "arrow", from: first, to: last } : null;
    case "stroke": {
      const kept: Pt[] = [];
      for (const p of pts) {
        const prev = kept[kept.length - 1];
        if (!prev || Math.hypot(p.x - prev.x, p.y - prev.y) >= STROKE_STEP) kept.push(p);
      }
      if (kept[kept.length - 1] !== last) kept.push(last);
      const bx = pts.map((p) => p.x);
      const by = pts.map((p) => p.y);
      if (kept.length < 2 || Math.hypot(Math.max(...bx) - Math.min(...bx), Math.max(...by) - Math.min(...by)) < MIN_SHAPE) return null;
      if (kept.length > STROKE_MAX) {
        const stride = kept.length / STROKE_MAX;
        const thin = Array.from({ length: STROKE_MAX - 1 }, (_, i) => kept[Math.floor(i * stride)]!);
        thin.push(kept[kept.length - 1]!);
        return { kind: "stroke", points: thin };
      }
      return { kind: "stroke", points: kept };
    }
  }
}

/** where the note's pin sits: the point, the top-left of a box, the start of an arrow or stroke */
export function pinOf(shape: NoteShapeData | null | undefined): Pt | null {
  if (!shape) return null;
  switch (shape.kind) {
    case "point":
      return shape.at;
    case "box":
      return { x: shape.rect.x, y: shape.rect.y };
    case "arrow":
      return shape.from;
    case "stroke":
      return shape.points[0] ?? null;
    default:
      return null;
  }
}

const fpsOf = (rate: { num: number; den: number }) => rate.num / rate.den;

/** the note is drawn at `frame`: inside its time range, or within half a second of its frame */
export function noteVisibleAt(n: NoteData, frame: number, rate: { num: number; den: number }): boolean {
  if (n.time.end_frame !== undefined) return frame >= n.time.frame && frame < n.time.end_frame;
  return Math.abs(frame - n.time.frame) <= Math.max(1, Math.round(fpsOf(rate) / 2));
}

export const noteNumber = (id: string) => id.replace(/^n/, "");

export function timeLabel(n: NoteData): string {
  const s = (v: number) => `${v.toFixed(2)} s`;
  return n.time.end_time_s !== undefined ? `${s(n.time.time_s)} – ${s(n.time.end_time_s)}` : s(n.time.time_s);
}

/** who wrote a note, in the Studio's words: Kamu, Agen, or the name */
export function whoName(a: { kind: string; id: string }): string {
  return a.kind === "agent" ? "Agen" : a.kind === "human" && (a.id === "studio" || a.id === "local") ? "Kamu" : a.id;
}

export function authorLabel(a: { kind: string; id: string }): string {
  if (a.kind === "agent") return "Agent";
  if (a.kind === "human") return a.id === "studio" || a.id === "local" ? "You" : a.id;
  return a.id;
}

export const statusLabel = (s: NoteData["status"]) => (s === "wont-fix" ? "Won't fix" : s === "resolved" ? "Resolved" : s === "open" ? "Open" : "Unknown");
export const statusTone = (s: NoteData["status"]) => (s === "open" ? ("warning" as const) : s === "resolved" ? ("success" as const) : ("neutral" as const));
export const shapeLabel = (s: NoteShapeData | undefined) => (s ? { point: "Point", box: "Box", arrow: "Arrow", stroke: "Stroke" }[s.kind] : "Time only");

/** open notes first, then in time order (the Core sorts the same way; this keeps a local merge stable) */
export function sortNotes(notes: NoteData[]): NoteData[] {
  return [...notes].sort((a, b) => Number(a.status !== "open") - Number(b.status !== "open") || a.time.frame - b.time.frame || Number(noteNumber(a.id)) - Number(noteNumber(b.id)));
}

/** a note a person wrote and no agent has answered can be deleted (the Core refuses the rest) */
export const canDeleteNote = (n: NoteData): boolean => n.author.kind === "human" && !n.replies.some((r) => r.author.kind === "agent");

/** what the runtime offers for notes */
export function notesSupport(caps: CapabilitiesData | null | undefined): { read: boolean; write: boolean } {
  const f = caps?.features ?? {};
  return { read: f["notes.read"]?.supported === true, write: f["notes.write"]?.supported === true };
}

/** the end of a time range set from the playhead: it must lie after the note's frame (the end is exclusive) */
export const rangeEnd = (frame: number, playhead: number): number | null => (playhead > frame ? playhead : null);

/**
 * A note belongs to its scene: when scenes were reordered or retimed after it was written, its stored global frame
 * points at whatever plays there now. Put it back on its scene (the scene's start now + the note's frame inside it),
 * and move a range's end by the same amount. A note whose scene is gone keeps its stored time.
 */
export function anchorNotes(notes: NoteData[], scenes: readonly { id: string; start_frame: number; frames: number }[]): NoteData[] {
  if (!scenes.length) return notes;
  const at = new Map(scenes.map((s) => [s.id, s]));
  return notes.map((n) => {
    const s = n.scene && at.get(n.scene.id);
    if (!s) return n;
    const frame = s.start_frame + Math.min(n.scene!.frame, Math.max(0, s.frames - 1));
    const d = frame - n.time.frame;
    if (!d) return n;
    const sec = (f: number) => (f * n.time.fps.den) / n.time.fps.num;
    const end = n.time.end_frame !== undefined ? n.time.end_frame + d : undefined;
    return { ...n, time: { ...n.time, frame, time_s: sec(frame), ...(end !== undefined ? { end_frame: end, end_time_s: sec(end) } : {}) } };
  });
}

/** what the agent's work did to a note: fixed in vN (Cek opens Compare from the version before it), or not touched yet */
export type FixTag = { kind: "fixed"; n: number; before: string | null } | { kind: "unchanged" };

/** the version a revision belongs to: itself, or for a notes write the newest real version before it (log is newest first) */
function versionIndexAt(revs: RevisionInfoData[], id: string): number {
  const content = versionsOf(revs);
  const i = revs.findIndex((r) => r.id === id);
  if (i < 0) return -1;
  for (let j = i; j < revs.length; j++) {
    const k = content.indexOf(revs[j]!);
    if (k >= 0) return k;
  }
  return -1;
}

export function noteFixTag(n: NoteData, revs: RevisionInfoData[]): FixTag | null {
  const content = versionsOf(revs);
  if (n.status === "resolved" && n.resolution?.by.kind === "agent") {
    const k = versionIndexAt(revs, n.resolution.revision);
    const num = k >= 0 ? versionNumber(revs, content[k]!.id) : null;
    return num ? { kind: "fixed", n: num, before: content[k + 1]?.id ?? null } : null;
  }
  if (n.status === "open" && n.revision.id) {
    const made = versionIndexAt(revs, n.revision.id);
    // an agent version newer than the one the note was written on, and this note still open
    if (made > 0 && content.slice(0, made).some((r) => r.author.kind === "agent")) return { kind: "unchanged" };
  }
  return null;
}
