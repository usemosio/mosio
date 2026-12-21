/**
 * Preview interaction: element selection, hover inspection, point / rectangle / freehand annotations, pan & zoom,
 * and the structured agent context payload (protocol `AgentContextSelection`, schema "mosio.selection/1").
 *
 * All geometry is stored in composition pixels (converted from pointer coordinates with the inverse viewport
 * transform), so it survives zoom, pan, resizes and device pixel ratio changes. Element IDs and source
 * references are attached only when the provider reports a reliable mapping; otherwise mapping = "coordinates".
 */
import { AgentContextSelection, MosioError, resolveFrame, layoutTimeline, type AgentContextSelectionData } from "@mosio/protocol";
import type { PickResult } from "../providers/types.ts";
import { toComposition, toProtocolViewport, zoomAt, insideComposition } from "../viewport.ts";
import type { Player } from "../player.ts";

export type Tool = "select" | "pin" | "box" | "pen" | "pan";

export interface Point {
  x: number;
  y: number;
}

export type AnnotationShape = { kind: "point"; at: Point } | { kind: "rect"; rect: { x: number; y: number; width: number; height: number } } | { kind: "freehand"; points: Point[] };

export interface Annotation {
  id: string;
  shape: AnnotationShape;
  frame: number;
  revision_id: string | null;
  note: string;
  author: { kind: "user" | "agent"; name?: string };
  created_at: string;
  /** element under the annotation when one was reliably mapped */
  pick: PickResult | null;
}

export interface Selection {
  frame: number;
  at: Point;
  pick: PickResult;
}

export interface InteractionState {
  tool: Tool;
  hover: PickResult | null;
  selection: Selection | null;
  annotations: Annotation[];
  draft: AnnotationShape | null;
  activeAnnotation: string | null;
}

let annSeq = 0;
const rid = () => `a${Date.now().toString(36)}${(annSeq++).toString(36)}`;

export class InteractionController {
  private surface: HTMLElement | null = null;
  private off: (() => void)[] = [];
  private hoverPending = false;
  private drag: { start: Point; startClient: Point; panStart?: { x: number; y: number } } | null = null;
  constructor(private p: Player) {}

  get state(): InteractionState {
    const s = this.p.store.get();
    return { tool: s.tool, hover: s.hover, selection: s.selection, annotations: s.annotations, draft: s.draft, activeAnnotation: s.activeAnnotation };
  }

  setTool(tool: Tool) {
    this.p.store.set({ tool, hover: null, draft: null });
    if (this.surface) this.surface.style.cursor = tool === "pan" ? "grab" : tool === "select" ? "default" : "crosshair";
  }

  attach(surface: HTMLElement) {
    this.surface = surface;
    const on = <K extends keyof HTMLElementEventMap>(t: K, f: (e: HTMLElementEventMap[K]) => void, o?: AddEventListenerOptions) => {
      surface.addEventListener(t, f as EventListener, o);
      this.off.push(() => surface.removeEventListener(t, f as EventListener, o));
    };
    on("pointerdown", (e) => this.down(e));
    on("pointermove", (e) => this.move(e));
    on("pointerup", (e) => void this.up(e));
    on("pointerleave", () => this.p.store.set({ hover: null }));
    on("wheel", (e) => this.wheel(e), { passive: false });
    this.setTool(this.p.store.get().tool);
  }

  /** client (CSS px, viewport) → composition px */
  toComp(clientX: number, clientY: number): Point {
    const r = this.surface!.getBoundingClientRect();
    return toComposition(this.p.viewport, clientX - r.left, clientY - r.top);
  }

  private down(e: PointerEvent) {
    if (e.button === 1 || this.state.tool === "pan" || (e.button === 0 && e.altKey)) {
      const s = this.p.store.get();
      this.drag = { start: this.toComp(e.clientX, e.clientY), startClient: { x: e.clientX, y: e.clientY }, panStart: { x: s.panX, y: s.panY } };
      if (s.fit !== "custom" && s.fit !== "actual") this.p.setZoom(s.zoom, undefined, true);
      this.surface!.setPointerCapture(e.pointerId);
      return;
    }
    if (e.button !== 0) return;
    const pt = this.toComp(e.clientX, e.clientY);
    const tool = this.state.tool;
    if (tool === "box") this.p.store.set({ draft: { kind: "rect", rect: { x: pt.x, y: pt.y, width: 0, height: 0 } } });
    else if (tool === "pen") this.p.store.set({ draft: { kind: "freehand", points: [pt] } });
    this.drag = { start: pt, startClient: { x: e.clientX, y: e.clientY } };
    this.surface!.setPointerCapture(e.pointerId);
  }

  private move(e: PointerEvent) {
    const pt = this.toComp(e.clientX, e.clientY);
    const d = this.drag;
    if (d?.panStart) {
      this.p.panTo(d.panStart.x + (e.clientX - d.startClient.x), d.panStart.y + (e.clientY - d.startClient.y));
      return;
    }
    const draft = this.p.store.get().draft;
    if (d && draft?.kind === "rect") {
      this.p.store.set({ draft: { kind: "rect", rect: { x: Math.min(d.start.x, pt.x), y: Math.min(d.start.y, pt.y), width: Math.abs(pt.x - d.start.x), height: Math.abs(pt.y - d.start.y) } } });
      return;
    }
    if (d && draft?.kind === "freehand") {
      const last = draft.points[draft.points.length - 1]!;
      const minStep = 2 / this.p.viewport.scale; // ~2 screen px
      if (Math.hypot(pt.x - last.x, pt.y - last.y) >= minStep && draft.points.length < 4096) this.p.store.set({ draft: { kind: "freehand", points: [...draft.points, pt] } });
      return;
    }
    if (!d && this.state.tool === "select" && this.p.capabilities?.elementPicking && !this.p.store.get().playing && !this.hoverPending) {
      this.hoverPending = true;
      requestAnimationFrame(() => {
        this.hoverPending = false;
        if (!insideComposition(this.p.viewport, pt)) return this.p.store.set({ hover: null });
        void this.p.pick(pt.x, pt.y).then((h) => this.p.store.set({ hover: h }), () => {});
      });
    }
  }

  private async up(e: PointerEvent) {
    const d = this.drag;
    this.drag = null;
    if (!d) return;
    if (d.panStart) return;
    const pt = this.toComp(e.clientX, e.clientY);
    const tool = this.state.tool;
    const draft = this.p.store.get().draft;
    this.p.store.set({ draft: null });
    if (tool === "select") {
      if (!insideComposition(this.p.viewport, pt)) return this.clearSelection();
      const pick = (await this.p.pick(pt.x, pt.y)) ?? { element_id: null, scene_id: null, rect: null, source_reference: null, mapping: "coordinates" as const };
      this.p.store.set({ selection: { frame: this.p.frame.get(), at: pt, pick } });
      this.p.events.emit("selection", this.p.store.get().selection);
    } else if (tool === "pin") {
      await this.add({ kind: "point", at: pt });
    } else if (tool === "box" && draft?.kind === "rect" && draft.rect.width > 2 && draft.rect.height > 2) {
      await this.add(draft);
    } else if (tool === "pen" && draft?.kind === "freehand" && draft.points.length >= 2) {
      await this.add(draft);
    }
  }

  private wheel(e: WheelEvent) {
    if (!(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    const r = this.surface!.getBoundingClientRect();
    this.p.zoomBy(Math.exp(-e.deltaY / 400), e.clientX - r.left, e.clientY - r.top);
  }

  async add(shape: AnnotationShape, note = "", author: Annotation["author"] = { kind: "user" }): Promise<Annotation> {
    const centre = shape.kind === "point" ? shape.at : shape.kind === "rect" ? { x: shape.rect.x + shape.rect.width / 2, y: shape.rect.y + shape.rect.height / 2 } : shape.points[0]!;
    let pick: PickResult | null = null;
    try {
      pick = await this.p.pick(centre.x, centre.y);
    } catch {
      /* coordinate-only annotation */
    }
    const a: Annotation = { id: rid(), shape, frame: this.p.frame.get(), revision_id: this.p.revisionId, note, author, created_at: new Date().toISOString(), pick };
    this.p.store.set((s) => ({ annotations: [...s.annotations, a], activeAnnotation: a.id }));
    this.p.events.emit("annotation", a);
    return a;
  }

  updateNote(id: string, note: string) {
    this.p.store.set((s) => ({ annotations: s.annotations.map((a) => (a.id === id ? { ...a, note } : a)) }));
  }
  remove(id: string) {
    this.p.store.set((s) => ({ annotations: s.annotations.filter((a) => a.id !== id), activeAnnotation: s.activeAnnotation === id ? null : s.activeAnnotation }));
  }
  clearSelection() {
    this.p.store.set({ selection: null });
    this.p.events.emit("selection", null);
  }
  /** annotations drawn on a given revision (revision-aware review) */
  annotationsFor(revisionId: string | null) {
    return this.state.annotations.filter((a) => a.revision_id === revisionId);
  }

  /**
   * Structured context for an agent. Uses (in order) the given annotation, the active annotation, the current
   * selection; includes the time range set on the player. Throws E_BAD_REQUEST if the result is not schema-valid.
   */
  context(instruction: string, opts: { annotationId?: string } = {}): AgentContextSelectionData {
    const p = this.p;
    const s = p.store.get();
    const snap = p.snapshot;
    if (!snap) throw new MosioError("E_NOT_LOADED", "player has no project loaded");
    const ann = s.annotations.find((a) => a.id === (opts.annotationId ?? s.activeAnnotation)) ?? null;
    const frame = ann?.frame ?? s.selection?.frame ?? p.frame.get();
    const pick = ann ? ann.pick : (s.selection?.pick ?? null);
    const layout = layoutTimeline(snap.scenes, snap.transitions, snap.composition.total_frames);
    const res = resolveFrame(layout, frame);
    const top = res.layers[res.layers.length - 1];
    const sceneId = pick?.scene_id ?? top?.sceneId ?? null;
    const layer = res.layers.find((l) => l.sceneId === sceneId);
    const elementMapped = pick?.mapping === "element" && !!pick.element_id;
    const annBox = ann
      ? ann.shape.kind === "rect"
        ? ann.shape.rect
        : ann.shape.kind === "point"
          ? { x: ann.shape.at.x, y: ann.shape.at.y, width: 0, height: 0 }
          : bbox(ann.shape.points)
      : null;
    const payload = {
      schema: "mosio.selection/1" as const,
      project_id: p.projectId!,
      revision_id: ann?.revision_id ?? p.revisionId,
      composition_id: sceneId ?? "timeline",
      element_id: elementMapped ? pick!.element_id : null,
      frame,
      scene_frame: layer ? layer.localFrame : null,
      time_range: s.timeRange,
      bounding_box: elementMapped && pick!.rect ? pick!.rect : annBox,
      viewport_transform: toProtocolViewport(p.viewport),
      source_reference: elementMapped ? pick!.source_reference : null,
      annotation: ann ? { id: ann.id, shape: ann.shape, frame: ann.frame, revision_id: ann.revision_id, note: ann.note, author: ann.author, created_at: ann.created_at } : null,
      user_instruction: instruction,
      preview: { provider: p.providerKind, exact: !!p.capabilities?.exact },
      mapping: elementMapped ? ("element" as const) : ("coordinates" as const),
    };
    const v = AgentContextSelection.safeParse(payload);
    if (!v.success) throw new MosioError("E_BAD_REQUEST", `context payload invalid: ${v.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`);
    return v.data;
  }

  detach() {
    this.off.forEach((f) => f());
    this.off = [];
    this.surface = null;
  }
}

function bbox(pts: Point[]) {
  const xs = pts.map((p) => p.x);
  const ys = pts.map((p) => p.y);
  const x = Math.min(...xs);
  const y = Math.min(...ys);
  return { x, y, width: Math.max(...xs) - x, height: Math.max(...ys) - y };
}

export { zoomAt };
