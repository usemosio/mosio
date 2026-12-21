/**
 * Viewport math: maps composition pixels ⇄ stage CSS pixels for fit / fill / actual / custom zoom + pan.
 * Annotations and selections are stored in composition pixels, so they are independent of zoom, pan, device
 * pixel ratio and container size; only rendering uses this transform.
 */
export type FitMode = "fit" | "fill" | "actual" | "custom";

export interface ViewportInput {
  compW: number;
  compH: number;
  stageW: number;
  stageH: number;
  fit: FitMode;
  /** multiplier on top of the fit scale in "custom" mode (1 = fit) */
  zoom: number;
  /** pan in stage CSS px */
  panX: number;
  panY: number;
  padding?: number;
  dpr?: number;
}

export interface ViewportTransformData {
  scale: number;
  offsetX: number;
  offsetY: number;
  compW: number;
  compH: number;
  stageW: number;
  stageH: number;
  dpr: number;
  fit: FitMode;
}

export function computeViewport(v: ViewportInput): ViewportTransformData {
  const pad = v.padding ?? 0;
  const aw = Math.max(1, v.stageW - 2 * pad);
  const ah = Math.max(1, v.stageH - 2 * pad);
  const fitScale = Math.min(aw / v.compW, ah / v.compH);
  const fillScale = Math.max(v.stageW / v.compW, v.stageH / v.compH);
  const scale = v.fit === "fit" ? fitScale : v.fit === "fill" ? fillScale : v.fit === "actual" ? 1 : fitScale * Math.max(0.05, v.zoom);
  const pan = v.fit === "custom" || v.fit === "actual" ? { x: v.panX, y: v.panY } : { x: 0, y: 0 };
  return {
    scale,
    offsetX: (v.stageW - v.compW * scale) / 2 + pan.x,
    offsetY: (v.stageH - v.compH * scale) / 2 + pan.y,
    compW: v.compW,
    compH: v.compH,
    stageW: v.stageW,
    stageH: v.stageH,
    dpr: v.dpr ?? 1,
    fit: v.fit,
  };
}

export const toStage = (t: ViewportTransformData, x: number, y: number) => ({ x: t.offsetX + x * t.scale, y: t.offsetY + y * t.scale });
export const toComposition = (t: ViewportTransformData, sx: number, sy: number) => ({ x: (sx - t.offsetX) / t.scale, y: (sy - t.offsetY) / t.scale });
export const rectToStage = (t: ViewportTransformData, r: { x: number; y: number; width: number; height: number }) => ({
  x: t.offsetX + r.x * t.scale,
  y: t.offsetY + r.y * t.scale,
  width: r.width * t.scale,
  height: r.height * t.scale,
});
export const insideComposition = (t: ViewportTransformData, p: { x: number; y: number }) => p.x >= 0 && p.y >= 0 && p.x < t.compW && p.y < t.compH;

/** zoom around a stage point so the composition point under the cursor stays put */
export function zoomAt(t: ViewportTransformData, input: ViewportInput, factor: number, sx: number, sy: number): Pick<ViewportInput, "zoom" | "panX" | "panY" | "fit"> {
  const c = toComposition(t, sx, sy);
  const fitScale = computeViewport({ ...input, fit: "fit" }).scale;
  const newScale = Math.min(32, Math.max(fitScale * 0.05, t.scale * factor));
  const zoom = newScale / fitScale;
  const baseX = (input.stageW - input.compW * newScale) / 2;
  const baseY = (input.stageH - input.compH * newScale) / 2;
  return { fit: "custom", zoom, panX: sx - c.x * newScale - baseX, panY: sy - c.y * newScale - baseY };
}

/** protocol ViewportTransform (snake_case) for agent payloads */
export const toProtocolViewport = (t: ViewportTransformData) => ({
  composition_width: t.compW,
  composition_height: t.compH,
  stage_width: t.stageW,
  stage_height: t.stageH,
  scale: t.scale,
  offset_x: t.offsetX,
  offset_y: t.offsetY,
  device_pixel_ratio: t.dpr,
  fit: t.fit,
});
