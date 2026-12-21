/**
 * Exact-frame provider: shows stills produced by the runtime's frame pipeline (`preview.frame`). With the local
 * runtime these are real Core renders (pinned headless Chromium, canonical history; PreviewFrame.exact = true).
 * The mock runtime returns deterministic SVG frames labelled exact = false; the provider reports the label it got.
 *
 * Transitions: both edge frames are fetched and blended on a canvas with the Core's integer formula
 * (export.rs `blend`). Parity with Core-encoded output is NOT verified (encoding to yuv420p changes pixels anyway).
 */
import { MosioError, layoutTimeline, resolveFrame, type TimelineLayout, type MethodResult } from "@mosio/protocol";
import type { ElementBoxData, PickResult, PresentResult, PreviewProvider, ProviderCapabilities, ProviderContext } from "./types.ts";

type Frame = MethodResult<"preview.frame">;

interface Entry {
  promise: Promise<{ meta: Frame; img: HTMLImageElement }>;
  ac: AbortController;
  done: boolean;
}

export interface ExactFrameOptions {
  cacheSize?: number;
  /** frames prefetched on each side when paused */
  prefetch?: number;
}

export class ExactFrameProvider implements PreviewProvider {
  readonly kind = "exact-frame" as const;
  capabilities: ProviderCapabilities = {
    exact: true,
    frameAccurateSeek: true,
    realtimePlayback: false,
    audio: false,
    elementPicking: true,
    elementBoxes: true,
    sourceMapping: "attribute",
    screenshot: true,
    transitions: "exact",
    hotReload: true,
    clock: "player",
    limitations: [
      "latency is the renderer's (local Core: one Chromium launch per uncached request)",
      "playback drops every frame that is not cached in time",
      "transition frames are blended client-side with the Core formula; byte parity with the encoded export is not verified",
    ],
  };
  private ctx: ProviderContext | null = null;
  private layout: TimelineLayout | null = null;
  private cache = new Map<string, Entry>();
  private canvas: HTMLCanvasElement;
  private img: [HTMLImageElement, HTMLImageElement];
  private front = 0;
  private shownKey = "";
  private current: { frame: number; boxes: ElementBoxData[]; sceneId: string } | null = null;
  private target = -1;
  /** bumped by load(): cache keys and in-flight results of older generations are never used */
  private gen = 0;
  private prefetchAc: AbortController | null = null;
  /** in-flight neighbour batch: kept alive when the next target is one of its frames */
  private prefetchJob: { keys: Set<string>; done: Promise<unknown> } | null = null;
  constructor(private o: ExactFrameOptions = {}) {
    const mk = () => {
      const i = new Image();
      i.decoding = "async";
      i.crossOrigin = "anonymous";
      Object.assign(i.style, { position: "absolute", inset: "0", width: "100%", height: "100%", display: "block" });
      return i;
    };
    this.img = [mk(), mk()];
    this.img[1].style.visibility = "hidden";
    this.canvas = document.createElement("canvas");
    Object.assign(this.canvas.style, { position: "absolute", inset: "0", width: "100%", height: "100%", display: "none" });
  }

  attach(layer: HTMLElement) {
    layer.append(this.img[0], this.img[1], this.canvas);
  }

  async load(ctx: ProviderContext) {
    this.gen++;
    this.prefetchAc?.abort();
    this.prefetchAc = null;
    this.prefetchJob = null;
    this.ctx = ctx;
    this.layout = layoutTimeline(ctx.snapshot.scenes, ctx.snapshot.transitions, ctx.snapshot.composition.total_frames);
    this.canvas.width = ctx.snapshot.composition.width;
    this.canvas.height = ctx.snapshot.composition.height;
    for (const e of this.cache.values()) if (!e.done) e.ac.abort();
    this.cache.clear();
  }

  private key(scene: string, local: number) {
    return `${this.gen}|${this.ctx!.projectId}|${this.ctx!.revisionId ?? "work"}|${scene}|${local}`;
  }

  private fetch(scene: string, local: number): Entry {
    const k = this.key(scene, local);
    const hit = this.cache.get(k);
    if (hit) {
      this.cache.delete(k);
      this.cache.set(k, hit); // LRU touch
      return hit;
    }
    const ac = new AbortController();
    const ctx = this.ctx!;
    const reqGen = this.gen;
    const e: Entry = {
      ac,
      done: false,
      promise: ctx.runtime.call("preview.frame", { project_id: ctx.projectId, scene_id: scene, frame: local, revision_id: ctx.revisionId }, { signal: ac.signal }).then(async (meta) => {
        const img = new Image();
        img.crossOrigin = "anonymous";
        img.src = meta.image_url;
        await img.decode();
        if (reqGen !== this.gen) throw new MosioError("E_CANCELLED", "superseded by a reload");
        e.done = true;
        if (!meta.exact) this.capabilities = { ...this.capabilities, exact: false };
        return { meta, img };
      }),
    };
    e.promise.catch(() => this.cache.delete(k));
    this.cache.set(k, e);
    const max = this.o.cacheSize ?? 240;
    while (this.cache.size > max) {
      const [oldK, old] = this.cache.entries().next().value!;
      if (!old.done) old.ac.abort();
      this.cache.delete(oldK);
    }
    return e;
  }

  async present(frame: number, opts: { playing: boolean }): Promise<PresentResult> {
    if (!this.ctx || !this.layout) return { ok: false, frame, error: { code: "E_NOT_LOADED", message: "provider not loaded" } };
    this.target = frame;
    const res = resolveFrame(this.layout, frame);
    const wanted = res.layers.map((l) => this.key(l.sceneId, l.localFrame));
    const job = this.prefetchJob;
    if (job && wanted.every((k) => job.keys.has(k) || this.cache.get(k)?.done)) {
      // the batch already rendering contains this frame: wait for it instead of starting a new render
      await job.done.catch(() => {});
    } else {
      // otherwise a new target wins over speculative work (with the local Core this kills the prefetch render)
      this.prefetchAc?.abort();
      this.prefetchAc = null;
      this.prefetchJob = null;
    }
    // abort superseded, unfinished requests that are not near the new target
    for (const [k, e] of this.cache) {
      if (e.done) continue;
      const [, sc, lf] = k.split("|");
      const near = res.layers.some((l) => l.sceneId === sc && Math.abs(Number(lf) - l.localFrame) <= (this.o.prefetch ?? 3));
      if (!near) (e.ac.abort(), this.cache.delete(k));
    }
    if (opts.playing) {
      // never wait during playback: show it only if already decoded
      const ready = res.layers.every((l) => this.cache.get(this.key(l.sceneId, l.localFrame))?.done);
      if (!ready) {
        res.layers.forEach((l) => this.fetch(l.sceneId, l.localFrame));
        return { ok: true, frame, stale: true };
      }
    }
    const myGen = this.gen;
    try {
      const got = await Promise.all(res.layers.map((l) => this.fetch(l.sceneId, l.localFrame).promise));
      if (this.target !== frame || myGen !== this.gen) return { ok: true, frame, stale: true };
      const top = got[got.length - 1]!;
      if (res.transition && got.length === 2) this.blend(got[0]!.img, got[1]!.img, res.transition.kind, res.transition.progress);
      else this.show(top.img, top.meta.image_url);
      this.current = { frame, boxes: top.meta.boxes, sceneId: top.meta.scene_id };
      if (!opts.playing) this.prefetch(frame);
      return { ok: true, frame };
    } catch (e) {
      const err = MosioError.from(e);
      if (err.code === "E_CANCELLED") return { ok: true, frame, stale: true };
      return { ok: false, frame, stale: true, error: { code: err.code, message: err.message, sceneId: res.layers[0]?.sceneId } };
    }
  }

  /**
   * Neighbour prefetch as ONE batched `preview.stills` request per scene (a single renderer launch), cancelled as
   * soon as a new target arrives. Per-frame prefetch requests would queue ahead of the next target on runtimes that
   * serialise renders (the local bridge does, per project).
   */
  private prefetch(frame: number) {
    const n = this.o.prefetch ?? 3;
    if (n <= 0 || !this.ctx) return;
    const byScene = new Map<string, number[]>();
    for (let d = 1; d <= n; d++)
      for (const f of [frame + d, frame - d]) {
        if (f < 0 || f >= this.layout!.totalFrames) continue;
        for (const l of resolveFrame(this.layout!, f).layers) {
          if (this.cache.has(this.key(l.sceneId, l.localFrame))) continue;
          byScene.set(l.sceneId, [...(byScene.get(l.sceneId) ?? []), l.localFrame]);
        }
      }
    if (!byScene.size) return;
    const ctx = this.ctx;
    if (!ctx.runtime.supports("preview.stills")) return;
    const ac = new AbortController();
    this.prefetchAc = ac;
    const keys = new Set<string>();
    const jobs: Promise<unknown>[] = [];
    for (const [scene, frames] of byScene) {
      const uniq = [...new Set(frames)].sort((a, b) => a - b);
      uniq.forEach((f) => keys.add(this.key(scene, f)));
      const reqGen = this.gen;
      jobs.push(ctx.runtime.call("preview.stills", { project_id: ctx.projectId, scene_id: scene, frames: uniq, revision_id: ctx.revisionId }, { signal: ac.signal }).then(
        (r) => {
          if (reqGen !== this.gen) return; // a reload/revision switch happened meanwhile
          for (const meta of r.stills) {
            const k = this.key(meta.scene_id, meta.frame);
            if (this.cache.has(k)) continue;
            const e: Entry = { ac: new AbortController(), done: false, promise: null as never };
            e.promise = (async () => {
              const img = new Image();
              img.crossOrigin = "anonymous";
              img.src = meta.image_url;
              await img.decode();
              e.done = true;
              return { meta, img };
            })();
            e.promise.catch(() => this.cache.delete(k));
            this.cache.set(k, e);
          }
        },
        () => {},
      ));
    }
    const job = { keys, done: Promise.all(jobs) };
    this.prefetchJob = job;
    void job.done.finally(() => {
      if (this.prefetchJob === job) this.prefetchJob = null;
    });
  }

  private show(img: HTMLImageElement, url: string) {
    this.canvas.style.display = "none";
    if (this.shownKey === url) return;
    const back = this.img[1 - this.front]!;
    back.src = img.src; // already decoded → swap without flicker
    back.style.visibility = "visible";
    this.img[this.front]!.style.visibility = "hidden";
    this.front = 1 - this.front;
    this.shownKey = url;
  }

  /** Core export.rs `blend` on RGBA, integer math (progress = (k+1)/(n+1)) */
  private blend(a: HTMLImageElement, b: HTMLImageElement, kind: string, p: { num: number; den: number }) {
    this.canvas.getContext("2d")!.putImageData(this.blendData(a, b, kind, p), 0, 0);
    this.canvas.style.display = "block";
    this.shownKey = "";
  }

  private blendData(a: HTMLImageElement, b: HTMLImageElement, kind: string, p: { num: number; den: number }): ImageData {
    const W = this.canvas.width;
    const H = this.canvas.height;
    const read = (img: HTMLImageElement) => {
      const c = document.createElement("canvas");
      c.width = W;
      c.height = H;
      const x = c.getContext("2d", { willReadFrequently: true })!;
      x.drawImage(img, 0, 0, W, H);
      return x.getImageData(0, 0, W, H).data;
    };
    const A = read(a);
    const B = read(b);
    const out = new ImageData(W, H);
    const o = out.data;
    const { num, den } = p;
    if (kind === "wipe-left") {
      const edge = Math.floor((W * (den - num)) / den);
      for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
        const i = (y * W + x) * 4;
        const src = x >= edge ? B : A;
        o[i] = src[i]!; o[i + 1] = src[i + 1]!; o[i + 2] = src[i + 2]!; o[i + 3] = src[i + 3]!;
      }
    } else if (kind === "push-left") {
      const shift = Math.floor((W * num) / den);
      for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
        const i = (y * W + x) * 4;
        const j = x < W - shift ? (y * W + x + shift) * 4 : (y * W + x - (W - shift)) * 4;
        const src = x < W - shift ? A : B;
        o[i] = src[j]!; o[i + 1] = src[j + 1]!; o[i + 2] = src[j + 2]!; o[i + 3] = src[j + 3]!;
      }
    } else {
      const wt = Math.floor((num * 256) / den);
      for (let i = 0; i < o.length; i++) o[i] = (A[i]! * (256 - wt) + B[i]! * wt + 128) >> 8;
    }
    return out;
  }

  /** element boxes of a frame WITHOUT changing what is displayed */
  async boxes(frame: number) {
    if (this.current?.frame === frame) return this.current.boxes;
    if (!this.layout) return [];
    const res = resolveFrame(this.layout, frame);
    const top = res.layers[res.layers.length - 1]!;
    return (await this.fetch(top.sceneId, top.localFrame).promise).meta.boxes;
  }

  async pick(frame: number, x: number, y: number): Promise<PickResult | null> {
    if (!this.layout) return null;
    const res = resolveFrame(this.layout, frame);
    const sceneId = res.layers[res.layers.length - 1]?.sceneId ?? null;
    const boxes = (await this.boxes(frame)).filter((b) => b.visible && x >= b.rect.x && y >= b.rect.y && x < b.rect.x + b.rect.width && y < b.rect.y + b.rect.height);
    if (!boxes.length) return { element_id: null, scene_id: sceneId, rect: null, source_reference: null, mapping: "coordinates" };
    boxes.sort((a, b) => a.rect.width * a.rect.height - b.rect.width * b.rect.height); // most specific element
    const b = boxes[0]!;
    const src = this.ctx!.snapshot.scenes.find((s) => s.id === sceneId)?.src;
    return { element_id: b.id, scene_id: sceneId, rect: b.rect, source_reference: src ? { file: src, element_id: b.id, confidence: "attribute" } : null, mapping: "element", text: b.text };
  }

  /** PNG of a frame, composed off-screen (does not touch the stage) */
  async capture(frame: number): Promise<Blob | null> {
    if (!this.layout) return null;
    const res = resolveFrame(this.layout, frame);
    const got = await Promise.all(res.layers.map((l) => this.fetch(l.sceneId, l.localFrame).promise));
    const c = document.createElement("canvas");
    c.width = this.canvas.width;
    c.height = this.canvas.height;
    const x = c.getContext("2d")!;
    if (res.transition && got.length === 2) x.putImageData(this.blendData(got[0]!.img, got[1]!.img, res.transition.kind, res.transition.progress), 0, 0);
    else x.drawImage(got[got.length - 1]!.img, 0, 0, c.width, c.height);
    return new Promise((r) => c.toBlob((b) => r(b), "image/png"));
  }

  async reload(ctx: ProviderContext, frame?: number) {
    const t0 = performance.now();
    const keep = frame ?? this.current?.frame ?? 0;
    await this.load(ctx);
    const r = await this.present(keep, { playing: false });
    if (!r.ok) throw new MosioError(r.error?.code ?? "E_PREVIEW", r.error?.message ?? "reload failed");
    return { ms: performance.now() - t0 };
  }

  dispose() {
    for (const e of this.cache.values()) if (!e.done) e.ac.abort();
    this.cache.clear();
    this.img.forEach((i) => i.remove());
    this.canvas.remove();
  }
}
