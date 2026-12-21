/**
 * Is an agent connected, and handing it the open notes. The connection signal is the `mosio.agent/1` heartbeat that
 * `mosio mcp` writes while it runs on the project (the host serves it; polled every 5 s). Sending: the agent reads the
 * notes itself through its notes tools, so "Kirim" has no push channel to a session; it gives the agent's request text
 * (the same as Salin) and says the notes are there for it to read.
 * A Studio -> agent-session push (so "Kirim ke Claude" starts the work) would need a channel the MCP
 * server does not have; today the agent pulls.
 */
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { NoteData } from "@mosio/protocol";
import { useStudio, useStudioContext } from "../state/react.ts";
import { versionNumber, versionsOf } from "../state/model.ts";
import type { AgentPresenceView, StudioController } from "../state/controller.ts";
import { notesPrompt } from "./draw.ts";
import { useNotes } from "./use-notes.ts";

const POLL_MS = 5000;
type Presence = AgentPresenceView | null | undefined; // undefined: not read yet; null: this host cannot say
interface Hub {
  value: Presence;
  subs: Set<() => void>;
  refs: number;
  timer: ReturnType<typeof setInterval> | null;
}
const hubs = new WeakMap<StudioController, Hub>();

function hubOf(c: StudioController): Hub {
  let h = hubs.get(c);
  if (!h) hubs.set(c, (h = { value: undefined, subs: new Set(), refs: 0, timer: null }));
  return h;
}

/** one poller per Studio, shared by whoever shows the connection (the scenes rail, the notes header) */
export function useAgentPresence(): Presence {
  const { controller } = useStudioContext();
  const projectId = useStudio((s) => s.project?.id ?? null);
  const hub = hubOf(controller);
  useEffect(() => {
    hub.refs++;
    let alive = true;
    const poll = () =>
      void controller.agentPresence().then(
        (p) => alive && ((hub.value = p), hub.subs.forEach((f) => f())),
        () => alive && ((hub.value = null), hub.subs.forEach((f) => f())),
      );
    hub.value = undefined;
    poll();
    if (!hub.timer) hub.timer = setInterval(poll, POLL_MS);
    return () => {
      alive = false;
      if (--hub.refs <= 0 && hub.timer) (clearInterval(hub.timer), (hub.timer = null), (hub.refs = 0));
    };
  }, [controller, hub, projectId]);
  return useSyncExternalStore(
    (f) => (hub.subs.add(f), () => void hub.subs.delete(f)),
    () => hub.value,
    () => hub.value,
  );
}

export const connectedOf = (p: Presence) => !!p && p.connected;

/** "Claude Code" for the clients we know, else what the client calls itself */
const CLIENTS: Record<string, string> = { "claude-code": "Claude", codex: "Codex", "codex-mcp-client": "Codex", cursor: "Cursor", "gemini-cli": "Gemini CLI" };
export const clientName = (c: string | null | undefined) => (c ? (CLIENTS[c.toLowerCase()] ?? c) : "agent");

/** copy the request for some notes, or hand them to the connected agent; `done` flips for a moment after it worked */
export function useSendNotes() {
  const { toasts } = useStudioContext();
  const presence = useAgentPresence();
  const connected = connectedOf(presence);
  const notes = useNotes((s) => s.notes);
  const project = useStudio((s) => s.project?.name ?? "video");
  const scenes = useStudio((s) => s.project?.snapshot?.scenes ?? []);
  const version = useStudio((s) => {
    const revs = s.project?.revisions ?? [];
    const n = versionNumber(revs, versionsOf(revs)[0]?.id);
    return n ? `v${n}` : null;
  });
  const [done, setDone] = useState<string | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(() => () => void (timer.current && clearTimeout(timer.current)), []);
  const open = notes.filter((n) => n.status === "open");
  const send = async (list: readonly NoteData[], key: string) => {
    const L = list.filter((n) => n.status === "open");
    if (!L.length) return void toasts.show({ tone: "info", message: "Tidak ada catatan yang belum selesai" });
    try {
      await navigator.clipboard.writeText(notesPrompt(L, scenes, project, version));
    } catch {
      return void toasts.show({ tone: "error", message: "Tidak bisa menyalin ke clipboard (browser menolak)." });
    }
    toasts.show({
      tone: "success",
      message: connected ? `${L.length} catatan siap dibaca ${clientName(presence?.client)} lewat MCP · teksnya juga disalin, minta ia membaca catatan` : `${L.length} catatan disalin · tempel ke Claude/ChatGPT`,
    });
    setDone(key);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setDone(null), 1400);
  };
  return { send, open, connected, presence, done };
}
