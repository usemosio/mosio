import { createElement, lazy, Suspense, type ComponentType } from "react";
import type { SlotRegistry } from "./types.ts";
import { MediaTimelineSlot } from "./media-timeline.tsx";

/** a slot whose code (and its libraries) loads the first time it is shown */
function lazySlot<P extends object>(load: () => Promise<ComponentType<P>>): ComponentType<P> {
  const L = lazy(() => load().then((c) => ({ default: c })));
  return (props: P) => createElement(Suspense, { fallback: null }, createElement(L as ComponentType<P>, props));
}

/**
 * Production components registered into the shell. A slot without a component renders its labelled placeholder
 * (slots/placeholder.tsx). The media timeline is @mosio/media-react over the SDK media.* methods; the 3D inspector
 * is @mosio/ui-3d. The agent panel and the 3D inspector only show in the panel workspace, so they load on demand.
 */
export const SLOTS: SlotRegistry = {
  agent: lazySlot(() => import("./agent-panel.tsx").then((m) => m.AgentPanelSlot)),
  timeline: MediaTimelineSlot,
  inspector3d: lazySlot(() => import("./inspector3d.tsx").then((m) => m.Studio3DInspector)),
};
