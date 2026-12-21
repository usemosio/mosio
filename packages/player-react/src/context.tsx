import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { Player, type PlayerOptions } from "@mosio/player";

const PlayerCtx = createContext<Player | null>(null);

/**
 * Creates (or adopts) one core Player for a subtree. The core is created detached and moved into the DOM by
 * <PlayerStage>, so toolbar/transport hooks work before and independently of the stage. StrictMode-safe: the
 * dispose is deferred and cancelled if React immediately re-mounts.
 */
export function MosioPlayerProvider({ player: external, options, children }: { player?: Player; options?: PlayerOptions; children: ReactNode }) {
  const [player] = useState(() => {
    if (!external && typeof document === "undefined") {
      throw new Error("@mosio/player-react renders on the client only: load <MosioPlayer> with a client-only (dynamic) import");
    }
    return external ?? new Player(document.createElement("div"), { overlay: false, padding: 24, ...options });
  });
  useEffect(() => {
    if (external) return;
    const p = player as Player & { __disposeTimer?: ReturnType<typeof setTimeout> };
    clearTimeout(p.__disposeTimer);
    return () => {
      p.__disposeTimer = setTimeout(() => p.dispose(), 0);
    };
  }, [player, external]);
  return <PlayerCtx.Provider value={player}>{children}</PlayerCtx.Provider>;
}

export function useMosioPlayer(): Player {
  const p = useContext(PlayerCtx);
  if (!p) throw new Error("useMosioPlayer must be used inside <MosioPlayerProvider> or <MosioPlayer>");
  return p;
}
