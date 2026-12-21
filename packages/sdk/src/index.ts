/**
 * @mosio/sdk — one API over any RuntimeAdapter (mock, local bridge, cloud, desktop). No React, no DOM required.
 *
 *   const mosio = new MosioClient(createMockRuntime({ runtimeJs }));
 *   await mosio.connect();
 *   const p = mosio.project("mock:ac-16c");
 *   const snap = await p.snapshot();
 *   const frame = await p.preview.frame({ scene_id: "kompresor", frame: 42 });
 *   await p.edit.style("kompresor/caption-02", "top", "1480px");   // carries base_revision = last seen HEAD
 *
 * The SDK keeps no authoritative project state. It caches the last snapshot only to supply base_revision and to
 * answer synchronous reads; every mutation goes to the runtime (Rust Core for the local adapter).
 */
import {
  MosioError,
  type EngineEventData,
  type FeatureName,
  type MethodName,
  type MethodParams,
  type MethodResult,
  type ProjectSnapshotData,
} from "@mosio/protocol";
import type { CallOptions, RuntimeAdapter } from "@mosio/runtime";

type Opts = Pick<CallOptions, "signal" | "timeoutMs">;

export class MosioClient {
  constructor(readonly runtime: RuntimeAdapter) {}

  connect() {
    return this.runtime.connect();
  }
  close() {
    return this.runtime.close();
  }

  readonly capabilities = {
    get: () => this.runtime.capabilities,
    supports: (f: FeatureName) => this.runtime.supports(f),
    refresh: () => this.runtime.call("capabilities.get", {}),
  };

  readonly events = {
    subscribe: (fn: (e: EngineEventData, seq: number) => void) => this.runtime.subscribe(fn),
    on: <T extends EngineEventData["type"]>(type: T, fn: (e: Extract<EngineEventData, { type: T }>) => void) =>
      this.runtime.subscribe((e) => e.type === type && fn(e as Extract<EngineEventData, { type: T }>)),
    connection: (fn: Parameters<RuntimeAdapter["onState"]>[0]) => this.runtime.onState(fn),
  };

  /** native media capabilities of the runtime (decoders, limits; `mosio media capabilities`) */
  mediaCapabilities(o?: Opts) {
    return this.runtime.call("media.capabilities", {}, o);
  }

  listProjects(o?: Opts) {
    return this.runtime.call("project.list", {}, o);
  }

  private handles = new Map<string, ProjectHandle>();
  project(id: string): ProjectHandle {
    let h = this.handles.get(id);
    if (!h) this.handles.set(id, (h = new ProjectHandle(this.runtime, id)));
    return h;
  }

  readonly render = {
    get: (job_id: string, o?: Opts) => this.runtime.call("render.get", { job_id }, o),
    cancel: (job_id: string, o?: Opts) => this.runtime.call("render.cancel", { job_id }, o),
  };
}

export class ProjectHandle {
  /**
   * last snapshot this client saw: the base for optimistic concurrency. After this client's own mutation, its tree
   * and HEAD are advanced to the post-write token the runtime returns; other changes are never absorbed silently.
   */
  last: ProjectSnapshotData | null = null;
  /** true when the runtime reported a change after `last` was fetched; call snapshot() to refresh */
  stale = false;
  private off: () => void;
  constructor(private rt: RuntimeAdapter, readonly id: string) {
    this.off = rt.subscribe((e) => {
      if ("project_id" in e && e.project_id !== id) return;
      if (e.type === "revision.created" || e.type === "revision.head_moved" || e.type === "session.resynced" || e.type === "project.changed") this.stale = true;
    });
  }
  dispose() {
    this.off();
  }

  private call<M extends MethodName>(m: M, extra: Omit<MethodParams<M>, "project_id">, o?: CallOptions): Promise<MethodResult<M>> {
    return this.rt.call(m, { project_id: this.id, ...extra } as MethodParams<M>, o);
  }

  /**
   * Mutation with optimistic concurrency: the base is the client's last snapshot (HEAD + working-tree token), fetched
   * once if missing; only this client's own writes advance it (via the post-write token). Runtimes report how strong the check is in
   * capabilities.features["mutations.conflict_detection"] (local bridge: level "limited", see the Core project lock).
   */
  private async mutate<M extends MethodName>(m: M, extra: Omit<MethodParams<M>, "project_id">, o: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string } = {}) {
    const snap = o.baseRevision === undefined || o.baseTree === undefined ? (this.last ?? (await this.snapshot())) : null;
    const baseRevision = o.baseRevision !== undefined ? o.baseRevision : (snap?.revision_id ?? null);
    const baseTree = o.baseTree !== undefined ? o.baseTree : (snap?.tree ?? null);
    const r = await this.call(m, extra, { ...o, baseRevision, baseTree });
    // Our own write moved the tree and/or HEAD. The next base must be exactly the state RIGHT AFTER our write: the
    // runtime returns that tree, taken under its write lock, so a concurrent external write that
    // lands afterwards still conflicts. An unlocked re-snapshot would silently absorb it.
    const after = (r as { tree?: unknown }).tree;
    if (typeof after === "string" && this.last) {
      // commit/rollback move HEAD to the returned revision; render.start commits LATER, so HEAD is unknown
      // until it finishes: drop the HEAD base (the tree base, unchanged by a render, still guards lost updates)
      const head =
        m === "revisions.commit" || m === "revisions.rollback"
          ? (r as { id: string }).id
          : m === "files.write" || m === "notes.add" || m === "notes.reply" || m === "notes.resolve" || m === "notes.reopen" || m === "notes.delete" || m === "notes.restore"
            ? ((r as { revision: { id: string } }).revision.id) // a file write or a note write records a revision
          : m === "media.edit" || m === "media.import"
            ? ((r as { revision?: { id?: string } | null }).revision?.id ?? null) // media edits record a revision
            : m === "videos.duplicate"
              ? ((r as { revision: string | null }).revision ?? null) // a duplicate records one revision
            : m === "render.start" || m === "media.cutout"
              ? null
              : this.last.revision_id;
      this.last = { ...this.last, tree: after, revision_id: head };
      this.stale = true; // content changed: call snapshot() for fresh data; the concurrency base is already exact
    } else {
      // runtimes without post-write tokens (render.start, older servers): best effort, the documented limit
      this.stale = true;
      await this.snapshot().catch(() => {});
    }
    return r;
  }

  /** `videoId`: the video to describe (default: the active video of a project with a `videos` block) */
  async snapshot(o?: Opts & { videoId?: string }) {
    this.last = await this.call("project.snapshot", o?.videoId ? { video_id: o.videoId } : {}, o);
    this.stale = false;
    return this.last;
  }
  /**
   * Read-only snapshot of an older revision, to compare with HEAD without rolling back. It never replaces the cached base
   * of this client (`snapshot()` does), carries `revision_id` of the revision asked for, `dirty: null` and no `tree`.
   */
  snapshotAt(revisionId: string, o?: Opts) {
    return this.call("project.snapshot", { revision_id: revisionId }, o);
  }
  check(o?: Opts) {
    return this.call("project.check", {}, o);
  }

  readonly composition = {
    get: async (o?: Opts) => (await this.snapshot(o)).composition,
  };
  readonly timeline = {
    get: (o?: Opts & { videoId?: string }) => this.call("timeline.get", o?.videoId ? { video_id: o.videoId } : {}, o),
  };
  readonly assets = {
    list: (o?: Opts) => this.call("assets.list", {}, o),
  };
  readonly preview = {
    live: (scene_id: string, revision_id: string | null = null, o?: Opts & { videoId?: string }) => this.call("preview.live", { scene_id, revision_id, ...(o?.videoId ? { video_id: o.videoId } : {}) }, o),
    frame: (p: Omit<MethodParams<"preview.frame">, "project_id">, o?: Opts) => this.call("preview.frame", p, o),
    stills: (p: Omit<MethodParams<"preview.stills">, "project_id">, o?: Opts) => this.call("preview.stills", p, o),
    /** a Storyboard in one call: frames of several scenes, one Core run; `preview.still` events stream each still as it finishes */
    board: (p: Omit<MethodParams<"preview.board">, "project_id">, o?: Opts) => this.call("preview.board", p, o),
    media: (role: "proxy" | "export", revision_id: string | null = null, o?: Opts & { videoId?: string }) => this.call("preview.media", { role, revision_id, ...(o?.videoId ? { video_id: o.videoId } : {}) }, o),
  };
  readonly inspection = {
    run: (scene_id?: string, o?: Opts) => this.call("inspection.run", scene_id ? { scene_id } : {}, o),
  };
  /**
   * Native media (read-only). Paths are project-relative DECLARED assets; anything else is refused
   * with E_UNDECLARED_ASSET. Results carry the Core's media documents with every field preserved.
   */
  readonly media = {
    manifest: (o?: Opts) => this.call("media.manifest", {}, o),
    assets: (o?: Opts) => this.call("media.assets", {}, o),
    probe: (path: string, o?: Opts) => this.call("media.probe", { path }, o),
    filmstrip: (path: string, p: { count?: number; height?: number } = {}, o?: Opts) => this.call("media.filmstrip", { path, ...p }, o),
    waveform: (path: string, samples_per_pixel?: number, o?: Opts) => this.call("media.waveform", { path, ...(samples_per_pixel ? { samples_per_pixel } : {}) }, o),
    still: (path: string, at: { frame: number } | { time: string }, width?: number, o?: Opts) => this.call("media.still", { path, ...at, ...(width ? { width } : {}) }, o),
    cues: (path: string, o?: Opts) => this.call("media.cues", { path }, o),
    clips: (o?: Opts) => this.call("media.clips", {}, o),
    // edits and imports are mutations (base revision + tree, idempotency key, post-write tree as next base)
    edit: (edit: MethodParams<"media.edit">["edit"], o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("media.edit", { edit }, o),
    /** put an HTML scene at zero-based `index` of the scene order (its entry transition travels with it); one revision */
    moveScene: (scene: string, index: number, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("media.edit", { edit: { op: "scene-move", scene, index } }, o),
    /** set an HTML scene's length: frames (`90`, `"90f"`) or seconds (`"1.5s"`); later scenes ripple; one revision */
    retimeScene: (scene: string, duration: number | string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("media.edit", { edit: { op: "scene-retime", scene, duration } }, o),
    /** set or clear (`null`) a scene's `title` and/or `role`; absent keeps a field. Labels never change a render; one revision */
    setSceneMeta: (scene: string, meta: { title?: string | null; role?: string | null }, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("media.edit", { edit: { op: "scene-meta", scene, ...meta } }, o),
    import: (source: string, as?: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("media.import", { source, ...(as ? { as } : {}) }, o),
    frame: (frame: number, o?: Opts) => this.call("media.frame", { frame }, o),
    /**
     * Cut a person out of a declared video: starts a long-running job (progress in `media.job` events, cancellable).
     * The WebM with alpha is declared in the project at `as` when it succeeds. Wait with `cutoutWait`.
     */
    cutout: (path: string, p: Omit<MethodParams<"media.cutout">, "project_id" | "path"> = {}, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("media.cutout", { path, ...p }, o),
    cutoutGet: (job_id: string, o?: Opts) => this.call("media.cutout_get", { job_id }, o),
    cutoutCancel: (job_id: string, o?: Opts) => this.call("media.cutout_cancel", { job_id }, o),
    /** resolves when the job finishes; uses `media.job` events, with a poll as the fallback */
    cutoutWait: (job_id: string, o: Opts & { pollMs?: number; onProgress?: (j: MethodResult<"media.cutout_get">) => void } = {}) =>
      new Promise<MethodResult<"media.cutout_get">>((resolve, reject) => {
        const done = (j: MethodResult<"media.cutout_get">) => ["succeeded", "failed", "cancelled"].includes(j.state);
        let timer: ReturnType<typeof setInterval> | null = null;
        const finish = (j: MethodResult<"media.cutout_get">) => {
          off();
          if (timer) clearInterval(timer);
          resolve(j);
        };
        const off = this.rt.subscribe((e) => {
          if (e.type !== "media.job" || e.job.job_id !== job_id) return;
          o.onProgress?.(e.job);
          if (done(e.job)) finish(e.job);
        });
        o.signal?.addEventListener("abort", () => {
          off();
          if (timer) clearInterval(timer);
          reject(new MosioError("E_CANCELLED", "wait cancelled"));
        });
        timer = setInterval(() => void this.rt.call("media.cutout_get", { job_id }).then((j) => done(j) && finish(j), () => {}), o.pollMs ?? 1000);
      }),
    plan: (o?: Opts) => this.call("media.plan", {}, o),
    /** an editing proxy for one declared footage asset */
    proxy: (path: string, o?: Opts) => this.call("preview.media", { role: "proxy", path }, o),
  };
  readonly revisions = {
    log: (o?: Opts & { take?: string }) => this.call("revisions.log", o?.take ? { take: o.take } : {}, o),
    diff: (from: string, to: string, o?: Opts) => this.call("revisions.diff", { from, to }, o),
    commit: (message: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("revisions.commit", { message }, o),
    rollback: (revision_id: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("revisions.rollback", { revision_id }, o),
    setStatus: (revision_id: string, status: MethodParams<"revisions.set_status">["status"], o?: Opts) => this.mutate("revisions.set_status", { revision_id, status }, o),
  };
  readonly edit = {
    text: (element_id: string, text: string | { runs: string[] }, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("edit.text", (typeof text === "string" ? { element_id, text } : { element_id, runs: text.runs }) as never, o),
    /** the element's text runs: direct text and inline children (id, class, text), and whether it is editable in place */
    textRuns: (element_id: string, o?: Opts) => this.call("edit.text_runs", { element_id }, o),
    style: (element_id: string, prop: string, value: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("edit.style", { element_id, prop, value }, o),
    /** provisional: pin (or with null, unpin) a mosio-three object's local position (m) / rotation (XYZ °) / scale */
    transform3d: (scene_id: string, object_id: string, prop: "position" | "rotation" | "scale", value: [number, number, number] | null, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("edit.transform3d", { scene_id, object_id, prop, value }, o),
  };
  /** project source files (scene HTML, shared CSS/JS, recipe params). Writes record a revision and carry the base. */
  readonly files = {
    list: (o?: Opts) => this.call("files.list", {}, o),
    read: (path: string, o?: Opts) => this.call("files.read", { path }, o),
    write: (path: string, content: string, o?: Opts & { message?: string; baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("files.write", { path, content, ...(o?.message ? { message: o.message } : {}) }, o),
  };
  /**
   * Review notes (mosio.notes/1): a region on a frame or time range plus a comment, answered by agents. Every write
   * records a revision (author `human:studio`, set by the runtime) and carries the base like any mutation. `resolve`
   * must name a revision (`"HEAD"` or an id). The capture image of a note is `get(id).capture_url`.
   */
  readonly notes = {
    list: (status: MethodParams<"notes.list">["status"] = "all", o?: Opts) => this.call("notes.list", { status }, o),
    get: (id: string, o?: Opts) => this.call("notes.get", { id }, o),
    add: (p: Omit<MethodParams<"notes.add">, "project_id">, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("notes.add", p, o),
    reply: (id: string, text: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("notes.reply", { id, text }, o),
    resolve: (id: string, revision_id: string, o?: Opts & { status?: "resolved" | "wont-fix"; text?: string; baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("notes.resolve", { id, revision_id, ...(o?.status ? { status: o.status } : {}), ...(o?.text ? { text: o.text } : {}) }, o),
    /** open a closed note again */
    reopen: (id: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("notes.reopen", { id }, o),
    /** delete a note a person wrote (refused when an agent answered it); the result's `note` is what `restore` takes back */
    delete: (id: string, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("notes.delete", { id }, o),
    /** put a deleted note back (its capture is taken again) */
    restore: (note: MethodParams<"notes.restore">["note"], o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) => this.mutate("notes.restore", { note }, o),
  };
  /** several videos per project (feature `videos`): the Core owns the layout; pass `videoId` to `render.plan|start` */
  readonly videos = {
    list: (o?: Opts) => this.call("videos.list", {}, o),
    /** copy a video under a new id; `ratio` ("9:16", keeps the pixel count) or `size`; one revision; the base advances to the returned tree */
    duplicate: (video_id: string, new_id: string, p: { name?: string; ratio?: string; size?: { width: number; height: number } } = {}, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("videos.duplicate", { video_id, new_id, ...p }, o),
    /** record the active video (not content: no revision, no base); `expect` makes it a compare-and-set */
    setActive: (video_id: string, expect?: string, o?: Opts) => this.call("videos.set_active", { video_id, ...(expect ? { expect } : {}) }, o),
  };
  /**
   * Named time points (`__mosio.at(label, seconds)` in scene code). `list` reports what each scene declares with its
   * default, stored override and effective time; `set` stores an override in timing.json (`null` clears it) and
   * records a revision. Send the base (`baseTree` or `baseRevision`) of the timeline the handle was dragged on.
   */
  readonly times = {
    list: (scene_id?: string, o?: Opts) => this.call("times.list", scene_id ? { scene_id } : {}, o),
    set: (scene_id: string, label: string, seconds: number | null, o?: Opts & { baseRevision?: string | null; baseTree?: string | null; idempotencyKey?: string }) =>
      this.mutate("times.set", { scene_id, label, seconds }, o),
  };
  readonly render = {
    plan: (preset = "default", o?: Opts & { videoId?: string }) => this.call("render.plan", { preset, ...(o?.videoId ? { video_id: o.videoId } : {}) }, o),
    start: (preset = "default", message = "render", o?: Opts & { baseRevision?: string | null; baseTree?: string | null; videoId?: string }) =>
      this.mutate("render.start", { preset, message, ...(o?.videoId ? { video_id: o.videoId } : {}) }, o),
    /** resolves when the job finishes; uses events when available, else polls render.get */
    wait: (job_id: string, o: Opts & { pollMs?: number } = {}) =>
      new Promise<MethodResult<"render.get">>((resolve, reject) => {
        const done = (j: MethodResult<"render.get">) => ["succeeded", "failed", "cancelled"].includes(j.state);
        let timer: ReturnType<typeof setInterval> | null = null;
        const off = this.rt.subscribe((e) => {
          if (e.type === "render.progress" && e.job.job_id === job_id && done(e.job)) finish(e.job);
        });
        const finish = (j: MethodResult<"render.get">) => {
          off();
          if (timer) clearInterval(timer);
          resolve(j);
        };
        o.signal?.addEventListener("abort", () => {
          off();
          if (timer) clearInterval(timer);
          reject(new MosioError("E_CANCELLED", "wait cancelled"));
        });
        timer = setInterval(() => void this.rt.call("render.get", { job_id }).then((j) => done(j) && finish(j), () => {}), o.pollMs ?? 1000);
      }),
  };
}

export { MosioError } from "@mosio/protocol";
