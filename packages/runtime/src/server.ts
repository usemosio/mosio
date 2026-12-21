/**
 * Server-side protocol dispatcher shared by the mock runtime and the Node bridge for the local Core.
 * Handles: version negotiation, sessions, event sequencing + replay buffer (resume), param validation,
 * per-request AbortSignal (cancel envelopes and deadlines), revision conflict checks, structured errors.
 */
import {
  CancelEnvelope,
  METHODS,
  MosioError,
  PROTOCOL_MIN_VERSION,
  PROTOCOL_VERSION,
  RETRYABLE_CODES,
  RequestEnvelope,
  featureOf,
  negotiate,
  type CapabilitiesData,
  type EngineEventData,
  type MethodName,
  type MethodResult,
} from "@mosio/protocol";
import type { z } from "zod";
import type { Channel } from "./channel.ts";

export interface HandlerContext {
  signal: AbortSignal;
  /** HEAD the client's view was based on (mutations); engines check it UNDER their own write lock */
  baseRevision: string | null | undefined;
  /** working-tree token the client's view was based on (mutations) */
  baseTree: string | null | undefined;
  sessionId: string;
  /** current event sequence: snapshots carry it as their resync anchor */
  lastSeq: number;
  /** mutations: the client's idempotency key (engines may pass it to the Core) */
  idempotencyKey?: string;
}

export type MethodHandlers = {
  [M in MethodName]?: (params: z.output<(typeof METHODS)[M]["params"]>, ctx: HandlerContext) => Promise<MethodResult<M>> | MethodResult<M>;
};

export interface Engine {
  capabilities(): CapabilitiesData;
  handlers: MethodHandlers;
}

interface Session {
  id: string;
  channels: Set<Channel>;
  /** request ids in flight on ANY of this session's channels (duplicates are refused session-wide) */
  ids: Set<string>;
}
const IDEM_TTL_MS = 10 * 60_000;
/** hard cap; entries younger than the TTL are evicted only past this (oldest first), so the ≥ 10 min retention holds below it */
const IDEM_MAX = 10_000;
type Outcome = { ok: true; result: unknown } | { ok: false; error: unknown };
interface IdemEntry {
  at: number;
  /** method + params fingerprint: reusing a key for a different mutation is refused */
  fp: string;
  /** the HANDLER's outcome (not the reply race): settles when the mutation really finished */
  done: Promise<Outcome>;
}

export class RuntimeServer {
  /** idempotency_key → outcome of the first execution (server-wide; TTL ≥ 10 min, see IDEM_MAX) */
  private idem = new Map<string, IdemEntry>();
  private pruneIdem() {
    const now = Date.now();
    for (const [k, v] of this.idem) if (now - v.at > IDEM_TTL_MS) this.idem.delete(k);
    while (this.idem.size > IDEM_MAX) this.idem.delete(this.idem.keys().next().value!);
  }

  private seq = 0;
  private buffer: { seq: number; event: EngineEventData }[] = [];
  private sessions = new Map<string, Session>();
  private bufferSize: number;
  constructor(private engine: Engine, opts: { bufferSize?: number } = {}) {
    this.bufferSize = opts.bufferSize ?? 512;
  }

  get lastSeq() {
    return this.seq;
  }

  /** Broadcast an event to every connected session (and keep it for resume). */
  emit(event: EngineEventData) {
    const seq = ++this.seq;
    this.buffer.push({ seq, event });
    if (this.buffer.length > this.bufferSize) this.buffer.shift();
    for (const s of this.sessions.values()) for (const ch of s.channels) ch.send({ v: PROTOCOL_VERSION, seq, event });
  }

  /** Attach a transport. Returns a detach function. */
  accept(ch: Channel): () => void {
    const inflight = new Map<string, AbortController>();
    let session: Session | null = null;
    const offMsg = ch.onMessage(async (raw) => {
      const cancel = CancelEnvelope.safeParse(raw);
      if (cancel.success) {
        inflight.get(cancel.data.cancel)?.abort(new MosioError("E_CANCELLED", "cancelled by client"));
        return;
      }
      const req = RequestEnvelope.safeParse(raw);
      if (!req.success) {
        const id = (raw as { id?: unknown })?.id;
        if (typeof id === "string") ch.send({ v: PROTOCOL_VERSION, id, ok: false, error: { code: "E_BAD_REQUEST", message: "malformed request envelope", retryable: false } });
        return;
      }
      const { id, method, params, base_revision, base_tree, timeout_ms, idempotency_key } = req.data;
      const reply = (r: { ok: true; result: unknown } | { ok: false; error: unknown }) => ch.send({ v: PROTOCOL_VERSION, id, ...r });
      if (inflight.has(id) || session?.ids.has(id)) {
        // a second request reusing an in-flight id would make responses ambiguous: refuse it, keep the first
        return reply({ ok: false, error: { code: "E_DUPLICATE_REQUEST", message: `request id ${id} is already in flight`, retryable: false } });
      }
      try {
        if (method === "session.hello") {
          const hp = METHODS["session.hello"].params.safeParse(params);
          if (!hp.success) throw new MosioError("E_BAD_REQUEST", `session.hello: ${hp.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`);
          const p = hp.data;
          const v = negotiate(p.protocol, { min: PROTOCOL_MIN_VERSION, max: PROTOCOL_VERSION });
          if (v === null) throw new MosioError("E_PROTOCOL_VERSION", `client speaks ${p.protocol.min}..${p.protocol.max}, server ${PROTOCOL_MIN_VERSION}..${PROTOCOL_VERSION}`, { fix: "upgrade the older side" });
          let resumed = false;
          if (p.resume && this.sessions.has(p.resume.session_id)) {
            const oldest = this.buffer[0]?.seq ?? this.seq + 1;
            if (p.resume.last_seq >= oldest - 1) {
              session = this.sessions.get(p.resume.session_id)!;
              resumed = true;
            }
          }
          if (!session) {
            session = { id: `s-${crypto.randomUUID()}`, channels: new Set(), ids: new Set() };
            this.sessions.set(session.id, session);
          }
          session.channels.add(ch);
          const result = { protocol: v, session_id: session.id, resumed, last_seq: resumed ? p.resume!.last_seq : this.seq, capabilities: this.engine.capabilities() };
          reply({ ok: true, result });
          if (resumed) for (const e of this.buffer) if (e.seq > p.resume!.last_seq) ch.send({ v: PROTOCOL_VERSION, seq: e.seq, event: e.event });
          return;
        }
        if (!session) throw new MosioError("E_BAD_REQUEST", "session.hello must be the first request");
        if (method === "capabilities.get") return reply({ ok: true, result: this.engine.capabilities() });
        // unknown methods are refused, never guessed (a newer client must negotiate or check capabilities first)
        if (!(method in METHODS)) throw new MosioError("E_UNKNOWN_METHOD", `unknown method ${method}`);
        const m = method as MethodName;
        const def = METHODS[m];
        const handler = this.engine.handlers[m] as ((p: unknown, c: HandlerContext) => unknown) | undefined;
        const caps = this.engine.capabilities();
        const feature = featureOf(m, params);
        if (!handler || (feature && !caps.features[feature]?.supported)) {
          throw new MosioError("E_UNSUPPORTED", `${m} is not supported by this runtime`, { details: { feature } });
        }
        const parsed = def.params.safeParse(params);
        if (!parsed.success) throw new MosioError("E_BAD_REQUEST", parsed.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; "));
        // idempotent replay: same key → the outcome of the FIRST execution, even if that request timed out,
        // was cancelled or its connection dropped (keys are server-wide, so they survive a non-resumed reconnect)
        const sess = session;
        const fp = idempotency_key ? `${m}\u0000${JSON.stringify(params)}` : "";
        if (def.mutating && idempotency_key) {
          this.pruneIdem();
          const prior = this.idem.get(idempotency_key);
          if (prior) {
            if (prior.fp !== fp) throw new MosioError("E_BAD_REQUEST", "idempotency_key was already used for a different mutation", { fix: "use a fresh key per logical mutation" });
            return reply(await prior.done);
          }
        }
        const ac = new AbortController();
        inflight.set(id, ac);
        sess.ids.add(id);
        const timer = timeout_ms ? setTimeout(() => ac.abort(new MosioError("E_TIMEOUT", `deadline ${timeout_ms} ms`, { retryable: !def.mutating })), timeout_ms) : null;
        const toOutcome = (p: Promise<unknown>): Promise<Outcome> =>
          p.then((result) => ({ ok: true as const, result }), (e) => ({ ok: false as const, error: MosioError.from(e).toJSON() }));
        // the handler keeps running after a deadline/cancel when it can no longer stop (e.g. a write already started)
        const handled = toOutcome(Promise.resolve().then(() => handler(parsed.data, { signal: ac.signal, baseRevision: base_revision, baseTree: base_tree, sessionId: sess.id, lastSeq: this.seq, idempotencyKey: idempotency_key })));
        if (def.mutating && idempotency_key) {
          const key = idempotency_key;
          this.idem.set(key, { at: Date.now(), fp, done: handled });
          // A retryable failure (cancelled while queued, E_BUSY, E_TIMEOUT, transport/renderer crashes) is NOT the
          // outcome to replay: the spec says "retry with the same key", so that retry must execute.
          // Writes that did land are still caught by the base_revision / base_tree check on the retry.
          void handled.then((r) => {
            const code = r.ok ? null : String((r.error as { code?: unknown })?.code ?? "");
            if (code && (code === "E_CANCELLED" || RETRYABLE_CODES.has(code)) && this.idem.get(key)?.done === handled) this.idem.delete(key);
          });
        }
        const aborted = new Promise<Outcome>((res) => ac.signal.addEventListener("abort", () => res({ ok: false, error: MosioError.from(ac.signal.reason).toJSON() }), { once: true }));
        try {
          reply(await Promise.race([handled, aborted]));
        } finally {
          if (timer) clearTimeout(timer);
          inflight.delete(id);
          sess.ids.delete(id);
        }
      } catch (e) {
        reply({ ok: false, error: MosioError.from(e).toJSON() });
      }
    });
    const offClose = ch.onClose(() => detach());
    const detach = () => {
      offMsg();
      offClose();
      inflight.forEach((c) => c.abort(new MosioError("E_CANCELLED", "connection closed")));
      session?.channels.delete(ch);
    };
    return detach;
  }
}
