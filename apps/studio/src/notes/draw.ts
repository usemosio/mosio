/**
 * Drawing on a frame, the pure parts: three tools (Coret = pen, Kotak = rounded box, Panah = curved arrow), four colours,
 * the shapes a drag makes (stored on the note in a 1600x900 space, whatever the video's size), how each is drawn as SVG
 * (pen strokes through perfect-freehand) and the plain-text request a note becomes for an agent. No DOM: unit-tested
 * in apps/studio/test/draw.test.ts.
 */
import type { NoteData, NoteDrawingData } from "@mosio/protocol";
import { NOTE_STROKE_POINTS_MAX } from "@mosio/protocol";

export const SPACE = { w: 1600, h: 900 } as const;
export type DrawTool = "pen" | "rect" | "arrow";
export type Drawing = NoteDrawingData;
export interface Pt {
  x: number;
  y: number;
}

export const DRAW_TOOLS: readonly { id: DrawTool; label: string; key: string }[] = [
  { id: "pen", label: "Coret", key: "D" },
  { id: "rect", label: "Kotak", key: "R" },
  { id: "arrow", label: "Panah", key: "A" },
];
export const DRAW_COLORS: readonly { hex: string; label: string }[] = [
  { hex: "#ff4d6d", label: "Merah" },
  { hex: "#2f6bff", label: "Biru" },
  { hex: "#ffd24d", label: "Kuning" },
  { hex: "#ffffff", label: "Putih" },
];
export const DEFAULT_COLOR = DRAW_COLORS[0]!.hex;
/** at most this many drawings on one note (the Core refuses more) */
export const MAX_DRAWINGS = 40;

const r1 = (n: number) => Math.round(n * 10) / 10;
const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));
/** a point in the 1600x900 space, kept to the frame (a stroke that ends at the edge stays on it) */
export const toSpace = (p: Pt): Pt => ({ x: r1(clamp(p.x, 0, SPACE.w)), y: r1(clamp(p.y, 0, SPACE.h)) });

/** smallest drawings that count (in the 1600x900 space) */
const MIN_RECT = 8;
const MIN_ARROW = 10;
const PEN_STEP = 2;

/** the pointer path of a drag (1600x900 points) → the drawing it makes, or null when it is too small to be one */
export function drawingFromDrag(tool: DrawTool, path: readonly Pt[], color: string): Drawing | null {
  const pts = path.map(toSpace);
  const first = pts[0];
  const last = pts[pts.length - 1];
  if (!first || !last) return null;
  if (tool === "rect") {
    const width = r1(Math.abs(last.x - first.x));
    const height = r1(Math.abs(last.y - first.y));
    return width >= MIN_RECT && height >= MIN_RECT ? { type: "rect", color, x: Math.min(first.x, last.x), y: Math.min(first.y, last.y), width, height } : null;
  }
  if (tool === "arrow") return Math.hypot(last.x - first.x, last.y - first.y) >= MIN_ARROW ? { type: "arrow", color, from: first, to: last } : null;
  const kept: Pt[] = [];
  for (const p of pts) {
    const prev = kept[kept.length - 1];
    if (!prev || Math.hypot(p.x - prev.x, p.y - prev.y) >= PEN_STEP) kept.push(p);
  }
  const tail = kept[kept.length - 1];
  if (!tail || tail.x !== last.x || tail.y !== last.y) kept.push(last);
  const xs = pts.map((p) => p.x);
  const ys = pts.map((p) => p.y);
  if (kept.length < 2 || Math.hypot(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys)) < MIN_ARROW) return null;
  if (kept.length > NOTE_STROKE_POINTS_MAX) {
    const stride = kept.length / NOTE_STROKE_POINTS_MAX;
    const thin = Array.from({ length: NOTE_STROKE_POINTS_MAX - 1 }, (_, i) => kept[Math.floor(i * stride)]!);
    thin.push(kept[kept.length - 1]!);
    return { type: "pen", color, points: thin };
  }
  return { type: "pen", color, points: kept };
}

/** the box a drawing covers, for placing things next to it */
export function drawingBounds(d: Drawing): { x: number; y: number; w: number; h: number } {
  const pts = d.type === "pen" ? d.points : d.type === "arrow" ? [d.from, d.to] : [{ x: d.x, y: d.y }, { x: d.x + d.width, y: d.y + d.height }];
  const xs = pts.map((p) => p.x);
  const ys = pts.map((p) => p.y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}

/** an outline polygon → a closed SVG path through the midpoints of its edges (smooth, like the pen's ink) */
export function outlinePath(stroke: readonly (readonly number[])[]): string {
  if (!stroke.length) return "";
  const d: (string | number)[] = ["M", stroke[0]![0]!, stroke[0]![1]!, "Q"];
  stroke.forEach(([x0, y0], i) => {
    const [x1, y1] = stroke[(i + 1) % stroke.length]!;
    d.push(x0!, y0!, (x0! + x1!) / 2, (y0! + y1!) / 2);
  });
  d.push("Z");
  return d.join(" ");
}

// perfect-freehand loads the first time a pen stroke is needed (a tool picked, or a note with a stroke on screen)
type GetStroke = (pts: number[][], o: Record<string, unknown>) => number[][];
let freehand: GetStroke | null = null;
let freehandLoad: Promise<void> | null = null;
let freehandVersion = 0;
const freehandSubs = new Set<() => void>();
export function loadFreehand(): Promise<void> {
  freehandLoad ??= import("perfect-freehand").then((m) => {
    freehand = m.getStroke as unknown as GetStroke;
    freehandVersion++;
    freehandSubs.forEach((f) => f());
  });
  return freehandLoad;
}
/** for useSyncExternalStore: re-render the layer once the pen is loaded */
export const freehandStore = {
  subscribe: (f: () => void) => (freehandSubs.add(f), () => void freehandSubs.delete(f)),
  version: () => freehandVersion,
};

/** a finished drawing's SVG is worked out once per size and kept on it (the stroke under the pointer is the only one redone) */
const svgCache = new WeakMap<object, { key: string; svg: DrawingSvg }>();
export function drawingSvgCached(d: Drawing, w: number, h: number, emphasis = false): DrawingSvg {
  const key = `${Math.round(w)}x${Math.round(h)}:${emphasis ? 1 : 0}:${freehandVersion}`;
  const hit = svgCache.get(d);
  if (hit && hit.key === key) return hit.svg;
  const svg = drawingSvg(d, w, h, emphasis);
  svgCache.set(d, { key, svg });
  return svg;
}

/** how one drawing is drawn on a frame `w` x `h` px: path data and widths, all in screen px (the 1600x900 space scaled) */
export type DrawingSvg =
  | { t: "pen"; d: string; color: string }
  /** the pen's ink before perfect-freehand has loaded: a plain line, never a filled outline of raw points */
  | { t: "line"; d: string; color: string; sw: number }
  | { t: "rect"; x: number; y: number; w: number; h: number; rx: number; sw: number; color: string }
  | { t: "arrow"; curve: string; head: string; sw: number; color: string };

export function drawingSvg(d: Drawing, w: number, h: number, emphasis = false): DrawingSvg {
  const sx = w / SPACE.w;
  const sy = h / SPACE.h;
  const k = sx; // one stroke width for both axes, so a drawing on a tall frame keeps an even line
  const e = emphasis ? 1.15 : 1;
  const P = (p: Pt): Pt => ({ x: p.x * sx, y: p.y * sy });
  if (d.type === "pen") {
    const pts = d.points.map((p) => [p.x * sx, p.y * sy]);
    if (!freehand) return { t: "line", d: `M${pts.map((q) => `${q[0]} ${q[1]}`).join(" L")}`, color: d.color, sw: Math.max(2.5, 6 * k * e) };
    const stroke = freehand(pts, { size: 9 * k * e, thinning: 0.62, smoothing: 0.55, streamline: 0.5, simulatePressure: true, start: { taper: 18 * k }, end: { taper: 28 * k } });
    return { t: "pen", d: outlinePath(stroke), color: d.color };
  }
  if (d.type === "rect") {
    const a = P({ x: d.x, y: d.y });
    return { t: "rect", x: a.x, y: a.y, w: d.width * sx, h: d.height * sy, rx: 18 * k, sw: Math.max(2.5, 5 * k * e), color: d.color };
  }
  const a = P(d.from);
  const b = P(d.to);
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len = Math.hypot(dx, dy) || 1;
  const bend = len * 0.12;
  const cx = (a.x + b.x) / 2 + (-dy / len) * bend;
  const cy = (a.y + b.y) / 2 + (dx / len) * bend;
  const ang = Math.atan2(b.y - cy, b.x - cx);
  const hs = Math.min(34 * k, len * 0.35) * e;
  const hw = hs * 0.62;
  const bx = b.x - Math.cos(ang) * hs * 0.85;
  const by = b.y - Math.sin(ang) * hs * 0.85;
  const p1 = [b.x - Math.cos(ang) * hs + Math.sin(ang) * hw, b.y - Math.sin(ang) * hs - Math.cos(ang) * hw];
  const p2 = [b.x - Math.cos(ang) * hs - Math.sin(ang) * hw, b.y - Math.sin(ang) * hs + Math.cos(ang) * hw];
  return { t: "arrow", curve: `M${a.x} ${a.y} Q${cx} ${cy} ${bx} ${by}`, head: `M${b.x} ${b.y} L${p1[0]} ${p1[1]} L${p2[0]} ${p2[1]} Z`, sw: Math.max(3, 7 * k * e), color: d.color };
}

// ---------- note kinds ----------

export type NoteKind = "frame" | "range" | "transition" | "audio";
export const KINDS: Record<NoteKind, { label: string; icon: string }> = {
  frame: { label: "Frame", icon: "" },
  range: { label: "Rentang", icon: "" },
  transition: { label: "Transisi", icon: "◆" },
  audio: { label: "Suara", icon: "" },
};
/** a note's kind; older notes have none: a range when they have an end frame, else a frame */
export function kindOf(n: Pick<NoteData, "time"> & { kind?: string }): NoteKind {
  return n.kind === "range" || n.kind === "transition" || n.kind === "audio" || n.kind === "frame" ? n.kind : n.time.end_frame !== undefined ? "range" : "frame";
}
/** the CSS variables of a kind (fill, ink on the fill, readable text colour on the panel) */
export const kindVars = (k: NoteKind) => ({ fill: `var(--kind-${k})`, ink: `var(--kind-${k}-ink)`, tc: `var(--kind-${k}-tc)` });

export const drawingsOf = (n: { drawings?: NoteDrawingData[] }): NoteDrawingData[] => n.drawings ?? [];

// ---------- time ----------

/** "1:05": minutes and seconds, like the timeline ruler */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds + 1e-6));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

// ---------- the request an agent gets ----------

export interface SceneRefLite {
  id: string;
  start_frame: number;
  frames: number;
  title?: string | null;
}
const sceneLabel = (s: SceneRefLite | undefined) => s?.title?.trim() || s?.id || "?";
const sceneIndex = (scenes: readonly SceneRefLite[], frame: number) => {
  for (let i = scenes.length - 1; i >= 0; i--) if (frame >= scenes[i]!.start_frame) return i;
  return 0;
};

/** where a note is, in words: a transition between two scenes, a time range, or a time (and its scene) */
export function noteWhere(n: NoteData, scenes: readonly SceneRefLite[]): string {
  const kind = kindOf(n);
  if (kind === "transition") {
    const i = sceneIndex(scenes, n.time.frame);
    return i > 0 ? `transisi ${sceneLabel(scenes[i - 1])} → ${sceneLabel(scenes[i])}` : `transisi ke ${sceneLabel(scenes[i])}`;
  }
  if (n.time.end_time_s !== undefined) return `${clock(n.time.time_s)}–${clock(n.time.end_time_s)}`;
  return `${clock(n.time.time_s)}${scenes.length ? ` (scene ${sceneLabel(scenes[sceneIndex(scenes, n.time.frame)])})` : ""}`;
}

/** what the drawings say, as positions in percent of the frame: "kotak di x20% y55%, panah ke x70% y80%" */
export function drawingsText(ds: readonly Drawing[]): string {
  return ds
    .map((d) => (d.type === "rect" ? `kotak di x${Math.round((d.x / SPACE.w) * 100)}% y${Math.round((d.y / SPACE.h) * 100)}%` : d.type === "arrow" ? `panah ke x${Math.round((d.to.x / SPACE.w) * 100)}% y${Math.round((d.to.y / SPACE.h) * 100)}%` : "coretan"))
    .join(", ");
}

/** one open note as a line of the request */
export function noteText(n: NoteData, scenes: readonly SceneRefLite[]): string {
  const dr = drawingsText(drawingsOf(n));
  return `- [${kindOf(n) === "audio" ? "suara " : ""}${noteWhere(n, scenes)}] ${n.text}${dr ? ` (${dr})` : ""}`;
}

/** the whole request: the open notes, for any agent (pasted) or Claude (sent) */
export function notesPrompt(notes: readonly NoteData[], scenes: readonly SceneRefLite[], project: string, version: string | null): string {
  const open = notes.filter((n) => n.status === "open");
  return `Perbaiki video ${project}${version ? ` (${version})` : ""} sesuai catatan ini:\n${open.map((n) => noteText(n, scenes)).join("\n")}`;
}

/** the shape of the note for the Core's capture (the first drawing, in composition pixels), so a still shows what was marked */
export function captureShape(ds: readonly Drawing[], comp: { w: number; h: number }) {
  const d = ds[0];
  if (!d) return undefined;
  const fx = comp.w / SPACE.w;
  const fy = comp.h / SPACE.h;
  const q = (p: Pt) => ({ x: Math.round(p.x * fx * 100) / 100, y: Math.round(p.y * fy * 100) / 100 });
  if (d.type === "rect") return { kind: "box" as const, rect: { ...q({ x: d.x, y: d.y }), width: Math.round(d.width * fx * 100) / 100, height: Math.round(d.height * fy * 100) / 100 } };
  if (d.type === "arrow") return { kind: "arrow" as const, from: q(d.from), to: q(d.to) };
  // a scribble can be long and winding: the capture marks the box around it
  const b = drawingBounds(d);
  const w = Math.round(b.w * fx * 100) / 100;
  const h = Math.round(b.h * fy * 100) / 100;
  return w >= 4 && h >= 4 ? { kind: "box" as const, rect: { ...q({ x: b.x, y: b.y }), width: w, height: h } } : undefined;
}


/** the topmost drawing under a point (with some slack, so a thin line is easy to hit), or -1 */
export function drawingAt(drawings: readonly Drawing[], p: Pt, slack = 24): number {
  for (let i = drawings.length - 1; i >= 0; i--) {
    const b = drawingBounds(drawings[i]!);
    if (p.x >= b.x - slack && p.x <= b.x + b.w + slack && p.y >= b.y - slack && p.y <= b.y + b.h + slack) return i;
  }
  return -1;
}

/** "Coret", "Kotak" or "Panah": what a drawing is, for its chip and its label */
export const drawingName = (d: Drawing) => (d.type === "pen" ? "Coret" : d.type === "rect" ? "Kotak" : "Panah");
