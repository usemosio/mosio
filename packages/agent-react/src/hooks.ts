import { type AgentHost, AgentHostError, type ConnectionState, type SessionMeta, type ThreadState, type VisualContext, emptyThread, newClientMsgId, reduce } from "@mosio/agent-protocol";
import { useCallback, useEffect, useReducer, useRef, useState } from "react";

type Action = { type: "event"; e: Parameters<typeof reduce>[1] } | { type: "reset"; id: string };

function threadReducer(s: ThreadState, a: Action): ThreadState {
  return a.type === "reset" ? emptyThread(a.id) : reduce(s, a.e);
}

export interface AgentSession {
  thread: ThreadState;
  connection: ConnectionState;
  busy: boolean;
  error: AgentHostError | null;
  send(text: string, context?: VisualContext): Promise<void>;
  cancel(): Promise<void>;
  answerPermission(requestId: string, optionId: string | null): Promise<void>;
  clearError(): void;
}

/** Live view of one session: replays its journal, then follows the stream (reconnects resume by seq). */
export function useAgentSession(host: AgentHost, sessionId: string | null): AgentSession {
  const [thread, dispatch] = useReducer(threadReducer, emptyThread(sessionId ?? ""));
  const [connection, setConnection] = useState<ConnectionState>("connecting");
  const [error, setError] = useState<AgentHostError | null>(null);
  const lastSeq = useRef(0);
  lastSeq.current = thread.lastSeq;

  useEffect(() => {
    if (!sessionId) return;
    dispatch({ type: "reset", id: sessionId });
    const sub = host.subscribe(sessionId, 0, (e) => dispatch({ type: "event", e }), setConnection);
    return () => sub.close();
  }, [host, sessionId]);

  const wrap = useCallback(async (f: () => Promise<unknown>) => {
    try {
      setError(null);
      await f();
    } catch (e) {
      setError(e instanceof AgentHostError ? e : new AgentHostError({ code: "E_TRANSPORT", message: String(e), retryable: true }));
    }
  }, []);

  const busy = ["starting", "running", "awaiting_permission", "cancelling"].includes(thread.state);
  return {
    thread,
    connection,
    busy,
    error,
    send: (text, context) => wrap(() => host.prompt(sessionId!, text, context, newClientMsgId())),
    cancel: () => wrap(() => host.cancel(sessionId!)),
    answerPermission: (rid, opt) => wrap(() => host.answerPermission(sessionId!, rid, opt)),
    clearError: () => setError(null),
  };
}

export function useSessions(host: AgentHost, refreshKey: unknown = 0) {
  const [sessions, setSessions] = useState<SessionMeta[]>([]);
  const reload = useCallback(() => host.listSessions().then(setSessions).catch(() => setSessions([])), [host]);
  useEffect(() => {
    void reload();
  }, [reload, refreshKey]);
  return { sessions, reload };
}
