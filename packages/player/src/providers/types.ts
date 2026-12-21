import type { Pick3dResult } from "./three-d.ts";
import type { FrameRange, ProjectSnapshotData, MethodName, MethodParams, MethodResult, EngineEventData, FeatureName } from "@mosio/protocol";

/** Structural subset of @mosio/runtime's RuntimeAdapter the Player needs (keeps the Player runtime-agnostic). */
export interface PlayerRuntime {
  call<M extends MethodName>(method: M, params: MethodParams<M>, opts?: { signal?: AbortSignal; timeoutMs?: number }): Promise<MethodResult<M>>;
  supports(feature: FeatureName): boolean;
  subscribe(fn: (e: EngineEventData, seq: number) => void): () => void;
}

export type ProviderKind = "live-html" | "media-proxy" | "exact-frame" | "final-export";

/**
 * Native media composited in a LIVE preview (hybrid projects). Always an approximation of the Core's frames: a UI shows
 * `approximations` / `notShown` next to the preview instead of presenting it as the final pixels.
 */
export interface LiveMediaInfo {
  fidelity: "approximate";
  /** footage clips drawn as <video> layers */
  layers: number;
  /** what differs from the Core's pixels */
  approximations: string[];
  /** project content the live preview does not draw at all */
  notShown: string[];
}

/** one live media layer, for diagnostics and sync checks */
export interface MediaLayerStatus {
  clip_id: string;
  track_id: string;
  path: string;
  source: "proxy" | "original" | null;
  state: "idle" | "loading" | "ready" | "failed";
  error: string | null;
  z_index: number;
  /** the clip covers the presented frame */
  visible: boolean;
  opacity: number;
  /** media time (s) the Core samples for the presented frame, null when not visible */
  wanted_s: number | null;
  current_s: number;
  /** element position minus wanted (ms), null when not visible */
  drift_ms: number | null;
  playing: boolean;
}

export interface ProviderCapabilities {
  /** pixels come from the Core renderer (deterministic export path) */
  exact: boolean;
  frameAccurateSeek: boolean;
  /** can sustain real-time playback */
  realtimePlayback: boolean;
  audio: boolean;
  elementPicking: boolean;
  elementBoxes: boolean;
  sourceMapping: "attribute" | "none";
  screenshot: boolean;
  transitions: "exact" | "approximate" | "none";
  hotReload: boolean;
  /** who advances time during playback */
  clock: "player" | "media";
  limitations: string[];
  /** native media drawn by this provider (live-html on hybrid projects); absent when the project has none */
  liveMedia?: LiveMediaInfo;
}

export interface ProviderContext {
  runtime: PlayerRuntime;
  projectId: string;
  revisionId: string | null;
  snapshot: ProjectSnapshotData;
  /** report non-fatal diagnostics (scene console errors, blocked reads) */
  diagnostic(d: { code: string; message: string; sceneId?: string }): void;
}

export interface PresentResult {
  ok: boolean;
  frame: number;
  error?: { code: string; message: string; sceneId?: string };
  /** true when the frame on screen is not the requested one (last good retained) */
  stale?: boolean;
  /** the requested frame IS on screen even though `ok` is false (e.g. the composition threw while drawing it) */
  composed?: boolean;
}

export interface NoteCaptureData {
  element: { id: string; rect: { x: number; y: number; width: number; height: number } } | null;
  label: string;
  png: string | null;
}

export interface PickResult {
  element_id: string | null;
  scene_id: string | null;
  rect: { x: number; y: number; width: number; height: number } | null;
  source_reference: { file: string; element_id?: string; selector?: string; confidence: "exact" | "attribute" | "heuristic" } | null;
  mapping: "element" | "coordinates";
  tag?: string | null;
  text?: string;
}

export interface ElementBoxData {
  id: string;
  rect: { x: number; y: number; width: number; height: number };
  visible: boolean;
  text?: string;
}

/**
 * Provider obligations (for Native Media, 3D and other provider authors):
 *   - `load()` / `reload()` start a new generation: everything cached, prefetched or in flight from before is invalid
 *     and must never be presented, returned from boxes()/pick()/capture(), or reported as on screen.
 *   - `present()` resolves `composed: true` only when the requested frame is actually what the user sees; a result
 *     that arrives after a newer load/reload must be reported `stale`.
 *   - boxes()/pick()/capture() are pure reads of the CURRENT generation (no rendering side effects).
 *   - errors use protocol-style codes (E_*, W_*); a superseded request is E_CANCELLED {details.reason: "superseded"}.
 */
export interface PreviewProvider {
  readonly kind: ProviderKind;
  readonly capabilities: ProviderCapabilities;
  /** mount into the composition-sized layer (W×H CSS px, transformed by the viewport) */
  attach(layer: HTMLElement): void;
  load(ctx: ProviderContext): Promise<void>;
  /** show `frame` (global). Must not throw; failures keep the last good frame and report via result */
  present(frame: number, opts: { playing: boolean }): Promise<PresentResult>;
  pick?(frame: number, x: number, y: number): Promise<PickResult | null>;
  boxes?(frame: number): Promise<ElementBoxData[]>;
  /** live 3D stages (mosio-three): object under a composition-pixel point, validated host-side (three-d.ts) */
  pick3d?(frame: number, x: number, y: number): Promise<Pick3dResult | null>;
  /** live 3D stages: `inspect3d`-shaped stage inspections of the current frame, sanitised host-side */
  inspect3d?(frame: number): Promise<Record<string, unknown>[]>;
  /** the camera rig of the top scene at `frame` (live HTML only; null without a camera) */
  camera?(frame: number): Promise<{ sceneId: string; plan: import("../camera.ts").CameraPlan } | null>;
  /** film every scene without its camera (the Studio's camera view) */
  cameraBypass?(on: boolean): Promise<void>;
  capture?(frame: number): Promise<Blob | null>;
  /**
   * What a note on `frame` needs from the page: the `data-mosio-id` element under the region and a small PNG of the
   * frame with the region drawn on it (live HTML only; approximate, `png` is null when the scene cannot be drawn)
   */
  noteCapture?(frame: number, shape: unknown): Promise<NoteCaptureData | null>;
  /** rebuild for new content, showing `frame` (the Player's current frame) when done */
  reload?(ctx: ProviderContext, frame?: number): Promise<{ ms: number }>;
  /** media-clock providers */
  play?(frame: number, speed: number): Promise<void>;
  pause?(): void;
  /** scenes whose document (and its fonts, images, video) is still loading; the Player names them while it waits */
  loadingScenes?(): string[];
  /** false when a scene this frame shows has no loaded document yet (the Player then holds playback there at once) */
  ready?(frame: number): boolean;
  /** a seek moved on while a frame is still loading: stop loading what only the older frame needed */
  supersede?(frame: number): void;
  setSpeed?(speed: number): void;
  onMediaFrame?(fn: (frame: number) => void): () => void;
  setMuted?(muted: boolean): void;
  setVolume?(v: number): void;
  /** live native media layers (hybrid projects) */
  mediaLayers?(): MediaLayerStatus[];
  /** frames covered by real-time-capable data (e.g. a proxy) */
  availableRange?(): FrameRange | null;
  dispose(): void;
}
