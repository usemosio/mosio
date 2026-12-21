/**
 * The page's `BrowserCheckDriver` for the cloud host: one hidden, sandboxed iframe per check on the project's isolated preview
 * origin (the `preview.live` document), talked to over the preview agent's MessagePort (the Player's handshake, without its pool).
 */
import { MosioError } from "@mosio/protocol";
import type { BrowserCheckDriver, PreviewSession } from "./browser-checks.ts";

export interface LiveDoc {
  url: string;
  origin: string;
}
export interface IframeDriverDeps {
  live(projectId: string, sceneId: string, revisionId: string | null): Promise<LiveDoc>;
  size(projectId: string): Promise<{ w: number; h: number }>;
  attachTimeoutMs?: number;
}

export function iframeCheckDriver(d: IframeDriverDeps): BrowserCheckDriver {
  return {
    async open(projectId, scene, revisionId): Promise<PreviewSession> {
      const [doc, size] = await Promise.all([d.live(projectId, scene.id, revisionId), d.size(projectId)]);
      const nonce = /mosio_nonce=([A-Za-z0-9_-]+)/.exec(doc.url)?.[1];
      if (!nonce) throw new MosioError("E_PREVIEW_UNAVAILABLE", "live document has no nonce");
      const origin = new URL(doc.url).origin;
      // composition code on the page's own origin could reach the Studio's DOM, storage and APIs
      if (origin === location.origin) throw new MosioError("E_PREVIEW_ISOLATION", `preview origin ${origin} equals the host origin; refusing to run untrusted composition code`);
      const f = document.createElement("iframe");
      f.setAttribute("sandbox", "allow-scripts allow-same-origin");
      f.setAttribute("referrerpolicy", "no-referrer");
      f.setAttribute("credentialless", "");
      f.setAttribute("title", `check ${scene.id}`);
      f.tabIndex = -1;
      Object.assign(f.style, { position: "fixed", left: "-99999px", top: "0", width: `${size.w}px`, height: `${size.h}px`, border: "0", opacity: "0", pointerEvents: "none" });
      let port: MessagePort | null = null;
      let seq = 0;
      const pending = new Map<number, { ok(v: unknown): void; fail(e: Error): void; timer: ReturnType<typeof setTimeout> }>();
      const failAll = (e: Error) => {
        for (const p of pending.values()) (clearTimeout(p.timer), p.fail(e));
        pending.clear();
      };
      let onWin: ((e: MessageEvent) => void) | null = null;
      const close = () => {
        if (onWin) removeEventListener("message", onWin);
        failAll(new MosioError("E_PREVIEW_UNAVAILABLE", "check closed"));
        port?.close();
        f.remove();
      };
      const attached = new Promise<void>((resolve, reject) => {
        const timer = setTimeout(() => reject(new MosioError("E_PREVIEW_TIMEOUT", `scene ${scene.id} did not attach within ${d.attachTimeoutMs ?? 20_000} ms`, { retryable: true })), d.attachTimeoutMs ?? 20_000);
        onWin = (e: MessageEvent) => {
          const m = e.data as { mosio?: string; nonce?: string } | null;
          if (!f.contentWindow || e.source !== f.contentWindow || e.origin !== origin || !m || m.mosio !== "preview-hello" || m.nonce !== nonce || port) return;
          const ch = new MessageChannel();
          port = ch.port1;
          port.onmessage = (ev) => {
            const r = ev.data as { id?: number; ok?: boolean; result?: unknown; error?: { code?: string; message?: string }; event?: string } | null;
            if (!r || typeof r.id !== "number") return;
            const p = pending.get(r.id);
            if (!p) return;
            pending.delete(r.id);
            clearTimeout(p.timer);
            if (r.ok) p.ok(r.result);
            else p.fail(new MosioError(r.error?.code || "E_PREVIEW_AGENT", r.error?.message || "agent error"));
          };
          f.contentWindow.postMessage({ mosio: "preview-port", nonce }, origin, [ch.port2]);
          clearTimeout(timer);
          resolve();
        };
        addEventListener("message", onWin);
        f.src = doc.url;
        document.body.appendChild(f);
      });
      try {
        await attached;
      } catch (e) {
        close();
        throw e;
      }
      return {
        close,
        call: (op, args = {}, timeoutMs = 20_000) =>
          new Promise((ok, fail) => {
            const id = ++seq;
            const timer = setTimeout(() => (pending.delete(id), fail(new MosioError("E_PREVIEW_TIMEOUT", `${op} timed out after ${timeoutMs} ms`, { retryable: true }))), timeoutMs);
            pending.set(id, { ok, fail, timer });
            port!.postMessage({ id, op, ...args });
          }),
      };
    },
  };
}
