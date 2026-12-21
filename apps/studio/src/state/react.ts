// React bindings for the Studio store (useSyncExternalStore with selectors; no extra state library).
import { createContext, useCallback, useContext, useRef, useSyncExternalStore } from "react";
import type { ToastQueue } from "@mosio/ui";
import type { Player } from "@mosio/player";
import type { AgentContextSelectionData } from "@mosio/protocol";
import type { StudioController } from "./controller.ts";
import type { SelectionView, StudioState } from "./model.ts";
import type { LayoutStore } from "./layouts.ts";
import type { SlotRegistry } from "../slots/types.ts";
import type { MediaSession } from "./media.ts";

export interface StudioContextValue {
  controller: StudioController;
  player: Player;
  toasts: ToastQueue;
  layouts: LayoutStore;
  slots: SlotRegistry;
  /** media timeline ↔ inspector (selected clip, media.edit) */
  media: MediaSession;
  /** set by the Workspace once Dockview is ready */
  workspace: { current: WorkspaceApi | null };
}

export interface WorkspaceApi {
  toggle(id: "navigator" | "agent" | "inspector" | "timeline" | "inspector3d" | "code" | "problems" | "notes"): void;
  isOpen(id: string): boolean;
  reset(): void;
  saveNamed(name: string): void;
  restoreNamed(name: string): void;
  current(): unknown;
  /** Teater: hide the side columns so the frame gets the room (simple layout only) */
  theater?(on: boolean): void;
}

export const StudioContext = createContext<StudioContextValue | null>(null);

export function useStudioContext(): StudioContextValue {
  const c = useContext(StudioContext);
  if (!c) throw new Error("useStudioContext outside <StudioContext.Provider>");
  return c;
}

const shallowEq = (a: unknown, b: unknown) => {
  if (Object.is(a, b)) return true;
  if (!a || !b || typeof a !== "object" || typeof b !== "object") return false;
  const ka = Object.keys(a);
  return ka.length === Object.keys(b).length && ka.every((k) => Object.is((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k]));
};

/** subscribe to a slice of the Studio state; re-renders only when the slice changes (shallow) */
export function useStudio<T>(selector: (s: StudioState) => T): T {
  const { controller } = useStudioContext();
  const cache = useRef<{ v: T } | null>(null);
  const get = useCallback(() => {
    const next = selector(controller.store.get());
    if (cache.current && shallowEq(cache.current.v, next)) return cache.current.v;
    cache.current = { v: next };
    return next;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [controller]);
  return useSyncExternalStore(controller.store.subscribe, get, get);
}

/**
 * The agent works outside Studio (Claude Code, Codex, ... in the project folder). "Copy for your agent" puts the
 * selected element's context on the clipboard as a ready-to-paste request, with the selection JSON underneath.
 */
type LiveContext = AgentContextSelectionData | null;

/** the Player's context right now: the active mark (pin / box / drawing) if any, else the selected element */
export function liveContext(player: Player | null): LiveContext {
  if (!player) return null;
  const st = player.store.get();
  if (!st.selection && !st.activeAnnotation) return null;
  try {
    return player.interaction.context("");
  } catch {
    return null;
  }
}

const describeMark = (c: AgentContextSelectionData): string | null => {
  const a = c.annotation;
  if (!a) return null;
  const sh = a.shape as { kind: string; at?: { x: number; y: number }; rect?: { x: number; y: number; width: number; height: number }; points?: unknown[] };
  const r = (n: number) => Math.round(n);
  const what =
    sh.kind === "point" && sh.at ? `a pin at (${r(sh.at.x)}, ${r(sh.at.y)})` :
    sh.kind === "rect" && sh.rect ? `a box at (${r(sh.rect.x)}, ${r(sh.rect.y)}), ${r(sh.rect.width)}×${r(sh.rect.height)} px` :
    `a drawing${c.bounding_box ? ` around (${r(c.bounding_box.x)}, ${r(c.bounding_box.y)}), ${r(c.bounding_box.width)}×${r(c.bounding_box.height)} px` : ""}`;
  return `${what} on frame ${a.frame}${a.note ? `, note: "${a.note}"` : ""}`;
};

export function agentRequest(projectId: string | null, sel: SelectionView | null, live: LiveContext = null): string {
  const ctx = live ?? sel?.payload ?? null;
  const el = live ? live.element_id : sel?.elementId ?? null;
  const scene = live ? live.composition_id : sel?.sceneId;
  const file = live ? live.source_reference?.file : sel?.sourceFile;
  const frame = live ? live.frame : sel?.frame;
  const lines = [`Mosio project: ${projectId ?? "(not open)"}`];
  if (ctx || sel) {
    lines.push(`Target: ${[el ? `element "${el}"` : "the marked area (no single element under it)", scene && `in scene ${scene}`, file && `(${file})`, frame !== undefined && `at frame ${frame}`].filter(Boolean).join(" ")}`);
    const mark = live ? describeMark(live) : null;
    if (mark) lines.push(`Marked: ${mark}. Coordinates are composition pixels.`);
    if (!live && sel?.text) lines.push(`Current text: "${sel.text}"`);
  } else lines.push("Target: the current frame");
  // a link back to this exact place (project, mode, frame, element) in the Studio
  if (typeof location !== "undefined" && /[?&]project=/.test(location.search)) lines.push(`Open in Studio: ${location.href}`);
  lines.push("", "Request: ");
  if (ctx) lines.push("", "Context (mosio.selection/1):", "```json", JSON.stringify(ctx, null, 2), "```");
  return lines.join("\n");
}

export async function copyForAgent(projectId: string | null, sel: SelectionView | null, toasts: { show(t: { tone: "success" | "error"; message: string }): unknown }, player: Player | null = null) {
  try {
    await navigator.clipboard.writeText(agentRequest(projectId, sel, liveContext(player)));
    toasts.show({ tone: "success", message: "Copied. Paste it into Claude Code, Codex or your agent, and write your request." });
  } catch {
    toasts.show({ tone: "error", message: "Could not copy to the clipboard (the browser refused). Select the text in the inspector instead." });
  }
}
