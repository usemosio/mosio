/**
 * Code session: the open files of the code editor, their unsaved buffers, and the save → preview → check loop.
 * It owns UI state only. Every write is `files.write` through the SDK (the Core records a revision); the browser
 * never touches the file system. After a successful save it
 *   1. refreshes the Studio projection (History shows the new revision),
 *   2. asks the Player to hot-reload, which keeps the current frame,
 *   3. runs `mosio check` and turns the findings into Problems (shown inline in the editor and in the list).
 * A save sends the SDK's last snapshot as its base (revision + working-tree token). When the project changed under the
 * editor, the Core answers E_REVISION_CONFLICT and the session keeps the buffer and offers "Reload".
 */
import { Store } from "@mosio/player";
import type { FileEntryData, FindingData } from "@mosio/protocol";
import { PARAMS_FILE } from "@mosio/protocol";
import { parseFindings, sortProblems, type Problem } from "./diagnostics.ts";

/** the part of the SDK project handle the session uses (a fake in unit tests) */
export interface FilesApi {
  files: {
    list(): Promise<{ files: FileEntryData[]; tree: string }>;
    read(path: string): Promise<{ content: string; tree: string }>;
    write(path: string, content: string, o?: { message?: string; baseTree?: string | null; baseRevision?: string | null }): Promise<{ changed: boolean; revision: { id: string } }>;
  };
  snapshot(): Promise<unknown>;
}

export interface CodeHost {
  /** the open project's SDK handle, or null */
  handle(): FilesApi | null;
  projectId(): string | null;
  /** working-tree token of the last snapshot; changes when anything outside this session wrote */
  treeToken(): string | null;
  refresh(): Promise<void>;
  check(): Promise<{ ok: boolean; findings: FindingData[] }>;
  reloadPlayer(): Promise<void>;
  notify(tone: "success" | "error" | "info", message: string): void;
  /** a write from this page is about to happen (not to be announced as an outside change) */
  markOwnWrite?(): void;
}

export interface FileBuffer {
  path: string;
  /** what the project holds (last read or last saved) */
  saved: string;
  /** what the editor shows */
  text: string;
  state: "loading" | "ready" | "error";
  error: string | null;
}

export interface SaveFailure {
  path: string;
  code: string;
  message: string;
  conflict: boolean;
}

export interface CodeState {
  projectId: string | null;
  files: FileEntryData[] | null;
  listError: string | null;
  tabs: string[];
  active: string | null;
  buffers: Record<string, FileBuffer>;
  saving: string | null;
  failure: SaveFailure | null;
  problems: Problem[];
  checking: boolean;
  checkError: string | null;
  /** count of completed saves, a cheap signal for the tests and the status bar */
  saves: number;
  /** a jump request from the Problems list: the editor scrolls to the line and bumps `n` */
  reveal: { file: string; line: number; n: number } | null;
}

const initial = (): CodeState => ({
  projectId: null, files: null, listError: null, tabs: [], active: null, buffers: {}, saving: null, failure: null,
  problems: [], checking: false, checkError: null, saves: 0, reveal: null,
});

const errCode = (e: unknown) => (e && typeof e === "object" && "code" in e ? String((e as { code: unknown }).code) : "E_INTERNAL");
const errMsg = (e: unknown) => (e instanceof Error ? e.message : String(e));

export class CodeSession {
  readonly store = new Store<CodeState>(initial());
  private offTree: (() => void) | null = null;
  private lastTree: string | null = null;
  private busy = false;

  constructor(private host: CodeHost) {}

  get state() {
    return this.store.get();
  }

  /** (re)bind to the open project: a different project resets everything */
  sync() {
    const pid = this.host.projectId();
    if (pid !== this.state.projectId) {
      this.store.set({ ...initial(), projectId: pid });
      this.lastTree = null;
      if (pid) void this.loadList();
    }
  }

  async loadList() {
    const h = this.host.handle();
    if (!h) return;
    try {
      const { files } = await h.files.list();
      this.store.set({ files: files.filter((f) => f.path !== PARAMS_FILE), listError: null });
    } catch (e) {
      this.store.set({ files: [], listError: errMsg(e) });
    }
  }

  private patchBuffer(path: string, patch: Partial<FileBuffer>) {
    this.store.set((s) => ({ buffers: { ...s.buffers, [path]: { ...(s.buffers[path] ?? { path, saved: "", text: "", state: "loading" as const, error: null }), ...patch } } }));
  }

  /** open a file in a tab (and make it active); reads it from the project the first time */
  async open(path: string, opts: { tab?: boolean } = {}) {
    const tab = opts.tab ?? true;
    this.store.set((s) => ({ tabs: tab && !s.tabs.includes(path) ? [...s.tabs, path] : s.tabs, active: tab ? path : s.active }));
    const b = this.state.buffers[path];
    if (b && b.state !== "error") return;
    await this.read(path);
  }

  private async read(path: string) {
    const h = this.host.handle();
    if (!h) return;
    this.patchBuffer(path, { state: "loading", error: null });
    try {
      const r = await h.files.read(path);
      this.patchBuffer(path, { saved: r.content, text: r.content, state: "ready", error: null });
    } catch (e) {
      this.patchBuffer(path, { state: "error", error: errMsg(e) });
    }
  }

  activate(path: string) {
    if (this.state.tabs.includes(path)) this.store.set({ active: path });
  }

  close(path: string) {
    this.store.set((s) => {
      const tabs = s.tabs.filter((t) => t !== path);
      const buffers = { ...s.buffers };
      delete buffers[path];
      const i = s.tabs.indexOf(path);
      return { tabs, buffers, active: s.active === path ? (tabs[Math.min(i, tabs.length - 1)] ?? null) : s.active, failure: s.failure?.path === path ? null : s.failure };
    });
  }

  isDirty(path: string) {
    const b = this.state.buffers[path];
    return !!b && b.state === "ready" && b.text !== b.saved;
  }

  /** the editor's text changed */
  edit(path: string, text: string) {
    const b = this.state.buffers[path];
    if (!b || b.state !== "ready" || b.text === text) return;
    this.patchBuffer(path, { text });
  }

  /** save = `files.write` (+ revision), then refresh, Player reload and check */
  async save(path: string, message?: string): Promise<boolean> {
    const h = this.host.handle();
    const b = this.state.buffers[path];
    if (!h || !b || b.state !== "ready" || this.busy) return false;
    this.busy = true;
    this.store.set({ saving: path, failure: null });
    const text = b.text;
    try {
      // The base is the file as read just now, not the SDK's last snapshot: a snapshot refreshed by an event would
      // already contain an outside change to this file and let the save overwrite it silently. The tree token of this
      // read is then checked by the bridge under its write lock, which closes the window between read and write (HEAD moving without
      // a change to the tree, such as a render, is harmless, so no HEAD check).
      let now: { content: string; tree: string };
      try {
        now = await h.files.read(path);
      } catch (e) {
        // never write without a base: a failed read (the file is gone, a transient error) fails the save instead
        const gone = errCode(e) === "E_NOT_FOUND";
        this.store.set({ failure: { path, code: gone ? "E_REVISION_CONFLICT" : errCode(e), conflict: gone, message: gone ? `${path} was removed from the project` : `Could not check ${path} before saving: ${errMsg(e)}` } });
        return false;
      }
      if (now.content !== b.saved) {
        this.store.set({ failure: { path, code: "E_REVISION_CONFLICT", conflict: true, message: `${path} changed in the project after you opened it` } });
        return false;
      }
      this.host.markOwnWrite?.();
      const r = await h.files.write(path, text, { message: message ?? `Edit ${path}`, baseTree: now.tree, baseRevision: null });
      this.patchBuffer(path, { saved: text });
      this.store.set((s) => ({ saves: s.saves + 1 }));
      await this.host.refresh();
      this.lastTree = this.host.treeToken();
      if (r.changed) this.host.notify("success", `Saved ${path} as revision ${r.revision.id.slice(0, 7)}`);
      void this.host.reloadPlayer().catch(() => {}); // not awaited: a scene that never settles must not hold back the check
      this.busy = false;
      this.store.set({ saving: null });
      await this.check();
      return true;
    } catch (e) {
      const code = errCode(e);
      this.store.set({ failure: { path, code, message: errMsg(e), conflict: code === "E_REVISION_CONFLICT" } });
      return false;
    } finally {
      this.busy = false;
      this.store.set({ saving: null });
    }
  }

  /** after a conflict (or any time): drop the local edit and take what the project holds now */
  async reload(path: string) {
    const h = this.host.handle();
    if (!h) return;
    await h.snapshot().catch(() => {}); // a fresh base for the next save
    await this.host.refresh();
    this.lastTree = this.host.treeToken();
    this.store.set((s) => ({ failure: s.failure?.path === path ? null : s.failure }));
    await this.read(path);
  }

  async check() {
    this.store.set({ checking: true, checkError: null });
    try {
      const r = await this.host.check();
      this.store.set({ problems: sortProblems(parseFindings(r.findings)), checking: false });
    } catch (e) {
      this.store.set({ checking: false, checkError: errMsg(e) });
    }
  }

  /** open the file of a problem and ask the editor to show its line */
  async goto(p: Problem) {
    if (!p.file) return;
    await this.open(p.file);
    if (p.line !== null) this.store.set((s) => ({ reveal: { file: p.file!, line: p.line!, n: (s.reveal?.n ?? 0) + 1 } }));
  }

  /**
   * The project changed outside this session (agent revision, external edit, rollback): clean buffers follow the
   * project; a buffer with unsaved edits is left alone, and its next save reports the conflict.
   */
  async onProjectChanged() {
    const tree = this.host.treeToken();
    if (tree === this.lastTree || this.busy) return;
    this.lastTree = tree;
    void this.loadList();
    const h = this.host.handle();
    if (!h) return;
    for (const b of Object.values(this.state.buffers)) {
      if (b.state !== "ready" || b.text !== b.saved) continue;
      try {
        const r = await h.files.read(b.path);
        if (r.content !== b.saved) this.patchBuffer(b.path, { saved: r.content, text: r.content });
      } catch {
        /* the file is gone: the next save recreates it */
      }
    }
  }
}
