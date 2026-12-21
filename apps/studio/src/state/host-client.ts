/** Browser client of the Studio host API (same origin; token from the page's meta tag). */
import { HOST_TOKEN_HEADER, HOST_TOKEN_META, type AddSceneResult, type CoreCheckView, type CreateVideoRequest, type HostErrorBody, type HostInfo, type OpenedProject, type PrimitiveInfo, type SettingsView, type StudioSettings } from "./host-api.ts";
import type { AgentPresenceView, HostApi } from "./controller.ts";
import type { MergeDoc, ResolutionInput, TakesView } from "./merge.ts";
import { withCode } from "@mosio/protocol";

export class HostError extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(withCode(code, message));
    this.code = code;
  }
}

export function hostTokenFromPage(doc: Document = document): string | null {
  const v = doc.querySelector(`meta[name="${HOST_TOKEN_META}"]`)?.getAttribute("content") ?? null;
  return v && !v.startsWith("%") ? v : null;
}

/** the page's focus update (protocol `FocusUpdate`, mosio.focus/1) */
export interface FocusPost {
  projectId: string;
  selection: unknown;
  playhead: { frame: number; time_s: number } | null;
  scene_id: string | null;
  note_id?: string | null;
}

export class HostClient implements HostApi {
  private token: string;
  private base: string;
  constructor(token: string, base = "") {
    this.token = token;
    this.base = base;
  }
  private async req<T>(path: string, body?: unknown): Promise<T> {
    const r = await fetch(`${this.base}/__studio/api/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: { [HOST_TOKEN_HEADER]: this.token, ...(body === undefined ? {} : { "content-type": "application/json" }) },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const json = (await r.json().catch(() => null)) as (T & { ok?: boolean }) | HostErrorBody | null;
    if (!r.ok || !json || (json as HostErrorBody).ok === false) {
      const e = json as HostErrorBody | null;
      throw new HostError(e?.code ?? `E_HTTP_${r.status}`, e?.message ?? r.statusText);
    }
    return json as T;
  }
  info() {
    return this.req<HostInfo>("info");
  }
  /** tell external agent CLIs what the person is looking at (`mosio.focus/1`; the host writes <project>/.mosio/focus.json) */
  focus(update: FocusPost) {
    return this.req<unknown>("focus", update);
  }
  agent(projectId: string) {
    return this.req<AgentPresenceView>(`agent?project=${encodeURIComponent(projectId)}`);
  }
  takes(projectId: string) {
    return this.req<TakesView>(`takes?project=${encodeURIComponent(projectId)}`);
  }
  mergePreview(projectId: string, target: string) {
    return this.req<MergeDoc>("merge-preview", { projectId, target });
  }
  mergeApply(projectId: string, target: string, resolutions: ResolutionInput[]) {
    return this.req<MergeDoc>("merge-apply", { projectId, target, resolutions });
  }
  open(dir: string, confirmOutside = false) {
    return this.req<OpenedProject>("open", confirmOutside ? { dir, confirmOutside: true } : { dir });
  }
  create(template: string, name: string) {
    return this.req<OpenedProject>("create", { template, name });
  }
  async primitives() {
    return (await this.req<{ primitives: PrimitiveInfo[] }>("primitives")).primitives;
  }
  createVideo(req: CreateVideoRequest) {
    return this.req<OpenedProject>("create-video", req);
  }
  addScene(projectId: string, primitive: string, id?: string) {
    return this.req<AddSceneResult>("add-scene", { projectId, primitive, ...(id ? { id } : {}) });
  }
  settings() {
    return this.req<SettingsView>("settings");
  }
  checkCore(path: string) {
    return this.req<CoreCheckView>("core-check", { path });
  }
  updateSettings(patch: Partial<StudioSettings> & { confirmCore?: boolean }) {
    return this.req<SettingsView>("settings", patch);
  }
}
