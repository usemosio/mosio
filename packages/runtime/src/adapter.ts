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
  EventFrame,
  EngineEvent,
  featureOf,
  type CapabilitiesData,
  type EngineEventData,
  type FeatureName,
  type MethodName,
  type MethodParams,
  type MethodResult,
} from "@mosio/protocol";
import type { z } from "zod";
import type { HelloResult } from "@mosio/protocol";
import type { Channel } from "./channel.ts";

/** event types this client understands (EngineEvent variants) */
const KNOWN_EVENT_TYPES = new Set<string>(EngineEvent.options.map((o) => o.shape.type.value));

export type ConnectionState = "idle" | "connecting" | "open" | "reconnecting" | "closed";

export interface CallOptions {
  signal?: AbortSignal;
  /** optimistic concurrency for mutating methods: HEAD the caller's view was based on (null/omitted = no HEAD check) */
  baseRevision?: string | null;
  /** optimistic concurrency for mutating methods: working-tree token from the caller's last snapshot */
  baseTree?: string | null;
  /** mutations: reuse to retry safely after E_TIMEOUT / E_TRANSPORT (returned in error.details.idempotency_key) */
  idempotencyKey?: string;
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
const instanceTag = Math.random().toString(36).slice(2, 8);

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
    let live = true;
    // events that arrive before the hello reply was applied (a replay delivered ahead of it, e.g. on a microtask
    // channel) are held and handled after lastSeq is set from the hello
    this.handshaking = true;
    this.early = [];
    ch.onMessage((m) => (this.handshaking && m && typeof m === "object" && "seq" in m ? this.early.push(m) : this.onMessage(m)));
    // a close from a channel that is no longer the current one (a failed handshake, a replaced transport) is not this connection's
    ch.onClose((r) => (live && this.ch === ch ? this.onClose(r) : undefined));
    let hello: z.output<typeof HelloResult>;
    try {
      hello = await this.rawCall("session.hello", {
        protocol: { min: PROTOCOL_MIN_VERSION, max: PROTOCOL_VERSION },
        client: this.o.client ?? { name: "@mosio/runtime", version: "0.1.0" },
        ...(this.sessionId ? { resume: { session_id: this.sessionId, last_seq: this.lastSeq } } : {}),
      }, { timeoutMs: 10_000 });
    } catch (e) {
      // the handshake failed: do not leave the transport open (a socket per failed reconnect attempt)
      live = false;
      this.handshaking = false;
      this.early = [];
      if (this.ch === ch) this.ch = null;
      try {
        ch.close();
      } catch {
        /* already closed */
      }
      throw e;
    }
    if (isReconnect && !hello.resumed) {
      // events were lost: tell subscribers to refetch snapshots instead of trusting incremental state
      this.listeners.forEach((f) => f({ type: "session.resynced", reason: "event replay unavailable after reconnect" }, hello.last_seq));
    }
    this.sessionId = hello.session_id;
    this.lastSeq = hello.last_seq;
    this.capabilities = hello.capabilities;
    this.handshaking = false;
    const early = this.early;
    this.early = [];
    for (const m of early) this.onMessage(m);
    this.setState("open");
    return hello;
  }

  private handshaking = false;
  private early: unknown[] = [];
  /** events skipped because this client does not know their type (forward compatibility) */
  unknownEvents = 0;
  /** known event types whose payload failed validation (each one triggers session.resynced) */
  invalidEvents = 0;

  private onMessage(m: unknown) {
    if (m && typeof m === "object" && "seq" in m) {
      const frame = EventFrame.safeParse(m);
      if (!frame.success) return;
      const seq = frame.data.seq;
      if (seq <= this.lastSeq) return; // duplicate (e.g. replay after resume)
      if (this.lastSeq > 0 && seq > this.lastSeq + 1) {
        // events were lost on this connection: incremental state can no longer be trusted
        this.listeners.forEach((f) => f({ type: "session.resynced", reason: `event gap ${this.lastSeq + 1}..${seq - 1}` }, seq));
      }
      this.lastSeq = seq;
      const ev = EngineEvent.safeParse(frame.data.event);
      if (!ev.success) {
        if (!KNOWN_EVENT_TYPES.has(frame.data.event.type)) {
          this.unknownEvents++;
          return; // a type this client does not know (newer server): skip, the sequence already advanced
        }
        // a KNOWN type whose payload we cannot read (a field changed incompatibly): never drop it silently
        // incremental state is no longer trustworthy, so subscribers refetch
        this.invalidEvents++;
        this.listeners.forEach((f) => f({ type: "session.resynced", reason: `unreadable ${frame.data.event.type} event` }, seq));
        return;
      }
      this.listeners.forEach((f) => f(ev.data, seq));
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
    if (def.mutating && !opts.idempotencyKey) opts = { ...opts, idempotencyKey: `idk-${crypto.randomUUID()}` };
    return this.rawCall(method, v.data as MethodParams<M>, opts);
  }

  private rawCall<M extends MethodName>(method: M, params: MethodParams<M>, opts: CallOptions = {}): Promise<MethodResult<M>> {
    const ch = this.ch;
    if (!ch) return Promise.reject(new MosioError("E_TRANSPORT", "not connected", { retryable: true }));
    if (opts.signal?.aborted) return Promise.reject(new MosioError("E_CANCELLED", `${method} cancelled before send`));
    const id = `c${++nextId}-${instanceTag}`;
    const timeoutMs = opts.timeoutMs ?? this.o.defaultTimeoutMs ?? 120_000;
    const mutating = METHODS[method].mutating;
    // a mutation whose outcome is unknown is only safe to retry with the same idempotency key
    const unknownOutcome = (code: string, msg: string) =>
      new MosioError(code, msg, { retryable: !!opts.idempotencyKey, details: mutating ? { outcome: "unknown", idempotency_key: opts.idempotencyKey } : undefined });
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.get(id)?.cleanup();
        this.pending.delete(id);
        ch.send({ v: PROTOCOL_VERSION, cancel: id });
        reject(mutating ? unknownOutcome("E_TIMEOUT", `${method} exceeded ${timeoutMs} ms (outcome unknown)`) : new MosioError("E_TIMEOUT", `${method} exceeded ${timeoutMs} ms`, { retryable: true }));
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
        reject: (e: MosioError) => reject(mutating && e.code === "E_TRANSPORT" ? unknownOutcome("E_TRANSPORT", e.message) : e),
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
        ...(mutating ? { base_revision: opts.baseRevision ?? null, base_tree: opts.baseTree ?? null, idempotency_key: opts.idempotencyKey } : {}),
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
