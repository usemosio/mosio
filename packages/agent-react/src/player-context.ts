/**
 * Visual context adapter. The Agent panel does not implement a Player: it consumes the SDK/Player contract
 * (`mosio.selection/1`, see the SDK/Player PROTOCOL-SPEC §10) through this small interface.
 *
 * `fromMosioPlayer` adapts the SDK/Player `MosioPlayer` duck-typed (it is not
 * a dependency here): it needs `interaction.context(instruction)` returning a selection payload and an optional
 * `subscribe`-able selection store. Anything unexpected yields an empty context instead of throwing.
 */
import { type ContextChip, type MosioSelection, type VisualContext, shortTimecode } from "@mosio/agent-protocol";

export interface PlayerContextSource {
  /** Calls back with the current context now and on every change. Returns an unsubscribe function. */
  subscribe(cb: (c: VisualContext) => void): () => void;
  /** Chips shown in the composer and under the user's message ("caption-02 · 09:12"). */
  chips(c: VisualContext): ContextChip[];
}

export const formatTimecode = shortTimecode;

/** Composer chips: one compact chip per selection ("caption-02 · 09:12"), plus range, comment and attachments. */
export function defaultChips(c: VisualContext): ContextChip[] {
  const out: ContextChip[] = [];
  const s = c.selection;
  if (s) {
    const parts = [s.element_id?.split("/").pop(), typeof s.frame === "number" ? formatTimecode(s.frame, c.fps ?? 30) : null].filter(Boolean);
    if (parts.length) out.push({ kind: s.element_id ? "element" : "frame", label: parts.join(" · ") });
    if (s.time_range) out.push({ kind: "range", label: `${formatTimecode(s.time_range.start, c.fps ?? 30)} → ${formatTimecode(s.time_range.end, c.fps ?? 30)}` });
    if (s.annotation?.note) out.push({ kind: "annotation", label: "comment" });
  }
  for (const a of c.attachments ?? []) out.push({ kind: a.kind, label: a.label });
  return out;
}

/** A static or manually driven source (tests, showcases, non-Player hosts). */
export function createStaticContext(initial: VisualContext | null = null): PlayerContextSource & { set(c: VisualContext | null): void } {
  let cur: VisualContext | null = initial;
  const subs = new Set<(c: VisualContext) => void>();
  return {
    subscribe(cb) {
      subs.add(cb);
      if (cur) cb(cur);
      return () => subs.delete(cb);
    },
    chips: defaultChips,
    set(c) {
      cur = c;
      subs.forEach((s) => s(c ?? {}));
    },
  };
}

interface PlayerLike {
  interaction?: { context?: (instruction?: string) => unknown };
  store?: { subscribe?: (cb: () => void) => () => void };
  fps?: number;
}

function isSelection(v: unknown): v is MosioSelection {
  return typeof v === "object" && v !== null && (v as { schema?: unknown }).schema === "mosio.selection/1";
}

export function fromMosioPlayer(player: PlayerLike, opts: { fps?: number } = {}): PlayerContextSource {
  const read = (): VisualContext => {
    try {
      const sel = player.interaction?.context?.("");
      return isSelection(sel) ? { selection: sel, fps: opts.fps ?? player.fps ?? 30 } : {};
    } catch {
      return {};
    }
  };
  return {
    subscribe(cb) {
      cb(read());
      const un = player.store?.subscribe?.(() => cb(read()));
      return () => un?.();
    },
    chips: defaultChips,
  };
}
