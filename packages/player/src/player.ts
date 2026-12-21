/**
 * Mosio Player core — framework-independent.
 *
 * Owns: per-instance store (no globals), the playback clock, one preview provider, the viewport, project audio,
 * interaction. Rendering a frame never touches a UI framework: providers write to the DOM directly and the
 * presented frame is published on a FrameSignal that bindings subscribe to selectively.
 *
 * Error policy: a failed frame never blanks the stage. The last good frame stays visible, `error` is set, and
 * `lastGood` records which frame/revision is on screen.
 */
import type { Pick3dResult } from "./providers/three-d.ts";
import { MosioError, formatTimecode, layoutTimeline, resolveFrame, type FrameRange, type ProjectSnapshotData } from "@mosio/protocol";
import type { CameraPlan } from "./camera.ts";
import { PlaybackClock } from "./clock.ts";
import { Emitter, FrameSignal, Store } from "./store.ts";
import { computeViewport, zoomAt, type FitMode, type ViewportTransformData } from "./viewport.ts";
import { AudioEngine, type MediaAudioClip } from "./audio.ts";
import { planLiveAudio } from "./providers/media-layers.ts";
import { InteractionController, type Annotation, type AnnotationShape, type Selection, type Tool } from "./interaction/controller.ts";
import { composeSheet, sampleFrames } from "./interaction/contact-sheet.ts";
import { LiveHtmlProvider, errorScene } from "./providers/live-html.ts";
import { ExactFrameProvider } from "./providers/exact-frame.ts";
import { MediaProvider } from "./providers/media.ts";
/** preview failures that a fresh try usually fixes (slow asset load, a document still attaching or rebuilt) */
/** what the store and the "error" event say about an error: its code, message and the scene it is about (when known) */
const errorInfo = (err: MosioError): { code: string; message: string; sceneId?: string } => {
  const sceneId = errorScene(err);
  return sceneId ? { code: err.code, message: err.message, sceneId } : { code: err.code, message: err.message };
};
const TRANSIENT = new Set(["E_BARRIER_TIMEOUT", "E_PREVIEW_TIMEOUT", "E_PREVIEW_UNAVAILABLE", "E_PREVIEW_RELOADED", "E_CANCELLED"]);
import type { MediaLayerStatus, PickResult, PlayerRuntime, PreviewProvider, ProviderCapabilities, ProviderContext, ProviderKind } from "./providers/types.ts";

export interface PlayerState {
  status: "idle" | "loading" | "ready" | "error";
  playing: boolean;
  /** waiting for the provider (e.g. exact frames not yet rendered) — distinct from paused */
  buffering: boolean;
  /** while buffering: the scenes still loading their document and assets (empty when it is just a slow frame) */
  loadingScenes: string[];
  projectId: string | null;
  revisionId: string | null;
  totalFrames: number;
  width: number;
  height: number;
  rate: { num: number; den: number };
  background: string;
  provider: ProviderKind;
  capabilities: ProviderCapabilities | null;
  speed: number;
  loop: boolean;
  range: FrameRange | null;
  /** agent-context time range (independent of the playback range) */
  timeRange: FrameRange | null;
  fit: FitMode;
  zoom: number;
  panX: number;
  panY: number;
  viewport: ViewportTransformData;
  muted: boolean;
  volume: number;
  fullscreen: boolean;
  error: { code: string; message: string; sceneId?: string; at: number } | null;
  diagnostics: { code: string; message: string; sceneId?: string }[];
  tool: Tool;
  /** safe-area preset id (protocol SAFE_AREA_PRESETS) or null */
  safeArea: string | null;
  /** the camera view: the stage filmed without the camera, with the camera's frame, path and stops drawn over it */
  camera: CameraView;
  hover: PickResult | null;
  selection: Selection | null;
  annotations: Annotation[];
  draft: AnnotationShape | null;
  activeAnnotation: string | null;
  reloads: number;
  lastReloadMs: number | null;
}

export interface CameraView {
  on: boolean;
  /** the scene the plan belongs to and its first global frame */
  sceneId: string | null;
  sceneStart: number;
  plan: CameraPlan | null;
  error: string | null;
}
const CAMERA_OFF: CameraView = { on: false, sceneId: null, sceneStart: 0, plan: null, error: null };

/** per-frame counters live outside the store so playback never wakes store subscribers */
export interface PlayerStats {
  presented: number;
  dropped: number;
  lastPresentMs: number;
  presentMs: number[];
  /** frame/revision currently on screen (last good) */
  lastGood: { frame: number; revisionId: string | null } | null;
}

export interface PlayerEvents extends Record<string, unknown> {
  ready: { snapshot: ProjectSnapshotData };
  play: { frame: number };
  pause: { frame: number };
  seeked: { frame: number };
  ended: { frame: number };
  error: { code: string; message: string; sceneId?: string };
  reloaded: { ms: number };
  selection: Selection | null;
  annotation: Annotation;
  providerchange: { kind: ProviderKind };
  /** a camera stop was dragged in the camera view: dropped at `to` (stage px), `delta` from where it was */
  camerastop: { sceneId: string; shot: number; stop: number; ids: string[]; target: string | null; to: { x: number; y: number }; delta: { x: number; y: number }; zoom: number };
}

export interface PlayerOptions {
  provider?: ProviderKind | PreviewProvider;
  fit?: FitMode;
  loop?: boolean;
  /** share a clock with other players (revision comparison) */
  clock?: PlaybackClock;
  /** hot-reload on project.changed events (default true) */
  autoReload?: boolean;
  /** stage padding in CSS px for fit mode */
  padding?: number;
  /** draw the minimal vanilla overlay (selection, annotations, safe area). React UI draws its own. */
  overlay?: boolean;
  /** this player owns project audio (false for the B side of a comparison) */
  audio?: boolean;
  /** play/pause also start/stop the clock (default: true when the player created its own clock) */
  controlsClock?: boolean;
}

export function createProvider(kind: ProviderKind): PreviewProvider {
  switch (kind) {
    case "live-html":
      return new LiveHtmlProvider();
    case "exact-frame":
      return new ExactFrameProvider();
    case "media-proxy":
      return new MediaProvider("proxy");
    case "final-export":
      return new MediaProvider("export");
  }
}

let instanceSeq = 0;

export class Player {
  readonly id = `mp${++instanceSeq}`;
  readonly store: Store<PlayerState>;
  /** requested position (clock) — what the transport shows */
  readonly frame = new FrameSignal();
  /** frame actually on screen */
  readonly presented = new FrameSignal();
  readonly events = new Emitter<PlayerEvents>();
  readonly stats: PlayerStats = { presented: 0, dropped: 0, lastPresentMs: 0, presentMs: [], lastGood: null };
  readonly clock: PlaybackClock;
  readonly interaction: InteractionController;
  readonly root: HTMLDivElement;
  readonly stage: HTMLDivElement;
  readonly composition: HTMLDivElement;
  readonly surface: HTMLDivElement;
  readonly overlay: SVGSVGElement;
  private provider: PreviewProvider | null = null;
  private runtime: PlayerRuntime | null = null;
  snapshot: ProjectSnapshotData | null = null;
  private audio = new AudioEngine();
  private ownsClock: boolean;
  private controls: boolean;
  private presenting = false;
  private pendingFrame: { frame: number; gen: number } | null = null;
  /**
   * Presentation generation: bumped by load / setProvider / setRevision / reload. A provider result is applied to the
   * visible-frame metadata only if its generation is still current.
   */
  private gen = 0;
  private reloadSeq = 0;
  private offs: (() => void)[] = [];
  private ro: ResizeObserver;
  private mediaOff: (() => void) | null = null;
  private loadSeq = 0;

  constructor(readonly container: HTMLElement, private opts: PlayerOptions = {}) {
    this.ownsClock = !opts.clock;
    this.controls = opts.controlsClock ?? this.ownsClock;
    this.clock = opts.clock ?? new PlaybackClock();
    const kind = typeof opts.provider === "object" ? opts.provider.kind : (opts.provider ?? "live-html");
    this.store = new Store<PlayerState>({
      status: "idle", playing: false, buffering: false, loadingScenes: [], projectId: null, revisionId: null, totalFrames: 1, width: 1920, height: 1080,
      rate: { num: 30, den: 1 }, background: "#000000", provider: kind, capabilities: null, speed: 1, loop: !!opts.loop, range: null,
      timeRange: null, fit: opts.fit ?? "fit", zoom: 1, panX: 0, panY: 0,
      viewport: computeViewport({ compW: 1920, compH: 1080, stageW: 1, stageH: 1, fit: "fit", zoom: 1, panX: 0, panY: 0 }),
      muted: false, volume: 1, fullscreen: false, error: null, diagnostics: [], tool: "select", safeArea: null, camera: CAMERA_OFF, hover: null, selection: null,
      annotations: [], draft: null, activeAnnotation: null, reloads: 0, lastReloadMs: null,
    });
    const el = <K extends keyof HTMLElementTagNameMap>(tag: K, style: Partial<CSSStyleDeclaration>, cls: string) => {
      const e = document.createElement(tag);
      e.className = cls;
      Object.assign(e.style, style);
      return e;
    };
    this.root = el("div", { position: "relative", width: "100%", height: "100%", overflow: "hidden", touchAction: "none", userSelect: "none" }, "mosio-player");
    this.root.dataset.mosioPlayer = this.id;
    this.stage = el("div", { position: "absolute", inset: "0", overflow: "hidden" }, "mosio-player__stage");
    this.composition = el("div", { position: "absolute", left: "0", top: "0", transformOrigin: "0 0", overflow: "hidden", contain: "strict" }, "mosio-player__composition");
    this.overlay = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    this.overlay.setAttribute("class", "mosio-player__overlay");
    Object.assign(this.overlay.style, { position: "absolute", inset: "0", width: "100%", height: "100%", pointerEvents: "none", overflow: "visible" });
    this.surface = el("div", { position: "absolute", inset: "0" }, "mosio-player__surface");
    this.stage.appendChild(this.composition);
    this.root.append(this.stage, this.overlay, this.surface);
    container.appendChild(this.root);
    this.interaction = new InteractionController(this);
    this.interaction.attach(this.surface);
    // back on the page (a view that took the stage away, such as Compare, closed): draw the frame held meanwhile
    this.ro = new ResizeObserver(() => (this.root.isConnected ? (this.layoutViewport(), this.unpark()) : this.park()));
    this.ro.observe(this.root);
    this.offs.push(this.clock.onTick((f, info) => this.onTick(f, info)));
    // audio-master timing: while project audio plays, the clock follows the heard position. Only a
    // Player that owns audio installs the source: in compare mode B (audio:false) shares A's clock and must not
    // replace A's source.
    if (opts.audio !== false) {
      this.clock.positionSource = () => (this.provider?.capabilities.clock !== "media" ? this.audio.positionSec() : null);
      // autoplay unblocked mid-playback: start the sources where the (wall-clock driven) picture is now
      this.audio.onResumed = () => {
        if (this.store.get().playing && this.provider?.capabilities.clock !== "media") this.audio.play(this.clock.position, this.store.get().speed);
      };
    }
    const fs = () => this.store.set({ fullscreen: document.fullscreenElement === this.root });
    document.addEventListener("fullscreenchange", fs);
    this.offs.push(() => document.removeEventListener("fullscreenchange", fs));
    if (opts.overlay !== false) this.offs.push(this.store.subscribe(() => this.drawOverlay()));
    this.provider = typeof opts.provider === "object" ? opts.provider : createProvider(kind);
    this.provider.attach(this.composition);
  }

  // ---------- accessors ----------
  get projectId() {
    return this.store.get().projectId;
  }
  get revisionId() {
    return this.store.get().revisionId;
  }
  get viewport() {
    return this.store.get().viewport;
  }
  get capabilities() {
    return this.store.get().capabilities;
  }
  get providerKind() {
    return this.store.get().provider;
  }
  timecode(frame = this.frame.get()) {
    return formatTimecode(frame, this.store.get().rate);
  }

  // ---------- loading ----------
  async load(source: { runtime: PlayerRuntime; projectId: string; revisionId?: string | null }) {
    const seq = ++this.loadSeq;
    this.runtime = source.runtime;
    this.store.set({ status: "loading", error: null, projectId: source.projectId });
    try {
      const snap = await source.runtime.call("project.snapshot", { project_id: source.projectId });
      if (seq !== this.loadSeq) return;
      this.gen++;
      const revisionId = source.revisionId === undefined ? null : source.revisionId;
      this.snapshot = snap;
      const c = snap.composition;
      this.clock.rate = c.rate;
      this.clock.totalFrames = c.total_frames;
      this.clock.loop = this.store.get().loop;
      this.store.set({ revisionId, totalFrames: c.total_frames, width: c.width, height: c.height, rate: c.rate, background: c.background, annotations: [], selection: null });
      this.stats.lastGood = null;
      Object.assign(this.composition.style, { width: `${c.width}px`, height: `${c.height}px`, background: c.background === "transparent" ? "transparent" : c.background });
      this.layoutViewport();
      if (this.opts.audio !== false) void this.loadAudio(snap, seq);
      await this.provider!.load(this.ctx());
      this.bindMedia();
      this.store.set({ status: "ready", capabilities: this.provider!.capabilities });
      this.events.emit("ready", { snapshot: snap });
      this.watchProject();
      await this.presentNow(Math.min(this.frame.get(), c.total_frames - 1));
    } catch (e) {
      const err = MosioError.from(e);
      this.store.set({ status: "error", error: { ...errorInfo(err), at: this.frame.get() } });
      this.events.emit("error", errorInfo(err));
    }
  }

  /**
   * The project's sound: its audio list plus the media timeline's audible clips (voice-over, music, sound effects,
   * footage sound), as the export mixes them. Playing while it loads restarts the sound at the current position.
   */
  private async loadAudio(snap: ProjectSnapshotData, seq?: number) {
    let clips: MediaAudioClip[] = [];
    const rt = this.runtime;
    if (rt?.supports("media.probe") && this.projectId) {
      const manifest = await rt.call("media.manifest", { project_id: this.projectId }, { timeoutMs: 8000 }).catch(() => null);
      const fps = snap.composition.rate.num / snap.composition.rate.den;
      clips = planLiveAudio(manifest, fps, (path) => snap.assets.find((a) => a.path === path)?.url ?? null);
    }
    if (seq !== undefined && seq !== this.loadSeq) return;
    if (this.snapshot !== snap) return;
    this.audio.load(snap, clips);
    this.syncAudioLoop();
    // already playing on the wall clock (sound arrived late): join the sound in at the current position
    if (this.store.get().playing && this.provider?.capabilities.clock !== "media") void this.audio.ready.then(() => this.snapshot === snap && this.store.get().playing && this.audio.play(this.clock.position, this.store.get().speed));
  }

  private ctx(): ProviderContext {
    return {
      runtime: this.runtime!,
      projectId: this.projectId!,
      revisionId: this.revisionId,
      snapshot: this.snapshot!,
      diagnostic: (d) => this.store.set((s) => ({ diagnostics: [...s.diagnostics.slice(-49), d] })),
    };
  }

  private watchOff: (() => void) | null = null;
  private watchProject() {
    this.watchOff?.();
    if (this.opts.autoReload === false || !this.runtime) return;
    this.watchOff = this.runtime.subscribe((e) => {
      if (e.type === "project.changed" && e.project_id === this.projectId && this.revisionId === null) void this.reload().catch(() => {});
      // events were lost (reconnect without replay, or a gap): incremental state is untrusted, rebuild from a snapshot
      if (e.type === "session.resynced") void this.reload().catch(() => {});
    });
  }

  /** switch preview provider; position, viewport, annotations are kept */
  async setProvider(p: ProviderKind | PreviewProvider) {
    const next = typeof p === "string" ? createProvider(p) : p;
    const wasPlaying = this.store.get().playing;
    if (wasPlaying) this.pause();
    const old = this.provider;
    this.mediaOff?.();
    next.attach(this.composition);
    this.provider = next;
    this.gen++;
    this.store.set({ provider: next.kind, capabilities: next.capabilities, error: null });
    this.events.emit("providerchange", { kind: next.kind });
    try {
      if (this.snapshot) {
        await next.load(this.ctx());
        if (this.store.get().camera.on) await next.cameraBypass?.(true).catch(() => {});
        this.bindMedia();
        const gen = this.gen;
        const f = this.frame.get();
        const r = await next.present(f, { playing: false });
        if (!r.ok) throw new MosioError(r.error?.code ?? "E_PREVIEW", r.error?.message ?? "provider failed");
        // the old provider's in-flight frame was discarded by the generation bump: this one is now on screen
        if (gen === this.gen && this.provider === next && !r.stale) {
          this.presented.set(f);
          this.stats.lastGood = { frame: f, revisionId: this.revisionId };
        }
      }
      old?.dispose();
      this.syncCamera();
    } catch (e) {
      // keep the previous provider on screen (last good) if the new one cannot show anything
      next.dispose();
      this.provider = old;
      if (old) this.store.set({ provider: old.kind, capabilities: old.capabilities });
      this.bindMedia();
      const err = MosioError.from(e);
      this.store.set({ error: { ...errorInfo(err), at: this.frame.get() } });
      this.events.emit("error", errorInfo(err));
      throw err;
    }
  }

  /** compare another revision of the same project */
  async setRevision(revisionId: string | null) {
    if (!this.runtime || !this.projectId) return;
    this.store.set({ revisionId });
    this.gen++;
    await this.provider!.load(this.ctx());
    await this.presentNow(this.frame.get());
  }

  private bindMedia() {
    this.mediaOff?.();
    this.mediaOff = null;
    const p = this.provider;
    if (p?.capabilities.clock === "media" && p.onMediaFrame) {
      this.mediaOff = p.onMediaFrame((f) => {
        const s = this.store.get();
        const end = s.range ? s.range.end : s.totalFrames;
        if (f >= end - 1 && s.playing) {
          if (s.loop) void p.play!(s.range?.start ?? 0, s.speed);
          else this.pause();
        }
        this.clock.follow(Math.min(f, s.totalFrames - 1));
        this.presented.set(f);
      });
    }
  }

  // ---------- presentation ----------
  private onTick(f: number, info: { playing: boolean; ended: boolean; wrapped?: boolean }) {
    this.frame.set(f);
    if (info.wrapped && this.opts.audio !== false) this.audio.play(f, this.store.get().speed); // loop: restart the master
    // media providers present themselves while playing; clock.follow() reports playing:false, so use the store
    // (otherwise every reported media frame scheduled a seek on the playing element)
    if (this.provider?.capabilities.clock === "media" && this.store.get().playing) return;
    this.schedule(f, info.playing);
    if (info.ended) {
      this.store.set({ playing: false });
      this.audio.pause();
      this.events.emit("ended", { frame: f });
    }
  }

  private schedule(f: number, playing: boolean) {
    if (this.offPage()) {
      // the stage was taken off the page (Compare replaced the Review): its scene documents are gone with it, so a frame
      // drawn now would build documents that never load and read as hung scenes. Hold the frame until the stage is back.
      this.parked = f;
      return;
    }
    if (this.presenting) {
      if (this.pendingFrame !== null && playing) this.stats.dropped++;
      this.pendingFrame = { frame: f, gen: this.gen };
      return;
    }
    void this.run(f, playing);
  }

  /** the frame a transient preview error was already retried at (a second failure there is shown) */
  private retried = -1;
  /** redraws in a row after a cancelled frame (bounded: something that cancels forever must not loop) */
  private cancels = 0;
  /** scene documents in a row that did not attach in time (rebuilt quietly up to three times) */
  private timeouts = 0;
  /**
   * Playing, but holding at a frame whose scene is still loading: the clock and the sound wait there and go on once it
   * shows (like a video buffering), instead of running ahead through scenes nobody saw.
   */
  private stalledAt: number | null = null;
  private stallGen = 0;
  private stall(f: number) {
    if (this.stalledAt !== null || !this.controls || !this.store.get().playing || this.provider?.capabilities.clock === "media") return;
    this.stalledAt = f;
    this.stallGen = this.gen;
    // hold where the clock is: never seek it back to the held frame, the playhead must not jump backwards
    this.clock.pause();
    this.audio.pause();
  }
  private unstall() {
    const f = this.stalledAt;
    if (f === null) return;
    this.stalledAt = null;
    if (!this.store.get().playing) return;
    this.clock.play();
    if (this.opts.audio !== false) this.audio.play(this.clock.position, this.store.get().speed);
  }

  private async run(f: number, playing: boolean) {
    this.presenting = true;
    const t0 = performance.now();
    const gen = this.gen;
    const provider = this.provider!;
    // playing into a scene whose document is not loaded yet: hold here at once (the playhead stays on this frame)
    // rather than letting the clock run on and the picture lag behind it
    if (playing && provider.ready?.(f) === false) this.stall(f);
    // a frame that takes long (a cold scene document, a far video seek) says so instead of looking frozen
    const slow = setTimeout(() => {
      if (gen !== this.gen || !this.presenting) return;
      const loading = provider.loadingScenes?.() ?? [];
      const cur = this.store.get().loadingScenes;
      this.store.set({ buffering: true, ...(loading.join() !== cur.join() ? { loadingScenes: loading } : {}) });
      if (loading.length) this.stall(f);
    }, 250);
    try {
      const r = await provider.present(f, { playing });
      const ms = performance.now() - t0;
      // a result from a superseded provider/revision/reload must not touch the visible-frame metadata
      if (gen !== this.gen || provider !== this.provider) return;
      // providers may refine their capabilities once they see real data (e.g. mock frames are not Core renders)
      if (this.provider && this.provider.capabilities !== this.store.get().capabilities) this.store.set({ capabilities: this.provider.capabilities });
      const st = this.stats;
      // "composed" = the frame is on screen, even if the composition also reported a problem
      const composed = r.composed ?? (r.ok && !r.stale);
      if (composed && !r.ok && r.error) {
        this.presented.set(f);
        st.lastGood = { frame: f, revisionId: this.revisionId };
        this.store.set({ buffering: false, error: { ...r.error, at: f } });
        this.events.emit("error", r.error);
      } else if (r.ok && !r.stale) {
        this.presented.set(f);
        st.presented++;
        st.lastPresentMs = ms;
        if (st.presentMs.length < 100_000) st.presentMs.push(ms);
        st.lastGood = { frame: f, revisionId: this.revisionId };
        this.retried = -1;
        this.cancels = 0;
        this.timeouts = 0;
        this.store.set({ buffering: false, error: null, ...(this.store.get().loadingScenes.length ? { loadingScenes: [] } : {}) }); // no-op unless a state actually changes
      } else if (!r.ok && (r.error?.code === "E_CANCELLED" || r.error?.code === "E_NOT_LOADED")) {
        // a scene document was dropped under this frame (reload, new revision, project switch), or the preview is still
        // being set up (E_NOT_LOADED, e.g. right after a view switch): never a failure.
        // Paused, the frame is drawn again once things settle; playing, the next tick draws a newer one
        if (playing) st.dropped++;
        else if (this.cancels++ < 20) setTimeout(() => gen === this.gen && provider === this.provider && this.frame.get() === f && this.schedule(f, false), 250);
        this.store.set({ buffering: true });
      } else if (!r.ok && r.error?.code === "E_PREVIEW_TIMEOUT" && this.timeouts < 3) {
        // a scene still building past its budget (a heavy 3D scene, a busy machine): the slow document was dropped,
        // so build it again with "Loading scene …" showing; only the third timeout in a row is shown as an error
        this.timeouts++;
        if (playing) st.dropped++;
        else setTimeout(() => gen === this.gen && provider === this.provider && this.frame.get() === f && this.schedule(f, false), 100);
        this.store.set({ buffering: true });
      } else if (!r.ok && r.error && TRANSIENT.has(r.error.code) && (playing || this.retried !== f)) {
        // a slow or rebuilt scene document: while playing the frame is simply dropped; paused, it is tried once more
        if (playing) st.dropped++;
        else {
          this.retried = f;
          setTimeout(() => gen === this.gen && provider === this.provider && this.frame.get() === f && this.schedule(f, false), 400);
        }
        this.store.set({ buffering: true });
      } else if (!r.ok && r.error) {
        this.store.set({ error: { ...r.error, at: f } });
        this.events.emit("error", r.error);
      } else if (r.stale) {
        // a newer seek on the same scene document took over (two Players on one clock in Compare, a sync seek): playing,
        // the next tick draws a newer frame; paused, nothing else would, so draw this one again (bounded like cancels)
        if (playing) st.dropped++;
        else if (this.cancels++ < 20) setTimeout(() => gen === this.gen && provider === this.provider && this.frame.get() === f && !this.presenting && this.schedule(f, false), 250);
        this.store.set({ buffering: true });
      }
    } finally {
      clearTimeout(slow);
      this.presenting = false;
      const next = this.pendingFrame;
      this.pendingFrame = null;
      if (this.stalledAt !== null) {
        if (this.stallGen !== this.gen || this.presented.get() === this.stalledAt || this.store.get().error) this.unstall();
        else if (playing && gen === this.gen && (next === null || next.frame === f)) {
          // the frame playback holds at was dropped as a playing frame: draw it again as a paused one (those retry)
          const at = this.stalledAt;
          setTimeout(() => this.stalledAt === at && !this.presenting && this.schedule(at, false), 250);
        }
      }
      if (next !== null && (next.frame !== f || next.gen !== gen)) void this.run(next.frame, this.store.get().playing);
    }
  }

  /** the frame asked for while the stage was off the page (drawn once it is back) */
  private parked: number | null = null;
  /** the stage has been on the page: a Player built on a detached element (headless, tests) presents as before */
  private wasOnPage = false;
  /** shown once, then taken off the page */
  private offPage() {
    if (this.root.isConnected) this.wasOnPage = true;
    return this.wasOnPage && !this.root.isConnected;
  }
  /**
   * The stage left the page: its scene documents are discarded with it, so the frame on screen is gone even when nobody
   * asks for another one meanwhile. Hold the current frame to draw again once the stage is back. The Player stage calls
   * it when it unmounts the Player (the ResizeObserver also sees the stage go).
   */
  park() {
    if (!this.wasOnPage || this.root.isConnected) return;
    this.parked ??= this.frame.get();
  }
  /** draw the frame held while the stage was off the page; the Player stage calls it when it mounts the Player again */
  unpark() {
    if (this.parked === null || !this.root.isConnected) return;
    this.parked = null;
    this.schedule(this.frame.get(), false);
  }

  private async presentNow(f: number) {
    this.frame.set(f);
    this.schedule(f, false);
  }

  // ---------- transport ----------
  async play() {
    const s = this.store.get();
    if (s.playing || s.status !== "ready") return;
    this.store.set({ playing: true });
    const p = this.provider!;
    if (p.capabilities.clock === "media" && p.play) {
      let f = this.frame.get();
      const end = s.range ? s.range.end : s.totalFrames;
      if (f >= end - 1) f = s.range?.start ?? 0;
      await p.play(f, s.speed);
    } else {
      // audio-master: wait (bounded) for decode so sound and picture start together
      if (this.opts.audio !== false) await Promise.race([this.audio.ready, new Promise((r) => setTimeout(r, 3000))]);
      if (!this.store.get().playing) return; // paused while waiting
      if (this.controls || !this.clock.isPlaying) this.clock.play();
      if (this.opts.audio !== false) {
        this.audio.play(this.clock.position, s.speed);
        // autoplay policy: report once that sound waits for a user gesture (picture keeps playing on wall time)
        setTimeout(() => {
          if (this.audio.blocked) {
            const d = { code: "W_AUDIO_BLOCKED", message: "audio is waiting for a user gesture (browser autoplay policy); the picture plays without sound" };
            this.store.set((st) => ({ diagnostics: st.diagnostics.some((x) => x.code === d.code) ? st.diagnostics : [...st.diagnostics.slice(-49), d] }));
            this.events.emit("error", d);
          }
        }, 500);
      }
    }
    this.events.emit("play", { frame: this.frame.get() });
  }
  pause() {
    if (!this.store.get().playing) return;
    this.store.set({ playing: false });
    this.stalledAt = null;
    this.provider?.pause?.();
    if (this.controls) this.clock.pause();
    this.audio.pause();
    this.events.emit("pause", { frame: this.frame.get() });
  }
  toggle() {
    return this.store.get().playing ? this.pause() : this.play();
  }
  seek(frame: number) {
    const s = this.store.get();
    const f = Math.max(0, Math.min(s.totalFrames - 1, Math.round(frame)));
    const wasPlaying = s.playing;
    if (wasPlaying && this.provider?.capabilities.clock === "media") {
      void this.provider.play!(f, s.speed);
    }
    // a frame still loading behind this seek: drop the scene documents only it needed, so this frame does not wait
    if (this.presenting) this.provider?.supersede?.(f);
    // holding for a loading scene: hold at the new frame instead, and play on from there once it shows
    if (this.stalledAt !== null) {
      this.stalledAt = f;
      this.stallGen = this.gen;
    }
    this.clock.seek(f);
    this.audio.seek(f);
    this.events.emit("seeked", { frame: f });
  }
  /** frame stepping pauses playback, like a video editor */
  step(delta: number) {
    this.pause();
    this.seek(this.frame.get() + delta);
  }
  setSpeed(speed: number) {
    this.clock.setSpeed(speed);
    this.provider?.setSpeed?.(speed);
    this.store.set({ speed });
    if (this.store.get().playing) this.audio.play(this.frame.get(), speed);
  }
  setLoop(loop: boolean) {
    this.clock.loop = loop;
    this.store.set({ loop });
    this.syncAudioLoop();
  }
  setRange(range: FrameRange | null) {
    this.clock.range = range;
    this.store.set({ range });
    this.syncAudioLoop();
  }
  setSafeArea(safeArea: string | null) {
    this.store.set({ safeArea });
  }

  private camOff: (() => void) | null = null;
  private camKey = "";
  /** the camera view on or off (live preview only); off films with the camera again */
  setCameraView(on: boolean) {
    if (on === this.store.get().camera.on) return;
    this.camOff?.();
    this.camOff = null;
    this.camKey = "";
    void this.provider?.cameraBypass?.(on).catch(() => {});
    if (!on) return void this.store.set({ camera: CAMERA_OFF });
    this.store.set({ camera: { ...CAMERA_OFF, on: true } });
    this.camOff = this.presented.subscribe(() => this.syncCamera());
    this.syncCamera();
  }
  /** fetch the plan of the scene under the playhead when it changes (or the project reloads) */
  private syncCamera() {
    const snap = this.snapshot, prov = this.provider;
    if (!snap || !this.store.get().camera.on) return;
    const f = this.presented.get();
    const layout = layoutTimeline(snap.scenes, snap.transitions, snap.composition.total_frames);
    const top = resolveFrame(layout, f).layers.at(-1);
    const key = `${this.revisionId ?? "work"}:${this.store.get().reloads}:${prov?.kind}:${top?.sceneId ?? ""}`;
    if (key === this.camKey) return;
    this.camKey = key;
    const sceneStart = layout.scenes.find((x) => x.id === top?.sceneId)?.range.start ?? 0;
    if (!top || !prov?.camera) return void this.store.set({ camera: { ...CAMERA_OFF, on: true, error: prov?.camera ? null : "The camera view needs the Live preview" } });
    prov.camera(f).then(
      (r) => this.camKey === key && this.store.set({ camera: { on: true, sceneId: top.sceneId, sceneStart, plan: r?.plan ?? null, error: null } }),
      (e) => {
        const m = MosioError.from(e).message;
        // an older Studio host's preview agent has no camera op
        const error = /unknown op camera/.test(m) ? "The camera view needs a newer Studio host (update and restart it)" : m;
        if (this.camKey === key) this.store.set({ camera: { ...CAMERA_OFF, on: true, sceneId: top.sceneId, sceneStart, error } });
      },
    );
  }
  setTimeRange(timeRange: FrameRange | null) {
    this.store.set({ timeRange });
  }
  setMuted(muted: boolean) {
    this.audio.setMuted(muted);
    this.provider?.setMuted?.(muted);
    this.store.set({ muted });
  }
  setVolume(volume: number) {
    this.audio.setVolume(volume);
    this.provider?.setVolume?.(volume);
    this.store.set({ volume });
  }
  /** the audio master schedules loop seams itself (sample-exact); a change while playing restarts it once */
  private syncAudioLoop() {
    const s = this.store.get();
    const r = s.range && s.range.end > s.range.start ? { start: Math.max(0, s.range.start), end: Math.min(s.totalFrames, s.range.end) } : { start: 0, end: s.totalFrames };
    this.audio.setLoop(s.loop ? r : null);
    if (s.playing && this.opts.audio !== false && this.provider?.capabilities.clock !== "media") this.audio.play(this.frame.get(), s.speed);
  }

  get audioStats() {
    return { drift: this.audio.drift, resyncs: this.audio.resyncs, starts: this.audio.starts, stalls: this.audio.stalls, unavailable: this.audio.unavailable, hasAudio: this.audio.hasAudio, outputLatencySec: this.audio.outputLatencySec, audioMaster: this.audio.positionSec() !== null };
  }

  // ---------- viewport ----------
  private layoutViewport() {
    const s = this.store.get();
    const r = this.root.getBoundingClientRect();
    const vp = computeViewport({ compW: s.width, compH: s.height, stageW: r.width, stageH: r.height, fit: s.fit, zoom: s.zoom, panX: s.panX, panY: s.panY, padding: this.opts.padding ?? 0, dpr: devicePixelRatio || 1 });
    this.composition.style.transform = `translate(${vp.offsetX}px, ${vp.offsetY}px) scale(${vp.scale})`;
    this.store.set({ viewport: vp });
  }
  setFit(fit: FitMode) {
    this.store.set({ fit, zoom: 1, panX: 0, panY: 0 });
    this.layoutViewport();
  }
  /** absolute zoom relative to fit (1 = fit). `keepCentre` converts the current fit view into custom mode */
  setZoom(zoom: number, at?: { x: number; y: number }, keepCentre = false) {
    const s = this.store.get();
    if (keepCentre && s.fit !== "custom") {
      const fitScale = computeViewport({ compW: s.width, compH: s.height, stageW: s.viewport.stageW, stageH: s.viewport.stageH, fit: "fit", zoom: 1, panX: 0, panY: 0, padding: this.opts.padding ?? 0 }).scale;
      this.store.set({ fit: "custom", zoom: s.viewport.scale / fitScale, panX: 0, panY: 0 });
      return this.layoutViewport();
    }
    const vp = s.viewport;
    const ax = at?.x ?? vp.stageW / 2;
    const ay = at?.y ?? vp.stageH / 2;
    this.zoomBy(zoom / (s.fit === "custom" ? s.zoom : vp.scale / computeViewport({ compW: s.width, compH: s.height, stageW: vp.stageW, stageH: vp.stageH, fit: "fit", zoom: 1, panX: 0, panY: 0 }).scale), ax, ay);
  }
  zoomBy(factor: number, sx: number, sy: number) {
    const s = this.store.get();
    const input = { compW: s.width, compH: s.height, stageW: s.viewport.stageW, stageH: s.viewport.stageH, fit: s.fit, zoom: s.zoom, panX: s.panX, panY: s.panY, padding: this.opts.padding ?? 0 };
    this.store.set(zoomAt(s.viewport, input, factor, sx, sy));
    this.layoutViewport();
  }
  panTo(panX: number, panY: number) {
    const s = this.store.get();
    if (s.fit !== "custom" && s.fit !== "actual") this.store.set({ fit: "custom" });
    this.store.set({ panX, panY });
    this.layoutViewport();
  }
  async requestFullscreen() {
    await this.root.requestFullscreen();
  }
  async exitFullscreen() {
    if (document.fullscreenElement) await document.exitFullscreen();
  }

  // ---------- inspection ----------
  async pick(x: number, y: number) {
    if (!this.provider?.pick) return { element_id: null, scene_id: null, rect: null, source_reference: null, mapping: "coordinates" as const };
    return this.provider.pick(this.frame.get(), x, y);
  }
  /** the element under a note's region and a small PNG of the frame, made in this browser; null unless `frame` is the frame on screen */
  async noteCapture(frame: number, shape: unknown) {
    if (!this.provider?.noteCapture || frame !== this.frame.get()) return null;
    return this.provider.noteCapture(frame, shape);
  }
  /** 3D object (mosio-three stage) under a composition-pixel point at the current frame; null without a live 3D stage */
  async pick3d(x: number, y: number): Promise<Pick3dResult | null> {
    return (await this.provider?.pick3d?.(this.frame.get(), x, y)) ?? null;
  }
  /** live native media layers (hybrid projects, live provider): sync state per footage clip; [] otherwise */
  mediaLayers(): MediaLayerStatus[] {
    return this.provider?.mediaLayers?.() ?? [];
  }
  /** `inspect3d`-shaped stage inspections at the current frame (live provider only; [] otherwise) */
  async inspect3d(): Promise<Record<string, unknown>[]> {
    return (await this.provider?.inspect3d?.(this.frame.get())) ?? [];
  }
  async boxes() {
    return (await this.provider?.boxes?.(this.frame.get())) ?? [];
  }
  async capture(frame = this.frame.get()): Promise<Blob> {
    if (this.provider?.capture && this.provider.capabilities.screenshot) {
      const b = await this.provider.capture(frame);
      if (b) return b;
    }
    // live HTML cannot be read by the host: fall back to the runtime's exact still if available
    const snap = this.snapshot;
    if (this.runtime?.supports("preview.frame") && snap) {
      const ex = new ExactFrameProvider({ prefetch: 0 });
      const holder = document.createElement("div");
      ex.attach(holder);
      await ex.load(this.ctx());
      const b = await ex.capture(frame);
      ex.dispose();
      if (b) return b;
    }
    throw new MosioError("E_UNSUPPORTED", `screenshots are not available for ${this.providerKind} on this runtime`);
  }
  async contactSheet(opts: { range?: FrameRange; count?: number; columns?: number } = {}) {
    const s = this.store.get();
    const range = opts.range ?? s.timeRange ?? { start: 0, end: s.totalFrames };
    const frames = sampleFrames(range, opts.count ?? 8);
    const images: { frame: number; blob: Blob }[] = [];
    for (const f of frames) images.push({ frame: f, blob: await this.capture(f) });
    const sheet = await composeSheet(images, { columns: opts.columns, label: (f) => formatTimecode(f, s.rate) });
    return { frames, sheet };
  }

  /** hot reload: re-fetch the snapshot and rebuild the preview without blanking (last good stays on failure) */
  async reload() {
    if (!this.runtime || !this.projectId) return;
    // latest-wins: overlapping reloads (bursts of project.changed) must not apply out of order
    const seq = ++this.reloadSeq;
    const loadSeq = this.loadSeq;
    const t0 = performance.now();
    try {
      const snap = await this.runtime.call("project.snapshot", { project_id: this.projectId });
      if (seq !== this.reloadSeq || loadSeq !== this.loadSeq) return;
      this.snapshot = snap;
      const c = snap.composition;
      this.clock.rate = c.rate;
      this.clock.totalFrames = c.total_frames;
      const frame = Math.min(this.frame.get(), c.total_frames - 1);
      this.store.set({ totalFrames: c.total_frames, width: c.width, height: c.height, rate: c.rate, background: c.background });
      Object.assign(this.composition.style, { width: `${c.width}px`, height: `${c.height}px`, background: c.background === "transparent" ? "transparent" : c.background });
      this.layoutViewport();
      if (this.opts.audio !== false) {
        // hot reload during playback: reload the tracks (decoded buffers are reused) and restart
        // the master at the current position once they are ready; the clock bridges the gap on wall time
        const wasPlaying = this.store.get().playing && this.provider?.capabilities.clock !== "media";
        void this.loadAudio(snap).then(() => {
          if (!wasPlaying) return;
          void this.audio.ready.then(() => {
            if (seq === this.reloadSeq && this.store.get().playing && this.provider?.capabilities.clock !== "media") this.audio.play(this.clock.position, this.store.get().speed);
          });
        });
      }
      this.gen++;
      const gen = this.gen;
      if (this.provider?.reload) {
        const r = await this.provider.reload(this.ctx(), frame);
        if (seq !== this.reloadSeq || gen !== this.gen) return;
        this.presented.set(frame); // the rebuilt document shows the frame the reload was started at
        this.stats.lastGood = { frame, revisionId: this.revisionId };
        void r;
      } else {
        await this.provider!.load(this.ctx());
        if (seq !== this.reloadSeq || gen !== this.gen) return;
      }
      // a seek issued while the document was being rebuilt moved the clock (and was dropped by the old generation):
      // apply the LATEST requested frame now that the new document is ready, instead of restoring the stale one
      const target = Math.max(0, Math.min(c.total_frames - 1, this.frame.get()));
      if (this.provider?.reload && target === frame) this.frame.set(frame);
      else {
        this.frame.set(target);
        this.schedule(target, false);
      }
      const ms = performance.now() - t0;
      this.store.set((s) => ({ error: null, reloads: s.reloads + 1, lastReloadMs: ms }));
      this.syncCamera();
      this.events.emit("reloaded", { ms });
    } catch (e) {
      // superseded by a newer reload or by a load() (which rebuilds the documents this reload was waiting on)
      if (seq !== this.reloadSeq || loadSeq !== this.loadSeq) return;
      const err = MosioError.from(e);
      this.store.set({ error: { ...errorInfo(err), at: this.frame.get() } });
      this.events.emit("error", errorInfo(err));
    }
  }


  // ---------- minimal vanilla overlay ----------
  private drawOverlay() {
    const s = this.store.get();
    const vp = s.viewport;
    const ns = "http://www.w3.org/2000/svg";
    const g = this.overlay;
    while (g.firstChild) g.removeChild(g.firstChild);
    const rect = (r: { x: number; y: number; width: number; height: number }, stroke: string, dash = "") => {
      const e = document.createElementNS(ns, "rect");
      e.setAttribute("x", String(vp.offsetX + r.x * vp.scale));
      e.setAttribute("y", String(vp.offsetY + r.y * vp.scale));
      e.setAttribute("width", String(r.width * vp.scale));
      e.setAttribute("height", String(r.height * vp.scale));
      e.setAttribute("fill", "none");
      e.setAttribute("stroke", stroke);
      e.setAttribute("stroke-width", "1.5");
      if (dash) e.setAttribute("stroke-dasharray", dash);
      g.appendChild(e);
    };
    if (s.hover?.rect) rect(s.hover.rect, "#8aa4ff", "4 3");
    if (s.selection?.pick.rect) rect(s.selection.pick.rect, "#3361f5");
    for (const a of s.annotations) {
      if (a.shape.kind === "rect") rect(a.shape.rect, "#8aa4ff", "6 4");
      else if (a.shape.kind === "point") {
        const c = document.createElementNS(ns, "circle");
        c.setAttribute("cx", String(vp.offsetX + a.shape.at.x * vp.scale));
        c.setAttribute("cy", String(vp.offsetY + a.shape.at.y * vp.scale));
        c.setAttribute("r", "8");
        c.setAttribute("fill", "#3361f5");
        g.appendChild(c);
      } else {
        const p = document.createElementNS(ns, "polyline");
        p.setAttribute("points", a.shape.points.map((q) => `${vp.offsetX + q.x * vp.scale},${vp.offsetY + q.y * vp.scale}`).join(" "));
        p.setAttribute("fill", "none");
        p.setAttribute("stroke", "#f59e0b");
        p.setAttribute("stroke-width", "2");
        g.appendChild(p);
      }
    }
    if (s.draft?.kind === "rect") rect(s.draft.rect, "#8aa4ff", "6 4");
  }

  dispose() {
    this.pause();
    this.offs.forEach((f) => f());
    this.watchOff?.();
    this.mediaOff?.();
    this.ro.disconnect();
    this.interaction.detach();
    this.provider?.dispose();
    this.audio.close();
    if (this.ownsClock) this.clock.dispose();
    this.root.remove();
  }
}
