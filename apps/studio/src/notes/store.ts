/**
 * Review notes state for the Studio: the runtime's notes (read through the SDK `notes.*` methods), the tool and the
 * draft being drawn, the selected note and the capture URLs. The runtime owns every note; this store only holds what
 * it last read and refetches on runtime events (an agent resolving a note through the CLI changes the project files)
 * and on a slow poll. Writes go through the SDK (author `human:studio`, a revision each) and are retried once after a
 * revision conflict, because a note edit commutes with whatever moved the tree (the Core applies it to the latest
 * document under its lock).
 */
import { humanError } from "../state/errors.ts";
import type { NoteData, NoteDrawingData, NoteShapeData } from "@mosio/protocol";
import type { NoteTool } from "./logic.ts";
import { anchorNotes, canDeleteNote, sortNotes } from "./logic.ts";
import { DEFAULT_COLOR, MAX_DRAWINGS, captureShape, loadFreehand, type DrawTool, type NoteKind } from "./draw.ts";

export interface NoteDetail {
  capture_url: string | null;
  source: { at: string } | null;
  changed_since_note: boolean;
  fetchedAt: number;
}

export interface Draft {
  shape: NoteShapeData | null;
  frame: number;
  endFrame: number | null;
}

/**
 * The note being written in the simple Review: what it is on (a frame, a range, a transition, the audio), the drawings on
 * the frame (1600x900 space) and the drawing tool. `frame: null` = the playhead (a frame note follows it until you draw
 * or type); a range or audio note has its own start and end, a transition note the start of the clip it leads into.
 */
export interface Compose {
  kind: NoteKind;
  frame: number | null;
  endFrame: number | null;
  drawings: NoteDrawingData[];
  tool: DrawTool | null;
  color: string;
  /** the drawing picked to remove (a click on it, or its chip in the composer), or null */
  picked: number | null;
  /** how many drawing steps (add, remove, clear) Ctrl+Z can take back */
  undos: number;
}
export const freshCompose = (over: Partial<Compose> = {}): Compose => ({ kind: "frame", frame: null, endFrame: null, drawings: [], tool: null, color: DEFAULT_COLOR, picked: null, undos: 0, ...over });

export interface NotesState {
  loaded: boolean;
  error: string | null;
  notes: NoteData[];
  counts: { open: number; resolved: number; "wont-fix": number };
  selected: string | null;
  tool: NoteTool;
  draft: Draft | null;
  /** a write in flight ("add", "reply:n1", "resolve:n1") */
  busy: string | null;
  writeError: string | null;
  details: Record<string, NoteDetail>;
  compose: Compose;
  /** the note the pointer is over (in the list or on the timeline): highlighted both places, its drawing previewed */
  peek: string | null;
}

/** the part of the SDK project handle the store uses (tests pass a fake) */
export interface NotesBackend {
  notes: {
    list(status?: "open" | "resolved" | "wont-fix" | "all"): Promise<{ counts: NotesState["counts"]; notes: NoteData[] }>;
    get(id: string): Promise<{ capture_url: string | null; source: { at: string } | null; changed_since_note: boolean }>;
    add(p: { frame: number; end_frame?: number; shape?: NoteShapeData; text: string; label?: string; kind?: NoteKind; drawings?: NoteDrawingData[]; element?: { id: string; rect: { x: number; y: number; width: number; height: number } }; capture?: string }): Promise<unknown>;
    reopen?(id: string): Promise<unknown>;
    delete?(id: string): Promise<unknown>;
    restore?(note: NoteData): Promise<unknown>;
    reply(id: string, text: string): Promise<unknown>;
    resolve(id: string, revision_id: string, o?: { status?: "resolved" | "wont-fix"; text?: string }): Promise<unknown>;
  };
  /** refetch the concurrency base (after a revision conflict) */
  snapshot(): Promise<unknown>;
}

export interface NotesBinding {
  backend: NotesBackend;
  /** runtime events that mean the project's files may have changed */
  subscribe?: (fn: () => void) => () => void;
  /** after a note write: refresh the Studio's projection (revisions, snapshot) */
  onWritten?: () => void | Promise<void>;
  /**
   * save the project's other changes as a version (an agent's edits not committed yet). The Core refuses a note write
   * on a dirty tree (E_NOTES_DIRTY) so the note's revision never carries them; this saves them first, then the write
   * goes through.
   */
  saveChanges?: () => Promise<unknown>;
  /**
   * the element under a note's region and a small image of the frame, made in this browser (the cloud host has no browser;
   * the local engine makes both itself, so it leaves this out). Best effort: null or a throw saves the note without them
   */
  capture?: (frame: number, shape: NoteShapeData | null) => Promise<{ element?: { id: string; rect: { x: number; y: number; width: number; height: number } }; capture?: string } | null>;
  /** the scenes as they are now: notes are placed on their scene (see anchorNotes) */
  scenes?: () => readonly { id: string; start_frame: number; frames: number }[];
}

const POLL_MS = 10_000;
/** capture URLs are served with a 10 minute TTL by the bridge */
const DETAIL_TTL_MS = 8 * 60_000;
const empty = (): NotesState => ({
  loaded: false, error: null, notes: [], counts: { open: 0, resolved: 0, "wont-fix": 0 }, selected: null, tool: "off", draft: null, busy: null, writeError: null, details: {}, compose: freshCompose(), peek: null,
});
const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));
const code = (e: unknown) => (e as { code?: string } | null)?.code;

export class NotesStore {
  private s: NotesState = empty();
  private subs = new Set<() => void>();
  private binding: NotesBinding | null = null;
  private offs: (() => void)[] = [];
  private poll: ReturnType<typeof setInterval> | null = null;
  private seq = 0;
  private refs = 0;
  private seeker: ((frame: number) => void) | null = null;
  private defaultSeeker: ((frame: number) => void) | null = null;
  constructor(private now: () => number = Date.now) {}

  get = () => this.s;
  subscribe = (fn: () => void) => {
    this.subs.add(fn);
    return () => void this.subs.delete(fn);
  };
  private set(p: Partial<NotesState>) {
    this.s = { ...this.s, ...p };
    this.subs.forEach((f) => f());
  }

  /**
   * the panel, the overlay and the markers each retain the binding; it is dropped when the last one goes. Each retain
   * hands a new binding object for the same project, so a read in flight is checked against the backend, not the object
   */
  retain(binding: NotesBinding): () => void {
    if (this.binding?.backend !== binding.backend) this.unbind();
    this.refs++;
    if (!this.binding) this.bind(binding);
    else this.binding = binding;
    let done = false;
    return () => {
      if (done) return;
      done = true;
      if (--this.refs <= 0) {
        this.refs = 0;
        this.unbind();
      }
    };
  }

  private bind(b: NotesBinding) {
    this.binding = b;
    this.s = { ...empty(), tool: this.s.tool, compose: this.s.compose };
    this.subs.forEach((f) => f());
    if (b.subscribe) this.offs.push(b.subscribe(() => void this.refresh()));
    this.poll = setInterval(() => void this.refresh(), POLL_MS);
    if (typeof (this.poll as { unref?: () => void }).unref === "function") (this.poll as { unref: () => void }).unref();
    void this.refresh();
  }

  private unbind() {
    this.offs.splice(0).forEach((f) => f());
    if (this.poll) clearInterval(this.poll);
    this.poll = null;
    this.binding = null;
    this.seq++;
  }

  async refresh(): Promise<void> {
    const b = this.binding;
    if (!b) return;
    const n = ++this.seq;
    try {
      const r = await b.backend.notes.list("all");
      if (n !== this.seq || b.backend !== this.binding?.backend) return; // a newer read, or another project
      const notes = sortNotes(anchorNotes(r.notes, b.scenes?.() ?? []));
      const selected = this.s.selected && notes.some((x) => x.id === this.s.selected) ? this.s.selected : null;
      // a note that changed since its detail was read has a stale detail (source line, changed flag)
      const details = Object.fromEntries(Object.entries(this.s.details).filter(([id]) => notes.some((x) => x.id === id && this.s.notes.find((o) => o.id === id)?.updated === x.updated)));
      this.set({ loaded: true, error: null, notes, counts: r.counts, selected, details });
    } catch (e) {
      if (n === this.seq && b.backend === this.binding?.backend) this.set({ loaded: true, error: msg(e) });
    }
  }

  setTool(tool: NoteTool) {
    this.set({ tool, ...(tool !== "off" ? { draft: null, writeError: null } : {}) });
  }
  setDraft(draft: Draft | null) {
    this.set({ draft, tool: draft ? "off" : this.s.tool, writeError: null });
  }
  setDraftEnd(endFrame: number | null) {
    if (this.s.draft) this.set({ draft: { ...this.s.draft, endFrame } });
  }
  select(id: string | null) {
    this.set({ selected: id });
  }
  /** the viewer that shows the notes registers how to move its playhead */
  setSeek(fn: ((frame: number) => void) | null) {
    this.seeker = fn;
  }
  /** used while no viewer with the overlay is mounted (Direct mode: the shell Player) */
  setDefaultSeek(fn: ((frame: number) => void) | null) {
    this.defaultSeeker = fn;
  }
  seek(frame: number) {
    (this.seeker ?? this.defaultSeeker)?.(frame);
  }

  /** capture URL, source line and "video changed since" of a note (re-read when the URL may have expired) */
  /** a note's frame capture landed (or failed) after the note was added: forget its cached detail so it is read again */
  dropDetail(id: string) {
    if (!(id in this.s.details)) return;
    const { [id]: _gone, ...rest } = this.s.details;
    this.set({ details: rest });
  }

  async ensureDetail(id: string, fresh = false): Promise<void> {
    const b = this.binding;
    const cur = this.s.details[id];
    if (!b || (!fresh && cur && this.now() - cur.fetchedAt < DETAIL_TTL_MS)) return;
    try {
      const g = await b.backend.notes.get(id);
      if (b.backend !== this.binding?.backend) return;
      this.set({ details: { ...this.s.details, [id]: { capture_url: g.capture_url, source: g.source, changed_since_note: g.changed_since_note, fetchedAt: this.now() } } });
    } catch {
      /* the thumbnail is a convenience: the note itself is already listed */
    }
  }

  /**
   * `retryOnConflict`: a reply or a resolution commutes with whatever moved the tree, so it is retried once on a fresh
   * base. An add does not: the region was drawn on the video the person saw, and the Core would capture another one.
   */
  private async write(label: string, run: (b: NotesBackend) => Promise<unknown>, retryOnConflict = true): Promise<boolean> {
    const b = this.binding;
    if (!b || this.s.busy) return false;
    this.set({ busy: label, writeError: null });
    try {
      try {
        await run(b.backend);
      } catch (e) {
        // the project has changes nobody saved yet (an agent's edits) or no version at all (made outside Studio, never
        // committed): save it as a version first, then write the note; the person never has to run `mosio commit`
        if (/E_NOTES_(DIRTY|NO_REVISION)/.test(`${code(e)} ${msg(e)}`) && b.saveChanges) {
          await b.saveChanges();
          await b.backend.snapshot();
          await run(b.backend);
          this.set({ busy: null });
          await this.refresh();
          await b.onWritten?.();
          return true;
        }
        if (code(e) !== "E_REVISION_CONFLICT") throw e;
        await b.backend.snapshot();
        if (!retryOnConflict) {
          this.set({ busy: null, writeError: "The video changed since you marked this region. Check the frame, then add the note again." });
          return false;
        }
        await run(b.backend);
      }
      this.set({ busy: null });
      await this.refresh();
      await b.onWritten?.();
      return true;
    } catch (e) {
      const h = humanError(code(e), msg(e));
      this.set({ busy: null, writeError: h.fix ? `${h.title} ${h.fix}` : h.title });
      return false;
    }
  }

  /** the element and the frame image from the page (cloud host), never blocking the note for more than a few seconds */
  private async browserCapture(frame: number, shape: NoteShapeData | null) {
    const cap = this.binding?.capture;
    if (!cap) return {};
    try {
      return (await Promise.race([cap(frame, shape), new Promise<null>((ok) => setTimeout(() => ok(null), 8000))])) ?? {};
    } catch {
      return {};
    }
  }

  /** save the draft as a note */
  async add(text: string, label?: string): Promise<boolean> {
    const d = this.s.draft;
    if (!d) return false;
    const extra = await this.browserCapture(d.frame, d.shape);
    const ok = await this.write("add", (b) =>
      b.notes.add({ ...extra, frame: d.frame, ...(d.endFrame !== null ? { end_frame: d.endFrame } : {}), ...(d.shape ? { shape: d.shape } : {}), ...(label ? { label } : {}), text }),
      false,
    );
    if (ok) {
      const newest = this.s.notes.filter((n) => n.time.frame === d.frame).sort((a, c) => Number(c.id.slice(1)) - Number(a.id.slice(1)))[0];
      this.set({ draft: null, selected: newest?.id ?? this.s.selected });
    }
    return ok;
  }
  /** a note on a moment of the video, without a drawn region (the composer in the Catatan tab) */
  addAt(frame: number, text: string, label?: string): Promise<boolean> {
    this.set({ draft: { shape: null, frame, endFrame: null }, tool: "off", writeError: null });
    return this.add(text, label);
  }
  // ---------- the note being written (simple Review) ----------
  private setCompose(p: Partial<Compose>) {
    this.set({ compose: { ...this.s.compose, ...p } });
  }
  /** the drawing tool (null: none); drawing is for a frame or a range, so a transition or audio note goes back to a frame note */
  setComposeTool(tool: DrawTool | null) {
    if (tool === "pen") void loadFreehand();
    const c = this.s.compose;
    const back = tool && c.kind !== "frame" && c.kind !== "range" ? { kind: "frame" as NoteKind, frame: null, endFrame: null } : {};
    this.setCompose({ tool: tool === c.tool ? null : tool, ...back });
  }
  setColor(color: string) {
    this.setCompose({ color });
  }
  /** a finished drawing; it pins a frame note to the frame it was drawn on */
  /** the drawings before each step (add, remove, clear), newest last: what Ctrl+Z goes back to */
  private drawHistory: NoteDrawingData[][] = [];
  private drawStep(drawings: NoteDrawingData[], more: Partial<Compose> = {}) {
    this.drawHistory = [...this.drawHistory, this.s.compose.drawings].slice(-50);
    this.setCompose({ drawings, picked: null, undos: this.drawHistory.length, ...more });
  }
  addDrawing(d: NoteDrawingData, frame: number) {
    const c = this.s.compose;
    if (c.drawings.length >= MAX_DRAWINGS) return;
    this.drawStep([...c.drawings, d], { frame: c.frame ?? frame });
  }
  /** take back the last drawing step: a new drawing goes, a removed one (or all of them) comes back */
  undoDrawing() {
    const prev = this.drawHistory[this.drawHistory.length - 1];
    if (!prev) return;
    this.drawHistory = this.drawHistory.slice(0, -1);
    this.setCompose({ drawings: prev, picked: null, undos: this.drawHistory.length });
  }
  /** pick one drawing (to show it and remove it), or none */
  pickDrawing(i: number | null) {
    const c = this.s.compose;
    const next = i !== null && i >= 0 && i < c.drawings.length ? i : null;
    if (c.picked !== next) this.setCompose({ picked: next });
  }
  /** remove one drawing; returns it so the caller can offer "Urungkan" */
  removeDrawing(i: number): NoteDrawingData | null {
    const c = this.s.compose;
    const d = c.drawings[i];
    if (!d) return null;
    this.drawStep(c.drawings.filter((_, j) => j !== i));
    return d;
  }
  /** put a removed drawing back where it was ("Urungkan" in its toast) */
  insertDrawing(i: number, d: NoteDrawingData) {
    const c = this.s.compose;
    const drawings = [...c.drawings];
    drawings.splice(Math.min(i, drawings.length), 0, d);
    this.drawStep(drawings);
  }
  /** remove every drawing; returns them so the caller can offer "Urungkan" */
  clearDrawings(): NoteDrawingData[] {
    const prev = this.s.compose.drawings;
    if (prev.length) this.drawStep([]);
    return prev;
  }
  restoreDrawings(drawings: NoteDrawingData[]) {
    this.drawStep(drawings);
  }
  /** a note on a range (drag on the notes lane), a transition (a diamond) or the audio (the audio lane); "frame" goes back to the playhead */
  startNote(kind: NoteKind, at: { frame?: number | null; endFrame?: number | null } = {}) {
    const c = this.s.compose;
    const frame = kind === "frame" ? (c.drawings.length ? c.frame : null) : (at.frame ?? c.frame);
    this.setCompose({ kind, frame, endFrame: kind === "range" || kind === "audio" ? (at.endFrame ?? null) : null, ...(kind === "transition" || kind === "audio" ? { tool: null } : {}) });
  }
  /** the range of a range or audio note while it is dragged */
  setComposeRange(frame: number, endFrame: number) {
    this.setCompose({ frame, endFrame });
  }
  resetCompose() {
    this.drawHistory = [];
    this.set({ compose: freshCompose({ color: this.s.compose.color }) });
  }
  setPeek(id: string | null) {
    if (this.s.peek !== id) this.set({ peek: id });
  }

  /** save the note being written: where it is comes from `compose` (and the playhead for a frame note) */
  async addCompose(text: string, playhead: number, comp: { w: number; h: number }, label?: string): Promise<boolean> {
    const c = this.s.compose;
    const frame = c.frame ?? playhead;
    const ranged = (c.kind === "range" || c.kind === "audio") && c.endFrame !== null && c.endFrame > frame;
    const shape = captureShape(c.drawings, comp);
    const kind = c.kind === "range" && !ranged ? "frame" : c.kind;
    const extra = await this.browserCapture(frame, shape ?? null);
    const ok = await this.write(
      "add",
      (b) =>
        b.notes.add({
          ...extra,
          frame,
          ...(ranged ? { end_frame: c.endFrame! } : {}),
          ...(shape ? { shape } : {}),
          ...(label ? { label } : {}),
          // a frame note is the default: leaving it out keeps plain notes working against a Core older than the kinds
          ...(kind !== "frame" ? { kind } : {}),
          ...(c.drawings.length ? { drawings: c.drawings } : {}),
          text,
        }),
      false,
    );
    if (ok) {
      const newest = this.s.notes.filter((n) => n.time.frame === frame).sort((a, d) => Number(d.id.slice(1)) - Number(a.id.slice(1)))[0];
      this.set({ selected: newest?.id ?? this.s.selected });
      this.resetCompose();
    }
    return ok;
  }

  /** open a closed note again */
  reopen(id: string) {
    return this.write(`reopen:${id}`, (b) => (b.notes.reopen ? b.notes.reopen(id) : Promise.reject(new Error("this runtime cannot open a note again"))));
  }
  /**
   * Delete a note: it leaves the list at once and the write follows. Returns the note (for "Urungkan"), or null when it
   * was not deleted: not deletable, another write is running, or the write failed (the note is back and `writeError` says why).
   */
  async remove(id: string): Promise<NoteData | null> {
    const n = this.s.notes.find((x) => x.id === id);
    if (!n || !canDeleteNote(n) || !this.binding || this.s.busy) return null;
    this.set({ notes: this.s.notes.filter((x) => x.id !== id), selected: this.s.selected === id ? null : this.s.selected, peek: this.s.peek === id ? null : this.s.peek });
    const ok = await this.write(`delete:${id}`, (b) => (b.notes.delete ? b.notes.delete(id) : Promise.reject(new Error("this runtime cannot delete a note"))));
    if (ok) return n;
    this.putBack(n);
    return null;
  }
  /** put a deleted note back ("Urungkan"): it shows at once; the Core takes its frame capture again */
  async restore(note: NoteData): Promise<boolean> {
    if (!this.binding || this.s.busy || this.s.notes.some((x) => x.id === note.id)) return false;
    this.putBack(note);
    const ok = await this.write(`restore:${note.id}`, (b) => (b.notes.restore ? b.notes.restore(note) : Promise.reject(new Error("this runtime cannot restore a note"))));
    if (!ok) this.set({ notes: this.s.notes.filter((x) => x.id !== note.id) });
    else this.set({ selected: note.id });
    return ok;
  }
  private putBack(n: NoteData) {
    if (this.s.notes.some((x) => x.id === n.id)) return;
    this.set({ notes: sortNotes([...this.s.notes, n]) });
  }
  reply(id: string, text: string) {
    return this.write(`reply:${id}`, (b) => b.notes.reply(id, text));
  }
  resolve(id: string, status: "resolved" | "wont-fix", text?: string) {
    return this.write(`resolve:${id}`, (b) => b.notes.resolve(id, "HEAD", { status, ...(text ? { text } : {}) }));
  }
}
