// Mock MediaClient for UI work without a Core. Deterministic, clearly synthetic: every image is a generated SVG,
// waveforms are a seeded pattern, renders progress on a timer. UIs must show `provenance === "mock"` visibly.
import type { AssetEntry, CompositedFrame, MediaClient, RenderJob } from "./client.ts";
import { MediaError } from "./client.ts";
import { type SceneDropped, type SceneRetargeted, SceneEditError, moveScene, retimeScene, sceneBlocks, sceneEditSummary, sceneProgramError } from "../../protocol/src/scene-edit.ts";
import { fpsRate } from "../../protocol/src/time.ts";
import type { Filmstrip, HybridPlan, MediaInfo, Peaks, Project } from "./types.ts";

const svg = (w: number, h: number, label: string, hue: number) =>
  `data:image/svg+xml;utf8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><defs><linearGradient id="g" x1="0" x2="1"><stop offset="0" stop-color="hsl(${hue} 45% 22%)"/><stop offset="1" stop-color="hsl(${hue + 40} 55% 40%)"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#g)"/><text x="8" y="${h - 10}" font-family="sans-serif" font-size="${Math.max(10, h / 8)}" fill="#fff8">${label}</text></svg>`,
  )}`;

const PROJECT: Project = {
  mosio: 0,
  name: "mock-project",
  width: 1080,
  height: 1920,
  fps: 30,
  assets: ["assets/phone.mp4", "assets/cam-a.mp4", "assets/voiceover.wav", "assets/music.wav", "assets/broken.mp4"],
  scenes: [{ id: "intro", src: "scenes/01-intro.html", frames: 300 }],
  tracks: [
    { id: "footage", kind: "video", clips: [{ id: "phone", src: "assets/phone.mp4", start: 0, frames: 150 }, { id: "cam", src: "assets/cam-a.mp4", start: 140, frames: 160, transition: { kind: "crossfade", frames: 10 } }] },
    { id: "vo", kind: "audio", clips: [{ id: "voiceover", src: "assets/voiceover.wav", start: 0, frames: 300 }] },
    { id: "music", kind: "audio", gain_db: -16, clips: [{ id: "bed", src: "assets/music.wav", start: 0, frames: 300, fade_out: 45 }] },
  ],
};

const info = (path: string, kind: MediaInfo["kind"], dur: number, w = 1920, h = 1080): MediaInfo => ({
  schema: "mosio.media-info/1",
  path,
  blake3: `mock-${path}`,
  size_bytes: 1_000_000,
  kind,
  container: kind === "audio" ? "wav" : "mov,mp4,m4a,3gp,3g2,mj2",
  duration_us: dur,
  video:
    kind === "audio"
      ? null
      : { stream: 0, codec: "h264", profile: "High", coded_width: w, coded_height: h, width: w, height: h, rotation: 0, pix_fmt: "yuv420p", alpha: false, decoder: null,
          time_base: { num: 1, den: 15360 }, r_frame_rate: { num: 30, den: 1 }, avg_frame_rate: { num: 30, den: 1 }, frames: Math.round(dur / 33333), keyframes: 5, max_gop_frames: 60,
          vfr: false, frame_duration_min_us: 33333, frame_duration_max_us: 33333, duration_us: dur, field_order: "progressive",
          color: { matrix: "bt709", primaries: "bt709", transfer: "bt709", range: "tv", assumed: false }, hdr: false, extradata_blake3: null, level: 40 },
  audio: { stream: kind === "audio" ? 0 : 1, codec: kind === "audio" ? "pcm_s16le" : "aac", sample_rate: 48000, channels: 2, channel_layout: "stereo", sample_fmt: "s16", start_us: 0, duration_us: dur },
  warnings: [],
});

export function createMockMediaClient(): MediaClient {
  // per client, so a scene edit in one mock does not leak into the next
  const project = structuredClone(PROJECT);
  const jobs = new Map<string, RenderJob>();
  const listeners = new Map<string, Set<(j: RenderJob) => void>>();
  const emit = (j: RenderJob) => listeners.get(j.id)?.forEach((f) => f({ ...j }));
  const assets: AssetEntry[] = [
    { path: "assets/phone.mp4", info: info("assets/phone.mp4", "video", 9_000_000, 1080, 1920), error: null, proxy: null },
    { path: "assets/cam-a.mp4", info: info("assets/cam-a.mp4", "video", 14_000_000), error: null, proxy: { path: "proxy/cam-a.mp4", url: "" } },
    { path: "assets/voiceover.wav", info: info("assets/voiceover.wav", "audio", 20_589_000), error: null, proxy: null },
    { path: "assets/music.wav", info: info("assets/music.wav", "audio", 24_000_000), error: null, proxy: null },
    { path: "assets/broken.mp4", info: null, error: { code: "E_MEDIA_CORRUPT", message: "broken.mp4 cannot be read: Invalid data found when processing input" }, proxy: null },
  ];
  return {
    provenance: "mock",
    capabilities: async () => ({ schema: "mosio.media-capabilities/1", mock: true }),
    projects: async () => [{ id: "mock", name: project.name }],
    project: async () => structuredClone(project),
    assets: async () => structuredClone(assets),
    probe: async (_id, path) => {
      const a = assets.find((x) => x.path === path);
      if (!a?.info) throw new MediaError(a?.error?.code ?? "E_MEDIA_MISSING", a?.error?.message ?? path);
      return a.info;
    },
    filmstrip: async (_id, path, count, height): Promise<Filmstrip> => {
      const tw = Math.round((height * 16) / 9);
      return { schema: "mosio.filmstrip/1", media: path, image: "", url: svg(tw * count, height, `mock filmstrip · ${path}`, 200), tile_width: tw, tile_height: height,
        tiles: Array.from({ length: count }, (_, k) => ({ x: k * tw, frame: k * 30, time_us: k * 1_000_000 })), decode_ms: 0 };
    },
    waveform: async (_id, path, spp): Promise<Peaks> => {
      const n = Math.ceil((20 * 48000) / spp);
      const data: number[] = [];
      for (let i = 0; i < n; i++) {
        const v = Math.round(Math.abs(Math.sin(i * 0.11) * Math.sin(i * 0.023)) * 20000) + 400;
        data.push(-v, v, -v, v);
      }
      return { version: 2, channels: 2, sample_rate: 48000, samples_per_pixel: spp, bits: 16, length: n, data, media: path, duration_us: 20_000_000 };
    },
    still: async (_id, path, at, width = 480) => ({ ok: true, frame: "frame" in at ? at.frame : 0, pts: 0, time_us: 0, image: "", url: svg(width, Math.round((width * 9) / 16), `mock still · ${path}`, 30), width, height: Math.round((width * 9) / 16), rgba_blake3: "mock", decode_ms: 0 }),
    frame: async (_id, frame): Promise<CompositedFrame> => ({ ok: true, frame, url: svg(540, 960, `mock frame ${frame}`, 220), exact: true, layers: [], ms: 0 }),
    plan: async (): Promise<HybridPlan> => ({ ok: true, mode: "hybrid", total_frames: 300, window_frames: 60, frames_to_composite: 60, frames_to_stream_copy: 0, frames_reused: 240, scene_runs: [{ scene: "intro", cached: true }],
      units: [0, 1, 2, 3, 4].map((i) => ({ id: `win:${String(i * 60).padStart(5, "0")}-${String(i * 60 + 60).padStart(5, "0")}`, status: i === 2 ? "miss" : "hit", path: i === 2 ? "composite" : "reuse", frames: 60, layers: ["video", "html"],
        requires: { chromium: true, decode: true, external_artifact: false, captions: false }, stream_copy: { eligible: false, why: "more than one layer (HTML, captions or several clips)" }, reason: i === 2 ? "layer cam changed" : "cached (identical layer stack)" })),
      clips: [] }),
    cues: async () => [{ start_us: 500_000, end_us: 3_900_000, text: "Mock caption one" }, { start_us: 4_400_000, end_us: 8_000_000, text: "Mock caption two" }],
    edit: async (_id, edit) => {
      if (edit.op !== "scene-move" && edit.op !== "scene-retime") return { ok: true, edited: { ...edit }, warnings: [], revision: { id: "mock", created: true } };
      // the Core's own model: one parser, one move rule, one validation (packages/protocol scene-edit.ts, pure)
      try {
        let { scenes, transitions } = { scenes: project.scenes, transitions: project.transitions ?? [] };
        const at = scenes.findIndex((x) => x.id === edit.scene);
        const old = scenes[at]?.frames ?? 0;
        let r: { changed: boolean; index?: [number, number]; frames?: [number, number]; retargeted_transitions?: SceneRetargeted[]; dropped_transitions?: SceneDropped[] };
        if (edit.op === "scene-move") {
          const m = moveScene(scenes, transitions, edit.scene, edit.index);
          ({ scenes, transitions } = m);
          r = { ...m, index: [at, edit.index] };
        } else {
          const m = retimeScene(scenes, edit.scene, edit.duration, fpsRate(project.fps));
          scenes = m.scenes;
          r = { changed: m.changed, frames: [old, scenes[at]!.frames] };
        }
        const bad = sceneProgramError(scenes, transitions);
        if (bad) throw new SceneEditError(bad.slice(0, bad.indexOf(":")), bad.slice(bad.indexOf(":") + 2));
        project.scenes = scenes;
        project.transitions = transitions;
        return { ok: true, edited: sceneEditSummary(edit.op, edit.scene, r), scenes: sceneBlocks(scenes, transitions), warnings: [], revision: r.changed ? { id: "mock", created: true } : (null as never) };
      } catch (e) {
        if (e instanceof SceneEditError) throw new MediaError(e.code, e.message.replace(/^[A-Z_]+: /, ""));
        throw e;
      }
    },
    proxy: async (_id, path) => ({ proxy: `proxy/${path}`, url: "", ms: 0 }),
    bench: async () => {
      throw new MediaError("E_UNSUPPORTED", "decode benchmarks need the live Core");
    },
    async render(id) {
      const job: RenderJob = { id: `mock-${jobs.size + 1}`, project: id, state: "running", started_ms: Date.now(), progress: null, result: null, error: null, output_url: null };
      jobs.set(job.id, job);
      let done = 0;
      const t = setInterval(() => {
        if (job.state !== "running") return clearInterval(t);
        done += 30;
        job.progress = { event: "progress", stage: done >= 300 ? "done" : "composite", unit: `win:${String(Math.floor(done / 60) * 60).padStart(5, "0")}`, frames_done: Math.min(done, 300), frames_total: 300, elapsed_ms: Date.now() - job.started_ms };
        if (done >= 300) {
          job.state = "done";
          clearInterval(t);
        }
        emit(job);
      }, 250);
      return { ...job };
    },
    jobs: async () => [...jobs.values()].map((j) => ({ ...j })),
    async cancel(jobId) {
      const j = jobs.get(jobId);
      if (!j) throw new MediaError("E_NOT_FOUND", jobId);
      if (j.state === "running") {
        j.state = "cancelled";
        j.error = { code: "E_CANCELLED", error: "render cancelled; finished units are cached, re-run to resume" };
        emit(j);
      }
      return { ...j };
    },
    watch(jobId, on) {
      if (!listeners.has(jobId)) listeners.set(jobId, new Set());
      listeners.get(jobId)!.add(on);
      return () => listeners.get(jobId)?.delete(on);
    },
  };
}
