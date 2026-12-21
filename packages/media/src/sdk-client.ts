// MediaClient over the Mosio SDK (protocol v2 `media.*` methods). Structural types keep @mosio/media free of a dependency on @mosio/sdk: pass a
// MosioClient (or anything with the same shape).
//
// Read methods; edits (through the runtime's write lock, base revision/tree, idempotency key),
// per-asset proxies, exact composited frames, plans, and renders with progress events. `bench` stays a CLI dev tool.
import { MediaError, type AssetEntry, type CompositedFrame, type MediaClient, type RenderJob } from "./client.ts";
import type { Cue, EditResult, Filmstrip, HybridPlan, MediaCapabilities, MediaEdit, MediaInfo, Peaks, ProgressEvent, Project, RenderResult, Still } from "./types.ts";

type Opts = { signal?: AbortSignal; timeoutMs?: number };
/** an SDK render job (protocol RenderJob) */
interface SdkJob {
  job_id: string;
  state: string;
  progress: { frames_done: number; frames_total: number } | null;
  output: string | null;
  error: { code: string; message: string } | null;
  report: Record<string, unknown> | null;
}
/** the subset of `ProjectHandle.media` this client uses */
export interface SdkProjectMedia {
  manifest(o?: Opts): Promise<unknown>;
  assets(o?: Opts): Promise<unknown>;
  probe(path: string, o?: Opts): Promise<unknown>;
  filmstrip(path: string, p?: { count?: number; height?: number }, o?: Opts): Promise<unknown>;
  waveform(path: string, samplesPerPixel?: number, o?: Opts): Promise<unknown>;
  still(path: string, at: { frame: number } | { time: string }, width?: number, o?: Opts): Promise<unknown>;
  cues(path: string, o?: Opts): Promise<unknown>;
  edit(edit: never, o?: Opts): Promise<unknown>;
  frame(frame: number, o?: Opts): Promise<unknown>;
  plan(o?: Opts): Promise<unknown>;
  proxy(path: string, o?: Opts): Promise<unknown>;
}
/** the subset of `MosioClient` this client uses */
export interface SdkLike {
  listProjects(o?: Opts): Promise<{ project_id: string; name: string }[]>;
  mediaCapabilities(o?: Opts): Promise<unknown>;
  project(id: string): { media: SdkProjectMedia; render: { start(preset?: string, message?: string): Promise<unknown> } };
  render: { get(jobId: string): Promise<unknown>; cancel(jobId: string): Promise<unknown> };
  events: { subscribe(fn: (e: { type: string; job?: unknown }, seq: number) => void): () => void };
}

/** SDK errors (MosioError: `code`, `message`) surface as MediaError with the same code */
const wrap = async <T>(p: Promise<unknown>): Promise<T> => {
  try {
    return (await p) as T;
  } catch (e) {
    const err = e as { code?: string; message?: string };
    throw new MediaError(err.code ?? "E_TRANSPORT", err.message ?? String(e));
  }
};
const refused =
  (what: string) =>
  (..._args: unknown[]): Promise<never> =>
    Promise.reject(new MediaError("E_UNSUPPORTED", `${what} is not a protocol method`));

const STATE: Record<string, RenderJob["state"]> = { queued: "queued", running: "running", succeeded: "done", failed: "failed", cancelled: "cancelled" };

export function createSdkMediaClient(sdk: SdkLike): MediaClient {
  const m = (id: string) => sdk.project(id).media;
  /** jobs started through this client: project id + start time (the protocol job carries neither) */
  const started = new Map<string, { project: string; at: number }>();
  const toJob = (j: SdkJob): RenderJob => {
    const s = started.get(j.job_id) ?? { project: "", at: Date.now() };
    const progress: ProgressEvent | null = j.progress
      ? { event: "progress", stage: "composite", unit: "", frames_done: j.progress.frames_done, frames_total: j.progress.frames_total, elapsed_ms: Date.now() - s.at }
      : null;
    return {
      id: j.job_id,
      project: s.project,
      state: STATE[j.state] ?? "failed",
      started_ms: s.at,
      progress,
      result: (j.report as RenderResult | null) ?? null,
      error: j.error ? { code: j.error.code, error: j.error.message } : null,
      output_url: j.output,
    };
  };
  return {
    provenance: "live",
    capabilities: () => wrap<MediaCapabilities>(sdk.mediaCapabilities()),
    projects: () => wrap<{ project_id: string; name: string }[]>(sdk.listProjects()).then((l) => l.map((p) => ({ id: p.project_id, name: p.name }))),
    project: (id) => wrap<Project>(m(id).manifest()),
    assets: (id) => wrap<AssetEntry[]>(m(id).assets()),
    probe: (id, path) => wrap<MediaInfo>(m(id).probe(path)),
    filmstrip: (id, path, count, height) => wrap<Filmstrip>(m(id).filmstrip(path, { count, height })),
    waveform: (id, path, spp) => wrap<Peaks>(m(id).waveform(path, spp)),
    still: (id, path, at, width) => wrap<Still>(m(id).still(path, at, width)),
    cues: (id, path) => wrap<Cue[]>(m(id).cues(path)),
    frame: (id, frame) => wrap<CompositedFrame>(m(id).frame(frame)),
    plan: (id) => wrap<HybridPlan>(m(id).plan()),
    edit: (id, e: MediaEdit) => wrap<EditResult>(m(id).edit(e as never)),
    proxy: async (id, path) => {
      const t0 = Date.now();
      const src = await wrap<{ url: string }>(m(id).proxy(path));
      return { proxy: src.url, url: src.url, ms: Date.now() - t0 };
    },
    bench: refused("bench (a CLI dev tool)"),
    render: async (id) => {
      const j = await wrap<SdkJob>(sdk.project(id).render.start());
      started.set(j.job_id, { project: id, at: Date.now() });
      return toJob(j);
    },
    jobs: async () => Promise.all([...started.keys()].map(async (jid) => toJob(await wrap<SdkJob>(sdk.render.get(jid))))),
    cancel: async (jobId) => toJob(await wrap<SdkJob>(sdk.render.cancel(jobId))),
    watch(jobId, on) {
      return sdk.events.subscribe((e) => {
        if (e.type !== "render.progress") return;
        const j = e.job as SdkJob | undefined;
        if (j?.job_id === jobId) on(toJob(j));
      });
    },
  };
}
