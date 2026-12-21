// Wire types of the Core's native media commands (`mosio media …`, `mosio plan/render` on hybrid projects).
// Field names are the Core's snake_case JSON. Schemas versioned by their `schema` string.

export interface Rational {
  num: number;
  den: number;
}

export interface MediaIssue {
  code: string;
  message: string;
}

export interface MediaColor {
  matrix: string;
  primaries: string;
  transfer: string;
  range: string;
  assumed: boolean;
}

export interface VideoInfo {
  stream: number;
  codec: string;
  profile: string | null;
  coded_width: number;
  coded_height: number;
  width: number;
  height: number;
  rotation: number;
  pix_fmt: string;
  alpha: boolean;
  decoder: string | null;
  time_base: Rational;
  r_frame_rate: Rational;
  avg_frame_rate: Rational;
  frames: number;
  keyframes: number;
  max_gop_frames: number;
  vfr: boolean;
  frame_duration_min_us: number;
  frame_duration_max_us: number;
  duration_us: number;
  field_order: string;
  color: MediaColor;
  hdr: boolean;
  extradata_blake3: string | null;
  level: number | null;
}

export interface AudioInfo {
  stream: number;
  codec: string;
  sample_rate: number;
  channels: number;
  channel_layout: string;
  sample_fmt: string;
  start_us: number;
  duration_us: number | null;
}

/** `mosio.media-info/1` */
export interface MediaInfo {
  schema: "mosio.media-info/1";
  path: string;
  blake3: string;
  size_bytes: number;
  kind: "video" | "image" | "audio";
  container: string;
  duration_us: number | null;
  video: VideoInfo | null;
  audio: AudioInfo | null;
  warnings: MediaIssue[];
}

export interface FrameIndex {
  time_base: Rational;
  pts: number[];
  key: boolean[];
  format_start: Rational;
}

/** `mosio.filmstrip/1` */
export interface Filmstrip {
  schema: "mosio.filmstrip/1";
  media: string;
  image: string;
  /** browser URL of the image (added by the bridge) */
  url?: string;
  tile_width: number;
  tile_height: number;
  tiles: { x: number; frame: number; time_us: number }[];
  decode_ms: number;
}

/** audiowaveform v2 layout: [min, max] per channel per bucket, 16-bit */
export interface Peaks {
  version: 2;
  channels: number;
  sample_rate: number;
  samples_per_pixel: number;
  bits: 16;
  length: number;
  data: number[];
  media: string;
  duration_us: number;
}

export interface Still {
  ok: true;
  frame: number;
  pts: number;
  time_us: number;
  image: string;
  url?: string;
  width: number;
  height: number;
  rgba_blake3: string;
  decode_ms: number;
}

export interface DecodeBench {
  ok: boolean;
  media: string;
  codec: string;
  width: number;
  height: number;
  decode_size: [number, number];
  frames: number;
  vfr: boolean;
  max_gop_frames: number;
  first_frame_ms: number;
  sequential: { frames: number; seconds: number; fps: number; realtime_x: number };
  random_seek: { count: number; seed: number; p50_ms: number; p95_ms: number; mismatched_frames: number[] };
  ffmpeg_children: { cpu_s: number; cpu_utilisation: number; max_rss_mb: number };
}

// ---------------------------------------------------------------- project / timeline

export interface Transform {
  x: number;
  y: number;
  scale: number;
  rotation: number;
}

export interface Crop {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Clip {
  id: string;
  /** display name (plain text, 1 to 80 characters); `id` stays the key */
  label?: string;
  src: string;
  start: number;
  frames: number;
  source_in?: number | string | Rational;
  speed?: number | string | Rational;
  fit?: "contain" | "cover" | "fill" | "none";
  transform?: Transform;
  crop?: Crop;
  opacity?: number;
  fade_in?: number;
  fade_out?: number;
  transition?: { kind: "crossfade" | "wipe-left"; frames: number };
  gain_db?: number;
  mute?: boolean;
  audio?: boolean;
  alpha?: "auto" | "straight" | "premultiplied" | "ignore";
}

export interface Track {
  id: string;
  kind: "video" | "audio";
  z?: number;
  gain_db?: number;
  mute?: boolean;
  solo?: boolean;
  /** audio tracks: go down while another audio track sounds (a bed under the voice) */
  duck?: { under: string; db?: number; attack_ms?: number; release_ms?: number; threshold_db?: number };
  clips: Clip[];
}

export interface CaptionTrack {
  id: string;
  src: string;
  z?: number;
  offset_frames?: number;
  style?: Record<string, unknown>;
  fonts?: string[];
}

/** One block of the HTML scene program (`mosio media clips` `scenes[]`). A scene has no absolute start: `start` is derived. */
export interface SceneBlock {
  id: string;
  src?: string;
  index: number;
  start: number;
  frames: number;
  end: number;
  transition_in: { from: string; to: string; kind: string; frames: number } | null;
  transition_out: { from: string; to: string; kind: string; frames: number } | null;
  /** shortest the scene can be retimed to (its transitions plus one frame) */
  min_frames: number;
  movable: boolean;
  retimable: boolean;
}

/** The subset of `mosio.json` (format v0 + media extension) the media UI reads. */
export interface Project {
  /** format 0 or 1; the runtime serves it normalized (fps a number, assets paths) */
  mosio: 0 | 1;
  name: string;
  width: number;
  height: number;
  fps: number;
  background?: string;
  assets?: string[];
  scenes: { id: string; src: string; frames: number }[];
  transitions?: { from: string; to: string; kind: string; frames: number }[];
  tracks?: Track[];
  captions?: CaptionTrack[];
}

export interface Cue {
  start_us: number;
  end_us: number;
  text: string;
}

// ---------------------------------------------------------------- plan / render

export type WindowPath = "reuse" | "stream_copy" | "composite";
export type WindowStatus = "hit" | "miss" | "dedup";

export interface PlanUnit {
  id: string;
  status: WindowStatus;
  path: WindowPath;
  frames: number;
  layers: string[];
  requires: { chromium: boolean; decode: boolean; external_artifact: boolean; captions: boolean };
  stream_copy: { eligible: true; clip: string; source_frame: number } | { eligible: false; why: string };
  reason: string;
}

export interface HybridPlan {
  ok: true;
  mode: "hybrid";
  total_frames: number;
  window_frames: number;
  frames_to_composite: number;
  frames_to_stream_copy: number;
  frames_reused: number;
  scene_runs: { scene: string; cached: boolean }[];
  units: PlanUnit[];
  clips: {
    id: string;
    track: string;
    start: number;
    frames: number;
    source_in: Rational;
    speed: Rational;
    decode_size: [number, number];
    source_size: [number, number];
    first_source_frame: number;
    last_source_frame: number;
  }[];
}

/** One JSONL event of `mosio render --progress jsonl` */
export interface ProgressEvent {
  event: "progress";
  stage: "plan" | "scene_run" | "composite" | "window" | "audio" | "mux" | "done";
  unit: string;
  frames_done: number;
  frames_total: number;
  elapsed_ms: number;
  path?: WindowPath;
  windows?: number;
  misses?: number;
  output?: string;
}

export interface RenderResult {
  ok: boolean;
  mode: "hybrid";
  output: string;
  total_frames: number;
  windows_total: number;
  windows_reused: number;
  windows_composited: number;
  windows_stream_copied: number;
  frames_composited: number;
  frames_stream_copied: number;
  frames_reused: number;
  scene_runs_rendered: string[];
  audio_pcm: string | null;
  revision: string | null;
  profile: Record<string, number>;
  windows: { id: string; start: number; end: number; status: WindowStatus; path: WindowPath; layers: string[]; reason: string }[];
}

export interface CoreError {
  ok: false;
  code: string;
  error: string;
}

/** Media edit operations accepted by `mosio media edit` (one per call; each records a revision). */
export type MediaEdit =
  | { op: "trim"; clip: string; head?: number; tail?: number }
  | { op: "split"; clip: string; at: number; new_id?: string }
  | { op: "slip"; clip: string; by: string }
  | { op: "move"; clip: string; to: number }
  | { op: "speed"; clip: string; speed: string; keep_source_range?: boolean }
  | { op: "freeze"; clip: string; at: number; frames: number }
  | { op: "crop"; clip: string; crop: Crop }
  | { op: "fit"; clip: string; fit: NonNullable<Clip["fit"]> }
  | { op: "transform"; clip: string; transform: Transform }
  | { op: "opacity"; clip: string; opacity: number }
  | { op: "gain"; clip: string; db: number }
  | { op: "fade"; clip: string; fade_in?: number; fade_out?: number }
  | { op: "mute" | "unmute"; clip: string }
  | { op: "transition"; clip: string; kind: "crossfade" | "wipe-left" | "none"; frames?: number }
  | { op: "track"; track: string; gain_db?: number; mute?: boolean; solo?: boolean }
  /** reorder the HTML scene program: the scene goes to zero-based position `index`; its entry transition travels with it */
  | { op: "scene-move"; scene: string; index: number }
  /** set an HTML scene's length: frames (`90`, `"90f"`) or seconds (`"1.5s"`); later scenes ripple */
  | { op: "scene-retime"; scene: string; duration: number | string }
  /** `captions`: the id of a captions track declared in mosio.json `captions` (not a path) */
  | { op: "caption-text"; captions: string; index: number; text: string };

export interface EditResult {
  ok: true;
  edited: Record<string, unknown>;
  /** scene ops: the scene program after the edit (`mosio media clips` `scenes[]`) */
  scenes?: SceneBlock[];
  warnings: { code: string; clip?: string; message: string }[];
  revision: { id: string; created: boolean };
}

export interface MediaCapabilities {
  schema: "mosio.media-capabilities/1";
  [feature: string]: unknown;
}
