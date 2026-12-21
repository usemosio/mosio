/**
 * Live HTML composition provider.
 *
 * Each scene document runs in its own sandboxed iframe on an isolated origin (local runtime: a per-project
 * loopback preview origin; mock: an opaque-origin srcdoc). The Core page runtime (runtime.js) is injected by the
 * runtime, so `seek(frame)` here calls the very same `__mosio._seek` the renderer uses: same virtual clock,
 * adapters (GSAP/WAAPI/CSS/video/onSeek) and frame-ready barrier. What is NOT the same is the compositor: this is
 * an interactive browser tab, not the pinned headless Chromium with canonical history, so pixels are an
 * approximation (capabilities.exact = false). Transitions are composited with CSS using the Core's progress
 * formula (approximate: CSS opacity blends in a different colour pipeline than the Core's integer blend).
 */
import { sanitizeInspect3d, sanitizePick3d, type Pick3dResult } from "./three-d.ts";
import { MosioError, layoutTimeline, resolveFrame, type TimelineLayout } from "@mosio/protocol";
import type { PickResult, PresentResult, PreviewProvider, ProviderCapabilities, ProviderContext, ElementBoxData, NoteCaptureData, MediaLayerStatus } from "./types.ts";
import { MediaLayerStack, planLiveMedia, type SourceCache } from "./media-layers.ts";
import { sanitizeCameraPlan, type CameraPlan } from "../camera.ts";

interface AgentReply {
  id?: number;
  ok?: boolean;
  result?: unknown;
  error?: { code?: string; message?: string };
  event?: string;
  message?: string;
}

const isObj = (x: unknown): x is Record<string, unknown> => !!x && typeof x === "object";
const num = (x: unknown, d = 0) => (typeof x === "number" && Number.isFinite(x) ? x : d);
const str = (x: unknown, max = 400) => (typeof x === "string" ? x.slice(0, max) : "");

class SceneSlot {
  iframe: HTMLIFrameElement;
  port: MessagePort | null = null;
  ready: Promise<void>;
  private seq = 0;
  private pending = new Map<number, { resolve: (v: unknown) => void; reject: (e: Error) => void; timer: ReturnType<typeof setTimeout> }>();
  private onWinMsg: (e: MessageEvent) => void;
  inflight: Promise<unknown> | null = null;
  /** a call is waiting on this document (a seek in progress): it must not be evicted under it */
  get busy() {
    return this.seeks > 0;
  }
  private seeks = 0;
  lastFrame = -1;
  failed: MosioError | null = null;
  /** uncaught exceptions reported by the composition since the last seek began (window error / unhandledrejection) */
  scriptErrors: string[] = [];
  /** the iframe navigated again after attaching (e.g. re-parented in the DOM): its port is dead, rebuild the slot */
  dead = false;
  /** last time the agent answered (ms, performance.now) — the watchdog compares against it */
  lastPong = performance.now();
  /** when the currently unanswered ping was sent (null = none outstanding) */
  private pingSince: number | null = null;
  /** last time the HOST ran a watchdog tick on schedule; a late tick means the host itself was stalled */
  private hostOkSince = performance.now();
  private lastTick = performance.now();
  private watchdog: ReturnType<typeof setInterval> | null = null;
  disposed = false;
  hung = false;
  /** the document answered `ready` (its fonts, images and video are loaded) */
  attached = false;
  /** settles `ready` as cancelled when the slot is dropped before it attached (otherwise it waits out its budget) */
  private cancelReady: ((e: Error) => void) | null = null;
  /** how long this document took to attach: a frame of a scene that loads slowly may legitimately take as long */
  private loadMs = 0;
  constructor(
    readonly key: string,
    readonly sceneId: string,
    readonly src: string,
    doc: { url: string; origin: string; srcdoc?: string },
    size: { w: number; h: number },
    private onEvent: (m: AgentReply) => void,
    timeoutMs: number,
  ) {
    const nonce = /mosio[-_]nonce=([A-Za-z0-9_-]+)/.exec(doc.url)?.[1];
    if (!nonce) throw new MosioError("E_PREVIEW_UNAVAILABLE", "live document has no nonce");
    if (!doc.srcdoc && new URL(doc.url).origin === location.origin) {
      // a composition served from the host origin could reach the Studio's DOM, storage and APIs
      throw new MosioError("E_PREVIEW_ISOLATION", `preview origin ${doc.origin} equals the host origin; refusing to run untrusted composition code`);
    }
    const f = document.createElement("iframe");
    f.width = String(size.w);
    f.height = String(size.h);
    f.setAttribute("sandbox", doc.srcdoc ? "allow-scripts" : "allow-scripts allow-same-origin");
    f.setAttribute("allow", "");
    f.setAttribute("referrerpolicy", "no-referrer");
    f.setAttribute("credentialless", "");
    f.setAttribute("title", `composition ${sceneId}`);
    f.tabIndex = -1;
    Object.assign(f.style, { position: "absolute", left: "0", top: "0", width: `${size.w}px`, height: `${size.h}px`, border: "0", opacity: "0", pointerEvents: "none", background: "transparent" });
    this.iframe = f;
    const expectOrigin = doc.srcdoc ? "null" : new URL(doc.url).origin;
    this.ready = new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => reject(new MosioError("E_PREVIEW_TIMEOUT", `scene ${sceneId} did not attach within ${timeoutMs} ms`, { retryable: true })), timeoutMs);
      this.cancelReady = (e) => (clearTimeout(timer), reject(e));
      this.onWinMsg = (e: MessageEvent) => {
        // a null source (a window that is already gone) equals the null contentWindow of a frame that is detached or
        // disposed: never treat it as this frame's hello
        if (!e.source || !f.contentWindow || e.source !== f.contentWindow || e.origin !== expectOrigin) return;
        const d = e.data;
        if (!isObj(d) || d.mosio !== "preview-hello" || d.nonce !== nonce || this.port) return;
        const ch = new MessageChannel();
        this.port = ch.port1;
        ch.port1.onmessage = (m) => this.onPort(m.data);
        f.contentWindow!.postMessage({ mosio: "preview-port", nonce }, doc.srcdoc ? "*" : expectOrigin, [ch.port2]);
        this.call("ready", {}, timeoutMs).then(
          (r) => {
            clearTimeout(timer);
            const res = r as { ok?: boolean; code?: string; errors?: string[]; pending?: string[]; detail?: string };
            if (res && res.ok === false) {
              this.failed = new MosioError(str(res.code) || "E_SCENE_SCRIPT_ERROR", `${sceneId}: ${str(res.detail) || (res.errors ?? res.pending ?? []).slice(0, 3).join("; ") || "its fonts, images or video were not ready in time"}`, { details: { sceneId } });
              return reject(this.failed);
            }
            resolve();
          },
          (err) => (clearTimeout(timer), reject(err)),
        );
      };
      window.addEventListener("message", this.onWinMsg);
    });
    const built = performance.now();
    this.ready.then(() => ((this.attached = true), (this.loadMs = performance.now() - built)), () => {});
    this.onWinMsg ??= () => {};
    // moving an iframe in the DOM (Dockview panel move, React remount) reloads it and orphans the port
    let loads = 0;
    f.addEventListener("load", () => {
      if (++loads > 1) {
        this.dead = true;
        // the old browsing context is gone: fail outstanding calls now so the provider can rebuild immediately
        this.pending.forEach((q) => (clearTimeout(q.timer), q.reject(new MosioError("E_PREVIEW_RELOADED", `scene ${this.sceneId} document was reloaded (moved in the DOM)`))));
        this.pending.clear();
        this.onEvent({ event: "reloaded" });
      }
    });
    // watchdog: the agent must answer pings; a busy loop in composition code stops the answers
    // Hung = a ping has been OUTSTANDING for > 4 s (30 s while a frame is being drawn) while the host kept running on schedule:
    // a long host task, a breakpoint or background-tab throttling delays our ticks too and must not count.
    void this.ready.then(() => {
      this.watchdog = setInterval(() => {
        if (this.disposed || this.dead) return;
        if (!f.isConnected) {
          // taken off the page (the stage unmounted: Compare replaced the Review): the browser discarded the document, so
          // pings go nowhere. That is a document to rebuild, never a hung scene; the outstanding calls end as cancelled.
          this.dead = true;
          this.pingSince = null;
          this.pending.forEach((q) => (clearTimeout(q.timer), q.reject(new MosioError("E_CANCELLED", `scene ${this.sceneId} document left the page`))));
          this.pending.clear();
          // out of the stage too, so the stage coming back does not load it again only to drop it
          f.remove();
          return;
        }
        const now = performance.now();
        if (now - this.lastTick > 1500) this.hostOkSince = now; // this tick ran late: the host was stalled
        this.lastTick = now;
        if (this.pingSince === null) {
          this.pingSince = now;
          void this.call("ping", {}, 60_000).then(() => {
            this.lastPong = performance.now();
            this.pingSince = null;
          }, () => {});
        }
        const outstanding = this.pingSince === null ? 0 : now - Math.max(this.pingSince, this.hostOkSince);
        // the scene runs in its own process (cross-site preview origin), so the host no longer stalls with it: while it
        // is drawing a frame (a seek or the first load in flight), a heavy 3D frame may legitimately hold it for many
        // seconds; an idle document that stops answering for 4 s is hung, a busy one gets twice what it took to load
        // (4 s for a light scene, up to 30 s for a heavy one), so a runaway loop in a light scene is still caught fast
        const busy = this.pending.size > 1 || this.seeks > 0;
        const grace = busy ? Math.min(30_000, Math.max(4000, this.loadMs * 2)) : 4000;
        if (outstanding > grace && !this.hung) {
          this.hung = true;
          // fail outstanding calls now instead of waiting for their own timeouts
          this.pending.forEach((q) => (clearTimeout(q.timer), q.reject(new MosioError("E_PREVIEW_HUNG", `scene ${this.sceneId} stopped responding (watchdog)`))));
          this.pending.clear();
          this.onEvent({ event: "hung" });
        }
      }, 1000);
    }, () => {});
    if (doc.srcdoc) f.srcdoc = doc.srcdoc;
    else f.src = doc.url;
  }

  private onPort(d: unknown) {
    if (!isObj(d)) return;
    const m = d as AgentReply;
    if (typeof m.id === "number") {
      const p = this.pending.get(m.id);
      if (!p) return;
      this.pending.delete(m.id);
      clearTimeout(p.timer);
      if (m.ok) p.resolve(m.result);
      else p.reject(new MosioError(str(m.error?.code) || "E_PREVIEW_AGENT", str(m.error?.message) || "agent error"));
      return;
    }
    if (typeof m.event === "string") {
      if (m.event === "error") this.scriptErrors.push(str(m.message));
      this.onEvent(m);
    }
  }

  call(op: string, args: Record<string, unknown>, timeoutMs = 20000): Promise<unknown> {
    if (!this.port) return Promise.reject(new MosioError("E_PREVIEW_UNAVAILABLE", "agent not attached"));
    const id = ++this.seq;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new MosioError("E_PREVIEW_TIMEOUT", `${op} timed out after ${timeoutMs} ms`, { retryable: true }));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
      this.port!.postMessage({ id, op, ...args });
    });
  }

  /** seek with coalescing: concurrent requests collapse to the latest target */
  private want = -1;
  /** the last frame was drawn by a live seek (its video may be a decoded frame or two off): a paused seek redraws it */
  private liveDrawn = false;
  async seek(frame: number, live = false): Promise<{ ok: boolean; code?: string; message?: string }> {
    this.seeks++;
    try {
      return await this.seekOnce(frame, live);
    } finally {
      this.seeks--;
    }
  }
  private async seekOnce(frame: number, live: boolean): Promise<{ ok: boolean; code?: string; message?: string }> {
    this.want = frame;
    while (this.inflight) await this.inflight.catch(() => {});
    if (this.want !== frame) return { ok: true, code: "SUPERSEDED" };
    if (this.lastFrame === frame && (live || !this.liveDrawn)) return { ok: true };
    // only errors raised while drawing THIS frame count against it; load-time errors count for the first
    if (this.lastFrame >= 0) this.scriptErrors = [];
    // live (playback): the Core leaves inline <video> to catch up instead of waiting for an exact decode per frame
    const p = this.call("seek", live ? { frame, live: true } : { frame });
    this.liveDrawn = live;
    this.inflight = p;
    try {
      const r = (await p) as { ok?: boolean; code?: string; errors?: string[]; pending?: string[]; detail?: string };
      if (r && r.ok === false) return { ok: false, code: str(r.code) || "E_SEEK", message: str(r.detail) || (r.errors ?? r.pending ?? []).slice(0, 3).join("; ") };
      this.lastFrame = frame;
      return { ok: true };
    } catch (e) {
      const err = MosioError.from(e);
      return { ok: false, code: err.code, message: err.toJSON().message };
    } finally {
      this.inflight = null;
    }
  }

  dispose() {
    this.disposed = true;
    if (this.watchdog) clearInterval(this.watchdog);
    window.removeEventListener("message", this.onWinMsg);
    this.pending.forEach((p) => (clearTimeout(p.timer), p.reject(new MosioError("E_CANCELLED", "slot disposed"))));
    this.cancelReady?.(new MosioError("E_CANCELLED", "slot disposed"));
    this.port?.close();
    this.iframe.remove();
  }
}

/** the scene an error is about, when the provider knew it (a scene document that failed to attach or to seek) */
export const errorScene = (e: MosioError): string | undefined => (typeof e.details?.sceneId === "string" ? e.details.sceneId : undefined);

/** a document that failed to attach for one of these reasons is rebuilt on the next frame */
const SLOW_LOAD = new Set(["E_BARRIER_TIMEOUT", "E_PREVIEW_TIMEOUT", "E_PREVIEW_UNAVAILABLE", "E_PREVIEW_RELOADED"]);
/** a frame whose scene is still loading clears the scenes it does not show after this long (a warm cut never blinks) */
const STALE_SCENE_MS = 120;
/** while playing, scenes starting within this many seconds are loaded ahead of the playhead */
const WARM_AHEAD_S = 6;

export interface LiveHtmlOptions {
  /** max warm scene documents kept per revision (default 6: the scenes around the playhead, so a seek back is warm) */
  maxSlots?: number;
  attachTimeoutMs?: number;
  /** false: do not draw native media (HTML layers only) */
  media?: boolean;
  /** "original": never ask the runtime for proxies (default: proxies, originals for alpha WebM and as fallback) */
  mediaSource?: "proxy" | "original";
}

export class LiveHtmlProvider implements PreviewProvider {
  /** scenes that attached at least once on this page: later attaches are warm */
  /** scenes that attached at least once on this page, with how long that took (ms) */
  private attachedOnce = new Map<string, number>();
  /**
   * How long a scene may take to attach. The first attach of a scene on a page is cold (fonts, images, a busy host):
   * give it 45 s. Later attaches use the Core's frame budget plus 2 s, as before.
   */
  private attachBudget(sceneId: string, coreTimeoutMs: number) {
    const warm = Math.max(5000, coreTimeoutMs + 2000);
    const took = this.attachedOnce.get(sceneId);
    // a heavy scene (3D: models, textures, shader compiles) stays slow to build even with its files cached: give it
    // three times what it took the first time, up to two minutes, instead of a fixed warm budget it can never meet
    return took === undefined ? Math.max(45_000, warm) : Math.max(warm, Math.min(120_000, took * 3));
  }
  readonly kind = "live-html" as const;
  capabilities: ProviderCapabilities = {
    exact: false,
    frameAccurateSeek: true,
    realtimePlayback: true,
    audio: false,
    elementPicking: true,
    elementBoxes: true,
    sourceMapping: "attribute",
    screenshot: false,
    transitions: "approximate",
    hotReload: true,
    clock: "player",
    limitations: [
      "pixels are an interactive-browser approximation, not the pinned renderer (use Exact for verification)",
      "transitions composited with CSS using the Core progress formula; colour blending differs from the Core integer blend",
      "no screenshots: cross-origin composition pixels are not readable by the host (by design)",
      "frames are dropped when a seek+barrier takes longer than one frame interval",
    ],
  };
  private layer: HTMLElement | null = null;
  private ctx: ProviderContext | null = null;
  private layout: TimelineLayout | null = null;
  private slots = new Map<string, SceneSlot>();
  private generation = 0;
  /** recent hang timestamps: a scene that keeps hanging is not restarted in a loop */
  private hangs: number[] = [];
  private visible = new Set<SceneSlot>();
  /** footage layers of a hybrid project (null without video tracks) */
  private media: MediaLayerStack | null = null;
  private mediaSources: SourceCache = new Map();
  private readonly baseCapabilities: ProviderCapabilities;
  constructor(private o: LiveHtmlOptions = {}) {
    this.baseCapabilities = this.capabilities;
  }

  /** footage clips of the manifest as a stack; never throws (a project without media, or a runtime that cannot read it) */
  private async buildMedia(ctx: ProviderContext): Promise<MediaLayerStack | null> {
    if (this.o.media === false || !ctx.runtime.supports("media.probe")) return null;
    try {
      const plan = planLiveMedia(await ctx.runtime.call("media.manifest", { project_id: ctx.projectId }));
      if (!plan.clips.length) return null;
      const stack = new MediaLayerStack(plan, ctx, this.mediaSources, { preferOriginal: this.o.mediaSource === "original" });
      if (this.layer) stack.attach(this.layer);
      stack.warm();
      return stack;
    } catch (e) {
      ctx.diagnostic({ code: "W_MEDIA_LAYER", message: `live media preview unavailable: ${MosioError.from(e).message}` });
      return null;
    }
  }

  private applyMediaInfo(stack: MediaLayerStack | null) {
    const info = stack?.info ?? null;
    this.capabilities = info
      ? { ...this.baseCapabilities, liveMedia: info, limitations: [...this.baseCapabilities.limitations, `native media is drawn as browser <video> layers: ${info.approximations.join("; ")}`, ...(info.notShown.length ? [`not drawn live: ${info.notShown.join("; ")}`] : [])] }
      : this.baseCapabilities;
  }

  mediaLayers(): MediaLayerStatus[] {
    return this.media?.status() ?? [];
  }

  /** the Core can seek inline <video> without waiting during playback (`preview.live_video_seek`) */
  private get liveVideoSeek() {
    return !!this.ctx?.runtime.supports("preview.live_video_seek" as Parameters<ProviderContext["runtime"]["supports"]>[0]);
  }

  loadingScenes() {
    const out = new Set<string>();
    for (const s of this.slots.values()) if (!s.disposed && !s.attached && s.key.startsWith(`${this.generation}:`)) out.add(s.sceneId);
    return [...out];
  }

  ready(frame: number) {
    if (!this.layout) return true;
    return resolveFrame(this.layout, frame).layers.every((l) => this.slots.get(this.key(l.sceneId))?.attached === true);
  }

  /**
   * Load the documents of the scenes coming up before the playhead reaches them. Playing: every scene that starts
   * within WARM_AHEAD_S (a document takes a second or more: fonts, images, footage), as many as the slots allow
   * beside the one on screen and the one before it. Paused: the next one, so pressing play does not stall at the cut.
   */
  private warmAhead(frame: number, sceneIndex: number, playing: boolean, gen: number) {
    const ctx = this.ctx!;
    const rate = ctx.snapshot.composition.rate;
    const until = frame + Math.round((WARM_AHEAD_S * rate.num) / rate.den);
    const room = playing ? Math.max(1, this.maxSlots - 2) : 1;
    for (let i = sceneIndex + 1; i <= sceneIndex + room && i < ctx.snapshot.scenes.length; i++) {
      if (this.layout!.scenes[i]!.range.start > until) break;
      void this.slot(ctx.snapshot.scenes[i]!.id, gen).catch(() => {});
    }
  }

  private get maxSlots() {
    return this.o.maxSlots ?? 6;
  }

  pause() {
    this.media?.pause();
    // playback drew frames with live video seeks: draw the frame it stopped on exactly (after a present in flight)
    if (!this.liveVideoSeek || this.lastPresented < 0) return;
    if (this.inFlight === 0) void this.present(this.lastPresented, { playing: false }).catch(() => {});
    else this.settle = this.started;
  }
  /** when set: the count of presents at pause; a newer present (play again, a scrub) makes the settle moot */
  private settle: number | false = false;
  private started = 0;
  setSpeed(speed: number) {
    this.media?.setSpeed(speed);
  }

  attach(layer: HTMLElement) {
    this.layer = layer;
  }

  async load(ctx: ProviderContext) {
    this.ctx = ctx;
    this.layout = layoutTimeline(ctx.snapshot.scenes, ctx.snapshot.transitions, ctx.snapshot.composition.total_frames);
    this.genCounter = Math.max(this.genCounter, this.generation) + 1;
    this.generation = this.genCounter;
    for (const s of this.slots.values()) s.dispose();
    this.slots.clear();
    this.visible.clear();
    this.media?.dispose();
    this.media = await this.buildMedia(ctx);
    this.applyMediaInfo(this.media);
  }

  private key(sceneId: string, gen = this.generation) {
    return `${gen}:${this.ctx?.revisionId ?? "work"}:${sceneId}`;
  }

  private async slot(sceneId: string, gen = this.generation, ctx = this.ctx!): Promise<SceneSlot> {
    const k = this.key(sceneId, gen);
    let s = this.slots.get(k);
    // most recently used last, so eviction drops the documents not used for longest
    if (s) (this.slots.delete(k), this.slots.set(k, s));
    if (s && (s.dead || s.hung)) {
      // a reloaded or hung document cannot be trusted: drop it (removing the frame lets the browser reclaim its process)
      s.dispose();
      this.slots.delete(k);
      this.visible.delete(s);
      if (s.hung) {
        const now = performance.now();
        this.hangs = [...this.hangs.filter((t) => now - t < 30_000), now];
        if (this.hangs.length >= 2) throw new MosioError("E_PREVIEW_HUNG", `scene ${sceneId} stopped responding repeatedly (possible infinite loop); fix the composition and reload`);
      }
      s = undefined;
    }
    if (!s) {
      const scene = ctx.snapshot.scenes.find((x) => x.id === sceneId);
      if (!scene) throw new MosioError("E_UNKNOWN_SCENE", sceneId);
      const doc = await ctx.runtime.call("preview.live", { project_id: ctx.projectId, scene_id: sceneId, revision_id: ctx.revisionId });
      // a concurrent caller created the slot while this one fetched the document: wait for it to attach too (returning it
      // early made the first seek fail with E_PREVIEW_UNAVAILABLE and the Player never presented that frame); a slow
      // first load is dropped there so the next frame rebuilds it
      const other = this.slots.get(k);
      if (other) return (await this.attached(other), other);
      s = new SceneSlot(k, sceneId, scene.src, doc, { w: ctx.snapshot.composition.width, h: ctx.snapshot.composition.height }, (m) => {
        if (m.event === "error") ctx.diagnostic({ code: "W_CONSOLE_ERROR", message: str(m.message), sceneId });
        if (m.event === "hung") ctx.diagnostic({ code: "E_PREVIEW_HUNG", message: `scene ${sceneId} stopped answering the watchdog`, sceneId });
        // the browser has no WebGL: the scene runs without its 3D (preview-agent.ts), the Studio says so instead of an error
        if (m.event === "notice" && str((m as { code?: unknown }).code) === "W_WEBGL_UNAVAILABLE") ctx.diagnostic({ code: "W_WEBGL_UNAVAILABLE", message: str(m.message), sceneId });
        // moved in the DOM while paused (Dockview): the reloaded document shows its initial state, so
        // rebuild and show the current frame now instead of waiting for the next seek
        // Only when idle: a present already in flight rebuilds the document itself, and a second seek here would
        // supersede it (its result would come back stale and the Player would never mark the frame presented).
        if (m.event === "reloaded" && this.lastPresented >= 0 && this.inFlight === 0 && gen === this.generation) void this.present(this.lastPresented, { playing: false }).catch(() => {});
      }, this.o.attachTimeoutMs ?? this.attachBudget(sceneId, doc.config.timeout_ms));
      this.slots.set(k, s);
      const slot = s;
      const built = performance.now();
      void slot.ready.then(() => this.attachedOnce.set(sceneId, Math.max(this.attachedOnce.get(sceneId) ?? 0, performance.now() - built)), () => {});
      // the camera view films every scene without its camera, the ones that load later too
      void slot.ready.then(() => (this.camOff ? slot.call("cameraBypass", { on: true }) : undefined), () => {}).catch(() => {});
      this.layer!.appendChild(s.iframe);
      this.evict(gen);
    }
    await this.attached(s);
    return s;
  }

  /**
   * Wait for a document to attach. A slow first load (assets not ready in time, a busy machine) is not the scene's
   * fault: that document is dropped so the next frame builds a fresh one instead of failing forever.
   */
  private async attached(s: SceneSlot) {
    try {
      await s.ready;
    } catch (e) {
      const err = MosioError.from(e);
      if (SLOW_LOAD.has(err.code) && this.slots.get(s.key) === s) {
        s.dispose();
        this.slots.delete(s.key);
        this.visible.delete(s);
      }
      throw err;
    }
  }

  private evict(gen: number) {
    const max = this.maxSlots;
    const mine = [...this.slots.values()].filter((s) => s.key.startsWith(`${gen}:`));
    for (const s of mine.slice(0, Math.max(0, mine.length - max))) {
      if (this.visible.has(s) || s.busy) continue;
      s.dispose();
      this.slots.delete(s.key);
    }
  }

  /**
   * A seek moved on while a frame was still waiting for scene documents: stop building the ones the new frame does not
   * need (a heavy 3D scene can take 20 s or more to load, and the frame the person asked for would wait behind it).
   */
  supersede(frame: number) {
    if (!this.layout) return;
    const need = new Set(resolveFrame(this.layout, frame).layers.map((l) => l.sceneId));
    for (const [k, s] of this.slots) {
      if (!k.startsWith(`${this.generation}:`) || s.attached || s.disposed || need.has(s.sceneId)) continue;
      s.dispose();
      this.slots.delete(k);
      this.visible.delete(s);
    }
  }

  /** last global frame requested (re-shown after a document reload) */
  private lastPresented = -1;
  /** presents in progress (a reload re-present is skipped while one runs) */
  private inFlight = 0;

  async present(frame: number, opts: { playing: boolean }, retry = true): Promise<PresentResult> {
    if (!this.ctx || !this.layout) return { ok: false, frame, error: { code: "E_NOT_LOADED", message: "provider not loaded" } };
    this.lastPresented = frame;
    this.started++;
    this.inFlight++;
    try {
      const r = await this.presentOnce(frame, opts);
      // a document that was reloaded underneath us (DOM move) is rebuilt and the frame retried once
      if (retry && !r.ok && r.error?.code === "E_PREVIEW_RELOADED") return await this.present(frame, opts, false);
      return r;
    } finally {
      this.inFlight--;
      if (this.settle !== false && this.inFlight === 0) {
        const due = this.settle === this.started;
        this.settle = false;
        if (due) void this.present(this.lastPresented, { playing: false }).catch(() => {});
      }
    }
  }

  private async presentOnce(frame: number, opts: { playing: boolean }): Promise<PresentResult> {
    if (!this.ctx || !this.layout) return { ok: false, frame, error: { code: "E_NOT_LOADED", message: "provider not loaded" } };
    const gen = this.generation;
    const res = resolveFrame(this.layout, frame);
    // footage decodes in parallel with the scene documents; the frame is shown when both are ready
    const footage = this.media?.present(frame, opts).catch(() => {});
    // A scene on stage that this frame does not show is another moment of the video. While the frame's own scene is
    // still loading (first visit, a heavy 3D scene) it must not stay up under the new time: that is how the Studio came
    // to disagree with the render. Scrubbing inside one scene keeps it, so only cuts to another scene can blank.
    const need = new Set(res.layers.map((l) => l.sceneId));
    const mine = this.started;
    const other = [...this.visible].some((s) => !need.has(s.sceneId));
    const clear = other ? setTimeout(() => this.started === mine && gen === this.generation && this.hideExcept(need), STALE_SCENE_MS) : undefined;
    try {
      const slots = await Promise.all(res.layers.map((l) => this.slot(l.sceneId, gen)));
      const live = opts.playing && this.liveVideoSeek;
      const results = await Promise.all(slots.map((s, i) => s.seek(res.layers[i]!.localFrame, live)));
      await footage;
      if (gen !== this.generation) return { ok: true, frame, stale: true };
      // a scene document evicted or reloaded mid-seek (playback moving on, a newer revision): this frame is just outdated
      if (results.some((r) => !r.ok && r.code === "E_CANCELLED")) return { ok: true, frame, stale: true };
      const bad = results.findIndex((r) => !r.ok);
      if (bad >= 0) return { ok: false, frame, stale: true, error: { code: results[bad]!.code ?? "E_SEEK", message: results[bad]!.message ?? "", sceneId: res.layers[bad]!.sceneId } };
      if (results.some((r) => r.code === "SUPERSEDED")) return { ok: true, frame, stale: true };
      this.compose(slots, res);
      // the frame is shown, but a composition that threw is reported as broken rather than silently accepted
      const broken = slots.find((s) => s.scriptErrors.length);
      if (broken) return { ok: false, composed: true, frame, error: { code: "E_SCENE_SCRIPT_ERROR", message: broken.scriptErrors.slice(-3).join("; "), sceneId: broken.sceneId } };
      // warm the scenes coming up so cuts do not stall
      this.warmAhead(frame, res.layers[res.layers.length - 1]!.sceneIndex, opts.playing, gen);
      return { ok: true, frame };
    } catch (e) {
      const err = MosioError.from(e);
      if (err.code === "E_CANCELLED") return { ok: true, frame, stale: true };
      return { ok: false, frame, stale: true, error: { code: err.code, message: err.toJSON().message, sceneId: errorScene(err) ?? res.layers[0]?.sceneId } };
    } finally {
      clearTimeout(clear);
    }
  }

  /** take every scene off the stage except the ones the requested frame shows */
  private hideExcept(sceneIds: Set<string>) {
    for (const s of this.visible) {
      if (sceneIds.has(s.sceneId)) continue;
      Object.assign(s.iframe.style, { opacity: "0", clipPath: "", transform: "", zIndex: "0" });
      this.visible.delete(s);
    }
  }

  private compose(slots: SceneSlot[], res: ReturnType<typeof resolveFrame>) {
    const W = this.ctx!.snapshot.composition.width;
    const next = new Set(slots);
    for (const s of this.visible) if (!next.has(s)) Object.assign(s.iframe.style, { opacity: "0", clipPath: "", transform: "", zIndex: "0" });
    slots.forEach((s, i) => {
      const st = s.iframe.style;
      st.zIndex = String((this.media?.htmlZ ?? 0) + i + 1);
      st.opacity = "1";
      st.clipPath = "";
      st.transform = "";
      if (res.transition) {
        const { num: n, den: d } = res.transition.progress;
        const kind = res.transition.kind;
        if (i === 1) {
          if (kind === "wipe-left") st.clipPath = `inset(0 0 0 ${Math.floor((W * (d - n)) / d)}px)`;
          else if (kind === "push-left") st.transform = `translateX(${W - Math.floor((W * n) / d)}px)`;
          else st.opacity = String(n / d);
        } else if (kind === "push-left") st.transform = `translateX(${-Math.floor((W * n) / d)}px)`;
      }
    });
    this.visible = next;
  }

  async pick(frame: number, x: number, y: number): Promise<PickResult | null> {
    if (!this.layout || !this.ctx) return null;
    const res = resolveFrame(this.layout, frame);
    const top = res.layers[res.layers.length - 1];
    if (!top) return null;
    const s = await this.slot(top.sceneId);
    const r = await s.call("pick", { x, y });
    if (!isObj(r)) return null;
    const rect = isObj(r.rect) ? { x: num(r.rect.x), y: num(r.rect.y), width: num(r.rect.width), height: num(r.rect.height) } : null;
    // the reply comes from composition-controlled code (same realm as the agent): treat it as a hint and accept only
    // ids scoped to this scene; edits are validated by the Core anyway (E_UNKNOWN_ID)
    const rawId = typeof r.element_id === "string" && r.element_id.length <= 256 ? r.element_id : null;
    const id = rawId && rawId.startsWith(`${top.sceneId}/`) ? rawId : null;
    const mappable = !!id && r.opaque_media !== true;
    return {
      element_id: mappable ? id : null,
      scene_id: top.sceneId,
      rect: mappable ? rect : null,
      source_reference: mappable ? { file: s.src, element_id: id!, selector: str(r.selector) || undefined, confidence: "attribute" } : null,
      mapping: mappable ? "element" : "coordinates",
      tag: str(r.tag, 32) || null,
      text: str(r.text, 200),
    };
  }

  async noteCapture(frame: number, shape: unknown): Promise<NoteCaptureData | null> {
    if (!this.layout || !this.ctx) return null;
    const top = resolveFrame(this.layout, frame).layers.at(-1);
    if (!top) return null;
    const s = await this.slot(top.sceneId);
    const sh = isObj(shape) ? shape : null;
    const pt = (v: unknown) => (isObj(v) ? { x: num(v.x), y: num(v.y) } : null);
    const list = sh && Array.isArray(sh.points) ? sh.points : [];
    const at = sh ? (sh.kind === "box" && isObj(sh.rect) ? { x: num(sh.rect.x), y: num(sh.rect.y), width: num(sh.rect.width), height: num(sh.rect.height) } : sh.kind === "arrow" ? pt(sh.to) : sh.kind === "stroke" ? pt(list[list.length - 1]) : pt(sh.at)) : null;
    const e = at ? await s.call("elementAt", at).catch(() => null) : null;
    const t = await s.call("thumbnail", { width: 480, shape: sh }, 30_000).catch(() => null);
    const id = isObj(e) && typeof e.element_id === "string" && e.element_id.length <= 256 && e.element_id.startsWith(`${top.sceneId}/`) ? e.element_id : null;
    const r = isObj(e) && isObj(e.rect) ? e.rect : null;
    const png = isObj(t) && typeof t.png === "string" && t.png.startsWith("data:image/png;base64,") && t.png.length <= 1_400_000 ? t.png : null;
    return { element: id && r ? { id, rect: { x: num(r.x), y: num(r.y), width: num(r.width), height: num(r.height) } } : null, label: isObj(e) ? str(e.label, 60) : "", png };
  }

  /** 3D object under a composition-pixel point of the top scene (mosio-three stages only; null otherwise) */
  async pick3d(frame: number, x: number, y: number): Promise<Pick3dResult | null> {
    if (!this.layout || !this.ctx) return null;
    const top = resolveFrame(this.layout, frame).layers.at(-1);
    if (!top) return null;
    const s = await this.slot(top.sceneId);
    return sanitizePick3d(top.sceneId, await s.call("pick3d", { x: num(x), y: num(y) }));
  }

  /** inspect3d-shaped stages of the top scene at the presented frame ([] without a 3D stage) */
  async inspect3d(frame: number): Promise<Record<string, unknown>[]> {
    if (!this.layout || !this.ctx) return [];
    const top = resolveFrame(this.layout, frame).layers.at(-1);
    if (!top) return [];
    const s = await this.slot(top.sceneId);
    const r = await s.call("inspect3d", {});
    const stages = sanitizeInspect3d(r);
    if (!stages.length && Array.isArray(r) && r.length) throw new MosioError("E_PREVIEW_LIMIT", "inspect3d reply is malformed or over budget");
    return stages;
  }

  private camOff = false;
  /** the camera rig of the top scene at `frame` (null without a camera); its times are scene seconds */
  async camera(frame: number): Promise<{ sceneId: string; plan: CameraPlan } | null> {
    if (!this.layout || !this.ctx) return null;
    const top = resolveFrame(this.layout, frame).layers.at(-1);
    if (!top) return null;
    const span = this.layout.scenes.find((x) => x.id === top.sceneId);
    const rate = this.ctx.snapshot.composition.rate;
    const fps = rate.num / rate.den;
    const s = await this.slot(top.sceneId);
    await s.ready;
    const plan = sanitizeCameraPlan(await s.call("camera", { until: span ? span.frames / fps : 0, step: 1 / fps }));
    return plan ? { sceneId: top.sceneId, plan } : null;
  }

  /** film the stage without the camera in every scene (the Studio's camera view), or with it again */
  async cameraBypass(on: boolean): Promise<void> {
    this.camOff = on;
    await Promise.all([...this.slots.values()].filter((s) => s.attached && !s.disposed && !s.dead).map((s) => s.call("cameraBypass", { on }).catch(() => {})));
  }

  async boxes(frame: number): Promise<ElementBoxData[]> {
    if (!this.layout) return [];
    const res = resolveFrame(this.layout, frame);
    const top = res.layers[res.layers.length - 1];
    if (!top) return [];
    const s = await this.slot(top.sceneId);
    const r = await s.call("boxes", {});
    if (!Array.isArray(r)) return [];
    return r.slice(0, 2000).filter((b) => isObj(b) && typeof b.id === "string" && b.id.startsWith(`${top.sceneId}/`) && isObj(b.rect)).map((b) => ({
      id: str(b.id, 256),
      rect: { x: num(b.rect.x), y: num(b.rect.y), width: num(b.rect.width), height: num(b.rect.height) },
      visible: b.visible === true,
      text: str(b.text, 120),
    }));
  }

  /**
   * Hot reload: build fresh documents in a new generation off-screen, seek them to the current frame, then swap.
   * If the new documents fail, the old ones stay visible (last good preview) and the error is reported.
   */
  private genCounter = 0;
  async reload(ctx: ProviderContext, requested?: number): Promise<{ ms: number }> {
    const t0 = performance.now();
    const oldGen = this.generation;
    const oldVisible = this.visible;
    this.genCounter = Math.max(this.genCounter, this.generation) + 1;
    const gen = this.genCounter; // monotonic: two overlapping reloads never share slot keys
    const layout = layoutTimeline(ctx.snapshot.scenes, ctx.snapshot.transitions, ctx.snapshot.composition.total_frames);
    const current = [...oldVisible][0];
    const frame = Math.min(requested ?? (current ? this.globalOf(current, layout) : 0), Math.max(0, layout.totalFrames - 1));
    const res = resolveFrame(layout, frame);
    const prevCtx = this.ctx;
    // the manifest may have changed (clip edits): a new footage stack, swapped in with the scene documents
    const media = await this.buildMedia(ctx);
    try {
      const slots = await Promise.all(res.layers.map((l) => this.slot(l.sceneId, gen, ctx)));
      const results = await Promise.all(slots.map((s, i) => s.seek(res.layers[i]!.localFrame)));
      const i = results.findIndex((r) => !r.ok);
      const bad = results[i];
      if (bad) throw new MosioError(bad.code ?? "E_SEEK", bad.message ?? "reload seek failed", { details: { sceneId: res.layers[i]!.sceneId } });
      if (gen !== this.genCounter) throw new MosioError("E_SUPERSEDED", "a newer reload started");
      await media?.present(frame, { playing: false }).catch(() => {});
      if (gen !== this.genCounter) throw new MosioError("E_SUPERSEDED", "a newer reload started");
      const oldMedia = this.media;
      this.media = media;
      this.applyMediaInfo(media);
      oldMedia?.dispose();
      this.ctx = ctx;
      this.layout = layout;
      this.generation = gen;
      this.compose(slots, res);
      for (const [k, s] of this.slots) if (!k.startsWith(`${gen}:`)) (s.dispose(), this.slots.delete(k));
      return { ms: performance.now() - t0 };
    } catch (e) {
      for (const [k, s] of this.slots) if (k.startsWith(`${gen}:`)) (s.dispose(), this.slots.delete(k));
      if (media !== this.media) media?.dispose();
      // `ctx` is only assigned on success, so there is normally nothing to put back. A `load()` that ran while this
      // reload was in flight (it clears the slots, which is why this one failed) has already installed its own context
      // together with its layout: restoring the older one would leave the two out of step (scenes the layout has but
      // the context lacks, so every frame in them failed with E_UNKNOWN_SCENE for good).
      if (this.ctx === ctx) this.ctx = prevCtx;
      throw MosioError.from(e);
    }
  }

  private globalOf(s: SceneSlot, layout: TimelineLayout) {
    const span = layout.scenes.find((x) => x.id === s.sceneId);
    return span ? span.range.start + Math.max(0, s.lastFrame) : 0;
  }

  dispose() {
    for (const s of this.slots.values()) s.dispose();
    this.slots.clear();
    this.media?.dispose();
    this.media = null;
  }
}
