/**
 * The width the Studio actually has. Inside Mosio Cloud it is embedded and gets only part of the window, so every layout
 * decision follows the width of its own root (a ResizeObserver here, `@container app` in review.css), never window.innerWidth.
 *   wide >= 1360: scenes | preview + timeline | notes
 *   narrow < 1360: scenes are a 60 px rail, notes a 320 px column
 *   sheet < 1024: notes slide in from the right over the preview (a "Catatan" button in the top bar)
 *   phone < 768: scenes hidden, a two-row top bar, the preview and the timeline get the screen
 */
import { createContext, useContext, useEffect, useState, type ReactNode, type RefObject } from "react";

export const NARROW = 1360;
export const SHEET = 1024;
export const PHONE = 768;
export type Tier = "wide" | "narrow" | "sheet" | "phone";
export const tierOf = (w: number): Tier => (w >= NARROW ? "wide" : w >= SHEET ? "narrow" : w >= PHONE ? "sheet" : "phone");

const Ctx = createContext<{ width: number; tier: Tier }>({ width: NARROW, tier: "wide" });
export const useAppTier = () => useContext(Ctx).tier;
export const useAppWidth = () => useContext(Ctx).width;

/** measures `root` (a passive effect: the root div is a parent, its ref is only set after the children's layout effects) and tells everything below how wide it is */
export function AppWidthProvider({ root, children }: { root: RefObject<HTMLElement | null>; children: ReactNode }) {
  const [width, setWidth] = useState(() => (typeof window === "undefined" ? NARROW : window.innerWidth));
  useEffect(() => {
    const el = root.current;
    if (!el) return;
    const read = () => setWidth(el.clientWidth || width);
    read();
    const ro = new ResizeObserver(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, [root]); // eslint-disable-line react-hooks/exhaustive-deps -- measured once, then observed
  return <Ctx.Provider value={{ width, tier: tierOf(width) }}>{children}</Ctx.Provider>;
}
