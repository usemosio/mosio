/**
 * The preview's own errors (a hung scene, a version Compare cannot load, a scene that threw) counted in PostHog: the host
 * sends each to the Cloud as `preview_error` with `origin: "studio"`, the code and the scene, once per code and scene per
 * page load (a scene that keeps failing is one event, not one per frame). Off where the host has no such endpoint.
 */
import type { Player } from "@mosio/player";

export interface PreviewErrorReport {
  code: string;
  scene: string | null;
  message: string;
  /** where it was seen: the Review's player or one side of Compare */
  view: "review" | "compare";
}

type Report = (e: PreviewErrorReport) => void;
let send: Report | null = null;
const sent = new Set<string>();

/** where reports go (the host's `reportPreviewError`); none = nothing is sent */
export function setPreviewErrorReporter(fn: Report | null | undefined) {
  send = fn ?? null;
}

export function reportPreviewError(e: PreviewErrorReport) {
  if (!send) return;
  const key = `${e.code}@${e.scene ?? ""}`;
  if (sent.has(key)) return;
  sent.add(key);
  try {
    // the code is its own field: the message without it in front (once or repeated, "E_X: E_X: …")
    send({ ...e, message: e.message.replace(/^(?:[EW]_[A-Z0-9_]+:\s*)+/, "") });
  } catch {
    /* reporting never breaks the preview */
  }
}

/** report what `player` shows as its error, and its error diagnostics (the watchdog's hung scenes), until the returned stop */
export function watchPreviewErrors(player: Player, view: PreviewErrorReport["view"]): () => void {
  const offError = player.store.select(
    (s) => s.error,
    (e) => e && reportPreviewError({ code: e.code, scene: e.sceneId ?? null, message: e.message, view }),
  );
  // at most 50 kept; a (code, scene) already sent is skipped, so looking at all of them again is cheap
  const offDiag = player.store.select(
    (s) => s.diagnostics,
    (d) => d.forEach((x) => /^E_/.test(x.code) && reportPreviewError({ code: x.code, scene: x.sceneId ?? null, message: x.message, view })),
  );
  return () => (offError(), offDiag());
}
