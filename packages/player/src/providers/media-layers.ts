/**
 * Live preview of native media (footage clips of a hybrid project) under and over the HTML scene layers.
 *
 * The Core composites hybrid projects from decoded frames (docs/media/NATIVE-MEDIA-ARCHITECTURE.md). The live preview
 * cannot run the Core, so every video clip of the manifest's video tracks gets one muted <video> element in the
 * composition layer, ordered with the HTML scene iframes by track `z` (ascending; at equal z media tracks come before
 * the HTML program, like the Core). The Player's frame is the master: paused, each clip seeks to the middle of the
 * frame interval (the Core's sampling rule: `source_in + (k + 1/2) * speed / fps`); playing, each clip runs at
 * `speed * playerSpeed` and is re-seeked only when it drifts past a threshold.
 *
 * Everything here is an approximation and is labelled as such through `LiveMediaInfo` (capabilities.liveMedia): the
 * browser decodes a 540p proxy (or the original for formats a proxy would damage), fades and transitions use CSS
 * blends, and some features are not drawn at all. Exact pixels still come from the Core (Exact provider, renders).
 */
import type { MediaAudioClip } from "../audio.ts";
import { MosioError } from "@mosio/protocol";
import type { LiveMediaInfo, MediaLayerStatus, PlayerRuntime, ProviderContext } from "./types.ts";

// ---------------------------------------------------------------- manifest → clips (pure)

export interface LiveClip {
  id: string;
  trackId: string;
  /** declared asset path */
  path: string;
  start: number;
  frames: number;
  /** seconds from media time zero */
  sourceIn: number;
  /** 0 = freeze on sourceIn */
  speed: number;
  fit: "contain" | "cover" | "fill" | "none";
  transform: { x: number; y: number; scale: number; rotation: number };
  opacity: number;
  fadeIn: number;
  fadeOut: number;
  transition: { kind: "crossfade" | "wipe-left"; frames: number } | null;
  /** zIndex inside the composition layer */
  zIndex: number;
}

export interface LiveMediaPlan {
  clips: LiveClip[];
  /** zIndex of the first HTML scene iframe is `htmlZ + 1` (a transition uses two) */
  htmlZ: number;
  info: LiveMediaInfo | null;
}

const isObj = (x: unknown): x is Record<string, unknown> => !!x && typeof x === "object" && !Array.isArray(x);
const finite = (x: unknown, d: number) => (typeof x === "number" && Number.isFinite(x) ? x : d);
const VIDEO_EXT = /\.(mp4|m4v|mov|webm|mkv)$/i;

/** exact rational as written in mosio.json: a number, "a/b" or a decimal string */
export function parseRational(x: unknown, d: number): number {
  if (typeof x === "number") return Number.isFinite(x) ? x : d;
  if (typeof x !== "string") return d;
  const m = /^\s*(-?\d+(?:\.\d+)?)\s*(?:\/\s*(\d+))?\s*$/.exec(x);
  if (!m) return d;
  const den = m[2] === undefined ? 1 : Number(m[2]);
  const v = Number(m[1]) / (den || 1);
  return den === 0 || !Number.isFinite(v) ? d : v;
}

const ZSTEP = 1000;

/**
 * Clips and stacking of a raw manifest (`media.manifest`). Tolerant: anything it does not understand is skipped and
 * reported in `notShown`, never thrown.
 */
export function planLiveMedia(manifest: unknown): LiveMediaPlan {
  const m = isObj(manifest) ? manifest : {};
  const tracks = Array.isArray(m.tracks) ? m.tracks.filter(isObj) : [];
  const notShown = new Set<string>();
  const approx = new Set<string>();
  // stacking: ascending z; equal z → media tracks in declaration order, then the HTML program
  type Entry = { z: number; order: number; track: Record<string, unknown> | null };
  const entries: Entry[] = tracks.flatMap((t, i) => (t.kind === "video" ? [{ z: finite(t.z, 0), order: i, track: t }] : []));
  entries.push({ z: finite(isObj(m.html_layer) ? m.html_layer.z : 0, 0), order: Number.MAX_SAFE_INTEGER, track: null });
  entries.sort((a, b) => a.z - b.z || a.order - b.order);
  const base = new Map(entries.map((e, i) => [e, (i + 1) * ZSTEP]));
  const clips: LiveClip[] = [];
  let htmlZ = ZSTEP;
  for (const e of entries) {
    const z = base.get(e)!;
    if (!e.track) {
      htmlZ = z;
      continue;
    }
    const t = e.track;
    (Array.isArray(t.clips) ? t.clips : []).filter(isObj).forEach((c, i) => {
      const src = typeof c.src === "string" ? c.src : "";
      const id = typeof c.id === "string" ? c.id : `${String(t.id)}#${i}`;
      if (!VIDEO_EXT.test(src)) {
        notShown.add(/artifact\.json$/i.test(src) ? "external-renderer (3D) clips" : "image and non-video clips");
        return;
      }
      const tr = isObj(c.transform) ? c.transform : {};
      const trn: LiveClip["transition"] = isObj(c.transition) && (c.transition.kind === "crossfade" || c.transition.kind === "wipe-left") ? { kind: c.transition.kind, frames: Math.max(0, Math.floor(finite(c.transition.frames, 0))) } : null;
      if (isObj(c.crop) && Object.values(c.crop).some((v) => typeof v === "number" && v > 0)) approx.add("crop is not applied");
      if (c.alpha === "ignore" || c.alpha === "premultiplied") approx.add("alpha mode follows the browser, not the clip's alpha setting");
      const fit = c.fit === "cover" || c.fit === "fill" || c.fit === "none" ? c.fit : "contain";
      clips.push({
        id,
        trackId: String(t.id ?? ""),
        path: src,
        start: Math.floor(finite(c.start, 0)),
        frames: Math.max(0, Math.floor(finite(c.frames, 0))),
        sourceIn: Math.max(0, parseRational(c.source_in, 0)),
        speed: Math.max(0, parseRational(c.speed, 1)),
        fit,
        transform: { x: finite(tr.x, 0), y: finite(tr.y, 0), scale: finite(tr.scale, 1), rotation: finite(tr.rotation, 0) },
        opacity: Math.min(1, Math.max(0, finite(c.opacity, 1))),
        fadeIn: Math.max(0, Math.floor(finite(c.fade_in, 0))),
        fadeOut: Math.max(0, Math.floor(finite(c.fade_out, 0))),
        transition: trn && trn.frames > 0 ? trn : null,
        zIndex: z + i + 1,
      });
    });
  }
  if (!clips.length) return { clips, htmlZ, info: null };
  if (Array.isArray(m.captions) && m.captions.length) notShown.add("captions");
  approx.add("browser-decoded 540p proxy (or the original for alpha WebM), not the Core's decoder");
  approx.add("fades, opacity and clip transitions are CSS blends, not the Core's integer blend");
  approx.add("frame accuracy depends on the browser decoder; running playback re-syncs when it drifts");
  return { clips, htmlZ, info: { fidelity: "approximate", layers: clips.length, approximations: [...approx], notShown: [...notShown] } };
}

/** what one clip looks like at global `frame`; null when it is not on screen */
export interface ClipFrame {
  k: number;
  /** media time (s) the Core would sample for this frame */
  time: number;
  opacity: number;
  /** CSS clip-path, "" for none */
  clipPath: string;
}

export function clipAt(c: LiveClip, frame: number, fps: number, width: number): ClipFrame | null {
  const k = frame - c.start;
  if (k < 0 || k >= c.frames) return null;
  let op = c.opacity;
  if (c.fadeIn > 0 && k < c.fadeIn) op *= (k + 1) / (c.fadeIn + 1);
  const left = c.frames - 1 - k;
  if (c.fadeOut > 0 && left < c.fadeOut) op *= (left + 1) / (c.fadeOut + 1);
  let clipPath = "";
  if (c.transition && k < c.transition.frames) {
    const p = (k + 1) / (c.transition.frames + 1);
    if (c.transition.kind === "crossfade") op *= p;
    else clipPath = `inset(0 0 0 ${Math.floor(width * (1 - p))}px)`;
  }
  return { k, time: c.sourceIn + ((k + 0.5) * c.speed) / fps, opacity: op, clipPath };
}

// ---------------------------------------------------------------- DOM stack

/** playing clips are re-seeked only past this much drift (s); below it a seek costs more than the error */
export const RESYNC_SECONDS = 0.15;
const SEEK_TIMEOUT_MS = 6000;
const PREROLL_FRAMES = 45;

type Source = { url: string; kind: "proxy" | "original" };

class ClipLayer {
  readonly video: HTMLVideoElement;
  src: Source | null = null;
  state: MediaLayerStatus["state"] = "idle";
  error: string | null = null;
  private loading: Promise<boolean> | null = null;
  private want = 0;
  private seeking: Promise<void> | null = null;
  private retried = false;
  wanted = 0;
  constructor(readonly clip: LiveClip, private resolve: (path: string, fresh: boolean) => Promise<Source | null>) {
    const v = document.createElement("video");
    v.muted = true;
    v.playsInline = true;
    v.preload = "auto";
    v.crossOrigin = "anonymous";
    v.disableRemotePlayback = true;
    v.tabIndex = -1;
    v.setAttribute("aria-hidden", "true");
    v.dataset.mosioClip = clip.id;
    Object.assign(v.style, {
      position: "absolute",
      left: "0",
      top: "0",
      width: "100%",
      height: "100%",
      objectFit: clip.fit,
      pointerEvents: "none",
      visibility: "hidden",
      background: "transparent",
      zIndex: String(clip.zIndex),
    });
    this.video = v;
  }

  /** resolve the source and wait for the first decoded frame (bounded); false = unavailable */
  load(): Promise<boolean> {
    if (this.state === "ready") return Promise.resolve(true);
    if (this.loading) return this.loading;
    this.state = "loading";
    const attempt = async (fresh: boolean): Promise<boolean> => {
      const src = await this.resolve(this.clip.path, fresh);
      if (!src) return this.fail("no playable source for this asset");
      const v = this.video;
      this.src = src;
      const ok = await new Promise<boolean>((res) => {
        const timer = setTimeout(() => done(false), SEEK_TIMEOUT_MS * 2);
        const done = (b: boolean) => (clearTimeout(timer), v.removeEventListener("loadeddata", onOk), v.removeEventListener("error", onBad), res(b));
        const onOk = () => done(true);
        const onBad = () => done(false);
        v.addEventListener("loadeddata", onOk, { once: true });
        v.addEventListener("error", onBad, { once: true });
        v.src = src.url;
        v.load();
      });
      if (ok) {
        this.state = "ready";
        return true;
      }
      // a proxy that expired or cannot be decoded: retry once with the declared original
      if (!this.retried) {
        this.retried = true;
        return attempt(true);
      }
      return this.fail(`cannot load ${this.clip.path} (${this.video.error?.message || this.video.error?.code || "timeout"})`);
    };
    this.loading = attempt(false).finally(() => (this.loading = null));
    return this.loading;
  }

  private fail(msg: string) {
    this.state = "failed";
    this.error = msg;
    return false;
  }

  /** put the paused element on `t`; resolves once the frame is decodable (latest request wins) */
  async settle(t: number): Promise<void> {
    if (!(await this.load())) return;
    const v = this.video;
    this.want = t;
    while (this.seeking) await this.seeking;
    if (this.want !== t) return; // superseded
    const target = v.duration && Number.isFinite(v.duration) ? Math.min(t, Math.max(0, v.duration - 1e-3)) : t;
    if (!v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - target) < 1e-3) return;
    this.seeking = new Promise<void>((resolve) => {
      const timer = setTimeout(() => (cleanup(), resolve()), SEEK_TIMEOUT_MS);
      const cleanup = () => (clearTimeout(timer), v.removeEventListener("seeked", onSeeked));
      const onSeeked = () => (cleanup(), requestAnimationFrame(() => resolve()));
      v.addEventListener("seeked", onSeeked, { once: true });
      v.currentTime = target;
    }).finally(() => (this.seeking = null));
    await this.seeking;
  }

  show(f: ClipFrame | null) {
    const st = this.video.style;
    if (!f) {
      st.visibility = "hidden";
      return;
    }
    st.visibility = "visible";
    st.opacity = String(f.opacity);
    st.clipPath = f.clipPath;
    const t = this.clip.transform;
    st.transform = t.x || t.y || t.rotation || t.scale !== 1 ? `translate(${t.x}px, ${t.y}px) rotate(${t.rotation}deg) scale(${t.scale})` : "";
  }

  dispose() {
    this.video.pause();
    this.video.removeAttribute("src");
    this.video.load();
    this.video.remove();
  }
}

export interface MediaStackOptions {
  /** prefer the original asset over a runtime proxy */
  preferOriginal?: boolean;
}

/** proxies by asset, shared by successive stacks of one provider (a reload must not transcode again) */
export type SourceCache = Map<string, Promise<Source | null>>;

export class MediaLayerStack {
  private layers: ClipLayer[];
  private playing = false;
  private speed = 1;
  private lastFrame = -1;
  private disposed = false;
  private fps: number;
  private width: number;
  private warned = new Set<string>();

  constructor(
    readonly plan: LiveMediaPlan,
    private ctx: ProviderContext,
    private cache: SourceCache,
    private o: MediaStackOptions = {},
  ) {
    this.fps = ctx.snapshot.composition.rate.num / ctx.snapshot.composition.rate.den;
    this.width = ctx.snapshot.composition.width;
    this.layers = plan.clips.map((c) => new ClipLayer(c, (p, fresh) => this.source(p, fresh)));
  }

  get info() {
    return this.plan.info;
  }

  attach(layer: HTMLElement) {
    for (const l of this.layers) layer.appendChild(l.video);
  }

  private warn(code: string, message: string) {
    if (this.warned.has(message)) return;
    this.warned.add(message);
    this.ctx.diagnostic({ code, message });
  }

  private source(path: string, fresh: boolean): Promise<Source | null> {
    const key = `${this.ctx.projectId}\0${path}`;
    if (!fresh) {
      const hit = this.cache.get(key);
      if (hit) return hit;
    }
    const p = this.resolveSource(path, fresh);
    this.cache.set(key, p);
    void p.then((s) => !s && this.cache.get(key) === p && this.cache.delete(key));
    return p;
  }

  /** `fallback`: the proxy failed to load (expired, undecodable): use the declared original */
  private async resolveSource(path: string, fallback: boolean): Promise<Source | null> {
    const asset = this.ctx.snapshot.assets.find((a) => a.path === path);
    const original: Source | null = asset?.url ? { url: asset.url, kind: "original" } : null;
    // an alpha WebM would lose its alpha in an H.264 proxy: play the declared original
    if (/\.webm$/i.test(path) || this.o.preferOriginal || fallback) return original;
    const rt: PlayerRuntime = this.ctx.runtime;
    if (!rt.supports("preview.media_proxy")) return original;
    try {
      const m = await rt.call("preview.media", { project_id: this.ctx.projectId, role: "proxy", revision_id: null, path }, { timeoutMs: 180_000 });
      return { url: m.url, kind: "proxy" };
    } catch (e) {
      this.warn("W_MEDIA_PROXY", `no proxy for ${path} (${MosioError.from(e).message}); playing the original`);
      return original;
    }
  }

  /** start fetching sources of every clip (frame 0 waits only for what it shows) */
  warm() {
    for (const l of this.layers) void l.load();
  }

  private active(frame: number) {
    return this.layers.map((l) => ({ l, f: clipAt(l.clip, frame, this.fps, this.width) }));
  }

  /**
   * Show `frame`. Paused: resolves once every visible clip has decoded its frame (bounded). Playing: starts or
   * re-syncs the visible clips and returns without waiting; clips about to enter are pre-rolled.
   */
  async present(frame: number, opts: { playing: boolean }): Promise<void> {
    if (this.disposed) return;
    this.lastFrame = frame;
    this.playing = opts.playing;
    const now = this.active(frame);
    const waits: Promise<void>[] = [];
    for (const { l, f } of now) {
      l.wanted = f ? f.time : 0;
      if (!f) {
        l.video.pause();
        l.show(null);
        // about to enter: have its first frame decoded
        const ahead = l.clip.start - frame;
        if (ahead > 0 && ahead <= PREROLL_FRAMES) void l.settle(clipAt(l.clip, l.clip.start, this.fps, this.width)!.time);
        continue;
      }
      l.show(f);
      if (!opts.playing || l.clip.speed === 0) {
        l.video.pause();
        waits.push(l.settle(f.time));
      } else {
        void this.follow(l, f.time);
      }
    }
    await Promise.all(waits);
    for (const l of this.layers) if (l.state === "failed" && l.error) this.warn("W_MEDIA_LAYER", l.error);
  }

  /** playing: keep the element running at the clip's rate; hard-seek only when it left the tolerance */
  private async follow(l: ClipLayer, want: number) {
    const v = l.video;
    const rate = Math.min(16, Math.max(0.0625, l.clip.speed * this.speed));
    if (!(await l.load())) return;
    if (!this.playing || this.disposed) return;
    if (v.playbackRate !== rate) v.playbackRate = rate;
    if (v.paused || Math.abs(v.currentTime - want) > RESYNC_SECONDS) {
      if (Math.abs(v.currentTime - want) > RESYNC_SECONDS) v.currentTime = want;
      void v.play().catch(() => {});
    }
  }

  pause() {
    this.playing = false;
    for (const l of this.layers) l.video.pause();
    // land exactly on the shown frame (playing elements stop within a few frames of it)
    if (this.lastFrame >= 0) void this.present(this.lastFrame, { playing: false });
  }

  setSpeed(s: number) {
    this.speed = s;
    if (!this.playing) return;
    for (const l of this.layers) if (l.clip.speed > 0) l.video.playbackRate = Math.min(16, Math.max(0.0625, l.clip.speed * s));
  }

  status(): MediaLayerStatus[] {
    const fr = this.lastFrame;
    return this.layers.map((l) => {
      const f = fr >= 0 ? clipAt(l.clip, fr, this.fps, this.width) : null;
      const v = l.video;
      return {
        clip_id: l.clip.id,
        track_id: l.clip.trackId,
        path: l.clip.path,
        source: l.src?.kind ?? null,
        state: l.state,
        error: l.error,
        z_index: l.clip.zIndex,
        visible: !!f,
        opacity: f ? f.opacity : 0,
        wanted_s: f ? f.time : null,
        current_s: v.currentTime,
        drift_ms: f ? (v.currentTime - f.time) * 1000 : null,
        playing: !v.paused,
      };
    });
  }

  /** zIndex below the first HTML scene iframe */
  get htmlZ() {
    return this.plan.htmlZ;
  }

  dispose() {
    this.disposed = true;
    for (const l of this.layers) l.dispose();
  }
}

/**
 * The audible clips of a media timeline, mixed the way the Core mixes them on export: audio-track clips, and video
 * clips' own sound unless `audio: false`; muted clips and tracks are silent, a soloed track silences the others; gain
 * is track gain + clip gain (dB); fades are linear, in frames. `urlOf` resolves a project path to a fetchable URL.
 */
export function planLiveAudio(manifest: unknown, fps: number, urlOf: (path: string) => string | null): MediaAudioClip[] {
  const m = isObj(manifest) ? manifest : {};
  const tracks = Array.isArray(m.tracks) ? m.tracks.filter(isObj) : [];
  const anySolo = tracks.some((t) => t.solo === true);
  const out: MediaAudioClip[] = [];
  for (const t of tracks) {
    if ((t.kind !== "audio" && t.kind !== "video") || t.mute === true || (anySolo && t.solo !== true)) continue;
    (Array.isArray(t.clips) ? t.clips : []).filter(isObj).forEach((c, i) => {
      if (c.mute === true || (t.kind === "video" && c.audio === false)) return;
      const src = typeof c.src === "string" ? c.src : "";
      if (t.kind === "video" && !VIDEO_EXT.test(src)) return;
      const url = src ? urlOf(src) : null;
      const frames = Math.max(0, Math.floor(finite(c.frames, 0)));
      const speed = parseRational(c.speed, 1);
      if (!url || !frames || !(speed > 0)) return;
      out.push({
        id: typeof c.id === "string" ? c.id : `${String(t.id)}#${i}`,
        url,
        startSec: Math.max(0, Math.floor(finite(c.start, 0))) / fps,
        durSec: frames / fps,
        offsetSec: Math.max(0, parseRational(c.source_in, 0)),
        gain: 10 ** ((finite(t.gain_db, 0) + finite(c.gain_db, 0)) / 20),
        fadeInSec: Math.max(0, Math.floor(finite(c.fade_in, 0))) / fps,
        fadeOutSec: Math.max(0, Math.floor(finite(c.fade_out, 0))) / fps,
        speed,
      });
    });
  }
  return out;
}
