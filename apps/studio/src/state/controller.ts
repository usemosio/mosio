/**
 * StudioController: the only writer of the Studio store. It projects the SDK runtime (snapshot, revisions, render
 * jobs, check results) into the store, mirrors the ONE long-lived Player's selection, and runs the commands the UI
 * and the command palette call. No project data is created or edited here: every mutation is an SDK call to the
 * runtime (local bridge → Core CLI), followed by a refetch.
 */
import { CLASSIC_LAYOUT } from "./features.ts";
import { buildDelta } from "./delta.ts";
import { reduceAgent, withSavedHead } from "./agent-activity.ts";
import { followRender } from "./agent-render.ts";
import type { RevisionInfoData } from "@mosio/protocol";
import { Store } from "@mosio/player";
import { humanError, userMessage } from "./errors.ts";
import type { AgentContextSelectionData, EngineEventData } from "@mosio/protocol";
import { MosioClient, type ProjectHandle } from "@mosio/sdk";
import type { RuntimeAdapter } from "@mosio/runtime";
import type { MergeDoc, ResolutionInput, TakesView } from "./merge.ts";
import type { AgentPresenceView, PlayerLike, TextRunsView } from "./controller-types.ts";
export type { AgentPresenceView, PlayerLike, TextRunsView } from "./controller-types.ts";
import type { AddSceneResult, CoreCheckView, CreateVideoRequest, HostInfo, OpenedProject, PrimitiveInfo, SettingsView, StudioSettings } from "./host-api.ts";
import {
  initialState,
  isTerminal,
  restoredFrom,
  selectionView,
  tabForMode,
  upsertRenderJob,
  versionNumber,
  versionsOf,
  type ViewingVersion,
  type DialogKind,
  type InspectorTab,
  type Mode,
  type RenderJob,
  type RuntimeKind,
  type SelectionView,
  type StudioState,
} from "./model.ts";

export interface HostApi {
  info(): Promise<HostInfo>;
  open(dir: string, confirmOutside?: boolean): Promise<OpenedProject>;
  create(template: string, name: string): Promise<OpenedProject>;
  primitives(): Promise<PrimitiveInfo[]>;
  createVideo(req: CreateVideoRequest): Promise<OpenedProject>;
  addScene(projectId: string, primitive: string, id?: string): Promise<AddSceneResult>;
  settings(): Promise<SettingsView>;
  checkCore(path: string): Promise<CoreCheckView>;
  updateSettings(patch: Partial<StudioSettings> & { confirmCore?: boolean }): Promise<SettingsView>;
  /** which agent CLIs are connected to a project through `mosio mcp` (`mosio.agent/1` heartbeats; poll, no event) */
  agent?(projectId: string): Promise<AgentPresenceView>;
  /** the project's takes, and `mosio merge` (dry run, and applied with the person's answers); a host without them: absent */
  takes?(projectId: string): Promise<TakesView>;
  mergePreview?(projectId: string, target: string): Promise<MergeDoc>;
  mergeApply?(projectId: string, target: string, resolutions: ResolutionInput[]): Promise<MergeDoc>;
}

/** a refresh within this long after one of our own writes is ours, not an outside change */
const OWN_WRITE_WINDOW_MS = 4000;
/** a refresh this soon after an `agent.activity` event is the change the timeline already shows */
const AGENT_CUE_WINDOW_MS = 15_000;

export interface Notice {
  tone: "success" | "error" | "warning" | "info";
  message: string;
  action?: { label: string; run: () => void };
  /** an error's full technical text (code, Core message) for the toast's Copy; the message itself stays human */
  copy?: string;
}

export interface StudioDeps {
  /** Studio host (lifecycle + bridges); null when the page is served without it */
  host: HostApi | null;
  /** SDK `local` runtime for a project the host opened */
  connectLocal: (p: OpenedProject) => RuntimeAdapter;
  /** in-process mock runtime (visibly labelled in the UI) */
  connectMock: () => RuntimeAdapter;
  player: PlayerLike | null;
  notify?: (n: Notice) => void;
  now?: () => number;
  /** debounce for refetches after runtime change events (ms) */
  refreshDelayMs?: number;
  /** how often a render the agent started is read (ms) */
  renderPollMs?: number;
}

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

export class StudioController {
  readonly store = new Store<StudioState>(initialState());
  sdk: MosioClient | null = null;
  runtime: RuntimeAdapter | null = null;
  handle: ProjectHandle | null = null;
  private deps: StudioDeps;
  private offs: (() => void)[] = [];
  private refreshTimer: ReturnType<typeof setTimeout> | null = null;
  private refreshing: Promise<void> | null = null;
  private generation = 0;

  constructor(deps: StudioDeps) {
    this.deps = deps;
    const p = deps.player;
    if (p) this.offs.push(p.store.select((s) => s.selection, () => this.syncSelection()));
  }

  get state() {
    return this.store.get();
  }
  private now() {
    return this.deps.now?.() ?? Date.now();
  }
  private notify(n: Notice) {
    this.deps.notify?.(n);
  }
  private set(patch: Partial<StudioState> | ((s: StudioState) => Partial<StudioState>)) {
    this.store.set(patch);
  }

  // ---------- host / lifecycle ----------
  async loadHost() {
    if (!this.deps.host) return this.set({ host: { available: false, info: null, error: null } });
    try {
      const info = await this.deps.host.info();
      this.set({ host: { available: true, info, error: null } });
    } catch (e) {
      this.set({ host: { available: false, info: null, error: msg(e) } });
    }
  }

  /** `confirmOutside`: the user typed this folder in the Open dialog (a folder outside the workspace that was never opened) */
  async openProject(dir: string, confirmOutside = false) {
    if (!this.deps.host) throw new Error("the Studio host is not available: open projects through `npm run start -w @mosio/studio`");
    this.set({ busy: "Opening project…", dialog: null });
    try {
      const opened = confirmOutside ? await this.deps.host.open(dir, true) : await this.deps.host.open(dir);
      await this.attach(this.deps.connectLocal(opened), "local", opened.projectId, opened.name, opened);
      void this.loadHost(); // recents changed
    } catch (e) {
      this.notify({ tone: "error", message: `Open failed. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    } finally {
      this.set({ busy: null });
    }
  }

  /**
   * `?project=<dir>` from the page URL. Any website can navigate a browser to the Studio URL, so a link must not
   * start a bridge or run Core commands by itself: it opens directly only a project already in recents (the user
   * opened it before); any other path is prefilled in the Open dialog and waits for an explicit click.
   */
  async openFromUrl(dir: string): Promise<"opened" | "needs-confirmation"> {
    const recents = this.state.host.info?.recents ?? [];
    if (recents.some((r) => r.projectId === dir)) {
      await this.openProject(dir);
      return "opened";
    }
    this.set({ openDraft: dir, dialog: "open-project" });
    return "needs-confirmation";
  }

  async createProject(template: string, name: string) {
    if (!this.deps.host) throw new Error("the Studio host is not available");
    this.set({ busy: "Creating project…", dialog: null });
    try {
      const opened = await this.deps.host.create(template, name);
      await this.attach(this.deps.connectLocal(opened), "local", opened.projectId, opened.name, opened);
      this.notify({ tone: "success", message: `Created ${opened.name} from ${template}` });
      void this.loadHost();
    } catch (e) {
      this.notify({ tone: "error", message: `Create failed. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    } finally {
      this.set({ busy: null });
    }
  }

  /** New video wizard: a blank project created by the host (prim.mjs), then opened */
  async createVideo(req: CreateVideoRequest) {
    if (!this.deps.host) throw new Error("the Studio host is not available");
    this.set({ busy: "Creating video…" });
    try {
      const opened = await this.deps.host.createVideo(req);
      await this.attach(this.deps.connectLocal(opened), "local", opened.projectId, opened.name, opened);
      this.set({ dialog: null });
      this.notify({ tone: "success", message: `Created ${opened.name}` });
      void this.loadHost();
      return opened;
    } catch (e) {
      this.notify({ tone: "error", message: `Create failed. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    } finally {
      this.set({ busy: null });
    }
  }

  async loadPrimitives() {
    if (!this.deps.host) return [];
    const primitives = await this.deps.host.primitives();
    this.set({ primitives });
    return primitives;
  }

  // ---------- settings (persisted by the host in the Studio state dir) ----------
  async loadSettings() {
    if (!this.deps.host) return null;
    try {
      const view = await this.deps.host.settings();
      this.set({ settings: view });
      return view;
    } catch (e) {
      this.notify({ tone: "error", message: `Settings unavailable. ${userMessage(e)}`, copy: msg(e) });
      return null;
    }
  }

  async checkCore(path: string) {
    if (!this.deps.host) throw new Error("the Studio host is not available");
    return this.deps.host.checkCore(path);
  }

  async saveSettings(patch: Partial<StudioSettings> & { confirmCore?: boolean }) {
    if (!this.deps.host) throw new Error("the Studio host is not available");
    const view = await this.deps.host.updateSettings(patch);
    this.set({ settings: view });
    return view;
  }

  /** the mock runtime: simulated data, always labelled "Mock runtime" in the UI */
  async openMock(projectId = "mock:ac-16c") {
    this.set({ busy: "Starting mock runtime…", dialog: null });
    try {
      const rt = this.deps.connectMock();
      await this.attach(rt, "mock", projectId, projectId);
    } finally {
      this.set({ busy: null });
    }
  }

  /** connect a runtime, load the project projection and the Player; replaces any previous project */
  /** `from`: what the host says of the project (its title stands over the manifest's name; the recipe it started from) */
  async attach(runtime: RuntimeAdapter, kind: RuntimeKind, projectId: string, name: string, from: Pick<OpenedProject, "titled" | "recipe"> = {}) {
    const gen = ++this.generation;
    this.detach();
    this.runtime = runtime;
    const sdk = (this.sdk = new MosioClient(runtime));
    this.set({
      connection: { status: "connecting", kind, error: null, capabilities: null },
      project: { id: projectId, name, snapshot: null, revisions: [], loading: true, error: null, check: null, recipe: from.recipe ?? null },
      selection: null,
      renders: [],
      viewing: null,
      delta: null,
      agent: null,
    });
    this.offs.push(
      runtime.onState((s) => this.set((st) => ({ connection: { ...st.connection, status: s === "idle" ? "connecting" : s } }))),
      runtime.subscribe((e) => this.onEvent(e)),
    );
    try {
      await sdk.connect();
    } catch (e) {
      // a newer open replaced this one while it connected (closing this connection): not a failure to report
      if (gen !== this.generation) return;
      this.set((st) => ({ connection: { ...st.connection, status: "error", error: msg(e) }, project: st.project && { ...st.project, loading: false, error: msg(e) } }));
      throw e;
    }
    if (gen !== this.generation) return;
    this.handle = sdk.project(projectId);
    this.set((st) => ({ connection: { ...st.connection, status: "open", capabilities: sdk.capabilities.get() } }));
    await this.refresh();
    if (gen !== this.generation) return;
    // the project's own name, unless the host titled it (Mosio Cloud's title is the one the rest of the app shows)
    const name2 = from.titled === true ? null : this.state.project?.snapshot?.name;
    if (name2) this.set((st) => ({ project: st.project && { ...st.project, name: name2 } }));
    await this.deps.player?.load({ runtime, projectId, revisionId: null });
  }

  private detach() {
    // keep the Player selection subscription (index 0 when a player exists); drop runtime subscriptions
    const keep = this.deps.player ? 1 : 0;
    this.offs.splice(keep).forEach((f) => f());
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.handle?.dispose();
    this.handle = null;
    const old = this.runtime;
    this.runtime = null;
    this.sdk = null;
    if (old) void old.close().catch(() => {});
  }

  dispose() {
    this.generation++;
    this.detach();
    this.offs.splice(0).forEach((f) => f());
  }

  // ---------- projection ----------
  /** refetch the runtime projection (snapshot + revisions); coalesces concurrent calls */
  refresh(): Promise<void> {
    if (this.refreshing) return this.refreshing;
    const h = this.handle;
    const sdk = this.sdk;
    if (!h || !sdk) return Promise.resolve();
    this.refreshing = (async () => {
      try {
        const before = this.state.project?.snapshot?.revision_id ?? null;
        const snap = await h.snapshot();
        const revisions = sdk.capabilities.supports("revisions.log") ? await h.revisions.log() : [];
        if (h !== this.handle) return;
        // an edit that did not come from this page (your agent over MCP/CLI, another window): say so once
        const head = (h.last ?? snap).revision_id;
        const rev = revisions.find((r) => r.id === head);
        // a note added or closed is also a revision, but not a change to the video: Feedback shows it
        // an agent the host names (`agent.activity`) is shown on the timeline, with its own Compare: no toast as well
        const agentSaid = this.now() - this.agentEventAt < AGENT_CUE_WINDOW_MS;
        if (before && head && head !== before && !agentSaid && this.now() - this.ownWriteAt > OWN_WRITE_WINDOW_MS && !/^notes: /.test(rev?.message ?? "")) {
          const who = rev?.author.kind === "agent" ? "your agent" : rev?.author.kind === "user" ? (rev.author.name ?? "you, outside Studio") : "outside Studio";
          this.notify({ tone: "info", message: `Updated by ${who}${rev?.message ? `: ${rev.message}` : ""}`, action: { label: "Compare", run: () => this.compare(before) } });
        }
        this.set((st) => ({ project: st.project && { ...st.project, snapshot: h.last ?? snap, revisions, loading: false, error: null }, agent: withSavedHead(st.agent, head) }));
        // the latest version's changes (an older version being viewed keeps its own)
        if (!this.state.viewing) void this.loadDelta(revisions, versionsOf(revisions)[0]?.id ?? null);
      } catch (e) {
        this.set((st) => ({ project: st.project && { ...st.project, loading: false, error: msg(e) } }));
      } finally {
        this.refreshing = null;
      }
    })();
    return this.refreshing;
  }

  /** when this page last wrote to the project (edits, undo, media edits); refreshes right after are our own */
  private ownWriteAt = 0;
  /** call before a write from this page, so its refresh is not announced as an outside change */
  markOwnWrite() {
    this.ownWriteAt = this.now();
  }

  private scheduleRefresh() {
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      void this.refresh();
    }, this.deps.refreshDelayMs ?? 150);
  }

  private onEvent(e: EngineEventData) {
    const pid = this.state.project?.id;
    switch (e.type) {
      case "render.progress":
        if (pid) this.set((st) => ({ renders: upsertRenderJob(st.renders, e.job, pid, this.now()) }));
        if (isTerminal(e.job.state)) this.onRenderDone(e.job);
        return;
      case "session.resynced":
        this.scheduleRefresh();
        void this.resyncJobs();
        return;
      case "agent.activity":
        if (e.project_id !== pid) return;
        this.agentEventAt = this.now();
        this.set((st) => ({
          agent: reduceAgent(st.agent, e, { head: st.project?.snapshot?.revision_id ?? null, scenes: st.project?.snapshot?.scenes ?? [], now: this.now() }),
        }));
        if (e.state === "rendering" && e.job_id && this.sdk && pid)
          void followRender(this.sdk, e.job_id, () => this.sdk, (job) => this.set((st) => ({ renders: upsertRenderJob(st.renders, job, pid, this.now()) })), this.deps.renderPollMs);
        return;
      case "project.changed":
      case "revision.created":
      case "revision.head_moved":
        if (e.project_id === pid) this.scheduleRefresh();
        return;
      default:
        return;
    }
  }

  /** jobs whose end was handled: an event and a poll can both report it */
  private endedJobs = new Set<string>();
  private onRenderDone(j: RenderJob) {
    if (this.endedJobs.has(j.job_id)) return;
    this.endedJobs.add(j.job_id);
    this.markOwnWrite(); // a finished render commits its revision
    // the simple top bar's Export says it itself (with Download / Retry); the panel workspace's Renders tab relies on these
    if (!CLASSIC_LAYOUT) return;
    if (j.state === "succeeded") this.notify({ tone: "success", message: `Render ${j.job_id} finished` });
    else if (j.state === "failed") this.notify({ tone: "error", message: `Render failed. ${humanError(j.error?.code, j.error?.message).title} Details are in the Renders tab.` });
    this.scheduleRefresh(); // render.start commits a revision
  }

  /** when the last `agent.activity` event arrived */
  private agentEventAt = -Infinity;

  /** events were lost: read every unfinished job back from the runtime */
  private async resyncJobs() {
    const sdk = this.sdk;
    const pid = this.state.project?.id;
    if (!sdk || !pid) return;
    for (const j of this.state.renders.filter((x) => !isTerminal(x.job.state))) {
      const cur = await sdk.render.get(j.job.job_id).catch(() => null);
      if (cur) this.set((st) => ({ renders: upsertRenderJob(st.renders, cur, pid, this.now()) }));
    }
  }

  // ---------- selection (Player → inspector) ----------
  private syncSelection() {
    const p = this.deps.player;
    if (!p) return;
    const sel = p.store.get().selection;
    let payload: AgentContextSelectionData | null = null;
    if (sel) {
      try {
        payload = p.interaction.context("");
      } catch {
        payload = null;
      }
    }
    const view = selectionView(sel, payload) as SelectionView | null;
    // picking an element shows its properties: the click's next step is the Props tab, whatever tab was open
    this.set((st) => ({ selection: view, inspectorTab: view && view.elementId !== st.selection?.elementId ? "props" : st.inspectorTab }));
  }

  // ---------- UI state ----------
  setMode(mode: Mode) {
    this.set((st) => ({ mode, inspectorTab: tabForMode(mode, st.inspectorTab) }));
  }
  /** Compare: the preview splits into that version and now (null leaves it) */
  compare(revisionId: string | null, opts: { frame?: number } = {}) {
    if (revisionId && opts.frame != null) this.deps.player?.seek(opts.frame);
    this.set({ compareWith: revisionId, mode: revisionId ? "review" : "direct" });
  }
  setInspectorTab(tab: InspectorTab) {
    this.set({ inspectorTab: tab });
  }
  setPalette(open: boolean) {
    this.set({ paletteOpen: open });
  }
  setDialog(dialog: DialogKind) {
    this.set({ dialog });
  }
  setCustomizingLayout(on: boolean) {
    this.set({ customizingLayout: on });
  }

  // ---------- commands (all through the SDK) ----------
  private need() {
    if (!this.handle || !this.sdk) throw new Error("no project is open");
    return { h: this.handle, sdk: this.sdk, pid: this.handle.id };
  }

  async startRender(presetIn?: string, retryOf: string | null = null) {
    this.markOwnWrite();
    const { h, pid } = this.need();
    const preset = presetIn ?? this.state.settings?.settings.renderPreset ?? "default";
    if (!this.sdk!.capabilities.supports("render.start")) throw new Error("this runtime cannot render");
    this.set({ inspectorTab: "renders" });
    try {
      const job = await h.render.start(preset, retryOf ? `render (retry of ${retryOf})` : "render");
      this.set((st) => ({ renders: upsertRenderJob(st.renders, job, pid, this.now(), retryOf) }));
      // a host that sends no progress once the job is queued (the cloud: the worker ends it) is read until it ends,
      // or Export says "Memulai ekspor…" forever, also after the MP4 is done or the render failed
      const sdk = this.sdk!;
      void followRender(sdk, job.job_id, () => this.sdk, (j) => {
        this.set((st) => ({ renders: upsertRenderJob(st.renders, j, pid, this.now()) }));
        if (isTerminal(j.state)) this.onRenderDone(j);
      }, this.deps.renderPollMs);
      return job;
    } catch (e) {
      this.notify({ tone: "error", message: `Render could not start. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    }
  }

  async cancelRender(jobId: string) {
    const { sdk, pid } = this.need();
    const job = await sdk.render.cancel(jobId);
    this.set((st) => ({ renders: upsertRenderJob(st.renders, job, pid, this.now()) }));
    return job;
  }

  /** a new render.start with the same preset, linked to the job it retries */
  retryRender(jobId: string) {
    const j = this.state.renders.find((x) => x.job.job_id === jobId);
    if (!j) throw new Error(`no render job ${jobId}`);
    return this.startRender(j.job.preset, jobId);
  }

  async runCheck() {
    const { h } = this.need();
    const check = await h.check();
    this.set((st) => ({ project: st.project && { ...st.project, check } }));
    return check;
  }

  /**
   * `text`, or `{ runs }` (one string per run of edit.text_runs) for text with inline children such as a highlight.
   * `edit text` only changes the files; the commit makes the edit its own revision, so undo ("restores the previous
   * revision") takes back this edit and not the revision before it (an agent's whole video, on a fresh project).
   */
  async editText(elementId: string, text: string | { runs: string[] }) {
    const { h, sdk } = this.need();
    this.markOwnWrite();
    const r = await (h.edit.text as (id: string, t: string | { runs: string[] }) => ReturnType<typeof h.edit.text>)(elementId, text);
    if (sdk.capabilities.supports("revisions.commit")) {
      const said = typeof text === "string" ? text : text.runs.join("");
      await h.revisions.commit(`Edit text ${elementId}: ${said.length > 60 ? `${said.slice(0, 59)}…` : said}`);
    }
    await this.refresh();
    return r;
  }

  /** the text's runs (plain text and inline children), when the runtime has the edit.text_runs preflight */
  async textRuns(elementId: string): Promise<TextRunsView | null> {
    const h = this.handle as unknown as { edit: { textRuns?: (id: string) => Promise<TextRunsView> } } | null;
    if (!h?.edit.textRuns) return null;
    return h.edit.textRuns(elementId);
  }

  /** pin a mosio-three object's local transform property, then commit it so the change is a reviewable revision */
  async editTransform3d(sceneId: string, objectId: string, prop: "position" | "rotation" | "scale", value: [number, number, number] | null) {
    this.markOwnWrite();
    const { h, sdk } = this.need();
    try {
      await h.edit.transform3d(sceneId, objectId, prop, value);
      if (sdk.capabilities.supports("revisions.commit")) await h.revisions.commit(value ? `Pin ${objectId} ${prop} ${value.map((n) => +n.toFixed(4)).join(", ")}` : `Unpin ${objectId} ${prop}`);
      await this.refresh();
    } catch (e) {
      this.notify({ tone: "error", message: `3D edit failed. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    }
  }

  /**
   * Add a scene from a primitive: the host installs it with the repository's prim tooling (never from the browser),
   * then the change is committed through the SDK so it is a revision (with a one-line message the agent and Review see).
   */
  async addSceneFromPrimitive(primitive: string) {
    this.markOwnWrite();
    const { h, sdk, pid } = this.need();
    if (!this.deps.host) throw new Error("the Studio host is not available");
    this.set({ busy: "Adding scene…" });
    try {
      const r = await this.deps.host.addScene(pid, primitive);
      await h.snapshot(); // the files changed outside the SDK: take the new tree token before committing
      if (sdk.capabilities.supports("revisions.commit")) await h.revisions.commit(`Add scene ${r.sceneId} (${primitive})`);
      await this.refresh();
      if (this.runtime) await this.deps.player?.load({ runtime: this.runtime, projectId: pid, revisionId: null });
      this.notify({ tone: "success", message: `Added scene ${r.sceneId}` });
      return r;
    } catch (e) {
      this.notify({ tone: "error", message: `Add scene failed. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    } finally {
      this.set({ busy: null });
    }
  }

  // ---------- takes and merge ----------
  /** the project's takes (the Core's `take list`); null when this host cannot list them */
  async takes(): Promise<TakesView | null> {
    const { pid } = this.need();
    return this.deps.host?.takes ? this.deps.host.takes(pid) : null;
  }

  /** what merging a take into the current one would do (a dry run: nothing is written) */
  async mergePreview(target: string): Promise<MergeDoc> {
    const { pid } = this.need();
    if (!this.deps.host?.mergePreview) throw new Error("this Studio host cannot merge takes");
    return this.deps.host.mergePreview(pid, target);
  }

  /**
   * Merge a take into the current one with the person's answers (none for a clean merge). Returns the Core's document:
   * `merge: "conflict"` means nothing was written and `conflicts` are still open; otherwise the project moved, so the
   * projection and the Player are reloaded.
   */
  async mergeTake(target: string, resolutions: ResolutionInput[] = []): Promise<MergeDoc> {
    const { pid } = this.need();
    if (!this.deps.host?.mergeApply) throw new Error("this Studio host cannot merge takes");
    this.markOwnWrite();
    this.set({ busy: "Merging…" });
    try {
      const doc = await this.deps.host.mergeApply(pid, target, resolutions);
      if (doc.merge !== "conflict") {
        await this.refresh();
        if (this.runtime) await this.deps.player?.load({ runtime: this.runtime, projectId: pid, revisionId: null });
        this.notify({ tone: "success", message: doc.merge === "up_to_date" ? `${target} is already part of this take.` : `Merged ${target}${resolutions.length ? ` (${resolutions.length} conflict${resolutions.length === 1 ? "" : "s"} resolved)` : ""}.` });
      }
      return doc;
    } finally {
      this.set({ busy: null });
    }
  }

  async rollback(revisionId: string) {
    const { h } = this.need();
    this.markOwnWrite();
    const before = this.state.project?.revisions ?? [];
    const from = versionNumber(before, revisionId);
    let r;
    try {
      r = await h.revisions.rollback(revisionId);
    } catch (e) {
      this.notify({ tone: "error", message: `Could not restore${from ? ` v${from}` : ""}. ${userMessage(e)}` });
      throw e;
    }
    if (this.state.viewing) await this.viewVersion(null);
    await this.refresh();
    const to = versionNumber(this.state.project?.revisions ?? [], r.id);
    this.notify({ tone: "success", message: from && to ? `Restored v${from} as v${to}. Nothing was deleted.` : `Restored ${revisionId.slice(0, 7)} as a new version.` });
    return r;
  }

  // ---------- versions: view one read-only, what changed in it ----------
  private deltaSeq = 0;
  /** what `toId` changed against the version before it in `list` (newest first); null when it is the first one */
  private async loadDelta(list: RevisionInfoData[], toId: string | null) {
    const seq = ++this.deltaSeq;
    const h = this.handle;
    const versions = versionsOf(list);
    const i = toId ? versions.findIndex((r) => r.id === toId) : -1;
    const prev = i >= 0 ? versions[i + 1] : undefined;
    if (!h || !toId || !prev || !this.sdk?.capabilities.supports("revisions.diff")) return this.set({ delta: null });
    try {
      const [set, to, from] = await Promise.all([h.revisions.diff(prev.id, toId), h.snapshotAt(toId), h.snapshotAt(prev.id)]);
      if (seq !== this.deltaSeq || h !== this.handle) return;
      this.set({ delta: buildDelta(toId, prev.id, set, to.scenes, from.scenes) });
    } catch {
      if (seq === this.deltaSeq) this.set({ delta: null }); // a runtime that cannot diff: the marks just stay off
    }
  }

  /** the revisions of another take (newest first), for the version list's take filter */
  async takeVersions(take: string): Promise<RevisionInfoData[]> {
    const { h } = this.need();
    return h.revisions.log({ take });
  }

  /**
   * Show an older version in the preview, read-only (the Player renders that revision; nothing is changed), or go back
   * to the latest with `null`. `list` is the version list the id came from (its take), for the change marks.
   */
  async viewVersion(v: { id: string; label: string; list: RevisionInfoData[] } | null) {
    const runtime = this.runtime;
    const pid = this.handle?.id;
    if (!runtime || !pid) return;
    const head = this.state.project?.snapshot?.revision_id ?? null;
    const latest = versionsOf(this.state.project?.revisions ?? [])[0]?.id ?? null;
    const view: ViewingVersion | null = v && v.id !== head && v.id !== latest ? { id: v.id, label: v.label, rev: v.list.find((r) => r.id === v.id) ?? null } : null;
    this.set({ viewing: view });
    await this.deps.player?.load({ runtime, projectId: pid, revisionId: view?.id ?? null });
    if (view && v) await this.loadDelta(v.list, v.id);
    else await this.loadDelta(this.state.project?.revisions ?? [], latest);
  }

  // ---------- undo / redo over revisions ----------
  // Every edit is a revision, so undo restores the state before the current one (as a new revision: nothing is
  // lost) and redo restores what was undone. A restore ("rollback to X") stands for X, so repeated undo walks back
  // through the edits instead of bouncing between two revisions. Any other new revision clears the redo stack.
  private redoStack: string[] = [];
  private expectHead: string | null = null;

  private logical(id: string | null | undefined) {
    const revs = this.state.project?.revisions ?? [];
    let r = revs.find((x) => x.id === id) ?? null;
    for (let i = 0; r && i < 64; i++) {
      const from = restoredFrom(r.message);
      if (!from) break;
      r = revs.find((x) => x.id.startsWith(from)) ?? null;
    }
    return r;
  }
  private syncRedo() {
    const head = this.state.project?.snapshot?.revision_id ?? null;
    if (head && this.expectHead && head !== this.expectHead) this.redoStack = [];
    if (head === this.expectHead) this.expectHead = null;
  }
  canUndo() {
    this.syncRedo();
    return !!this.logical(this.state.project?.snapshot?.revision_id)?.parent;
  }
  canRedo() {
    this.syncRedo();
    return this.redoStack.length > 0;
  }
  /**
   * The project moved under the Studio (an agent's edit, a note saved as a version) while its view was older: read it
   * again and do the step once more on the fresh state, instead of asking the person to repeat it.
   */
  private async onFreshHead<T>(step: () => Promise<T>): Promise<T> {
    try {
      return await step();
    } catch (e) {
      if (!/E_REVISION_CONFLICT/.test(`${(e as { code?: string }).code ?? ""} ${msg(e)}`)) throw e;
      await this.refresh();
      return step();
    }
  }
  /**
   * Undo and redo run one after another: Ctrl+Z pressed five times quickly is five steps back, each on the version the
   * step before it made (sent at once, every one after the first was refused as a conflict).
   */
  private historyQueue: Promise<unknown> = Promise.resolve();
  private inOrder<T>(step: () => Promise<T>): Promise<T> {
    const run = this.historyQueue.then(step, step);
    this.historyQueue = run.catch(() => {});
    return run;
  }
  undo() {
    return this.inOrder(() =>
      this.onFreshHead(async () => {
        const cur = this.logical(this.state.project?.snapshot?.revision_id);
        if (!cur?.parent) return;
        const r = await this.restoreQuiet(cur.parent);
        this.redoStack.push(cur.id);
        this.notify({ tone: "info", message: `Undone: ${cur.message || cur.id.slice(0, 7)}` });
        return r;
      }),
    );
  }
  redo() {
    return this.inOrder(async () => {
      this.syncRedo();
      const id = this.redoStack.pop();
      if (!id) return;
      const r = await this.onFreshHead(() => this.restoreQuiet(id));
      const rev = (this.state.project?.revisions ?? []).find((x) => x.id === id);
      this.notify({ tone: "info", message: `Redone: ${rev?.message || id.slice(0, 7)}` });
      return r;
    });
  }
  private async restoreQuiet(revisionId: string) {
    const { h } = this.need();
    this.markOwnWrite();
    const r = await h.revisions.rollback(revisionId);
    this.expectHead = r.id;
    await this.refresh();
    return r;
  }

  /** name a scene or give it a role (null clears, absent keeps); labels never change a render; one version */
  async setSceneMeta(sceneId: string, meta: { title?: string | null; role?: string | null }) {
    const { h } = this.need();
    const media = (h as unknown as { media?: { setSceneMeta?: (s: string, m: typeof meta) => Promise<unknown> } }).media;
    if (!media?.setSceneMeta) throw new Error("This runtime cannot name scenes yet.");
    this.markOwnWrite();
    try {
      await media.setSceneMeta(sceneId, meta);
    } catch (e) {
      this.notify({ tone: "error", message: `Could not save the scene name. ${userMessage(e)}`, copy: msg(e) });
      throw e;
    }
    await this.refresh();
  }

  /** rewrite one scene's file (read, change, write as a revision); a project that moved meanwhile is read again once */
  async editSceneSource(sceneId: string, change: (text: string) => string, message: string) {
    const { h } = this.need();
    const scene = this.state.project?.snapshot?.scenes.find((x) => x.id === sceneId);
    if (!scene) throw new Error(`There is no scene ${sceneId}.`);
    const files = (h as unknown as { files: { read(p: string): Promise<{ content: string; tree: string }>; write(p: string, c: string, o: { message: string; baseTree: string; baseRevision: null }): Promise<unknown> } }).files;
    this.markOwnWrite();
    await this.onFreshHead(async () => {
      const cur = await files.read(scene.src);
      const next = change(cur.content);
      if (next !== cur.content) await files.write(scene.src, next, { message, baseTree: cur.tree, baseRevision: null });
    });
    await this.refresh();
  }

  /** the agent presence of the open project; null when the host has no presence endpoint (an older host) */
  async agentPresence(): Promise<AgentPresenceView | null> {
    const host = this.deps.host;
    const pid = this.state.project?.id;
    if (!host?.agent || !pid || !this.state.host.available) return null;
    try {
      return await host.agent(pid);
    } catch (e) {
      if (/E_HTTP_404|E_NOT_FOUND/.test((e as { code?: string }).code ?? "")) return null;
      throw e;
    }
  }

  seekScene(sceneId: string) {
    const snap = this.state.project?.snapshot;
    const s = snap?.scenes.find((x) => x.id === sceneId);
    // past the transition into it, so the scene shows on its own and not half faded into the one before
    const into = snap?.transitions?.find((t) => t.to === sceneId);
    if (s) this.deps.player?.seek(s.start_frame + Math.min(into?.frames ?? 0, Math.max(0, s.frames - 1)));
  }
}
