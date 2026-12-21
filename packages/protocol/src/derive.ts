/**
 * Pure conversions from Core JSON (crates/mosio: mosio.json v0, `mosio log`, `mosio diff`,
 * `mosio inspect`, `mosio preview`) into protocol objects. Shared by every runtime adapter so the mock and
 * the local runtime produce identical shapes. No state is kept here.
 */
import { type FrameRate, fpsRate, rational } from "./time.ts";
import { layoutTimeline, rangesForScenes, tracksEnd } from "./timeline.ts";
import type { z } from "zod";
import type * as S from "./schema.ts";

type Snapshot = z.output<typeof S.ProjectSnapshot>;
type Timeline = z.output<typeof S.TimelineSchema>;
type AssetRef = z.output<typeof S.AssetRef>;

/** `fps` as written in mosio.json: an integer, "N/D" or {num, den} (format 1). */
export type CoreFps = number | string | { num: number; den: number };

/** The nested structures of mosio.json (schemas/mosio.project-1.schema.json `$defs`; tests/protocol/manifest-format.test.ts). */
export interface CoreAssetProxy { path: string; sha256?: string }
export interface CoreAssetObject { path: string; sha256?: string; role?: string; proxy?: CoreAssetProxy }
/** One `assets` entry as written: a path, or (format 1) an object with metadata. */
export type CoreAssetEntry = string | CoreAssetObject;
export interface CoreReads { params?: string[]; files?: string[] }
export interface CoreSceneEntry { id: string; src: string; frames: number; replay?: string; reads?: CoreReads; /** false = pool scene of a project with `videos` */ primary?: boolean; /** "direct": single frames seek straight to the frame (renders always replay) */ seek?: "replay" | "direct" }
export interface CoreTransitionEntry { from: string; to: string; kind: string; frames: number; params?: Record<string, unknown>; easing?: string }
export interface CoreAudioEntry { id: string; src: string; start_frame?: number; gain_db?: number }
export interface CoreTime { mode?: string; audio_rate?: number }
export interface CoreParamSpec { type: string; default: unknown; description?: string; min?: number; max?: number; step?: number; options?: string[] }
export interface CoreParams { schema?: Record<string, CoreParamSpec>; values?: Record<string, unknown> }
export interface CoreLoudness { standard?: string; mode?: "measure" | "normalize"; target_lufs?: number; true_peak_dbtp?: number; lra_max?: number }
export interface CoreOutputAudio { codec?: string; bitrate_kbps?: number; sample_rate?: number; channels?: number; loudness?: CoreLoudness }
export interface CoreOutputColor { primaries?: string; transfer?: string; range?: string; bit_depth?: number }
export interface CoreOutputPreset { codec?: string; crf?: number; preset?: string; pix_fmt?: string; gop_frames?: number; scale?: number; threads?: number; audio?: CoreOutputAudio; color?: CoreOutputColor }

/** mosio.json as written by authors, format 0 or 1 (project.rs `Project`; schemas/mosio.project-1.schema.json). */
export interface CoreManifestFile extends Omit<CoreManifest, "mosio" | "fps" | "rate" | "assets" | "scenes" | "transitions" | "audio" | "output"> {
  mosio: 0 | 1;
  fps: CoreFps;
  assets?: CoreAssetEntry[];
  scenes: CoreSceneEntry[];
  transitions?: CoreTransitionEntry[];
  audio?: CoreAudioEntry[];
  output?: Record<string, CoreOutputPreset>;
  time?: CoreTime;
  replay?: string;
  params?: CoreParams;
  requires?: string[];
  extensions?: Record<string, unknown>;
  /** native media layer order, Chromium renderer profile and external renderer sources (their own docs) */
  html_layer?: Record<string, unknown>;
  renderer?: Record<string, unknown>;
  renders?: Record<string, unknown>[];
}

/** The frame rate of `fps` as written (reduced). Decimals are refused by the Core (E_FPS_AMBIGUOUS); here they read as-is. */
export function manifestRate(fps: CoreFps): FrameRate {
  if (typeof fps === "number") return fpsRate(fps);
  if (typeof fps === "string") {
    const [n, d = "1"] = fps.split("/");
    return rational(Number(n), Number(d));
  }
  return rational(fps.num, fps.den);
}

/** The path of an `assets` entry. */
export const assetPath = (a: CoreAssetEntry): string => (typeof a === "string" ? a : a.path);

/**
 * The runtime's view of a manifest of either format: `fps` as a number (`num / den`) and `assets` as paths. Every
 * other field is kept as written.
 */
export function normalizeManifest(m: CoreManifestFile): CoreManifest {
  const r = manifestRate(m.fps);
  return { ...m, mosio: m.mosio, fps: r.num / r.den, rate: r, assets: m.assets?.map(assetPath) } as CoreManifest;
}

/** The runtime's normalized view of mosio.json (see `normalizeManifest`; project.rs `Project`). */
export interface CoreManifest {
  mosio: number;
  name: string;
  description?: string;
  width: number;
  height: number;
  fps: number;
  /** the exact frame rate (set by `normalizeManifest`; `fps` is `num / den`) */
  rate?: FrameRate;
  seed?: number;
  background?: string;
  libraries?: string[];
  shared?: string[];
  assets?: string[];
  scenes: { id: string; src: string; frames: number }[];
  transitions?: { from: string; to: string; kind: string; frames: number }[];
  audio?: { id: string; src: string; start_frame?: number; gain_db?: number }[];
  output?: Record<string, unknown>;
  /** media tracks (Native Media): they extend the timeline to their last clip */
  tracks?: { id: string; clips: { start: number; frames: number }[] }[];
  captions?: { id: string; src: string }[];
  /** the manifest's `videos` block, kept opaque: the Core owns its layout (`mosio videos`) */
  videos?: unknown;
}

const EXT_KIND: Record<string, AssetRef["kind"]> = {
  png: "image", jpg: "image", jpeg: "image", webp: "image", gif: "image", svg: "image", avif: "image",
  mp4: "video", webm: "video", mov: "video",
  wav: "audio", mp3: "audio", ogg: "audio", m4a: "audio", flac: "audio",
  otf: "font", ttf: "font", woff: "font", woff2: "font",
  json: "data", txt: "data", csv: "data",
  css: "style", js: "script", mjs: "script",
};
export const assetKind = (path: string): AssetRef["kind"] => EXT_KIND[path.split(".").pop()?.toLowerCase() ?? ""] ?? "other";

export interface SnapshotOptions {
  projectId: string;
  revisionId: string | null;
  dirty?: boolean | null;
  seq?: number;
  assetUrl?: (path: string) => string | undefined;
}

/** `title` / `role` of a scene from `extensions["mosio.scenes"]` (crates/mosio/src/scene_edit.rs); nothing when none is set */
export function sceneMeta(m: object, id: string): { title?: string; role?: string } {
  const block = (m as { extensions?: Record<string, unknown> }).extensions?.["mosio.scenes"] as { scenes?: Record<string, { title?: unknown; role?: unknown }> } | undefined;
  const e = block?.scenes?.[id];
  // re-validated on read, like the Core: a hand-edited value the Core would refuse is not reported
  const title = typeof e?.title === "string" && e.title === e.title.trim() && e.title.length > 0 && [...e.title].length <= 80 && !/[\u0000-\u001f\u007f-\u009f]/.test(e.title);
  const role = typeof e?.role === "string" && /^[a-z][a-z0-9_-]{0,31}$/.test(e.role);
  return { ...(title ? { title: e!.title as string } : {}), ...(role ? { role: e!.role as string } : {}) };
}

export function snapshotFromManifest(m: CoreManifest, o: SnapshotOptions): Snapshot {
  const transitions = m.transitions ?? [];
  const layout = layoutTimeline(m.scenes, transitions, tracksEnd(m.tracks));
  const asset = (path: string, declared_as: "asset" | "shared"): AssetRef => {
    const url = o.assetUrl?.(path);
    return { path, kind: assetKind(path), declared_as, ...(url ? { url } : {}) };
  };
  return {
    project_id: o.projectId,
    name: m.name,
    description: m.description ?? "",
    format_version: m.mosio,
    revision_id: o.revisionId,
    dirty: o.dirty ?? null,
    composition: {
      width: m.width,
      height: m.height,
      rate: m.rate ?? fpsRate(m.fps),
      total_frames: layout.totalFrames,
      background: m.background ?? "#000000",
      seed: m.seed ?? 0,
      libraries: m.libraries ?? [],
    },
    scenes: m.scenes.map((s, i) => ({ id: s.id, src: s.src, frames: s.frames, start_frame: layout.scenes[i]!.range.start, ...sceneMeta(m, s.id) })),
    transitions: layout.transitions.map((t) => ({ from: t.from, to: t.to, kind: t.kind, frames: t.frames, start_frame: t.range.start })),
    audio: (m.audio ?? []).map((a) => ({ id: a.id, src: a.src, start_frame: a.start_frame ?? 0, gain_db: a.gain_db ?? 0 })),
    assets: [...(m.shared ?? []).map((p) => asset(p, "shared")), ...(m.assets ?? []).map((p) => asset(p, "asset"))],
    seq: o.seq ?? 0,
  };
}

/**
 * Read-only timeline projection: one scene track, one transition track, one track per audio entry. `audioSeconds`
 * (asset path -> length in seconds, probed by the caller) ends each audio clip where its sound ends; without it a clip
 * spans the rest of the timeline, the way the Core mixes it.
 */
export function deriveTimeline(s: Snapshot, audioSeconds?: Readonly<Record<string, number>>): Timeline {
  const end = (start: number, frames: number) => start + frames;
  const total = s.composition.total_frames;
  const fps = s.composition.rate.num / s.composition.rate.den;
  const audioEnd = (src: string, start: number) => {
    const sec = audioSeconds?.[src];
    if (sec === undefined || !Number.isFinite(sec) || sec <= 0) return total;
    return Math.min(total, start + Math.max(1, Math.ceil(sec * fps)));
  };
  return {
    revision_id: s.revision_id,
    rate: s.composition.rate,
    total_frames: s.composition.total_frames,
    derived: true,
    tracks: [
      {
        id: "scenes",
        kind: "scene",
        label: "Motion",
        clips: s.scenes.map((sc) => ({
          id: `scene:${sc.id}`,
          track_id: "scenes",
          label: sc.src.split("/").pop() ?? sc.id,
          range: { start: sc.start_frame, end: end(sc.start_frame, sc.frames) },
          source: { kind: "scene" as const, scene_id: sc.id, in_frame: 0 },
        })),
      },
      {
        id: "transitions",
        kind: "transition",
        label: "Transitions",
        clips: s.transitions.map((t) => ({
          id: `transition:${t.from}>${t.to}`,
          track_id: "transitions",
          label: t.kind,
          range: { start: t.start_frame, end: end(t.start_frame, t.frames) },
          source: { kind: "transition" as const, from: t.from, to: t.to, effect: t.kind },
        })),
      },
      ...s.audio.map((a) => ({
        id: `audio:${a.id}`,
        kind: "audio" as const,
        label: a.id,
        clips: [
          {
            id: `audio:${a.id}:0`,
            track_id: `audio:${a.id}`,
            label: a.src.split("/").pop() ?? a.src,
            // the Core mixes audio up to the end of the video (encode.rs); a sound lasts as long as its file, once probed
            range: { start: Math.min(a.start_frame, total), end: audioEnd(a.src, Math.min(a.start_frame, total)) },
            source: { kind: "audio" as const, track_id: a.id, asset: a.src, gain_db: a.gain_db },
          },
        ],
      })),
    ],
  };
}

/** `mosio log` revisions entry (revision.rs `log`). */
export interface CoreLogEntry {
  id: string;
  parent: string | null;
  message: string;
  created_unix: number;
  /** C-04 v2 (`--author kind:id`) */
  author?: { kind: string; id: string } | null;
  /** user requests behind the revision (`--prompt`); absent on older revisions */
  prompt?: string[];
  /** model that made it (`--model`) */
  model?: string;
  /** take it was made on */
  take?: string;
}

/**
 * Protocol order: newest first, one entry per revision id. The Core's log.jsonl is append-only, oldest first. Since
 * C-04 v2 a rollback is a NEW revision ("rollback to <id>", parent = the previous HEAD), so ids rarely repeat; a
 * repeated line (a commit retried after a crash) carries the same identity. Identity (parent, message, created)
 * comes from the FIRST occurrence, so the parent graph stays acyclic. Order = first appearance, newest first.
 */
export function revisionsFromCoreLog(entries: CoreLogEntry[], head: string | null): z.output<typeof S.RevisionInfo>[] {
  const first = new Map<string, CoreLogEntry>();
  for (const e of entries) if (!first.has(e.id)) first.set(e.id, e);
  const unique = [...first.values()].reverse();
  return unique.map((e) => ({
    id: e.id,
    parent: e.parent ?? null,
    message: e.message,
    created_unix: e.created_unix,
    ...(e.prompt?.length ? { prompt: e.prompt } : {}),
    ...(e.model ? { model: e.model } : {}),
    ...(e.take ? { take: e.take } : {}),
    // Core v0 has no proposed/approved concept: HEAD is the working base, the rest is history.
    status: e.id === head ? ("working" as const) : ("historical" as const),
    status_source: "runtime" as const,
    author: e.author
      ? { kind: e.author.kind === "human" ? ("user" as const) : e.author.kind === "agent" || e.author.kind === "system" ? (e.author.kind as "agent" | "system") : ("unknown" as const), name: e.author.id }
      : { kind: "unknown" as const },
    head: e.id === head,
  }));
}

/** `mosio diff` output (revision.rs `diff`) + the `to` snapshot → ChangeSet with affected scenes and ranges. */
export function changeSetFromCoreDiff(
  diff: { from: string; to: string; changes: { file: string; kind: string; [k: string]: unknown }[] },
  to: Snapshot,
  sceneReads?: Record<string, string[]>,
): z.output<typeof S.ChangeSet> {
  const affected = new Set<string>();
  let whole = false;
  for (const c of diff.changes) {
    // review notes and their captures (review/…) are not part of the video: a note-only difference changes no scene
    if (c.file.startsWith("review/")) continue;
    const bySrc = to.scenes.find((s) => s.src === c.file);
    if (bySrc) {
      affected.add(bySrc.id);
      continue;
    }
    if (sceneReads) {
      const readers = Object.entries(sceneReads).filter(([, reads]) => reads.some((r) => r.replace(/^\//, "") === c.file));
      if (readers.length) {
        readers.forEach(([id]) => affected.add(id));
        continue;
      }
    }
    // mosio.json, shared files or anything unknown: conservatively the whole project (Core marks such scenes opaque)
    whole = true;
  }
  if (whole) to.scenes.forEach((s) => affected.add(s.id));
  const layout = layoutTimeline(to.scenes, to.transitions, to.composition.total_frames);
  return {
    from: diff.from,
    to: diff.to,
    changes: diff.changes as z.output<typeof S.ChangeSet>["changes"],
    affected_scenes: [...affected],
    changed_ranges: rangesForScenes(layout, affected),
    whole_project: whole,
  };
}

/** Core inspection/preview finding (inspect.rs) → protocol Finding. */
export function findingFromCore(f: Record<string, unknown>): z.output<typeof S.Finding> {
  const str = (k: string) => (typeof f[k] === "string" ? (f[k] as string) : undefined);
  const sev = str("severity");
  return {
    code: str("code") ?? "E_INTERNAL",
    severity: sev === "error" || sev === "warning" || sev === "info" ? sev : "warning",
    detail: str("detail") ?? str("message") ?? "",
    ...(str("fix") ? { fix: str("fix") } : {}),
    ...(str("scene") ? { scene_id: str("scene") } : {}),
    ...(str("id") ? { element_id: str("id") } : {}),
    ...(typeof f.frame === "number" ? { frame: f.frame } : {}),
    ...(str("evidence_image") ? { evidence_image: str("evidence_image") } : {}),
    ...(str("source") ? { source: str("source") } : {}),
  };
}

/**
 * Core still box `{id, rect, visible, text?, text_overflow?}`. The Core emits `rect: [x, y, width, height]`
 * (inspect.rs:28); object forms are accepted for robustness. Anything else is rejected rather than
 * silently becoming a 0×0 box.
 */
export function boxFromCore(b: Record<string, unknown>): z.output<typeof S.ElementBox> {
  const raw = b.rect;
  let rect: { x: number; y: number; width: number; height: number };
  if (Array.isArray(raw) && raw.length === 4 && raw.every((v) => typeof v === "number" && Number.isFinite(v))) {
    rect = { x: raw[0], y: raw[1], width: raw[2], height: raw[3] };
  } else if (raw && typeof raw === "object") {
    const r = raw as Record<string, number>;
    rect = { x: r.x ?? r.left, y: r.y ?? r.top, width: r.width ?? r.w, height: r.height ?? r.h } as typeof rect;
  } else {
    throw new Error(`E_BAD_RESPONSE: element box ${String(b.id)} has no usable rect`);
  }
  if (![rect.x, rect.y, rect.width, rect.height].every((v) => typeof v === "number" && Number.isFinite(v))) {
    throw new Error(`E_BAD_RESPONSE: element box ${String(b.id)} rect is not numeric`);
  }
  return {
    id: String(b.id),
    rect,
    visible: b.visible !== false,
    ...(typeof b.text === "string" ? { text: b.text } : {}),
    ...(typeof b.text_overflow === "boolean" ? { text_overflow: b.text_overflow } : {}),
  };
}
