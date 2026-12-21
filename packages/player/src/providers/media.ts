/**
 * Media provider (proxy playback or final exported media): one <video> element.
 * Playback is driven by the media clock: requestVideoFrameCallback reports the presented frame's mediaTime,
 * which is mapped to an integer frame with the rational rate. Paused seeks target the middle of the frame
 * interval (same rule as the Core runtime) and resolve on `seeked` + the next presented video frame.
 * Frame accuracy depends on the browser's decoder; it is measured (barcode fixture), not assumed.
 */
import { MosioError, mediaSeekSeconds, secondsToFrame, type FrameRate } from "@mosio/protocol";
import type { PresentResult, PreviewProvider, ProviderCapabilities, ProviderContext } from "./types.ts";

type RVFC = (cb: (now: number, meta: { mediaTime: number; presentedFrames: number }) => void) => number;

export class MediaProvider implements PreviewProvider {
  readonly kind: "media-proxy" | "final-export";
  readonly capabilities: ProviderCapabilities;
  readonly video: HTMLVideoElement;
  private rate: FrameRate = { num: 30, den: 1 };
  private frameListeners = new Set<(f: number) => void>();
  private rvfcId: number | null = null;
  private rafId: number | null = null;
  private presented = -1;
  private totalFrames = 0;
  /**
   * `opts.path`: for a proxy, the declared footage asset to play (a runtime may proxy per asset only; the local Core
   * runtime does). Without it the runtime picks the project proxy, when it has one.
   */
  constructor(
    readonly role: "proxy" | "export",
    readonly opts: { path?: string } = {},
  ) {
    this.kind = role === "proxy" ? "media-proxy" : "final-export";
    this.capabilities = {
      exact: role === "export",
      frameAccurateSeek: true,
      realtimePlayback: true,
      audio: true,
      elementPicking: false,
      elementBoxes: false,
      sourceMapping: "none",
      screenshot: true,
      transitions: role === "export" ? "exact" : "approximate",
      hotReload: false,
      clock: "media",
      limitations: [
        "no element mapping: selections fall back to coordinates",
        role === "export" ? "shows the last export for the revision; edits appear only after a new render" : "proxy quality; not the final pixels",
        "lossy codec: pixels differ from the Core's raw frames",
      ],
    };
    const v = document.createElement("video");
    v.playsInline = true;
    v.preload = "auto";
    v.crossOrigin = "anonymous";
    v.disableRemotePlayback = true;
    Object.assign(v.style, { position: "absolute", inset: "0", width: "100%", height: "100%", display: "block", background: "#000" });
    this.video = v;
  }

  attach(layer: HTMLElement) {
    layer.appendChild(this.video);
  }

  async load(ctx: ProviderContext) {
    const m = await ctx.runtime.call("preview.media", { project_id: ctx.projectId, role: this.role, revision_id: ctx.revisionId, ...(this.opts.path ? { path: this.opts.path } : {}) });
    this.rate = m.rate;
    this.totalFrames = m.total_frames;
    const v = this.video;
    await new Promise<void>((resolve, reject) => {
      const ok = () => (cleanup(), resolve());
      const bad = () => (cleanup(), reject(new MosioError("E_ASSET_DECODE", `cannot load ${this.role} media (${v.error?.message ?? v.error?.code ?? "unknown"})`)));
      const cleanup = () => (v.removeEventListener("loadeddata", ok), v.removeEventListener("error", bad));
      v.addEventListener("loadeddata", ok, { once: true });
      v.addEventListener("error", bad, { once: true });
      v.src = m.url;
      v.load();
    });
  }

  /** how paused seeks were confirmed (for benchmarks): presented-frame callback vs rAF fallback */
  readonly seekStats = { rvfc: 0, fallback: 0 };

  private seekTo(frame: number): Promise<void> {
    const v = this.video;
    const t = Math.min(mediaSeekSeconds(frame, this.rate), Math.max(0, v.duration - 1e-3));
    if (Math.abs(v.currentTime - t) < 1e-6 && this.presented === frame) return Promise.resolve();
    return new Promise((resolve, reject) => {
      // bounded: a seek that never completes (decode error, src swap) must not wedge the Player
      const timer = setTimeout(() => (cleanup(), reject(new MosioError("E_MEDIA_SEEK_TIMEOUT", `seek to frame ${frame} did not complete`))), 5000);
      const onErr = () => (cleanup(), reject(new MosioError("E_ASSET_DECODE", `media error during seek (${v.error?.code ?? "?"})`)));
      const cleanup = () => {
        clearTimeout(timer);
        v.removeEventListener("seeked", done);
        v.removeEventListener("error", onErr);
      };
      v.addEventListener("error", onErr, { once: true });
      const done = () => {
        cleanup();
        // confirm the new frame reached the compositor: rVFC when the engine delivers it for paused media,
        // otherwise (observed in headless shells) fall back after two animation frames
        const rvfc = (v as unknown as { requestVideoFrameCallback?: RVFC }).requestVideoFrameCallback;
        let settled = false;
        const finish = (via: "rvfc" | "fallback") => {
          if (settled) return;
          settled = true;
          this.seekStats[via]++;
          resolve();
          void reject;
        };
        if (rvfc) rvfc.call(v, () => finish("rvfc"));
        requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => finish("fallback"), 50)));
      };
      v.addEventListener("seeked", done, { once: true });
      v.currentTime = t;
    });
  }

  async present(frame: number, opts: { playing: boolean }): Promise<PresentResult> {
    if (opts.playing && !this.video.paused) return { ok: true, frame }; // media clock is presenting
    try {
      if (frame >= this.totalFrames) return { ok: false, frame, stale: true, error: { code: "E_FRAME_RANGE", message: `media has ${this.totalFrames} frames` } };
      await this.seekTo(frame);
      this.presented = frame;
      return { ok: true, frame };
    } catch (e) {
      const err = MosioError.from(e);
      return { ok: false, frame, stale: true, error: { code: err.code, message: err.message } };
    }
  }

  onMediaFrame(fn: (f: number) => void) {
    this.frameListeners.add(fn);
    return () => void this.frameListeners.delete(fn);
  }

  private loop = () => {
    const v = this.video as HTMLVideoElement & { requestVideoFrameCallback?: RVFC; cancelVideoFrameCallback?: (id: number) => void };
    if (v.paused) return;
    if (v.requestVideoFrameCallback) {
      this.rvfcId = v.requestVideoFrameCallback((_now, meta) => {
        // mediaTime is the presented frame's START time, quantised by the container (WebM: 1 ms) → nearest frame
        // (floor would report k-1 for ~1/3 of frames at 30 fps)
        this.report(Math.round((meta.mediaTime * this.rate.num) / this.rate.den));
        this.loop();
      });
    } else {
      this.rafId = requestAnimationFrame(() => {
        this.report(secondsToFrame(v.currentTime, this.rate));
        this.loop();
      });
    }
  };

  private report(f: number) {
    if (f === this.presented) return;
    this.presented = f;
    this.frameListeners.forEach((l) => l(f));
  }

  async play(frame: number, speed: number) {
    await this.seekTo(frame);
    this.video.playbackRate = speed;
    try {
      await this.video.play();
    } catch (e) {
      // autoplay with sound can be blocked; retry muted rather than failing silently
      if ((e as DOMException)?.name === "NotAllowedError") {
        this.video.muted = true;
        await this.video.play();
      } else throw e;
    }
    this.loop();
  }

  pause() {
    this.video.pause();
    const v = this.video as HTMLVideoElement & { cancelVideoFrameCallback?: (id: number) => void };
    if (this.rvfcId !== null) v.cancelVideoFrameCallback?.(this.rvfcId);
    if (this.rafId !== null) cancelAnimationFrame(this.rafId);
    this.rvfcId = this.rafId = null;
  }

  setSpeed(s: number) {
    this.video.playbackRate = s;
  }
  setMuted(m: boolean) {
    this.video.muted = m;
  }
  setVolume(x: number) {
    this.video.volume = Math.max(0, Math.min(1, x));
  }

  async capture(frame: number): Promise<Blob | null> {
    await this.present(frame, { playing: false });
    const c = document.createElement("canvas");
    c.width = this.video.videoWidth;
    c.height = this.video.videoHeight;
    c.getContext("2d")!.drawImage(this.video, 0, 0);
    return new Promise((res) => c.toBlob((b) => res(b), "image/png"));
  }

  availableRange() {
    return { start: 0, end: this.totalFrames };
  }

  dispose() {
    this.pause();
    this.video.removeAttribute("src");
    this.video.load();
    this.video.remove();
    this.frameListeners.clear();
  }
}
