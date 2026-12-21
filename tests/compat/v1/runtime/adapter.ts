/**
 * RuntimeAdapter: the single public contract every runtime (mock, local Core, cloud, desktop) implements.
 * The SDK and Player only see this interface, so swapping runtimes never changes calling code.
 */
import {
  METHODS,
  MosioError,
  PROTOCOL_MIN_VERSION,
  PROTOCOL_VERSION,
  ResponseEnvelope,
  EventEnvelope,
  featureOf,
  type CapabilitiesData,
  type EngineEventData,
  type FeatureName,
  type MethodName,
  type MethodParams,
  type MethodResult,
} from "../protocol/index.ts";
import type { z } from "zod";
import type { HelloResult } from "../protocol/index.ts";
import type { Channel } from "./channel.ts";

export type ConnectionState = "idle" | "connecting" | "open" | "reconnecting" | "closed";

export interface CallOptions {
  signal?: AbortSignal;
  /** optimistic concurrency for mutating methods; omitted = the adapter's last known HEAD */
  baseRevision?: string | null;
  timeoutMs?: number;
}

export interface RuntimeAdapter {
  readonly kind: "mock" | "local" | "cloud" | "desktop";
  readonly state: ConnectionState;
  readonly capabilities: CapabilitiesData | null;
  connect(): Promise<z.output<typeof HelloResult>>;
  call<M extends MethodName>(method: M, params: MethodParams<M>, opts?: CallOptions): Promise<MethodResult<M>>;
  supports(feature: FeatureName): boolean;
  subscribe(fn: (event: EngineEventData, seq: number) => void): () => void;
  onState(fn: (s: ConnectionState) => void): () => void;
  close(): Promise<void>;
}

export interface ChannelAdapterOptions {
  kind: RuntimeAdapter["kind"];
  /** opens a fresh channel; called again on reconnect */
  open: () => Promise<Channel>;
  client?: { name: string; version: string };
  defaultTimeoutMs?: number;
  reconnect?: { attempts: number; baseDelayMs: number } | false;
  /** validate results against the method's result schema (default true) */
  validate?: boolean;
}

let nextId = 0;

/** Generic client over any Channel: correlation ids, cancellation, timeouts, validation, reconnect + resume. */
export class ChannelAdapter implements RuntimeAdapter {
  readonly kind: RuntimeAdapter["kind"];
  state: ConnectionState = "idle";
  capabilities: CapabilitiesData | null = null;
  private ch: Channel | null = null;
  private pending = new Map<string, { resolve: (v: unknown) => void; reject: (e: MosioError) => void; method: MethodName; cleanup: () => void }>();
  private listeners = new Set<(e: EngineEventData, seq: number) => void>();
  private stateListeners = new Set<(s: ConnectionState) => void>();
  private sessionId: string | null = null;
  private lastSeq = 0;
  private closing = false;
  private connecting: Promise<z.output<typeof HelloResult>> | null = null;
  constructor(private o: ChannelAdapterOptions) {
    this.kind = o.kind;
  }

  private setState(s: ConnectionState) {
    this.state = s;
    this.stateListeners.forEach((f) => f(s));
  }

  connect() {
    if (this.connecting) return this.connecting;
    this.connecting = this.doConnect(false).finally(() => (this.connecting = null));
    return this.connecting;
  }

  private async doConnect(isReconnect: boolean) {
    this.setState(isReconnect ? "reconnecting" : "connecting");
    const ch = await this.o.open();
    this.ch = ch;
    ch.onMessage((m) => this.onMessage(m));
    ch.onClose((r) => this.onClose(r));
    const hello = await this.rawCall("session.hello", {
      protocol: { min: PROTOCOL_MIN_VERSION, max: PROTOCOL_VERSION },
      client: this.o.client ?? { name: "@mosio/runtime", version: "0.1.0" },
      ...(this.sessionId ? { resume: { session_id: this.sessionId, last_seq: this.lastSeq } } : {}),
    }, { timeoutMs: 10_000 });
    if (isReconnect && !hello.resumed) {
      // events were lost: tell subscribers to refetch snapshots instead of trusting incremental state
      this.listeners.forEach((f) => f({ type: "session.resynced", reason: "event replay unavailable after reconnect" }, hello.last_seq));
    }
    this.sessionId = hello.session_id;
    this.lastSeq = hello.last_seq;
    this.capabilities = hello.capabilities;
    this.setState("open");
    return hello;
  }

  private onMessage(m: unknown) {
    if (m && typeof m === "object" && "seq" in m) {
      const ev = EventEnvelope.safeParse(m);
      if (!ev.success) return;
      if (ev.data.seq <= this.lastSeq) return; // duplicate after resume
      this.lastSeq = ev.data.seq;
      this.listeners.forEach((f) => f(ev.data.event, ev.data.seq));
      return;
    }
    const r = ResponseEnvelope.safeParse(m);
    if (!r.success) return;
    const p = this.pending.get(r.data.id);
    if (!p) return; // late response for a cancelled/timed-out call
    this.pending.delete(r.data.id);
    p.cleanup();
    if (!r.data.ok) return p.reject(MosioError.from(r.data.error));
    if (this.o.validate === false) return p.resolve(r.data.result);
    const parsed = METHODS[p.method].result.safeParse(r.data.result);
    if (!parsed.success) {
      return p.reject(new MosioError("E_BAD_RESPONSE", `${p.method} result failed validation: ${parsed.error.issues.slice(0, 3).map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`));
    }
    p.resolve(parsed.data);
  }

  private onClose(reason: string) {
    this.ch = null;
    for (const [id, p] of this.pending) {
      this.pending.delete(id);
      p.cleanup();
      p.reject(new MosioError("E_TRANSPORT", `connection lost during ${p.method}: ${reason}`, { retryable: true }));
    }
    if (this.closing || this.o.reconnect === false) return this.setState("closed");
    void this.reconnectLoop();
  }

  private async reconnectLoop() {
    const { attempts, baseDelayMs } = this.o.reconnect || { attempts: 6, baseDelayMs: 250 };
    for (let i = 0; i < attempts && !this.closing; i++) {
      this.setState("reconnecting");
      await new Promise((r) => setTimeout(r, baseDelayMs * 2 ** i));
      try {
        await this.doConnect(true);
        return;
      } catch {
        /* next attempt */
      }
    }
    this.setState("closed");
  }

  supports(feature: FeatureName) {
    return this.capabilities?.features[feature]?.supported === true;
  }

  async call<M extends MethodName>(method: M, params: MethodParams<M>, opts: CallOptions = {}): Promise<MethodResult<M>> {
    if (this.state !== "open") await this.connect();
    const def = METHODS[method];
    const feature = featureOf(method, params);
    if (feature && !this.supports(feature)) {
      const note = this.capabilities?.features[feature]?.note;
      throw new MosioError("E_UNSUPPORTED", `${method} is not supported by the ${this.kind} runtime${note ? ` (${note})` : ""}`, { details: { feature } });
    }
    const v = def.params.safeParse(params);
    if (!v.success) throw new MosioError("E_BAD_REQUEST", `${method}: ${v.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`);
    return this.rawCall(method, v.data as MethodParams<M>, opts);
  }

  private rawCall<M extends MethodName>(method: M, params: MethodParams<M>, opts: CallOptions = {}): Promise<MethodResult<M>> {
    const ch = this.ch;
    if (!ch) return Promise.reject(new MosioError("E_TRANSPORT", "not connected", { retryable: true }));
    if (opts.signal?.aborted) return Promise.reject(new MosioError("E_CANCELLED", `${method} cancelled before send`));
    const id = `c${++nextId}`;
    const timeoutMs = opts.timeoutMs ?? this.o.defaultTimeoutMs ?? 120_000;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        ch.send({ v: PROTOCOL_VERSION, cancel: id });
        reject(new MosioError("E_TIMEOUT", `${method} exceeded ${timeoutMs} ms`, { retryable: true }));
      }, timeoutMs);
      const onAbort = () => {
        if (!this.pending.delete(id)) return;
        clearTimeout(timer);
        ch.send({ v: PROTOCOL_VERSION, cancel: id });
        reject(new MosioError("E_CANCELLED", `${method} cancelled`));
      };
      opts.signal?.addEventListener("abort", onAbort, { once: true });
      this.pending.set(id, {
        resolve: resolve as (v: unknown) => void,
        reject,
        method,
        cleanup: () => {
          clearTimeout(timer);
          opts.signal?.removeEventListener("abort", onAbort);
        },
      });
      ch.send({
        v: PROTOCOL_VERSION,
        id,
        method,
        params,
        ...(METHODS[method].mutating ? { base_revision: opts.baseRevision === undefined ? null : opts.baseRevision } : {}),
        timeout_ms: timeoutMs,
      });
    });
  }

  subscribe(fn: (e: EngineEventData, seq: number) => void) {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  }

  onState(fn: (s: ConnectionState) => void) {
    this.stateListeners.add(fn);
    return () => void this.stateListeners.delete(fn);
  }

  async close() {
    this.closing = true;
    this.ch?.close();
    this.setState("closed");
  }

  /** test hook: drop the transport without closing the adapter (simulates a network failure) */
  _dropTransport() {
    this.ch?.close();
  }
}
