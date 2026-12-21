// MediaClient: the minimal native-media surface the Player and Studio need. Implementations:
// - the SDK runtime (`@mosio/sdk` media.* methods, served by the Studio host's bridge: sdk-client.ts);
// - createMockMediaClient (mock.ts): canned data for UI work without a Core; every result is tagged `mock`.
import type {
  Cue,
  DecodeBench,
  EditResult,
  Filmstrip,
  HybridPlan,
  MediaCapabilities,
  MediaEdit,
  MediaInfo,
  Peaks,
  ProgressEvent,
  Project,
  RenderResult,
  Still,
} from "./types.ts";

export type Provenance = "live" | "mock";

export interface AssetEntry {
  path: string;
  info: MediaInfo | null;
  error: { code: string; message: string } | null;
  proxy: { path: string; url: string } | null;
}

export interface RenderJob {
  id: string;
  project: string;
  state: "queued" | "running" | "done" | "failed" | "cancelled";
  started_ms: number;
  progress: ProgressEvent | null;
  result: RenderResult | null;
  error: { code: string; error: string } | null;
  output_url: string | null;
}

export interface CompositedFrame {
  ok: true;
  frame: number;
  url: string;
  exact: true;
  layers: Record<string, unknown>[];
  ms: number;
}

export interface MediaClient {
  readonly provenance: Provenance;
  capabilities(): Promise<MediaCapabilities>;
  projects(): Promise<{ id: string; name: string }[]>;
  project(id: string): Promise<Project>;
  assets(id: string): Promise<AssetEntry[]>;
  probe(id: string, path: string): Promise<MediaInfo>;
  filmstrip(id: string, path: string, count: number, height: number): Promise<Filmstrip>;
  waveform(id: string, path: string, samplesPerPixel: number): Promise<Peaks>;
  still(id: string, path: string, at: { frame: number } | { time: string }, width?: number): Promise<Still>;
  /** One exact composited timeline frame (native preview). */
  frame(id: string, frame: number): Promise<CompositedFrame>;
  plan(id: string): Promise<HybridPlan>;
  /** SRT/VTT cues of a caption file (Core parser). */
  cues(id: string, path: string): Promise<Cue[]>;
  edit(id: string, edit: MediaEdit): Promise<EditResult>;
  proxy(id: string, path: string): Promise<{ proxy: string; url: string; ms: number }>;
  bench(id: string, path: string, seeks?: number, width?: number): Promise<DecodeBench>;
  render(id: string): Promise<RenderJob>;
  jobs(): Promise<RenderJob[]>;
  cancel(jobId: string): Promise<RenderJob>;
  /** Progress events and the final job state; returns an unsubscribe function. */
  watch(jobId: string, on: (job: RenderJob) => void): () => void;
}

export class MediaError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}
