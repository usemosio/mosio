// mosio.render-artifact/2. Source of truth: schemas/mosio.render-artifact-2.schema.json;
// tests/media/artifact-schema.test.ts checks these types and constants against it.
import type { Rational } from "./types.ts";

export const RENDER_ARTIFACT_SCHEMA = "mosio.render-artifact/2" as const;
export const ARTIFACT_QUALITIES = ["final", "proxy"] as const;
export const ARTIFACT_PIXEL_FORMATS = ["rgba8", "rgb8", "rgba16", "rgba_f16"] as const;
export const ARTIFACT_ALPHA = ["opaque", "straight", "premultiplied"] as const;
export const ARTIFACT_STATES = ["complete", "partial", "failed", "cancelled"] as const;
export const ARTIFACT_OUTPUT_KINDS = ["image_sequence", "media"] as const;
export const ARTIFACT_ENCODINGS = ["display", "scene_linear"] as const;
export const ARTIFACT_TRANSFERS = ["srgb", "bt709", "iec61966-2-1", "linear"] as const;
/** Bound on |num| and den of every rational (after reduction); larger values are E_RATIONAL. */
export const RATIONAL_MAX = 2147483647;
/** Bound on |pts| of a frame file. */
export const PTS_MAX = 1073741824;

export interface ArtifactSidecar {
  path: string;
  blake3: string;
}

export interface ArtifactFrameFile {
  index: number;
  /** presentation time in `timebase` units */
  pts: number;
  path: string;
  blake3: string;
  bytes: number;
  meta?: ArtifactSidecar;
}

export interface RenderArtifactV2 {
  schema: typeof RENDER_ARTIFACT_SCHEMA;
  artifact_id: string;
  revision_id: string | null;
  producer: { kind: string; version: string; capability: string; config?: Record<string, unknown> };
  quality: (typeof ARTIFACT_QUALITIES)[number];
  timebase: Rational;
  rate: Rational;
  frames: { start: number; count: number };
  width: number;
  height: number;
  pixel_format: (typeof ARTIFACT_PIXEL_FORMATS)[number];
  alpha: (typeof ARTIFACT_ALPHA)[number];
  color: {
    primaries: string;
    transfer: (typeof ARTIFACT_TRANSFERS)[number];
    matrix: string;
    range: "full" | "limited";
    encoding: (typeof ARTIFACT_ENCODINGS)[number];
    view_transform?: string;
    display?: string;
  };
  output: {
    kind: (typeof ARTIFACT_OUTPUT_KINDS)[number];
    files?: ArtifactFrameFile[];
    media?: { path: string; blake3: string; bytes: number; container: string; codec: string };
  };
  inputs: { path: string; blake3: string; role?: string }[];
  /** producer's staleness key ("inputs changed"); never a cache identity */
  input_key: string;
  /** Mosio-computed; the only cache identity */
  content_key: string;
  status: {
    state: (typeof ARTIFACT_STATES)[number];
    progress: { frames_done: number; frames_total: number };
    error?: { code: string; message: string; frame?: number | null; retryable?: boolean };
  };
  provenance?: Record<string, unknown>;
  extensions?: Record<string, unknown>;
  diagnostics: Record<string, unknown>;
}

/** Result of `mosio media artifact <manifest>` */
export interface ArtifactValidation {
  ok: boolean;
  schema: typeof RENDER_ARTIFACT_SCHEMA;
  layout: "v2" | "v1-nm" | "v1-3d";
  artifact: string;
  frames: number;
  content_key: string;
  input_key: string;
  composable: boolean;
  warnings: { code: string; message: string }[];
  errors: { code: string; message: string }[];
}
