/**
 * Remote adapters. All three speak the same envelopes as the mock; only the transport differs.
 *  - local:   WebSocket to the Rust bridge of `mosio studio` on 127.0.0.1, bearer token in the
 *             Sec-WebSocket-Protocol header (browsers cannot set Authorization on WebSocket).
 *  - cloud:   same client, wss:// + token. INTERFACE ONLY: no Mosio cloud server exists yet; nothing here has
 *             been tested against one. Capability negotiation decides what is usable.
 *  - desktop: a host-provided IPC bridge object (e.g. Electron/Tauri preload). INTERFACE ONLY; tested with a fake.
 */
import { ChannelAdapter, type RuntimeAdapter } from "./adapter.ts";
import { websocketChannel, type Channel } from "./channel.ts";
import { MosioError } from "@mosio/protocol";

export interface WebSocketRuntimeOptions {
  url: string;
  token: string;
  kind?: "local" | "cloud";
  /** inject a WebSocket constructor (Node tests pass `ws`) */
  WebSocketImpl?: new (url: string, protocols?: string | string[]) => WebSocket;
  reconnect?: { attempts: number; baseDelayMs: number } | false;
  defaultTimeoutMs?: number;
}

export const TOKEN_PROTOCOL_PREFIX = "mosio.token.";

export function createWebSocketRuntime(o: WebSocketRuntimeOptions): RuntimeAdapter {
  const WS = o.WebSocketImpl ?? globalThis.WebSocket;
  if (!WS) throw new MosioError("E_TRANSPORT", "no WebSocket implementation available");
  if (o.kind === "cloud" && !o.url.startsWith("wss://")) throw new MosioError("E_TRANSPORT", "cloud runtime requires wss://");
  return new ChannelAdapter({
    kind: o.kind ?? "local",
    reconnect: o.reconnect,
    defaultTimeoutMs: o.defaultTimeoutMs,
    open: () =>
      new Promise<Channel>((resolve, reject) => {
        const ws = new WS(o.url, ["mosio.v1", TOKEN_PROTOCOL_PREFIX + o.token]);
        const fail = () => reject(new MosioError("E_TRANSPORT", `cannot connect to ${o.url}`, { retryable: true }));
        ws.addEventListener("open", () => {
          ws.removeEventListener("error", fail);
          resolve(websocketChannel(ws as never));
        }, { once: true });
        ws.addEventListener("error", fail, { once: true });
      }),
  });
}

/** Contract a desktop shell must expose (e.g. `window.mosioDesktop`). */
export interface DesktopBridge {
  /** send one JSON envelope to the native runtime */
  postMessage(msg: unknown): void;
  /** subscribe to envelopes from the native runtime; returns unsubscribe */
  onMessage(fn: (msg: unknown) => void): () => void;
  /** optional: notified when the native side restarts */
  onDisconnect?(fn: (reason: string) => void): () => void;
}

export function createDesktopRuntime(bridge: DesktopBridge): RuntimeAdapter {
  return new ChannelAdapter({
    kind: "desktop",
    open: async () => {
      const closers = new Set<(r: string) => void>();
      const off = bridge.onDisconnect?.((r) => closers.forEach((f) => f(r)));
      return {
        send: (m) => bridge.postMessage(m),
        onMessage: (fn) => bridge.onMessage(fn),
        onClose: (fn) => (closers.add(fn), () => closers.delete(fn)),
        close: () => {
          off?.();
          closers.forEach((f) => f("closed"));
        },
      };
    },
  });
}
