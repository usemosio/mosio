/** Pure math for the range being composed on the timeline: handles, drags and the readable element name. */

/** the range clamped to the video: whole frames, 0 <= start, end <= total (exclusive), at least one frame long */
export function clampRange(start: number, end: number, total: number): { frame: number; endFrame: number } {
  const t = Math.max(1, Math.round(total));
  let a = Math.round(Math.min(start, end));
  let b = Math.round(Math.max(start, end));
  a = Math.max(0, Math.min(t - 1, a));
  b = Math.max(a + 1, Math.min(t, b));
  return { frame: a, endFrame: b };
}

/** move one end of a range to `to` (a frame); the other end stays and the range keeps one frame at least */
export function moveEdge(range: { frame: number; endFrame: number }, edge: "start" | "end", to: number, total: number): { frame: number; endFrame: number } {
  const t = Math.max(1, Math.round(total));
  const f = Math.round(to);
  if (edge === "start") return { frame: Math.max(0, Math.min(range.endFrame - 1, f)), endFrame: range.endFrame };
  return { frame: range.frame, endFrame: Math.min(t, Math.max(range.frame + 1, f)) };
}

/** the frame under a pointer on a lane of the given box, clamped to the video */
export function frameFromX(clientX: number, left: number, width: number, total: number): number {
  return Math.max(0, Math.min(total - 1, Math.round(((clientX - left) / Math.max(1, width)) * total)));
}

/** a keyboard step for a handle: arrows 1 frame, Shift 1 second; null for other keys */
export function stepFor(key: string, shift: boolean, fps: number): number | null {
  if (key !== "ArrowLeft" && key !== "ArrowRight") return null;
  const n = shift ? Math.max(1, Math.round(fps)) : 1;
  return key === "ArrowLeft" ? -n : n;
}

/** "hero-title" / "scene1/hero_title" -> "Hero title": the last part of an element id, humanized */
export function elementName(id: string): string {
  const last = id.split(/[/:#.>\s]+/).filter(Boolean).pop() ?? id;
  const words = last.replace(/([a-z0-9])([A-Z])/g, "$1 $2").replace(/[-_]+/g, " ").trim();
  return words ? words.charAt(0).toUpperCase() + words.slice(1).toLowerCase() : id;
}
