/**
 * React hooks over the core Player. All use useSyncExternalStore with selectors, so a component re-renders only
 * when the slice it reads changes. The playback frame is a separate signal: only components that call
 * useCurrentFrame()/usePresentedFrame() re-render per frame (e.g. the timecode readout), never the whole Studio.
 */
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { ComparePlayer, PlayerState, CompareState, ViewportTransformData } from "@mosio/player";
import { useMosioPlayer } from "./context.tsx";

export function usePlayerState<T>(selector: (s: PlayerState) => T, equal: (a: T, b: T) => boolean = Object.is): T {
  const p = useMosioPlayer();
  const cache = useRef<{ v: T } | null>(null);
  const get = useCallback(() => {
    const next = selector(p.store.get());
    if (cache.current && equal(cache.current.v, next)) return cache.current.v;
    cache.current = { v: next };
    return next;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [p]);
  return useSyncExternalStore(p.store.subscribe, get, get);
}

const shallow = <T extends object>(a: T, b: T) => {
  const ka = Object.keys(a) as (keyof T)[];
  return ka.length === Object.keys(b).length && ka.every((k) => Object.is(a[k], b[k]));
};

export function usePlaybackState() {
  return usePlayerState((s) => ({ status: s.status, playing: s.playing, buffering: s.buffering, speed: s.speed, loop: s.loop, range: s.range, totalFrames: s.totalFrames, rate: s.rate, muted: s.muted, volume: s.volume, fullscreen: s.fullscreen, error: s.error }), shallow);
}

/** requested (clock) frame: drives the transport readout */
export function useCurrentFrame() {
  const p = useMosioPlayer();
  return useSyncExternalStore(p.frame.subscribe, p.frame.get, p.frame.get);
}

/** frame actually on screen */
export function usePresentedFrame() {
  const p = useMosioPlayer();
  return useSyncExternalStore(p.presented.subscribe, p.presented.get, p.presented.get);
}

export function usePreviewProvider() {
  const p = useMosioPlayer();
  const s = usePlayerState((x) => ({ kind: x.provider, capabilities: x.capabilities }), shallow);
  return { ...s, setProvider: (k: Parameters<typeof p.setProvider>[0]) => p.setProvider(k) };
}

export function useViewport(): ViewportTransformData {
  return usePlayerState((s) => s.viewport);
}

export function useElementSelection() {
  const p = useMosioPlayer();
  const s = usePlayerState((x) => ({ tool: x.tool, selection: x.selection, hover: x.hover, annotations: x.annotations, draft: x.draft, activeAnnotation: x.activeAnnotation, timeRange: x.timeRange }), shallow);
  return {
    ...s,
    setTool: (t: typeof s.tool) => p.interaction.setTool(t),
    clear: () => p.interaction.clearSelection(),
    removeAnnotation: (id: string) => p.interaction.remove(id),
    setNote: (id: string, note: string) => p.interaction.updateNote(id, note),
    context: (instruction: string, annotationId?: string) => p.interaction.context(instruction, { annotationId }),
    setTimeRange: (r: typeof s.timeRange) => p.setTimeRange(r),
  };
}

export function useRevisionComparison(compare: ComparePlayer | null) {
  const sub = useCallback((fn: () => void) => (compare ? compare.store.subscribe(fn) : () => {}), [compare]);
  const get = useCallback(() => compare?.store.get() ?? null, [compare]);
  const state = useSyncExternalStore(sub, get, get) as CompareState | null;
  return {
    state,
    setMode: (m: CompareState["mode"]) => compare?.setMode(m),
    setWipe: (x: number) => compare?.setWipe(x),
    setOpacity: (x: number) => compare?.setOpacity(x),
    nextChange: () => compare?.nextChange(),
  };
}

/** Diagnostic render counter (benchmarks read window.__mosioRenders). Zero cost when unused. */
export function useRenderCount(name: string) {
  const w = globalThis as unknown as { __mosioRenders?: Record<string, number> };
  w.__mosioRenders ??= {};
  w.__mosioRenders[name] = (w.__mosioRenders[name] ?? 0) + 1;
}

/** throttle a fast value for labels (e.g. 10 Hz) */
export function useThrottled<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  const last = useRef(0);
  useEffect(() => {
    const now = performance.now();
    if (now - last.current >= ms) {
      last.current = now;
      setV(value);
      return;
    }
    const t = setTimeout(() => {
      last.current = performance.now();
      setV(value);
    }, ms - (now - last.current));
    return () => clearTimeout(t);
  }, [value, ms]);
  return v;
}
