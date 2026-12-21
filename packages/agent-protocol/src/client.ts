/**
 * Agent Host client. `AgentHost` is the interface the UI depends on; `HttpAgentHost` talks to `mosio-agent serve`
 * (HTTP + WebSocket), `createMockHost` (mock-host.ts) runs the same contract in the browser for showcases/tests.
 *
 * Event delivery is ordered and gapless: the stream is opened with `since=<lastSeq>`; on reconnect it resumes from
 * the last applied seq; any gap triggers a replay over HTTP. Duplicates are dropped by seq.
 */

import { type AgentEvent, type AgentError, type ArtifactSummary, type ProviderInfo, type Proposal, type SessionMeta, type VisualContext, parseEvent } from "./types.ts";

export class AgentHostError extends Error implements AgentError {
  code: string;
  retryable: boolean;
  fix?: string;
  details?: unknown;
  status: number;
  constructor(e: AgentError, status = 0) {
    super(e.message);
    this.code = e.code;
    this.retryable = e.retryable;
    this.fix = e.fix;
    this.details = e.details;
    this.status = status;
  }
}

export type ConnectionState = "connecting" | "open" | "reconnecting" | "closed";

export interface Subscription {
  close(): void;
}

export interface AgentHost {
  readonly kind: "http" | "mock";
  providers(): Promise<ProviderInfo[]>;
  listSessions(): Promise<SessionMeta[]>;
  createSession(provider: string, title?: string): Promise<SessionMeta>;
  getSession(id: string): Promise<SessionMeta>;
  forkSession(id: string, atSeq?: number): Promise<SessionMeta>;
  events(id: string, since?: number): Promise<AgentEvent[]>;
  /** Ordered live events from `since` (exclusive). `onEvent` never sees a duplicate or a gap. */
  subscribe(id: string, since: number, onEvent: (e: AgentEvent) => void, onState?: (s: ConnectionState) => void): Subscription;
  prompt(id: string, text: string, context?: VisualContext, clientMsgId?: string): Promise<{ turn_id: string }>;
  cancel(id: string): Promise<boolean>;
  setContext(id: string, context: VisualContext): Promise<void>;
  answerPermission(id: string, requestId: string, optionId: string | null): Promise<void>;
  rebase(id: string): Promise<string>;
  /** `digest` is required to approve: the content digest the reviewer saw. */
  decideProposal(proposalId: string, action: "approve" | "reject" | "revert", digest?: string): Promise<Proposal>;
  editArtifact(artifactId: string, baseVersion: number, data: Record<string, unknown>, note?: string): Promise<ArtifactSummary>;
  decideArtifact(artifactId: string, action: "approve" | "reject" | "select", opts?: { version?: number; option?: string }): Promise<ArtifactSummary>;
  /** Raw ACP traffic (playground only). */
  protocol?(id: string, offset?: number): Promise<{ ts_ms: number; dir: "in" | "out"; msg: unknown }[]>;
  /** URL for a project-relative media path (previews, storyboard frames). */
  mediaUrl(path: string): string;
}

export interface HttpHostOptions {
  /** e.g. http://127.0.0.1:7421 */
  baseUrl: string;
  token: string;
  fetch?: typeof fetch;
  WebSocket?: typeof WebSocket;
  /** Reconnect backoff in ms: initial, max. */
  backoff?: [number, number];
}

export function newClientMsgId(): string {
  const c = globalThis.crypto;
  return c && "randomUUID" in c ? `m_${c.randomUUID().replace(/-/g, "").slice(0, 24)}` : `m_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 10)}`;
}

export class HttpAgentHost implements AgentHost {
  readonly kind = "http" as const;
  private base: string;
  private token: string;
  private f: typeof fetch;
  private WS: typeof WebSocket;
  private backoff: [number, number];

  constructor(o: HttpHostOptions) {
    this.base = o.baseUrl.replace(/\/$/, "");
    this.token = o.token;
    this.f = o.fetch ?? globalThis.fetch.bind(globalThis);
    this.WS = o.WebSocket ?? globalThis.WebSocket;
    this.backoff = o.backoff ?? [250, 5000];
  }

  private async req<T>(method: string, path: string, body?: unknown): Promise<T> {
    const r = await this.f(`${this.base}${path}`, {
      method,
      headers: { Authorization: `Bearer ${this.token}`, ...(body !== undefined ? { "Content-Type": "application/json" } : {}) },
      body: body !== undefined ? JSON.stringify(body) : undefined,
    });
    const j = (await r.json().catch(() => ({}))) as Record<string, unknown>;
    if (!r.ok) {
      const e = (j.error as AgentError | undefined) ?? { code: "E_TRANSPORT", message: `HTTP ${r.status}`, retryable: r.status >= 500 };
      throw new AgentHostError(e, r.status);
    }
    return j as T;
  }

  async providers() {
    return (await this.req<{ providers: ProviderInfo[] }>("GET", "/api/providers")).providers;
  }
  async listSessions() {
    return (await this.req<{ sessions: SessionMeta[] }>("GET", "/api/sessions")).sessions;
  }
  async createSession(provider: string, title?: string) {
    return (await this.req<{ session: SessionMeta }>("POST", "/api/sessions", { provider, title })).session;
  }
  async getSession(id: string) {
    return (await this.req<{ session: SessionMeta }>("GET", `/api/sessions/${encodeURIComponent(id)}`)).session;
  }
  async forkSession(id: string, atSeq?: number) {
    return (await this.req<{ session: SessionMeta }>("POST", `/api/sessions/${encodeURIComponent(id)}/fork`, { at_seq: atSeq })).session;
  }
  async events(id: string, since = 0) {
    const r = await this.req<{ events: unknown[] }>("GET", `/api/sessions/${encodeURIComponent(id)}/events?since=${since}`);
    return r.events.map(parseEvent).filter((e): e is AgentEvent => e !== null);
  }
  async prompt(id: string, text: string, context?: VisualContext, clientMsgId = newClientMsgId()) {
    return this.req<{ turn_id: string }>("POST", `/api/sessions/${encodeURIComponent(id)}/prompt`, { text, context, client_msg_id: clientMsgId });
  }
  async cancel(id: string) {
    return (await this.req<{ cancelled: boolean }>("POST", `/api/sessions/${encodeURIComponent(id)}/cancel`)).cancelled;
  }
  async setContext(id: string, context: VisualContext) {
    await this.req("POST", `/api/sessions/${encodeURIComponent(id)}/context`, context);
  }
  async answerPermission(id: string, requestId: string, optionId: string | null) {
    await this.req("POST", `/api/sessions/${encodeURIComponent(id)}/permissions/${encodeURIComponent(requestId)}`, { option_id: optionId });
  }
  async rebase(id: string) {
    return (await this.req<{ base_revision: string }>("POST", `/api/sessions/${encodeURIComponent(id)}/rebase`)).base_revision;
  }
  async decideProposal(pid: string, action: "approve" | "reject" | "revert", digest?: string) {
    return (await this.req<{ proposal: Proposal }>("POST", `/api/proposals/${encodeURIComponent(pid)}/${action}`, digest ? { proposal_digest: digest } : undefined)).proposal;
  }
  async editArtifact(aid: string, baseVersion: number, data: Record<string, unknown>, note?: string) {
    return (await this.req<{ artifact: ArtifactSummary }>("PUT", `/api/artifacts/${encodeURIComponent(aid)}`, { base_version: baseVersion, data, note })).artifact;
  }
  async decideArtifact(aid: string, action: "approve" | "reject" | "select", opts: { version?: number; option?: string } = {}) {
    return (await this.req<{ artifact: ArtifactSummary }>("POST", `/api/artifacts/${encodeURIComponent(aid)}/${action}`, opts)).artifact;
  }
  async protocol(id: string, offset = 0) {
    return (await this.req<{ messages: { ts_ms: number; dir: "in" | "out"; msg: unknown }[] }>("GET", `/api/sessions/${encodeURIComponent(id)}/protocol?offset=${offset}`)).messages;
  }
  mediaUrl(path: string) {
    return `${this.base}/api/files?path=${encodeURIComponent(path)}&token=${encodeURIComponent(this.token)}`;
  }

  subscribe(id: string, since: number, onEvent: (e: AgentEvent) => void, onState?: (s: ConnectionState) => void): Subscription {
    let last = since;
    let closed = false;
    let ws: WebSocket | null = null;
    let attempt = 0;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const deliver = (e: AgentEvent) => {
      if (e.seq <= last) return;
      if (e.seq !== last + 1) {
        // Gap: replay over HTTP, then continue.
        void this.events(id, last).then((evs) => evs.forEach(deliver));
        return;
      }
      last = e.seq;
      onEvent(e);
    };
    const open = () => {
      if (closed) return;
      onState?.(attempt === 0 ? "connecting" : "reconnecting");
      const url = `${this.base.replace(/^http/, "ws")}/api/sessions/${encodeURIComponent(id)}/stream?since=${last}&token=${encodeURIComponent(this.token)}`;
      ws = new this.WS(url);
      ws.onopen = () => {
        attempt = 0;
        onState?.("open");
      };
      ws.onmessage = (m) => {
        let v: unknown;
        try {
          v = JSON.parse(String(m.data));
        } catch {
          return;
        }
        const e = parseEvent(v);
        if (e) deliver(e);
      };
      ws.onclose = () => {
        ws = null;
        if (closed) return;
        attempt += 1;
        const [a, b] = this.backoff;
        timer = setTimeout(open, Math.min(b, a * 2 ** Math.min(attempt, 6)));
        onState?.("reconnecting");
      };
      ws.onerror = () => ws?.close();
    };
    open();
    return {
      close: () => {
        closed = true;
        if (timer) clearTimeout(timer);
        ws?.close();
        onState?.("closed");
      },
    };
  }
}
