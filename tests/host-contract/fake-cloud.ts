/**
 * An in-process fake of the Cloud Studio host API (docs/STUDIO-CLOUD-HOST.md 3.4), backed by the mock engine, so the
 * contract kit and the transport tests run against CloudHost over real HTTP + WebSocket without the Rust server.
 * It follows the real shape: cookie auth (checked as a header here), `GET /info`, `POST /projects/:id/open`,
 * `POST /projects/:id/rpc` (failures are HTTP 200 `ok:false`), `POST .../rpc/cancel`, events as a WebSocket with `?since=`.
 */
import { createServer, type IncomingMessage, type Server } from "node:http";
import type { AddressInfo } from "node:net";
import { WebSocketServer, type WebSocket } from "ws";
import { PROTOCOL_VERSION, negotiate, PROTOCOL_MIN_VERSION, type EngineEventData } from "@mosio/protocol";
import { loopbackPair, type Channel } from "../../packages/runtime/src/channel.ts";
import { MockEngine } from "../../packages/runtime/src/mock/engine.ts";
import { RuntimeServer } from "../../packages/runtime/src/server.ts";

/** older revisions the fake host can show from a read-only view (Compare); any other answers 404 revision_not_found */
const OLD_REVISIONS = new Set(["r1"]);

export const FAKE_COOKIE = "mosio_session=fake";

export interface FakeCloud {
  url: string;
  /** every rpc request body seen, in order */
  requests: { method: string; idempotency_key?: string; id: string }[];
  /** every `source` GET seen (path and query) */
  sources: string[];
  /** bodies the page sent to `preview-error` */
  previewErrors: unknown[];
  /** emit an event as if an outside writer changed the project */
  emit(e: EngineEventData): void;
  /** close every event socket (a network drop) */
  dropEvents(): void;
  /** fail the next n rpc POSTs with this HTTP status (before the method) */
  failNext(n: number, status: number): void;
  /** make the next n rpc POSTs drop the connection without answering */
  hangupNext(n: number): void;
  /** sockets currently attached and the `since` of every attach */
  attaches: number[];
  engine: MockEngine;
  close(): Promise<void>;
}

const body = (req: IncomingMessage) =>
  new Promise<string>((res) => {
    let s = "";
    req.on("data", (c) => (s += c));
    req.on("end", () => res(s));
  });

export async function startFakeCloud(o: { events?: boolean } = {}): Promise<FakeCloud> {
  const engine = new MockEngine({ runtimeJs: "" });
  const server = new RuntimeServer(engine);
  const log: { seq: number; event: EngineEventData }[] = [];
  const sockets = new Set<WebSocket>();
  const wss = new WebSocketServer({ noServer: true });
  const requests: FakeCloud["requests"] = [];
  const sources: string[] = [];
  /** what the page sent to `preview-error` */
  const previewErrors: unknown[] = [];
  const attaches: number[] = [];
  const fail = { n: 0, status: 500, hang: 0 };
  const cancels = new Map<string, () => void>();
  const projectId = "mock:ac-16c";
  const name = "AC 16°C — salah kaprah";
  const emit = (e: EngineEventData) => {
    server.emit(e);
    const frame = { seq: server.lastSeq, event: e };
    log.push(frame);
    for (const s of sockets) s.send(JSON.stringify({ v: PROTOCOL_VERSION, ...frame }));
  };
  engine.emit = emit;

  /** one request through the real dispatcher on a private loopback (the real server holds no session across HTTP calls) */
  const dispatch = (env: Record<string, unknown>, id: string) =>
    new Promise<unknown>((resolve) => {
      const [client, srv] = loopbackPair();
      const off = server.accept(srv);
      const done = (r: unknown) => (off(), client.close(), resolve(r));
      client.onMessage((m) => {
        const r = m as { id?: string; seq?: number };
        if (r.id === "hello") return client.send(env);
        if (r.id === id) done(m);
      });
      cancels.set(id, () => client.send({ v: PROTOCOL_VERSION, cancel: id }));
      client.send({ v: PROTOCOL_VERSION, id: "hello", method: "session.hello", params: { protocol: { min: PROTOCOL_MIN_VERSION, max: PROTOCOL_VERSION }, client: { name: "fake", version: "0" } } });
    }).finally(() => cancels.delete(id));

  const http: Server = createServer(async (req, res) => {
    const json = (status: number, v: unknown) => (res.writeHead(status, { "content-type": "application/json" }), res.end(JSON.stringify(v)));
    if (!req.headers.cookie?.includes(FAKE_COOKIE)) return json(401, { code: "unauthorized" });
    const path = new URL(req.url!, "http://x").pathname;
    if (req.method === "GET" && path === "/api/studio/host/info") {
      return json(200, { projects: [{ id: projectId, name, updated_at: new Date().toISOString() }], templates: [] });
    }
    const src = /^\/api\/studio\/host\/projects\/([^/]+)\/source$/.exec(path);
    if (req.method === "GET" && src && decodeURIComponent(src[1]!) === projectId) {
      // what the real host reads from the working copy: the manifest, HEAD, the tree token (the mock engine's own)
      const e = engine as unknown as { project(id: string): { manifest: object; head: string | null }; treeToken(p: unknown): string };
      const p = e.project(projectId);
      sources.push(req.url!);
      // an older revision: the real host reads it from a read-only view of that revision and names where it is served
      const rev = new URL(req.url!, "http://x").searchParams.get("revision");
      if (rev) {
        if (!OLD_REVISIONS.has(rev)) return json(404, { code: "revision_not_found", message: "Versi ini tidak ditemukan di riwayat video." });
        return json(200, { manifest: p.manifest, head: rev, tree: "t1:old", seq: server.lastSeq, videos: null, previewBase: `https://s${rev}-{n}.preview.test` });
      }
      return json(200, { manifest: p.manifest, head: p.head, tree: e.treeToken(p), seq: server.lastSeq, videos: null });
    }
    const pe = /^\/api\/studio\/host\/projects\/([^/]+)\/preview-error$/.exec(path);
    if (req.method === "POST" && pe && decodeURIComponent(pe[1]!) === projectId) {
      previewErrors.push(JSON.parse(await body(req)));
      return res.writeHead(204), res.end();
    }
    const m = /^\/api\/studio\/host\/projects\/([^/]+)\/(open|rpc|rpc\/cancel)$/.exec(path);
    if (!m || req.method !== "POST") return json(404, { code: "not_found" });
    if (decodeURIComponent(m[1]!) !== projectId) return json(404, { code: "not_found" });
    if (m[2] === "open") {
      return json(200, { projectId, name, rpcUrl: `/api/studio/host/projects/${projectId}/rpc`, events: o.events === false ? null : `/api/studio/host/projects/${projectId}/events`, previewBase: null });
    }
    const env = JSON.parse(await body(req)) as Record<string, unknown> & { id: string; method?: string; cancel?: string };
    if (m[2] === "rpc/cancel") {
      cancels.get(env.cancel!)?.();
      return json(200, { ok: true });
    }
    if (fail.hang > 0) return fail.hang--, req.socket.destroy();
    if (fail.n > 0) return fail.n--, json(fail.status, { code: "unavailable" });
    requests.push({ method: String(env.method), idempotency_key: env.idempotency_key as string | undefined, id: env.id });
    if (env.method === "session.hello") {
      // stateless over HTTP, like the real host: no resume; last_seq is where the event stream stands
      const p = env.params as { protocol: { min: number; max: number } };
      const v = negotiate(p.protocol, { min: PROTOCOL_MIN_VERSION, max: PROTOCOL_VERSION });
      return json(200, { v: PROTOCOL_VERSION, id: env.id, ok: true, result: { protocol: v, session_id: `s-${crypto.randomUUID()}`, resumed: false, last_seq: server.lastSeq, capabilities: engine.capabilities() } });
    }
    res.on("close", () => !res.writableEnded && cancels.get(env.id)?.());
    // `env.id` becomes the dispatcher's request id; the hello it needs first is internal
    const reply = await dispatch(env, env.id);
    json(200, reply);
  });
  http.on("upgrade", (req, socket, head) => {
    const u = new URL(req.url!, "http://x");
    if (!req.headers.cookie?.includes(FAKE_COOKIE) || u.pathname !== `/api/studio/host/projects/${projectId}/events`) return socket.destroy();
    wss.handleUpgrade(req, socket, head, (ws) => {
      const since = Number(u.searchParams.get("since") ?? 0);
      attaches.push(since);
      sockets.add(ws);
      ws.on("close", () => sockets.delete(ws));
      for (const f of log) if (f.seq > since) ws.send(JSON.stringify({ v: PROTOCOL_VERSION, ...f }));
    });
  });
  await new Promise<void>((r) => http.listen(0, "127.0.0.1", r));
  const url = `http://127.0.0.1:${(http.address() as AddressInfo).port}`;
  return {
    url,
    requests,
    sources,
    previewErrors,
    attaches,
    engine,
    emit,
    dropEvents: () => sockets.forEach((s) => s.terminate()),
    failNext: (n, status) => ((fail.n = n), (fail.status = status)),
    hangupNext: (n) => (fail.hang = n),
    close: async () => {
      sockets.forEach((s) => s.terminate());
      wss.close();
      http.closeAllConnections();
      await new Promise<void>((r) => http.close(() => r()));
    },
  };
}
export type { Channel };
