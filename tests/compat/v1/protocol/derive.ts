/**
 * Pure conversions from Core JSON (crates/mosio: mosio.json v0, `mosio log`, `mosio diff`,
 * `mosio inspect`, `mosio preview`) into protocol objects. Shared by every runtime adapter so the mock and
 * the local runtime produce identical shapes. No state is kept here.
 */
import { fpsRate } from "./time.ts";
import { layoutTimeline, rangesForScenes } from "./timeline.ts";
import type { z } from "zod";
import type * as S from "./schema.ts";

type Snapshot = z.output<typeof S.ProjectSnapshot>;
type Timeline = z.output<typeof S.TimelineSchema>;
type AssetRef = z.output<typeof S.AssetRef>;

/** mosio.json v0 as written by authors (project.rs `Project`). */
export interface CoreManifest {
  mosio: number;
  name: string;
  description?: string;
  width: number;
  height: number;
  fps: number;
  seed?: number;
  background?: string;
  libraries?: string[];
  shared?: string[];
  assets?: string[];
  scenes: { id: string; src: string; frames: number }[];
  transitions?: { from: string; to: string; kind: string; frames: number }[];
  audio?: { id: string; src: string; start_frame?: number; gain_db?: number }[];
  output?: Record<string, unknown>;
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

export function snapshotFromManifest(m: CoreManifest, o: SnapshotOptions): Snapshot {
  const transitions = m.transitions ?? [];
  const layout = layoutTimeline(m.scenes, transitions);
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
      rate: fpsRate(m.fps),
      total_frames: layout.totalFrames,
      background: m.background ?? "#000000",
      seed: m.seed ?? 0,
      libraries: m.libraries ?? [],
    },
    scenes: m.scenes.map((s, i) => ({ id: s.id, src: s.src, frames: s.frames, start_frame: layout.scenes[i]!.range.start })),
    transitions: layout.transitions.map((t) => ({ from: t.from, to: t.to, kind: t.kind, frames: t.frames, start_frame: t.range.start })),
    audio: (m.audio ?? []).map((a) => ({ id: a.id, src: a.src, start_frame: a.start_frame ?? 0, gain_db: a.gain_db ?? 0 })),
    assets: [...(m.shared ?? []).map((p) => asset(p, "shared")), ...(m.assets ?? []).map((p) => asset(p, "asset"))],
    seq: o.seq ?? 0,
  };
}

/** Read-only timeline projection: one scene track, one transition track, one track per audio entry. */
export function deriveTimeline(s: Snapshot): Timeline {
  const end = (start: number, frames: number) => start + frames;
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
            // Core mixes audio to the end of the video (encode.rs); its true length needs a probe, so the clip spans the rest of the timeline.
            range: { start: Math.min(a.start_frame, s.composition.total_frames), end: s.composition.total_frames },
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
}

/**
 * Protocol order: newest first, one entry per revision id. The Core's log.jsonl is append-only, oldest first, and a
 * rollback appends the restored revision again, so entries are reversed and de-duplicated (latest occurrence wins).
 */
export function revisionsFromCoreLog(entries: CoreLogEntry[], head: string | null): z.output<typeof S.RevisionInfo>[] {
  const seen = new Set<string>();
  const unique = [...entries].reverse().filter((e) => (seen.has(e.id) ? false : (seen.add(e.id), true)));
  return unique.map((e) => ({
    id: e.id,
    parent: e.parent ?? null,
    message: e.message,
    created_unix: e.created_unix,
    // Core v0 has no proposed/approved concept: HEAD is the working base, the rest is history.
    status: e.id === head ? ("working" as const) : ("historical" as const),
    status_source: "runtime" as const,
    author: { kind: "unknown" as const },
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
  const layout = layoutTimeline(to.scenes, to.transitions);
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

/** Core still box `{id, rect, visible, text?, text_overflow?}`; rect may be {x,y,w,h} or {x,y,width,height}. */
export function boxFromCore(b: Record<string, unknown>): z.output<typeof S.ElementBox> {
  const r = (b.rect ?? {}) as Record<string, number>;
  return {
    id: String(b.id),
    rect: { x: r.x ?? r.left ?? 0, y: r.y ?? r.top ?? 0, width: r.width ?? r.w ?? 0, height: r.height ?? r.h ?? 0 },
    visible: b.visible !== false,
    ...(typeof b.text === "string" ? { text: b.text } : {}),
    ...(typeof b.text_overflow === "boolean" ? { text_overflow: b.text_overflow } : {}),
  };
}
