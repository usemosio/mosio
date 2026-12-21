/**
 * Safe-area guide presets in normalised composition coordinates (0..1). These are Mosio's own approximations
 * for preview guidance, taken from the Studio design (Wonder file "Penguin", artboard "Mosio Studio Final
 * Direct": unsafe bottom band 77/560 px, right action rail 41/315 px from y = 249/560). They are NOT
 * platform-published specifications; platforms change their UI overlays without notice.
 */
export interface NormRect {
  x: number;
  y: number;
  w: number;
  h: number;
}
export interface SafeAreaPreset {
  id: string;
  label: string;
  /** aspect ratios (w/h) the preset is meant for; empty = any */
  aspects: number[];
  /** regions covered by platform UI (drawn hatched) */
  unsafe: NormRect[];
  /** inset guide rectangles (drawn as outlines) */
  guides: { label: string; rect: NormRect }[];
}

export const SAFE_AREA_PRESETS: SafeAreaPreset[] = [
  {
    id: "reels-9x16",
    label: "Reels / Shorts (approx.)",
    aspects: [9 / 16],
    unsafe: [
      { x: 0, y: 1 - 77 / 560, w: 1, h: 77 / 560 },
      { x: 1 - 41 / 315, y: 249 / 560, w: 41 / 315, h: 1 - 249 / 560 - 77 / 560 },
    ],
    guides: [],
  },
  {
    id: "broadcast",
    label: "Action 93% / Title 90%",
    aspects: [],
    unsafe: [],
    guides: [
      { label: "action", rect: { x: 0.035, y: 0.035, w: 0.93, h: 0.93 } },
      { label: "title", rect: { x: 0.05, y: 0.05, w: 0.9, h: 0.9 } },
    ],
  },
];

/** Rect in composition pixels for a normalised rect. */
export const denorm = (r: NormRect, width: number, height: number) => ({ x: r.x * width, y: r.y * height, width: r.w * width, height: r.h * height });

/** Does a composition-pixel box intersect any unsafe region? Used for the "in unsafe zone" tag. */
export function intersectsUnsafe(box: { x: number; y: number; width: number; height: number }, preset: SafeAreaPreset, width: number, height: number) {
  return preset.unsafe.some((u) => {
    const r = denorm(u, width, height);
    return box.x < r.x + r.width && box.x + box.width > r.x && box.y < r.y + r.height && box.y + box.height > r.y;
  });
}
