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
  RequestEnvelope,
  featureOf,
  negotiate,
  type CapabilitiesData,
  type EngineEventData,
  type MethodName,
  type MethodResult,
} from "../protocol/index.ts";
import type { z } from "zod";
import type { Channel } from "./channel.ts";

export interface HandlerContext {
  signal: AbortSignal;
  baseRevision: string | null | undefined;
  sessionId: string;
}

export type MethodHandlers = {
  [M in MethodName]?: (params: z.output<(typeof METHODS)[M]["params"]>, ctx: HandlerContext) => Promise<MethodResult<M>> | MethodResult<M>;
};

export interface Engine {
  capabilities(): CapabilitiesData;
  handlers: MethodHandlers;
  /** current HEAD for a project, used for base_revision conflict checks; undefined = cannot check */
  head?(projectId: string): Promise<string | null | undefined>;
}

interface Session {
  id: string;
  channels: Set<Channel>;
}

export class RuntimeServer {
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
      const { id, method, params, base_revision, timeout_ms } = req.data;
      const reply = (r: { ok: true; result: unknown } | { ok: false; error: unknown }) => ch.send({ v: PROTOCOL_VERSION, id, ...r });
      try {
        if (method === "session.hello") {
          const p = METHODS["session.hello"].params.parse(params);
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
            session = { id: `s-${crypto.randomUUID()}`, channels: new Set() };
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
        if (method === "events.ack") return reply({ ok: true, result: { ok: true } });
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
        if (def.mutating && base_revision !== undefined && base_revision !== null && this.engine.head) {
          const pid = (parsed.data as { project_id?: string }).project_id;
          const head = pid ? await this.engine.head(pid) : undefined;
          if (head !== undefined && head !== base_revision) {
            throw new MosioError("E_REVISION_CONFLICT", `base revision ${base_revision} is not HEAD (${head})`, {
              fix: "refetch the project snapshot, re-apply the change on the new HEAD",
              retryable: false,
              details: { base_revision, head },
            });
          }
        }
        const ac = new AbortController();
        inflight.set(id, ac);
        const timer = timeout_ms ? setTimeout(() => ac.abort(new MosioError("E_TIMEOUT", `deadline ${timeout_ms} ms`, { retryable: true })), timeout_ms) : null;
        try {
          const result = await Promise.race([
            Promise.resolve(handler(parsed.data, { signal: ac.signal, baseRevision: base_revision, sessionId: session.id })),
            new Promise((_, rej) => ac.signal.addEventListener("abort", () => rej(ac.signal.reason), { once: true })),
          ]);
          reply({ ok: true, result });
        } finally {
          if (timer) clearTimeout(timer);
          inflight.delete(id);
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
