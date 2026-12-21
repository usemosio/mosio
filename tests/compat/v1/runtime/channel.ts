/** A bidirectional, ordered message channel carrying protocol envelopes as plain JSON values. */
export interface Channel {
  send(msg: unknown): void;
  onMessage(fn: (msg: unknown) => void): () => void;
  onClose(fn: (reason: string) => void): () => void;
  close(): void;
}

/** In-process pair (used by the mock runtime so the client path is identical to a real transport). */
export function loopbackPair(opts: { latencyMs?: number; clone?: boolean } = {}): [Channel, Channel] {
  const mk = () => ({ msg: new Set<(m: unknown) => void>(), close: new Set<(r: string) => void>(), closed: false });
  const a = mk();
  const b = mk();
  const deliver = (to: typeof a, m: unknown) => {
    // structuredClone enforces JSON-like data across the boundary, like a real wire would
    const copy = opts.clone === false ? m : structuredClone(m);
    const run = () => !to.closed && to.msg.forEach((f) => f(copy));
    opts.latencyMs ? setTimeout(run, opts.latencyMs) : queueMicrotask(run);
  };
  const side = (me: typeof a, peer: typeof a): Channel => ({
    send: (m) => !me.closed && deliver(peer, m),
    onMessage: (f) => (me.msg.add(f), () => me.msg.delete(f)),
    onClose: (f) => (me.close.add(f), () => me.close.delete(f)),
    close: () => {
      if (me.closed) return;
      me.closed = peer.closed = true;
      me.close.forEach((f) => f("closed"));
      peer.close.forEach((f) => f("peer closed"));
    },
  });
  return [side(a, b), side(b, a)];
}

/** Channel over a WebSocket-like object (browser WebSocket or `ws`). */
export function websocketChannel(ws: {
  send(d: string): void;
  close(code?: number, reason?: string): void;
  addEventListener(t: "message", f: (e: { data: unknown }) => void): void;
  addEventListener(t: "close", f: (e: { code?: number; reason?: string }) => void): void;
  removeEventListener(t: string, f: (...a: never[]) => void): void;
}): Channel {
  return {
    send: (m) => ws.send(JSON.stringify(m)),
    onMessage: (fn) => {
      const h = (e: { data: unknown }) => {
        try {
          fn(JSON.parse(typeof e.data === "string" ? e.data : String(e.data)));
        } catch {
          /* malformed frame: ignore; the peer gets a timeout */
        }
      };
      ws.addEventListener("message", h);
      return () => ws.removeEventListener("message", h as never);
    },
    onClose: (fn) => {
      const h = (e: { code?: number; reason?: string }) => fn(`ws close ${e.code ?? ""} ${e.reason ?? ""}`.trim());
      ws.addEventListener("close", h);
      return () => ws.removeEventListener("close", h as never);
    },
    close: () => ws.close(1000, "client close"),
  };
}
