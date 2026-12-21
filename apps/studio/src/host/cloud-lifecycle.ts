/**
 * What the web Studio needs beyond the plain client (docs/STUDIO-CLOUD-HOST.md, M6): preview labels that stay valid, and
 * the situations a long-lived tab meets (session ended, edited elsewhere, connection lost) as signals for the page.
 */
import { MosioError, type EngineEventData } from "@mosio/protocol";
import type { RuntimeAdapter } from "@mosio/runtime";
import type { HostSignal } from "./types.ts";

export class Signals {
  private subs = new Set<(s: HostSignal) => void>();
  private expired = false;
  on = (fn: (s: HostSignal) => void) => (this.subs.add(fn), () => void this.subs.delete(fn));
  emit(s: HostSignal) {
    // a dead session fails every call after it: say it once
    if (s.kind === "session_expired") {
      if (this.expired) return;
      this.expired = true;
    }
    this.subs.forEach((f) => f(s));
  }
}

const codeOf = (e: unknown) => (e as { code?: unknown } | null)?.code;
export const isUnauthorized = (e: unknown) => codeOf(e) === "E_UNAUTHORIZED";
export const isPreviewGone = (e: unknown) => codeOf(e) === "E_PREVIEW_GONE" || (e instanceof Error && /E_PREVIEW_GONE/.test(e.message));
/** a write that lost to another edit (an MCP edit, another tab) */
export const isConflict = (e: unknown) => codeOf(e) === "E_REVISION_CONFLICT" || (e as { details?: { kind?: unknown } } | null)?.details?.kind === "project_edited";

export interface OpenLabel {
  previewBase: string | null;
  previewTtlSecs: number | null;
}

/**
 * The preview origin's name is a label for one project version that expires (about 6 h). Keeps the current label per
 * project, renews it before it runs out, and again when the project moves to a new version; `run` retries once with a
 * fresh label when the preview answers `E_PREVIEW_GONE`.
 */
export class PreviewLabels {
  private cur = new Map<string, { base: string; expiresAt: number }>();
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private inflight = new Map<string, Promise<string | null>>();
  private subs = new Set<(projectId: string, base: string | null) => void>();
  constructor(
    private fetchLabel: (projectId: string) => Promise<OpenLabel>,
    private now: () => number = Date.now,
  ) {}

  /** a label the host just handed out (the answer of `open`) */
  set(projectId: string, l: OpenLabel) {
    const t = this.timers.get(projectId);
    if (t) clearTimeout(t);
    this.timers.delete(projectId);
    if (!l.previewBase || !l.previewTtlSecs) return void this.cur.delete(projectId);
    const ttl = l.previewTtlSecs * 1000;
    this.cur.set(projectId, { base: l.previewBase, expiresAt: this.now() + ttl });
    // renew ahead of the end: 10 minutes, or a fifth of a short life
    this.timers.set(projectId, setTimeout(() => void this.refresh(projectId).catch(() => {}), Math.max(1000, ttl - Math.min(600_000, ttl / 5))));
  }

  /** the label to use now; null when the host serves no preview origin */
  async base(projectId: string): Promise<string | null> {
    const c = this.cur.get(projectId);
    if (c && c.expiresAt - this.now() > 60_000) return c.base;
    return this.refresh(projectId);
  }

  refresh(projectId: string): Promise<string | null> {
    const running = this.inflight.get(projectId);
    if (running) return running;
    const p = this.fetchLabel(projectId)
      .then((l) => {
        this.set(projectId, l);
        this.subs.forEach((f) => f(projectId, l.previewBase));
        return l.previewBase;
      })
      .finally(() => this.inflight.delete(projectId));
    this.inflight.set(projectId, p);
    return p;
  }

  /** the project has a new version: the old label would answer E_PREVIEW_GONE soon, so renew now (failures surface on the next `base`) */
  newVersion(projectId: string) {
    this.cur.delete(projectId);
    void this.refresh(projectId).catch(() => {});
  }

  async run<T>(projectId: string, fn: (base: string) => Promise<T>): Promise<T> {
    const go = async (fresh: boolean) => {
      const base = await (fresh ? this.refresh(projectId) : this.base(projectId));
      if (!base) throw new MosioError("E_UNSUPPORTED", "this host serves no preview origin");
      return fn(base);
    };
    try {
      return await go(false);
    } catch (e) {
      if (!isPreviewGone(e)) throw e;
      return go(true);
    }
  }

  /** called with the new label after every renewal (a preview that is showing should reload from it) */
  onChange(fn: (projectId: string, base: string | null) => void) {
    this.subs.add(fn);
    return () => void this.subs.delete(fn);
  }

  dispose() {
    this.timers.forEach((t) => clearTimeout(t));
    this.timers.clear();
    this.subs.clear();
  }
}

const NEW_VERSION = new Set<EngineEventData["type"]>(["project.changed", "revision.created", "revision.head_moved"]);

/**
 * Hooks a cloud runtime up to the page's signals and the preview labels without changing its type: a session that ended
 * (401), a write that lost to another edit, new versions, and the connection going away and coming back.
 */
export function watchRuntime(rt: RuntimeAdapter, projectId: string, hooks: { signals: Signals; labels: PreviewLabels; loginUrl: string }): RuntimeAdapter {
  const { signals, labels, loginUrl } = hooks;
  const guard = (e: unknown) => {
    if (isUnauthorized(e)) signals.emit({ kind: "session_expired", loginUrl });
    else if (isConflict(e)) signals.emit({ kind: "conflict" });
  };
  const call = rt.call.bind(rt);
  const connect = rt.connect.bind(rt);
  const close = rt.close.bind(rt);
  rt.call = (async (...a: Parameters<typeof call>) => call(...a).catch((e) => (guard(e), Promise.reject(e)))) as typeof rt.call;
  rt.connect = async () => connect().catch((e) => (guard(e), Promise.reject(e)));
  let closing = false;
  rt.close = async () => ((closing = true), close());
  rt.subscribe((e) => {
    if (NEW_VERSION.has(e.type) && "project_id" in e && e.project_id === projectId) labels.newVersion(projectId);
    if (e.type === "session.resynced") labels.newVersion(projectId);
  });
  let was = rt.state;
  rt.onState((s) => {
    if (!closing) {
      if (s === "reconnecting") signals.emit({ kind: "reconnecting" });
      else if (s === "open" && was === "reconnecting") signals.emit({ kind: "reconnected" });
      else if (s === "closed") signals.emit({ kind: "offline" });
    }
    was = s;
  });
  return rt;
}
