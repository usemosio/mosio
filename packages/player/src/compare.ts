/**
 * Revision comparison: two Player instances on ONE shared PlaybackClock, so A and B always present the same
 * frame (synchronised playback by construction). Modes:
 *   split       side by side
 *   wipe        B over A, clipped at a draggable divider
 *   difference  B over A with mix-blend-mode: difference (composited by the browser, so it also works for
 *               cross-origin live-HTML previews whose pixels the host cannot read)
 *   overlay     B over A at adjustable opacity
 * Changed time ranges come from the runtime's revisions.diff (Core diff + Core layout), never from a client-side
 * revision store.
 */
import { MosioError, type FrameRange, type MethodResult } from "@mosio/protocol";
import { PlaybackClock } from "./clock.ts";
import { Player, type PlayerOptions } from "./player.ts";
import { Emitter, Store } from "./store.ts";
import type { PlayerRuntime, ProviderKind } from "./providers/types.ts";

export type CompareMode = "split" | "wipe" | "difference" | "overlay";

export interface CompareState {
  mode: CompareMode;
  wipe: number;
  opacity: number;
  a: string | null;
  b: string | null;
  changes: MethodResult<"revisions.diff"> | null;
  changesError: string | null;
}

export class ComparePlayer {
  readonly clock = new PlaybackClock();
  readonly a: Player;
  readonly b: Player;
  readonly store: Store<CompareState>;
  readonly events = new Emitter<{ changes: MethodResult<"revisions.diff"> | null }>();
  readonly root: HTMLDivElement;
  readonly paneA: HTMLDivElement;
  readonly paneB: HTMLDivElement;
  readonly handle: HTMLDivElement;
  private offs: (() => void)[] = [];
  private syncing = false;

  constructor(container: HTMLElement, opts: { mode?: CompareMode; provider?: ProviderKind; player?: Omit<PlayerOptions, "clock" | "provider"> } = {}) {
    this.store = new Store<CompareState>({ mode: opts.mode ?? "split", wipe: 0.5, opacity: 0.5, a: null, b: null, changes: null, changesError: null });
    const mk = (cls: string) => {
      const d = document.createElement("div");
      d.className = cls;
      return d;
    };
    this.root = mk("mosio-compare");
    Object.assign(this.root.style, { position: "relative", width: "100%", height: "100%", display: "flex", gap: "0", overflow: "hidden" });
    this.paneA = mk("mosio-compare__a");
    this.paneB = mk("mosio-compare__b");
    this.handle = mk("mosio-compare__handle");
    Object.assign(this.handle.style, { position: "absolute", top: "0", bottom: "0", width: "2px", marginLeft: "-1px", background: "#fafafa", cursor: "ew-resize", zIndex: "5", display: "none", touchAction: "none" });
    this.root.append(this.paneA, this.paneB, this.handle);
    container.appendChild(this.root);
    const base = { ...opts.player, provider: opts.provider ?? "live-html", clock: this.clock };
    this.a = new Player(this.paneA, { ...base, audio: true, autoReload: false, controlsClock: true });
    this.b = new Player(this.paneB, { ...base, audio: false, autoReload: false });
    // keep zoom/pan/fit identical so stacked modes line up pixel for pixel
    this.offs.push(this.a.store.select((s) => [s.fit, s.zoom, s.panX, s.panY] as const, ([fit, zoom, panX, panY]) => this.mirror(this.b, fit, zoom, panX, panY), (x, y) => x.every((v, i) => v === y[i])));
    this.offs.push(this.b.store.select((s) => [s.fit, s.zoom, s.panX, s.panY] as const, ([fit, zoom, panX, panY]) => this.mirror(this.a, fit, zoom, panX, panY), (x, y) => x.every((v, i) => v === y[i])));
    this.offs.push(this.store.subscribe(() => this.applyMode()));
    this.bindHandle();
    this.applyMode();
  }

  private mirror(target: Player, fit: import("./viewport.ts").FitMode, zoom: number, panX: number, panY: number) {
    if (this.syncing) return;
    this.syncing = true;
    target.store.set({ fit, zoom, panX, panY });
    (target as unknown as { layoutViewport(): void }).layoutViewport();
    this.syncing = false;
  }

  private applyMode() {
    const { mode, wipe, opacity } = this.store.get();
    const stacked = mode !== "split";
    const pane = (p: HTMLDivElement) => Object.assign(p.style, stacked ? { position: "absolute", inset: "0", width: "auto" } : { position: "relative", inset: "", flex: "1 1 0", width: "50%" });
    pane(this.paneA);
    pane(this.paneB);
    Object.assign(this.paneB.style, {
      clipPath: mode === "wipe" ? `inset(0 0 0 ${wipe * 100}%)` : "",
      mixBlendMode: mode === "difference" ? "difference" : "normal",
      opacity: mode === "overlay" ? String(opacity) : "1",
      pointerEvents: stacked ? "none" : "auto",
      isolation: "auto",
    });
    this.handle.style.display = mode === "wipe" ? "block" : "none";
    this.handle.style.left = `${wipe * 100}%`;
  }

  private bindHandle() {
    let drag = false;
    const move = (e: PointerEvent) => {
      if (!drag) return;
      const r = this.root.getBoundingClientRect();
      this.setWipe((e.clientX - r.left) / r.width);
    };
    this.handle.addEventListener("pointerdown", (e) => {
      drag = true;
      this.handle.setPointerCapture(e.pointerId);
    });
    this.handle.addEventListener("pointermove", move);
    this.handle.addEventListener("pointerup", () => (drag = false));
  }

  async load(src: { runtime: PlayerRuntime; projectId: string; a: string | null; b: string | null }) {
    this.store.set({ a: src.a, b: src.b, changes: null, changesError: null });
    await Promise.all([
      this.a.load({ runtime: src.runtime, projectId: src.projectId, revisionId: src.a }),
      this.b.load({ runtime: src.runtime, projectId: src.projectId, revisionId: src.b }),
    ]);
    if (src.a && src.b && src.runtime.supports("revisions.diff")) {
      try {
        const changes = await src.runtime.call("revisions.diff", { project_id: src.projectId, from: src.a, to: src.b });
        this.store.set({ changes });
        this.events.emit("changes", changes);
      } catch (e) {
        this.store.set({ changesError: MosioError.from(e).message });
      }
    }
  }

  get changedRanges(): FrameRange[] {
    return this.store.get().changes?.changed_ranges ?? [];
  }

  setMode(mode: CompareMode) {
    this.store.set({ mode });
  }
  setWipe(x: number) {
    this.store.set({ wipe: Math.max(0, Math.min(1, x)) });
  }
  setOpacity(x: number) {
    this.store.set({ opacity: Math.max(0, Math.min(1, x)) });
  }
  async setProvider(kind: ProviderKind) {
    await Promise.all([this.a.setProvider(kind), this.b.setProvider(kind)]);
  }

  // transport goes through A (owner of audio); B follows the shared clock
  play() {
    this.b.store.set({ playing: true });
    return this.a.play();
  }
  pause() {
    this.a.pause();
    this.b.store.set({ playing: false });
    this.clock.pause();
  }
  seek(f: number) {
    this.a.seek(f);
  }
  step(d: number) {
    this.pause();
    this.a.seek(this.a.frame.get() + d);
  }
  /** jump to the start of the next changed range after the current frame */
  nextChange() {
    const f = this.a.frame.get();
    const r = this.changedRanges.find((x) => x.start > f) ?? this.changedRanges[0];
    if (r) this.seek(r.start);
  }

  dispose() {
    this.offs.forEach((f) => f());
    this.a.dispose();
    this.b.dispose();
    this.clock.dispose();
    this.root.remove();
  }
}
