/**
 * httpChannel: the protocol envelope over HTTP, for a host that cannot hold one socket per project (the Cloud API).
 * A `Channel` like the WebSocket one, so `ChannelAdapter` (ids, validation, timeouts, reconnect, idempotency) is unchanged.
 *
 *  - request  `send(RequestEnvelope)` is `POST <rpcUrl>`; the reply body is the `ResponseEnvelope` and is delivered
 *             through `onMessage`. A call that fails inside the protocol is HTTP 200 with `ok:false`; an HTTP status is
 *             only "before the method" (no session, flag off, not your project) and becomes a protocol error here.
 *  - cancel   `send({cancel: id})` aborts that fetch and tells the server (`POST <rpcUrl>/cancel`).
 *  - retry    a network failure or 502/503/504/429 is retried with backoff, but only for a read or a mutation that
 *             carries an idempotency key (the server replays the first outcome), never blind.
 *  - events   an optional stream (`GET <events>?since=<seq>`, event frames `{v, seq, event}`: a WebSocket, or server-sent
 *             events with `eventsTransport: "sse"`, which is what the Cloud API serves) feeds `onMessage`. When it
 *             drops the channel closes, so the adapter reconnects with backoff, resumes from `seq` or emits
 *             `session.resynced`.
 *  - auth     the browser's session cookie (`credentials: "same-origin"`); nothing secret is ever put in a URL.
 */
import { PROTOCOL_VERSION } from "@mosio/protocol";
import type { Channel } from "./channel.ts";
import { websocketChannel } from "./channel.ts";

/** highest event `seq` seen; shared across the channels of one runtime so a reconnect resumes where the last one stopped */
export interface SeqCursor {
  value: number;
}

export interface HttpChannelOptions {
  rpcUrl: string;
  /** default: `<rpcUrl>/cancel` */
  cancelUrl?: string;
  /** websocket URL for events from `since` (`null`/absent: this host sends no events) */
  eventsUrl?: ((since: number) => string | null) | null;
  /** how `eventsUrl` is read: a WebSocket (default) or server-sent events (the Cloud API) */
  eventsTransport?: "websocket" | "sse";
  EventSourceImpl?: new (url: string) => EventSourceLike;
  seq?: SeqCursor;
  fetch?: typeof fetch;
  WebSocketImpl?: new (url: string, protocols?: string | string[]) => WebSocket;
  /** extra headers per request (e.g. `X-Mosio-Workspace`); never credentials */
  headers?: () => Record<string, string>;
  credentials?: RequestCredentials;
  retry?: { attempts: number; baseDelayMs: number };
}

/** the part of `EventSource` the channel uses */
export interface EventSourceLike {
  addEventListener(type: string, fn: (e: { data?: unknown }) => void): void;
  close(): void;
}

/** a read-only `Channel` over server-sent events: frames are JSON in `data`; an error ends it (the adapter reconnects from its `seq`, so the browser's own retry is switched off) */
async function sseChannel(url: string, ES: new (url: string) => EventSourceLike): Promise<Channel> {
  const es = new ES(url);
  const msgs = new Set<(m: unknown) => void>();
  const closers = new Set<(r: string) => void>();
  let done = false;
  const end = (reason: string) => {
    if (done) return;
    done = true;
    es.close();
    closers.forEach((f) => f(reason));
  };
  let opened = false;
  await new Promise<void>((resolve, reject) => {
    es.addEventListener("open", () => ((opened = true), resolve()));
    es.addEventListener("error", () => {
      if (!opened) {
        done = true;
        es.close();
        reject(Object.assign(new Error("cannot connect to the event stream"), { code: "E_TRANSPORT", retryable: true }));
      } else end("event stream error");
    });
  });
  es.addEventListener("message", (e) => {
    try {
      const m = JSON.parse(String(e.data));
      msgs.forEach((f) => f(m));
    } catch {
      /* malformed frame: ignore */
    }
  });
  return {
    send: () => {},
    onMessage: (fn) => (msgs.add(fn), () => void msgs.delete(fn)),
    onClose: (fn) => (closers.add(fn), () => void closers.delete(fn)),
    close: () => end("closed"),
  };
}

const RETRY_STATUS = new Set([429, 502, 503, 504]);
const sleep = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve) => {
    const t = setTimeout(resolve, ms);
    signal.addEventListener("abort", () => (clearTimeout(t), resolve()), { once: true });
  });

const errorReply = (id: string, code: string, message: string, retryable = false) => ({ v: PROTOCOL_VERSION, id, ok: false, error: { code, message, retryable } });

/** what an HTTP status means for a call that never reached its method */
function statusReply(id: string, status: number): unknown {
  if (status === 401) return errorReply(id, "E_UNAUTHORIZED", "the session has ended: sign in again");
  if (status === 403) return errorReply(id, "E_UNAUTHORIZED", "this account may not use the project");
  if (status === 404) return errorReply(id, "E_NOT_FOUND", "project not found");
  if (RETRY_STATUS.has(status)) return errorReply(id, "E_TRANSPORT", `host answered ${status}`, true);
  if (status >= 500) return errorReply(id, "E_INTERNAL", `host answered ${status}`);
  return errorReply(id, "E_BAD_REQUEST", `host refused the request (${status})`);
}

export async function openHttpChannel(o: HttpChannelOptions): Promise<Channel> {
  const doFetch = o.fetch ?? globalThis.fetch.bind(globalThis);
  const retry = o.retry ?? { attempts: 3, baseDelayMs: 200 };
  const cancelUrl = o.cancelUrl ?? `${o.rpcUrl.replace(/\/$/, "")}/cancel`;
  const msgs = new Set<(m: unknown) => void>();
  const closers = new Set<(r: string) => void>();
  const inflight = new Map<string, AbortController>();
  const life = new AbortController();
  let closed = false;
  let events: Channel | null = null;

  const emit = (m: unknown) => msgs.forEach((f) => f(m));
  const shut = (reason: string) => {
    if (closed) return;
    closed = true;
    life.abort();
    inflight.forEach((c) => c.abort());
    inflight.clear();
    try {
      events?.close();
    } catch {
      /* already closed */
    }
    closers.forEach((f) => f(reason));
  };

  // events first: a channel that cannot hear the host is not open (the adapter then retries with backoff)
  const evUrl = o.eventsUrl?.(o.seq?.value ?? 0) ?? null;
  if (evUrl) {
    if (o.eventsTransport === "sse") {
      const ES = o.EventSourceImpl ?? (globalThis as { EventSource?: new (url: string) => EventSourceLike }).EventSource;
      if (!ES) throw Object.assign(new Error("no EventSource implementation available"), { code: "E_TRANSPORT" });
      events = await sseChannel(evUrl, ES);
    } else {
      const WS = o.WebSocketImpl ?? globalThis.WebSocket;
      if (!WS) throw Object.assign(new Error("no WebSocket implementation available"), { code: "E_TRANSPORT" });
      const ws = await new Promise<WebSocket>((resolve, reject) => {
        const s = new WS(evUrl);
        const fail = () => reject(Object.assign(new Error("cannot connect to the event stream"), { code: "E_TRANSPORT", retryable: true }));
        s.addEventListener("open", () => (s.removeEventListener("error", fail), resolve(s)), { once: true });
        s.addEventListener("error", fail, { once: true });
      });
      events = websocketChannel(ws as never);
    }
    events.onMessage((m) => {
      const seq = (m as { seq?: unknown } | null)?.seq;
      if (typeof seq === "number" && o.seq && seq > o.seq.value) o.seq.value = seq;
      emit(m);
    });
    events.onClose((r) => shut(`event stream closed: ${r}`));
  }

  async function post(id: string, body: unknown, retryable: boolean, ac: AbortController): Promise<unknown> {
    for (let attempt = 0; ; attempt++) {
      const last = attempt + 1 >= (retryable ? retry.attempts : 1);
      let reply: unknown;
      try {
        const r = await doFetch(o.rpcUrl, {
          method: "POST",
          headers: { "content-type": "application/json", ...o.headers?.() },
          body: JSON.stringify(body),
          credentials: o.credentials ?? "same-origin",
          signal: ac.signal,
        });
        if (r.status === 200) {
          reply = await r.json().catch(() => errorReply(id, "E_BAD_RESPONSE", "the host sent a body that is not JSON"));
        } else {
          reply = statusReply(id, r.status);
        }
      } catch (e) {
        if (ac.signal.aborted) return null;
        reply = errorReply(id, "E_TRANSPORT", `cannot reach the host: ${e instanceof Error ? e.message : String(e)}`, true);
      }
      const transient = (reply as { ok?: boolean; error?: { code?: string } }).ok === false && (reply as { error: { code?: string } }).error.code === "E_TRANSPORT";
      if (!transient || last) return reply;
      await sleep(retry.baseDelayMs * 2 ** attempt, ac.signal);
      if (ac.signal.aborted) return null;
    }
  }

  return {
    send(msg) {
      if (closed) return;
      const m = msg as { id?: unknown; cancel?: unknown; idempotency_key?: unknown; method?: unknown };
      if (typeof m.cancel === "string") {
        inflight.get(m.cancel)?.abort();
        void doFetch(cancelUrl, {
          method: "POST",
          headers: { "content-type": "application/json", ...o.headers?.() },
          body: JSON.stringify(msg),
          credentials: o.credentials ?? "same-origin",
          keepalive: true,
        }).catch(() => {});
        return;
      }
      if (typeof m.id !== "string") return;
      const id = m.id;
      const ac = new AbortController();
      inflight.set(id, ac);
      // a read is always safe to repeat; a mutation only under its idempotency key
      const mutating = "idempotency_key" in m || "base_revision" in m;
      const retryable = !mutating || typeof m.idempotency_key === "string";
      void post(id, msg, retryable, ac).then((reply) => {
        inflight.delete(id);
        if (reply && !closed) emit(reply);
      });
    },
    onMessage: (fn) => (msgs.add(fn), () => void msgs.delete(fn)),
    onClose: (fn) => (closers.add(fn), () => void closers.delete(fn)),
    close: () => shut("closed"),
  };
}
