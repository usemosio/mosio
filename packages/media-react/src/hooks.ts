// useMediaProject: one place that turns a MediaClient into timeline/inspector/asset/render view state.
// Everything comes from the client (live Core or mock); edits go back through it and trigger a refresh.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { type AssetEntry, type Cue, type EditResult, type Filmstrip, type HybridPlan, type MediaClient, type MediaEdit, type Peaks, type Project, type RenderJob, Q, clipSourceSpan } from "@mosio/media";
import type { CacheUnit, TimelineTrack } from "./components/timeline.tsx";

export interface MediaProjectState {
  project: Project | null;
  assets: AssetEntry[];
  plan: HybridPlan | null;
  tracks: TimelineTrack[];
  cache: CacheUnit[];
  jobs: RenderJob[];
  filmstrips: Record<string, Filmstrip>;
  error: string | null;
  busy: boolean;
  lastEdit: EditResult | null;
  refresh: () => Promise<void>;
  edit: (e: MediaEdit) => Promise<EditResult | null>;
  render: () => Promise<void>;
  cancel: (id: string) => Promise<void>;
}

const parseCacheUnit = (u: HybridPlan["units"][number]): CacheUnit => {
  const [a, b] = u.id.replace("win:", "").split("-").map(Number);
  return { id: u.id, start: a!, end: b!, status: u.status, path: u.path, reason: u.reason };
};

export function useMediaProject(client: MediaClient, projectId: string, opts: { filmstripHeight?: number } = {}): MediaProjectState {
  const [project, setProject] = useState<Project | null>(null);
  const [assets, setAssets] = useState<AssetEntry[]>([]);
  const [plan, setPlan] = useState<HybridPlan | null>(null);
  const [jobs, setJobs] = useState<RenderJob[]>([]);
  const [filmstrips, setFilmstrips] = useState<Record<string, Filmstrip>>({});
  const [peaks, setPeaks] = useState<Record<string, Peaks>>({});
  const [cues, setCues] = useState<Record<string, Cue[]>>({});
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [lastEdit, setLastEdit] = useState<EditResult | null>(null);
  const [rendering, setRendering] = useState<Record<string, true>>({});
  const loaded = useRef(new Set<string>());

  const refresh = useCallback(async () => {
    try {
      const [p, a, pl] = await Promise.all([client.project(projectId), client.assets(projectId), client.plan(projectId)]);
      setProject(p);
      setAssets(a);
      setPlan(pl);
      setError(null);
      // media derivatives, once per asset path (they are content-cached in the Core bridge)
      for (const e of a) {
        if (!e.info || loaded.current.has(e.path)) continue;
        loaded.current.add(e.path);
        if (e.info.video && e.info.kind === "video")
          client.filmstrip(projectId, e.path, 12, opts.filmstripHeight ?? 64).then((f) => setFilmstrips((m) => ({ ...m, [e.path]: f })), () => {});
        if (e.info.kind === "image") client.still(projectId, e.path, { frame: 0 }, 160).then((s) => setFilmstrips((m) => ({ ...m, [e.path]: { schema: "mosio.filmstrip/1", media: e.path, image: s.image, url: s.url, tile_width: s.width, tile_height: s.height, tiles: [{ x: 0, frame: 0, time_us: 0 }], decode_ms: s.decode_ms } })), () => {});
        if (e.info.audio) client.waveform(projectId, e.path, 480).then((w) => setPeaks((m) => ({ ...m, [e.path]: w })), () => {});
      }
      for (const c of p.captions ?? []) client.cues(projectId, c.src).then((cs) => setCues((m) => ({ ...m, [c.id]: cs })), () => {});
    } catch (e) {
      setError(String((e as Error).message ?? e));
    }
  }, [client, projectId, opts.filmstripHeight]);

  useEffect(() => {
    void refresh();
    client.jobs().then(setJobs, () => {});
  }, [refresh, client]);

  const tracks = useMemo<TimelineTrack[]>(() => {
    if (!project) return [];
    const fps = project.fps;
    const out: TimelineTrack[] = [];
    for (const c of project.captions ?? []) {
      out.push({
        id: `cc:${c.id}`,
        name: "Captions",
        kind: "captions",
        icon: "captions",
        clips: (cues[c.id] ?? []).map((q, i) => ({ id: `${c.id}#${i}`, name: q.text, kind: "caption" as const, start: Math.round((q.start_us * fps) / 1e6) + (c.offset_frames ?? 0), frames: Math.max(1, Math.round(((q.end_us - q.start_us) * fps) / 1e6)), note: `cue ${i}` })),
      });
    }
    if (project.scenes.length) {
      let at = 0;
      const clips = project.scenes.map((s, i) => {
        const tr = project.transitions?.find((t) => t.from === s.id && t.to === project.scenes[i + 1]?.id);
        const c = { id: `scene:${s.id}`, name: prettyStem(s.src), kind: "html" as const, start: at, frames: s.frames };
        at += s.frames - (tr?.frames ?? 0);
        return c;
      });
      out.push({ id: "html", name: "Motion", kind: "motion", icon: "motion", clips });
    }
    for (const t of project.tracks ?? []) {
      const video = t.kind === "video";
      out.push({
        id: t.id,
        name: trackName(t.id, video),
        kind: video ? "video" : "audio",
        icon: video ? (t.clips.some((c) => c.src.endsWith("artifact.json")) ? "render" : "footage") : /music|bed/i.test(t.id) ? "music" : "voice",
        muted: t.mute,
        solo: t.solo,
        compact: !video && /music|bed/i.test(t.id),
        clips: t.clips.map((c) => {
          const info = assets.find((a) => a.path === c.src)?.info;
          const span = clipSourceSpan(c, fps);
          const fs = filmstrips[c.src];
          const speed = Q.of(c.speed, new Q(1n)).toNumber();
          return {
            id: c.id,
            name: clipName(c as typeof c & { label?: string | null }, t.id, video),
            kind: c.src.endsWith("artifact.json") ? "sequence" : !video ? "audio" : info?.kind === "image" ? "image" : "video",
            start: c.start,
            frames: c.frames,
            sourceIn: span.in,
            sourceOut: span.out,
            filmstrip: fs?.url ? { url: fs.url, tileWidth: fs.tile_width, tileHeight: fs.tile_height, count: fs.tiles.length, durationUs: info?.kind === "image" ? 1 : (info?.duration_us ?? 1) } : undefined,
            peaks: peaks[c.src],
            muted: c.mute || (video && c.audio === false && false),
            speed: speed !== 1 ? speed : undefined,
            transitionFrames: c.transition?.frames,
            note: !video ? (c.gain_db ? `${c.gain_db > 0 ? "+" : ""}${c.gain_db} dB` : t.gain_db ? `track ${t.gain_db} dB` : undefined) : undefined,
          };
        }),
      });
    }
    return out;
  }, [project, assets, filmstrips, peaks, cues]);

  // only frame windows (`win:<a>-<b>`) draw on the cache lane; other units (scene runs) have no span and would be NaN
  const cache = useMemo(() => (plan?.units ?? []).map(parseCacheUnit).filter((u) => Number.isFinite(u.start) && Number.isFinite(u.end)).map((u) => (rendering[u.id] ? { ...u, status: "rendering" as const } : u)), [plan, rendering]);

  const edit = useCallback(
    async (e: MediaEdit) => {
      setBusy(true);
      try {
        const r = await client.edit(projectId, e);
        await refresh(); // the plan must reflect the edit before the UI reports what it invalidated
        setLastEdit(r);
        return r;
      } catch (err) {
        setError(String((err as Error).message ?? err));
        return null;
      } finally {
        setBusy(false);
      }
    },
    [client, projectId, refresh],
  );

  const render = useCallback(async () => {
    const j = await client.render(projectId);
    setJobs((js) => [...js.filter((x) => x.id !== j.id), j]);
    client.watch(j.id, (job) => {
      setJobs((js) => js.map((x) => (x.id === job.id ? job : x)));
      const u = job.progress?.unit;
      if (u?.startsWith("win:")) setRendering((m) => ({ ...m, [u]: true }));
      if (job.state !== "running") {
        setRendering({});
        void refresh();
      }
    });
  }, [client, projectId, refresh]);

  const cancel = useCallback(async (id: string) => {
    const j = await client.cancel(id);
    setJobs((js) => js.map((x) => (x.id === id ? { ...x, ...j } : x)));
  }, [client]);

  return { project, assets, plan, tracks, cache, jobs, filmstrips, error, busy, lastEdit, refresh, edit, render, cancel };
}

/**
 * Names people read on the timeline, not file names: a clip's own `label` when the project gives one; else its file
 * name without folder, extension or ordering number ("01-ward.html" → "Ward", "whoosh.wav" → "Whoosh"); a file named
 * after its track ("vo.wav" on the vo track) takes the track's name. The file stays in the clip's tooltip.
 */
const TRACK_NAMES: Record<string, string> = { vo: "Voice-over", voice: "Voice-over", voiceover: "Voice-over", narration: "Narration", music: "Music", bed: "Music", sfx: "Sound effects", fx: "Sound effects", footage: "Footage", video: "Footage", broll: "B-roll" };
export function trackName(id: string, video: boolean): string {
  const k = id.toLowerCase().replace(/[^a-z]/g, "");
  return TRACK_NAMES[k] ?? (titleCase(id.replace(/[-_]+/g, " ")) || (video ? "Video" : "Audio"));
}
export function prettyStem(src: string): string {
  const file = src.split("/").pop() ?? src;
  const stem = file.replace(/\.[a-z0-9]+$/i, "").replace(/^\d+[-_ .]+/, "").replace(/[-_]+/g, " ").trim();
  return titleCase(stem) || file;
}
function clipName(c: { src: string; label?: string | null }, trackId: string, video: boolean): string {
  if (typeof c.label === "string" && c.label.trim()) return c.label.trim();
  if (c.src.endsWith("artifact.json")) return `${prettyStem(c.src.split("/").slice(-2, -1)[0] ?? "")} · 3D sequence`;
  const stem = (c.src.split("/").pop() ?? "").replace(/\.[a-z0-9]+$/i, "").toLowerCase().replace(/[^a-z]/g, "");
  if (stem && stem === trackId.toLowerCase().replace(/[^a-z]/g, "")) return trackName(trackId, video);
  return prettyStem(c.src);
}
const titleCase = (x: string) => (x ? x[0]!.toUpperCase() + x.slice(1) : x);
