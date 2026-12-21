// React bindings for the code session: one session per StudioController, created on first use (the shell does not
// own it), bound to the open project, and exposed on `window.__studio.code` for the e2e tests.
import { useEffect, useSyncExternalStore } from "react";
import { CodeSession, type CodeState, type FilesApi } from "./session.ts";
import { useStudioContext, type StudioContextValue } from "../state/react.ts";
import type { StudioController } from "../state/controller.ts";

const sessions = new WeakMap<StudioController, CodeSession>();

function create(ctx: StudioContextValue): CodeSession {
  const { controller, player, toasts } = ctx;
  return new CodeSession({
    handle: () => controller.handle as unknown as FilesApi | null,
    projectId: () => controller.state.project?.id ?? null,
    treeToken: () => controller.state.project?.snapshot?.tree ?? null,
    refresh: () => controller.refresh(),
    check: () => controller.runCheck(),
    reloadPlayer: () => player.reload(),
    notify: (tone, message) => void toasts.show({ tone, message }),
    markOwnWrite: () => controller.markOwnWrite(),
  });
}

export function useCodeSession(): CodeSession {
  const ctx = useStudioContext();
  let s = sessions.get(ctx.controller);
  if (!s) sessions.set(ctx.controller, (s = create(ctx)));
  const session = s;
  useEffect(() => {
    session.sync();
    const w = window as unknown as { __studio?: Record<string, unknown> };
    if (w.__studio) w.__studio.code = session;
    const offProject = ctx.controller.store.select((st) => st.project?.id ?? null, () => session.sync());
    const offTree = ctx.controller.store.select((st) => st.project?.snapshot?.tree ?? null, () => void session.onProjectChanged());
    return () => (offProject(), offTree());
  }, [ctx.controller, session]);
  return session;
}

export function useCodeState(session: CodeSession): CodeState {
  return useSyncExternalStore(session.store.subscribe, session.store.get, session.store.get);
}
