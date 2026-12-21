/**
 * Mock engine: a functional in-memory runtime implementing the protocol for development and tests.
 * It is NOT the Core. It never claims Core behaviour: capabilities.runtime.kind = "mock", exact frames are
 * SVG renders of the deterministic mock scene model, and render jobs produce no media.
 */
import {
  MosioError,
  PROTOCOL_VERSION,
  changeSetFromCoreDiff,
  deriveTimeline,
  layoutTimeline,
  resolveFrame,
  snapshotFromManifest,
  type CapabilitiesData,
  type CoreManifest,
  type FeatureName,
  type MethodResult,
  type NoteData,
  type RevisionInfoData,
  SceneEditError,
  moveScene,
  retimeScene,
  sceneBlocks,
  sceneEditSummary,
  sceneProgramError,
  manifestRate,
} from "@mosio/protocol";
import type { Engine, MethodHandlers } from "../server.ts";
import { SRCDOC_CSP, injectPreviewScripts } from "../preview-agent.ts";
import { sceneSeed } from "../scene-seed.ts";
import { mockLib, mockSceneHtml } from "./scene-lib.ts";

export interface MockRevision {
  id: string;
  parent: string | null;
  message: string;
  created_unix: number;
  status: RevisionInfoData["status"];
  author: RevisionInfoData["author"];
  /** per-scene model params (e.g. captionY) */
  params: Record<string, Record<string, unknown>>;
  /** scene order and durations at this revision (absent in revisions made before a scene edit: params only) */
  layout?: { scenes: CoreManifest["scenes"]; transitions: NonNullable<CoreManifest["transitions"]> };
}

export interface MockProject {
  id: string;
  manifest: CoreManifest;
  mode: Record<string, "svg" | "canvas" | "broken-script" | "never-ready">;
  revisions: MockRevision[];
  head: string;
  /** working-tree params (edits land here until committed) */
  working: Record<string, Record<string, unknown>>;
}

export interface MockOptions {
  /** Core page runtime source (crates/mosio/src/runtime.js) injected into live documents */
  runtimeJs: string;
  inspectorJs?: string;
  unidentifiedJs?: string;
  /** simulated renderer latency for exact frames, ms */
  exactLatencyMs?: number;
  /** media URLs for proxy/export playback, e.g. generated fixture files; absent = feature unsupported */
  media?: Partial<Record<"proxy" | "export", { url: string; mime: string; has_audio: boolean }>>;
  /** override projects (default: built-in fixtures) */
  projects?: MockProject[];
  barrierTimeoutMs?: number;
}

const T0 = 1_795_000_000;

export function builtinProjects(): MockProject[] {
  const ac: CoreManifest = {
    mosio: 0, name: "AC 16°C — salah kaprah", width: 1080, height: 1920, fps: 30, seed: 7, background: "#0b1626",
    scenes: [
      { id: "hook", src: "scenes/hook.html", frames: 120 },
      { id: "kompresor", src: "scenes/kompresor.html", frames: 210 },
      { id: "aturan", src: "scenes/aturan.html", frames: 120 },
    ],
    transitions: [],
    audio: [{ id: "voice", src: "assets/audio/voice-take-03.wav", start_frame: 0, gain_db: 0 }],
    assets: ["assets/audio/voice-take-03.wav"],
  };
  const base = { hook: { captionY: 1560, captionSize: 56 }, kompresor: { captionY: 1560, captionSize: 56 }, aturan: { captionY: 1560, captionSize: 56 } };
  const v14 = { hook: { captionY: 1480, captionSize: 52 }, kompresor: { captionY: 1480, captionSize: 52 }, aturan: { captionY: 1432, captionSize: 52 } };
  const rev = (id: string, parent: string | null, message: string, status: MockRevision["status"], kind: "user" | "agent", params: MockRevision["params"], dt: number): MockRevision => ({
    id, parent, message, status, author: { kind, name: kind === "agent" ? "Agent R-007" : "MS" }, params: structuredClone(params), created_unix: T0 + dt,
  });
  const landscape: CoreManifest = {
    mosio: 0, name: "Promo landscape", width: 1920, height: 1080, fps: 30, seed: 1, background: "#0a0a0f",
    scenes: [ { id: "title", src: "scenes/title.html", frames: 90 }, { id: "bars", src: "scenes/bars.html", frames: 120 } ],
    transitions: [{ from: "title", to: "bars", kind: "crossfade", frames: 15 }],
  };
  return [
    {
      id: "mock:ac-16c",
      manifest: ac,
      mode: { hook: "svg", kompresor: "svg", aturan: "svg" },
      revisions: [
        rev("v12", null, "Add HUD suhu to scene 02", "historical", "agent", base, 0),
        rev("v13", "v12", "Trim ac-outdoor-unit.mp4", "approved", "user", base, 600),
        rev("v14", "v13", "Move captions into Reels safe zone", "proposed", "agent", v14, 1200),
      ],
      head: "v14",
      working: structuredClone(v14),
    },
    {
      id: "mock:promo-landscape",
      manifest: landscape,
      mode: { title: "svg", bars: "svg" },
      revisions: [rev("r1", null, "initial", "working", "user", { title: {}, bars: {} }, 0)],
      head: "r1",
      working: { title: {}, bars: {} },
    },
    {
      id: "mock:long-10min",
      manifest: { mosio: 0, name: "Long 10 min", width: 1920, height: 1080, fps: 30, background: "#0a0a0f", scenes: [{ id: "counter", src: "scenes/counter.html", frames: 18000 }] },
      mode: { counter: "svg" },
      revisions: [rev("l1", null, "initial", "working", "user", { counter: { total: 18000 } }, 0)],
      head: "l1",
      working: { counter: { total: 18000 } },
    },
    {
      id: "mock:opaque-canvas",
      manifest: { mosio: 0, name: "Opaque canvas", width: 1080, height: 1080, fps: 30, background: "#0a0a0f", scenes: [{ id: "canvas", src: "scenes/canvas.html", frames: 300 }] },
      mode: { canvas: "canvas" },
      revisions: [rev("c1", null, "initial", "working", "user", { canvas: {} }, 0)],
      head: "c1",
      working: { canvas: {} },
    },
    {
      id: "mock:invalid",
      manifest: {
        mosio: 0, name: "Invalid compositions", width: 1280, height: 720, fps: 30,
        scenes: [ { id: "throws", src: "scenes/throws.html", frames: 60 }, { id: "stuck", src: "scenes/stuck.html", frames: 60 } ],
      },
      mode: { throws: "broken-script", stuck: "never-ready" },
      revisions: [rev("i1", null, "initial", "working", "user", { throws: {}, stuck: {} }, 0)],
      head: "i1",
      working: { throws: {}, stuck: {} },
    },
  ];
}

const ALL: FeatureName[] = [
  "project.snapshot", "project.check", "timeline.get", "assets.list", "preview.live", "preview.frame", "preview.stills", "preview.board",
  "inspection.run", "revisions.log", "revisions.diff", "revisions.commit", "revisions.rollback", "revisions.status",
  "edit.text", "edit.style", "render.plan", "render.start", "render.cancel", "render.progress", "events.project_changed",
  "events.resume", "mutations.conflict_detection", "notes.read", "notes.write",
];

export class MockEngine implements Engine {
  readonly projects = new Map<string, MockProject>();
  private jobs = new Map<string, MethodResult<"render.start"> & { timer?: ReturnType<typeof setInterval> }>();
  private nonceCounter = 0;
  /** review notes per project (in memory; the Core keeps them in review/notes.json) */
  private notes = new Map<string, NoteData[]>();
  emit: (e: Parameters<import("../server.ts").RuntimeServer["emit"]>[0]) => void = () => {};
  constructor(private o: MockOptions) {
    for (const p of o.projects ?? builtinProjects()) this.projects.set(p.id, p);
  }

  capabilities(): CapabilitiesData {
    const features = Object.fromEntries(ALL.map((f) => [f, { supported: true, provisional: false }])) as CapabilitiesData["features"];
    features["preview.media_proxy"] = this.o.media?.proxy ? { supported: true, provisional: false } : { supported: false, note: "no proxy media configured for the mock", provisional: false };
    features["preview.live_video_seek"] = { supported: false, note: "mock scenes have no video elements", provisional: false };
    features["preview.inline_media_proxy"] = { supported: false, note: "the mock serves no media", provisional: false };
    features["preview.final_export"] = this.o.media?.export ? { supported: true, provisional: false } : { supported: false, note: "no export media configured for the mock", provisional: false };
    features["media.clips"] = { supported: true, note: "mock: scenes[] only", provisional: false };
    features["media.edit"] = { supported: true, note: "mock: scene-move and scene-retime only", provisional: false };
    features["media.scene_edit"] = { supported: true, provisional: false };
    features["notes.write"] = { supported: true, note: "in memory: no capture image and no element resolution (the Core adds both)", provisional: false };
    features["edit.asset"] = { supported: false, note: "mock has no asset bytes", provisional: false };
    features["render.start"] = { supported: true, note: "simulated job: progress events only, no media is produced", provisional: false };
    features["mutations.conflict_detection"] = { supported: true, level: "full", provisional: false, note: "mock: single-threaded, HEAD + tree check and write are atomic" };
    return { protocol_version: PROTOCOL_VERSION, runtime: { kind: "mock", name: "@mosio/runtime mock", version: "0.1.0", core_commit: null }, features };
  }

  /** working-tree token of the mock (content = working params) */
  treeToken(p: MockProject) {
    let h = 2166136261;
    for (const ch of JSON.stringify([p.working, p.manifest.scenes, p.manifest.transitions ?? []])) h = Math.imul(h ^ ch.charCodeAt(0), 16777619) >>> 0;
    return `t1:mock-${h.toString(16)}`;
  }

  /** base checks; the mock is single-threaded, so check + write are atomic here */
  private guard(p: MockProject, ctx: { baseRevision?: string | null; baseTree?: string | null }) {
    if (ctx.baseRevision && ctx.baseRevision !== p.head) {
      throw new MosioError("E_REVISION_CONFLICT", `base revision ${ctx.baseRevision} is not HEAD (${p.head})`, { details: { kind: "revision", base: ctx.baseRevision, current: p.head } });
    }
    const tree = this.treeToken(p);
    if (ctx.baseTree && ctx.baseTree !== tree) {
      throw new MosioError("E_REVISION_CONFLICT", "the working tree changed since the client's snapshot", { details: { kind: "tree", base: ctx.baseTree, current: tree } });
    }
  }

  project(id: string): MockProject {
    const p = this.projects.get(id);
    if (!p) throw new MosioError("E_NOT_FOUND", `no project ${id}`);
    return p;
  }

  private params(p: MockProject, revisionId: string | null, scene: string): Record<string, unknown> {
    const src = revisionId ? this.rev(p, revisionId).params : p.working;
    return { width: p.manifest.width, height: p.manifest.height, background: p.manifest.background, ...(src[scene] ?? {}) };
  }

  private layout(p: MockProject): NonNullable<MockRevision["layout"]> {
    return { scenes: structuredClone(p.manifest.scenes), transitions: structuredClone(p.manifest.transitions ?? []) };
  }

  private rev(p: MockProject, id: string) {
    const r = p.revisions.find((x) => x.id === id);
    if (!r) throw new MosioError("E_NOT_FOUND", `no revision ${id}`);
    return r;
  }

  private info(p: MockProject, r: MockRevision): RevisionInfoData {
    return { id: r.id, parent: r.parent, message: r.message, created_unix: r.created_unix, status: r.status, status_source: "runtime", author: r.author, head: r.id === p.head };
  }

  private snapshot(p: MockProject, seq: number) {
    const dirty = JSON.stringify(p.working) !== JSON.stringify(this.rev(p, p.head).params);
    return { ...snapshotFromManifest(p.manifest, { projectId: p.id, revisionId: p.head, dirty, seq }), tree: this.treeToken(p) };
  }

  private sceneOf(p: MockProject, id: string) {
    const s = p.manifest.scenes.find((x) => x.id === id);
    if (!s) throw new MosioError("E_UNKNOWN_SCENE", `no scene ${id}`);
    return s;
  }

  private delay(ms: number, signal: AbortSignal) {
    return new Promise<void>((res, rej) => {
      const t = setTimeout(res, ms);
      signal.addEventListener("abort", () => (clearTimeout(t), rej(signal.reason)), { once: true });
    });
  }

  private frameResult(p: MockProject, scene: string, frame: number, revisionId: string | null, elapsed: number): MethodResult<"preview.frame"> {
    const prm = this.params(p, revisionId, scene);
    const svg = mockLib().svg(scene, frame, prm);
    return {
      scene_id: scene, frame, revision_id: revisionId,
      image_url: "data:image/svg+xml;base64," + btoa(unescape(encodeURIComponent(svg))),
      width: p.manifest.width, height: p.manifest.height,
      boxes: mockLib().boxes(scene, frame, prm),
      exact: false, // mock frames are deterministic but NOT produced by the Core renderer
      renderer_fingerprint: "mock-svg-1",
      elapsed_ms: elapsed,
    };
  }

  private note(p: MockProject, id: string): NoteData {
    const n = this.notes.get(p.id)?.find((x) => x.id === id);
    if (!n) throw new MosioError("E_NOTE_NOT_FOUND", `no note ${id}`);
    return n;
  }

  /** a note write records a revision with the same content (notes are not scene params) */
  private noteRevision(p: MockProject, note: NoteData, message: string) {
    const head = this.rev(p, p.head);
    const r: MockRevision = { id: `w${p.revisions.length + 1}-${Date.now().toString(36)}`, parent: p.head, message, created_unix: Math.floor(Date.now() / 1000), status: "working", author: { kind: "user" }, params: structuredClone(head.params) };
    for (const x of p.revisions) if (x.status === "working") x.status = "historical";
    p.revisions.push(r);
    p.head = r.id;
    const info = this.info(p, r);
    this.emit({ type: "revision.created", project_id: p.id, revision: info });
    this.emit({ type: "revision.head_moved", project_id: p.id, revision_id: r.id });
    return { note: structuredClone(note), revision: { ...info, tree: this.treeToken(p) }, tree: this.treeToken(p) };
  }

  /** element id → [scene, param overrides] for edit.* on the mock captions */
  private editTarget(p: MockProject, elementId: string) {
    const scene = elementId.split("/")[0]!;
    this.sceneOf(p, scene);
    return scene;
  }

  handlers: MethodHandlers = {
    "project.list": () => [...this.projects.values()].map((p) => ({ project_id: p.id, name: p.manifest.name })),
    "project.snapshot": ({ project_id }, ctx) => this.snapshot(this.project(project_id), ctx.lastSeq),
    "project.check": ({ project_id }) => {
      const p = this.project(project_id);
      const findings = Object.entries(p.mode).filter(([, m]) => m === "broken-script" || m === "never-ready").map(([scene, m]) => ({
        code: m === "broken-script" ? "E_SCENE_SCRIPT_ERROR" : "E_BARRIER_TIMEOUT",
        severity: "error" as const,
        detail: m === "broken-script" ? "scene script throws on load" : "delayFrame(\"never\") is never resolved",
        scene_id: scene,
        fix: m === "broken-script" ? "fix the exception in the scene script" : "call done() on the handle",
      }));
      return { ok: findings.length === 0, findings };
    },
    "timeline.get": ({ project_id }) => deriveTimeline(this.snapshot(this.project(project_id), 0)),
    "assets.list": ({ project_id }) => this.snapshot(this.project(project_id), 0).assets,
    "preview.live": ({ project_id, scene_id, revision_id }) => {
      const p = this.project(project_id);
      this.sceneOf(p, scene_id);
      const mode = p.mode[scene_id] ?? "svg";
      const nonce = `n${Date.now().toString(36)}${(this.nonceCounter++).toString(36)}`.padEnd(10, "x");
      const extra = mode === "broken-script" ? "throw new Error('mock scene failure: undefined is not a function');" : mode === "never-ready" ? "__mosio.delayFrame('never');" : "";
      const html = mockSceneHtml(scene_id, this.params(p, revision_id, scene_id), mode === "canvas" ? "canvas" : "svg", extra);
      const timeout = this.o.barrierTimeoutMs ?? 3000;
      const seed = sceneSeed(p.manifest.seed ?? 0, scene_id);
      const srcdoc = injectPreviewScripts(html, { runtimeJs: this.o.runtimeJs, inspectorJs: this.o.inspectorJs, unidentifiedJs: this.o.unidentifiedJs, fps: p.manifest.fps, seed, width: p.manifest.width, height: p.manifest.height, timeoutMs: timeout, nonce, csp: SRCDOC_CSP });
      return { scene_id, url: `about:srcdoc#mosio-nonce=${nonce}`, origin: "null", srcdoc, config: { fps: p.manifest.fps, seed, timeout_ms: timeout }, revision_id };
    },
    "preview.frame": async ({ project_id, scene_id, frame, revision_id }, ctx) => {
      const p = this.project(project_id);
      const s = this.sceneOf(p, scene_id);
      if (frame >= s.frames) throw new MosioError("E_FRAME_RANGE", `frame ${frame} outside 0..${s.frames}`);
      const mode = p.mode[scene_id];
      if (mode === "broken-script" || mode === "never-ready") throw new MosioError(mode === "broken-script" ? "E_SCENE_SCRIPT_ERROR" : "E_BARRIER_TIMEOUT", `scene ${scene_id} cannot render`);
      const t0 = performance.now();
      await this.delay(this.o.exactLatencyMs ?? 80, ctx.signal);
      return this.frameResult(p, scene_id, frame, revision_id, performance.now() - t0);
    },
    "preview.stills": async ({ project_id, scene_id, frames, revision_id }, ctx) => {
      const p = this.project(project_id);
      const s = this.sceneOf(p, scene_id);
      const t0 = performance.now();
      await this.delay((this.o.exactLatencyMs ?? 80) + frames.length * 10, ctx.signal);
      const stills = frames.filter((f) => f < s.frames).map((f) => this.frameResult(p, scene_id, f, revision_id, performance.now() - t0));
      return { stills, contact_sheet_url: null };
    },
    "preview.board": async ({ project_id, shots, revision_id, request_id }, ctx) => {
      const p = this.project(project_id);
      const t0 = performance.now();
      const n = shots.reduce((a, x) => a + x.frames.length, 0);
      await this.delay((this.o.exactLatencyMs ?? 80) + n * 10, ctx.signal);
      const stills: MethodResult<"preview.frame">[] = [];
      for (const sh of shots) {
        const s = this.sceneOf(p, sh.scene_id);
        for (const f of sh.frames.filter((x) => x < s.frames)) {
          const still = this.frameResult(p, sh.scene_id, f, revision_id, performance.now() - t0);
          stills.push(still);
          this.emit({ type: "preview.still", project_id, request_id: request_id ?? null, still, done: stills.length, total: n });
        }
      }
      return { stills };
    },
    "preview.media": ({ role }) => {
      const m = this.o.media?.[role];
      if (!m) throw new MosioError("E_UNSUPPORTED", `no ${role} media in the mock`);
      return { role, url: m.url, mime: m.mime, rate: { num: 30, den: 1 }, total_frames: 300, revision_id: null, has_audio: m.has_audio };
    },
    "inspection.run": async ({ project_id, scene_id }, ctx) => {
      const p = this.project(project_id);
      await this.delay(this.o.exactLatencyMs ?? 80, ctx.signal);
      const scenes = p.manifest.scenes.filter((s) => !scene_id || s.id === scene_id);
      const findings: MethodResult<"inspection.run">["findings"] = [];
      const stills: MethodResult<"inspection.run">["stills"] = [];
      for (const s of scenes) {
        const mid = Math.floor(s.frames / 2);
        const prm = this.params(p, null, s.id);
        const boxes = mockLib().boxes(s.id, mid, prm);
        stills.push({ scene_id: s.id, frame: mid, image: this.frameResult(p, s.id, mid, null, 0).image_url, boxes });
        // the same measured check the Studio shows: captions inside the Reels unsafe band
        for (const b of boxes) if (b.id.includes("caption") && b.rect.y + b.rect.height > p.manifest.height * (1 - 77 / 560)) {
          findings.push({ code: "W_UNSAFE_ZONE", severity: "warning", detail: `${b.id} overlaps the bottom unsafe band`, fix: "raise it above the band", scene_id: s.id, element_id: b.id, frame: mid });
        }
      }
      return { ok: true, errors: 0, warnings: findings.length, findings, stills, contact_sheet: null };
    },
    "revisions.log": ({ project_id }) => {
      const p = this.project(project_id);
      return [...p.revisions].reverse().map((r) => this.info(p, r));
    },
    "revisions.diff": ({ project_id, from, to }) => {
      const p = this.project(project_id);
      const a = this.rev(p, from);
      const b = this.rev(p, to);
      const changes: { file: string; kind: string; id?: string; pointer?: string; before?: unknown; after?: unknown }[] = [];
      for (const s of p.manifest.scenes) {
        const pa = a.params[s.id] ?? {};
        const pb = b.params[s.id] ?? {};
        for (const k of new Set([...Object.keys(pa), ...Object.keys(pb)])) {
          if (JSON.stringify(pa[k]) === JSON.stringify(pb[k])) continue;
          // the element these params drive (mock captions): the id the boxes report, so UIs can locate it
          const el = mockLib().boxes(s.id, 0, this.params(p, to, s.id)).find((bx) => bx.id.includes("caption"))?.id ?? `${s.id}/caption`;
          changes.push({ file: s.src, kind: "element_changed", id: el, pointer: k, before: pa[k], after: pb[k] });
        }
      }
      return changeSetFromCoreDiff({ from, to, changes }, this.snapshot(p, 0));
    },
    "revisions.commit": ({ project_id, message }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const r: MockRevision = { id: `w${p.revisions.length + 1}-${Date.now().toString(36)}`, parent: p.head, message, created_unix: Math.floor(Date.now() / 1000), status: "working", author: { kind: "user" }, params: structuredClone(p.working), layout: this.layout(p) };
      for (const x of p.revisions) if (x.status === "working") x.status = "historical";
      p.revisions.push(r);
      p.head = r.id;
      const info = this.info(p, r);
      this.emit({ type: "revision.created", project_id, revision: info });
      return { ...info, tree: this.treeToken(p) };
    },
    "revisions.rollback": ({ project_id, revision_id }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const target = this.rev(p, revision_id);
      // like the Core (C-04 v2): a rollback is a new revision holding the target's content, on top of HEAD
      const r: MockRevision = { id: `w${p.revisions.length + 1}-${Date.now().toString(36)}`, parent: p.head, message: `rollback to ${target.id}`, created_unix: Math.floor(Date.now() / 1000), status: "working", author: { kind: "user" }, params: structuredClone(target.params), layout: target.layout && structuredClone(target.layout) };
      for (const x of p.revisions) if (x.status === "working") x.status = "historical";
      p.revisions.push(r);
      p.working = structuredClone(r.params);
      if (r.layout) {
        p.manifest.scenes = structuredClone(r.layout.scenes);
        p.manifest.transitions = structuredClone(r.layout.transitions);
      }
      p.head = r.id;
      this.emit({ type: "revision.head_moved", project_id, revision_id: r.id });
      this.emit({ type: "project.changed", project_id, files: p.manifest.scenes.map((s) => s.src), revision_id: r.id });
      return { ...this.info(p, r), tree: this.treeToken(p) };
    },
    "revisions.set_status": ({ project_id, revision_id, status }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, { baseRevision: ctx.baseRevision });
      const r = this.rev(p, revision_id);
      r.status = status;
      r.author = r.author;
      return this.info(p, r);
    },
    "media.clips": ({ project_id }) => {
      const p = this.project(project_id);
      return { scenes: sceneBlocks(p.manifest.scenes, p.manifest.transitions ?? []) };
    },
    // the mock edits scene order and length only (the other media ops need decoded footage), with the Core's rules
    "media.edit": ({ project_id, edit }, ctx) => {
      const p = this.project(project_id);
      if (edit.op !== "scene-move" && edit.op !== "scene-retime") throw new MosioError("E_UNSUPPORTED", `the mock runtime has no footage: ${edit.op} needs the Core`);
      if (!ctx.baseTree && !ctx.baseRevision) throw new MosioError("E_BAD_REQUEST", `media.edit ${edit.op} needs base_tree or base_revision`, { fix: "send the tree token (or revision id) of the snapshot you read" });
      this.guard(p, ctx);
      try {
        let scenes = p.manifest.scenes;
        let transitions = p.manifest.transitions ?? [];
        let changed: boolean;
        let summary: ReturnType<typeof sceneEditSummary>;
        if (edit.op === "scene-move") {
          const from = scenes.findIndex((x) => x.id === edit.scene);
          const m = moveScene(scenes, transitions, edit.scene, edit.index);
          ({ scenes, transitions, changed } = m);
          summary = sceneEditSummary(edit.op, edit.scene, { ...m, index: [from, edit.index] });
        } else {
          const old = scenes.find((x) => x.id === edit.scene)?.frames ?? 0;
          const m = retimeScene(scenes, edit.scene, edit.duration, manifestRate(p.manifest.rate ?? p.manifest.fps));
          ({ scenes, changed } = m);
          summary = sceneEditSummary(edit.op, edit.scene, { ...m, frames: [old, scenes.find((x) => x.id === edit.scene)!.frames] });
        }
        const bad = sceneProgramError(scenes, transitions);
        if (bad) throw new SceneEditError(bad.slice(0, bad.indexOf(":")), bad.slice(bad.indexOf(":") + 2));
        const blocks = sceneBlocks(scenes, transitions);
        if (!changed) return { ok: true, edited: summary, scenes: blocks, revision: null, tree: this.treeToken(p) };
        p.manifest.scenes = scenes;
        p.manifest.transitions = transitions;
        const r: MockRevision = { id: `w${p.revisions.length + 1}-${Date.now().toString(36)}`, parent: p.head, message: `${edit.op} ${edit.scene}`, created_unix: Math.floor(Date.now() / 1000), status: "working", author: { kind: "user" }, params: structuredClone(p.working), layout: this.layout(p) };
        for (const x of p.revisions) if (x.status === "working") x.status = "historical";
        p.revisions.push(r);
        p.head = r.id;
        this.emit({ type: "revision.created", project_id, revision: this.info(p, r) });
        this.emit({ type: "project.changed", project_id, files: [], revision_id: r.id });
        return { ok: true, edited: summary, scenes: blocks, revision: { id: r.id, created: true }, tree: this.treeToken(p) };
      } catch (e) {
        if (e instanceof SceneEditError) throw new MosioError(e.code, e.message.replace(/^[A-Z_]+: /, ""));
        throw e;
      }
    },
    "edit.text_runs": ({ project_id, element_id }) => {
      const p = this.project(project_id);
      const scene = this.editTarget(p, element_id);
      const text = String((p.working[scene] as { headline?: unknown } | undefined)?.headline ?? "");
      return { element_id, has_children: false, editable: true, runs: [{ kind: "text", text }], text };
    },
    "edit.text": ({ project_id, element_id, text, runs }, ctx) => {
      if ((text === undefined) === (runs === undefined)) throw new MosioError("E_EDIT_TEXT", "give either text or runs");
      const p = this.project(project_id);
      this.guard(p, ctx);
      const scene = this.editTarget(p, element_id);
      const headline = text ?? (runs ?? []).join("");
      p.working[scene] = { ...p.working[scene], headline };
      this.emit({ type: "project.changed", project_id, files: [this.sceneOf(p, scene).src], revision_id: null });
      return { files: [this.sceneOf(p, scene).src], element_id, affected_scenes: [scene], tree: this.treeToken(p) };
    },
    "edit.style": ({ project_id, element_id, prop, value }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const scene = this.editTarget(p, element_id);
      const n = parseFloat(value);
      if (!Number.isFinite(n)) throw new MosioError("E_EDIT_STYLE", "mock supports numeric top/font-size only");
      const key = prop === "top" ? "captionY" : prop === "font-size" ? "captionSize" : null;
      if (!key) throw new MosioError("E_EDIT_STYLE", `mock supports top and font-size, not ${prop}`);
      p.working[scene] = { ...p.working[scene], [key]: n };
      this.emit({ type: "project.changed", project_id, files: [this.sceneOf(p, scene).src], revision_id: null });
      return { files: [this.sceneOf(p, scene).src], element_id, affected_scenes: [scene], tree: this.treeToken(p) };
    },
    "notes.list": ({ project_id, status }) => {
      const all = this.notes.get(this.project(project_id).id) ?? [];
      const count = (s: string) => all.filter((n) => n.status === s).length;
      const shown = all.filter((n) => status === "all" || n.status === status).sort((a, b) => Number(a.status !== "open") - Number(b.status !== "open") || a.time.frame - b.time.frame);
      return { counts: { open: count("open"), resolved: count("resolved"), "wont-fix": count("wont-fix") }, notes: shown };
    },
    "notes.get": ({ project_id, id }) => {
      const p = this.project(project_id);
      return { note: this.note(p, id), source: null, changed_since_note: false, head: p.head, capture_url: null };
    },
    "notes.add": ({ project_id, frame, end_frame, shape, text, label, kind, drawings }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const snap = this.snapshot(p, 0);
      const total = snap.composition.total_frames;
      if (frame >= total || (end_frame !== undefined && end_frame > total)) throw new MosioError("E_NOTE_TIME", `frame ${frame} is outside the video (${total} frames)`);
      const layer = resolveFrame(layoutTimeline(snap.scenes, snap.transitions, total), frame).layers.at(-1);
      const list = this.notes.get(p.id) ?? [];
      const at = new Date().toISOString();
      const rate = snap.composition.rate;
      const sec = (f: number) => Math.round((f * rate.den * 1e6) / rate.num) / 1e6;
      const note: NoteData = {
        id: `n${Math.max(0, ...list.map((n) => Number(n.id.slice(1)))) + 1}`, created: at, updated: at, author: { kind: "human", id: "studio" },
        revision: { id: p.head, tree: this.treeToken(p) },
        time: { fps: rate, frame, time_s: sec(frame), ...(end_frame !== undefined ? { end_frame, end_time_s: sec(end_frame) } : {}) },
        ...(layer ? { scene: { id: layer.sceneId, frame: layer.localFrame } } : {}), ...(shape ? { shape } : {}),
        text, replies: [], status: "open", ...(label ? { label } : {}), ...(kind ? { kind } : {}), ...(drawings?.length ? { drawings } : {}),
      };
      this.notes.set(p.id, [...list, note]);
      return this.noteRevision(p, note, `notes: add ${note.id}`);
    },
    "notes.reply": ({ project_id, id, text }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const n = this.note(p, id);
      n.replies.push({ id: `r${n.replies.length + 1}`, created: new Date().toISOString(), author: { kind: "human", id: "studio" }, text });
      n.updated = new Date().toISOString();
      return this.noteRevision(p, n, `notes: reply ${id}`);
    },
    "notes.resolve": ({ project_id, id, revision_id, status, text }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const rev = revision_id === "HEAD" ? p.head : p.revisions.find((x) => x.id === revision_id)?.id;
      if (!rev) throw new MosioError("E_NOTE_REVISION", `${revision_id} is not a revision of this project`);
      const n = this.note(p, id);
      if (n.status !== "open") throw new MosioError("E_NOTE_CLOSED", `note ${id} is already ${n.status}`);
      const at = new Date().toISOString();
      if (text) n.replies.push({ id: `r${n.replies.length + 1}`, created: at, author: { kind: "human", id: "studio" }, text });
      n.status = status;
      n.resolution = { revision: rev, by: { kind: "human", id: "studio" }, at };
      n.updated = at;
      return this.noteRevision(p, n, `notes: ${status} ${id}`);
    },
    "notes.reopen": ({ project_id, id }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const n = this.note(p, id);
      if (n.status === "open") throw new MosioError("E_NOTE_OPEN", `note ${id} is already open`);
      n.status = "open";
      delete n.resolution;
      n.updated = new Date().toISOString();
      return this.noteRevision(p, n, `notes: reopen ${id}`);
    },
    "notes.delete": ({ project_id, id }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const n = this.note(p, id);
      if (n.author.kind !== "human") throw new MosioError("E_NOTE_DELETE", `note ${id} was written by ${n.author.kind}, only a note a person wrote can be deleted`);
      if (n.replies.some((r) => r.author.kind === "agent")) throw new MosioError("E_NOTE_DELETE", `note ${id} has an answer from an agent, so it stays`);
      this.notes.set(p.id, (this.notes.get(p.id) ?? []).filter((x) => x.id !== id));
      return this.noteRevision(p, n, `notes: delete ${id}`);
    },
    "notes.restore": ({ project_id, note }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const list = this.notes.get(p.id) ?? [];
      if (list.some((x) => x.id === note.id)) throw new MosioError("E_NOTE_EXISTS", `there is already a note ${note.id}`);
      this.notes.set(p.id, [...list, note]);
      return this.noteRevision(p, note, `notes: restore ${note.id}`);
    },
    "render.plan": ({ project_id }) => {
      const p = this.project(project_id);
      const total = this.snapshot(p, 0).composition.total_frames;
      return { total_frames: total, frames_to_render: total, units: p.manifest.scenes.map((s) => ({ id: `body:${s.id}`, status: "miss", frames: s.frames, reason: "mock: no cache" })), opaque_scenes: [] };
    },
    "render.start": ({ project_id, preset }, ctx) => {
      const p = this.project(project_id);
      this.guard(p, ctx);
      const total = this.snapshot(p, 0).composition.total_frames;
      const job: MethodResult<"render.start"> & { timer?: ReturnType<typeof setInterval> } = {
        job_id: `job-${Date.now().toString(36)}`, state: "running", preset, progress: { frames_done: 0, frames_total: total }, output: null, revision_id: p.head, error: null, report: null,
      };
      job.timer = setInterval(() => {
        const pr = job.progress!;
        const done = Math.min(pr.frames_total, pr.frames_done + Math.ceil(pr.frames_total / 10));
        job.progress = { frames_done: done, frames_total: pr.frames_total };
        if (done >= pr.frames_total) {
          clearInterval(job.timer);
          job.state = "succeeded";
          job.report = { note: "mock render: no media produced" };
        }
        const { timer: _t, ...pub } = job;
        this.emit({ type: "render.progress", job: pub });
      }, 100);
      this.jobs.set(job.job_id, job);
      const { timer: _t, ...pub } = job;
      return pub;
    },
    "render.get": ({ job_id }) => {
      const j = this.jobs.get(job_id);
      if (!j) throw new MosioError("E_NOT_FOUND", `no job ${job_id}`);
      const { timer: _t, ...pub } = j;
      return pub;
    },
    "render.cancel": ({ job_id }) => {
      const j = this.jobs.get(job_id);
      if (!j) throw new MosioError("E_NOT_FOUND", `no job ${job_id}`);
      if (j.timer) clearInterval(j.timer);
      if (j.state === "running" || j.state === "queued") j.state = "cancelled";
      const { timer: _t, ...pub } = j;
      this.emit({ type: "render.progress", job: pub });
      return pub;
    },
  };
}
