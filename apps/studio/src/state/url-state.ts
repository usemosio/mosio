/**
 * Where you are lives in the URL, so a reload or a shared link comes back to the same place:
 *   ?project=<dir>&video=<id>&mode=review&t=<frame>&sel=<element id>   (video: projects with several videos)
 * The address is updated in place (history.replaceState, 300 ms after the last change: no back-button entry per
 * frame). Parameters the Studio does not own (?create, ?runtime=mock, ...) are kept as they are.
 */
import type { Player } from "@mosio/player";
import type { StudioController } from "./controller.ts";
import type { Mode } from "./model.ts";

const MODES: readonly Mode[] = ["direct", "review", "storyboard"];

export interface UrlState {
  video: string | null;
  mode: Mode | null;
  frame: number | null;
  sel: string | null;
}

export function readUrlState(search = typeof location === "undefined" ? "" : location.search): UrlState {
  const q = new URLSearchParams(search);
  const mode = q.get("mode") as Mode | null;
  const t = Number(q.get("t"));
  const video = q.get("video");
  return { video: video && /^[a-z0-9][a-z0-9-]{0,31}$/.test(video) ? video : null, mode: mode && MODES.includes(mode) ? mode : null, frame: q.has("t") && Number.isInteger(t) && t >= 0 ? t : null, sel: q.get("sel") || null };
}

/** after the project opened: the mode, the frame, then the element (picked at its box's centre on that frame) */
export async function applyUrlState(controller: StudioController, player: Player, st: UrlState) {
  // the video first: everything after it (frame, element) belongs to that video
  const snap = controller.state.project?.snapshot as { video_id?: string; videos?: { id: string }[] } | undefined;
  const videos = (controller.handle as unknown as { videos?: { setActive(id: string): Promise<unknown> } } | null)?.videos;
  if (st.video && videos && snap?.videos?.some((v) => v.id === st.video) && snap.video_id !== st.video) {
    await videos.setActive(st.video).catch(() => {});
    await controller.refresh();
    await player.reload().catch(() => {});
  }
  if (st.mode) controller.setMode(st.mode);
  if (st.frame !== null) player.seek(st.frame);
  if (!st.sel) return;
  try {
    const boxes = (await player.boxes()) as { id: string; rect: { x: number; y: number; width: number; height: number } }[];
    const b = boxes.find((x) => x.id === st.sel);
    if (!b) return;
    const at = { x: b.rect.x + b.rect.width / 2, y: b.rect.y + b.rect.height / 2 };
    const pick = await player.pick(at.x, at.y);
    if (pick?.element_id === st.sel) player.store.set({ selection: { frame: player.frame.get(), at, pick } });
  } catch {
    /* the element is not on this frame or the preview is not ready: the rest of the state still applies */
  }
}

export function startUrlSync(controller: StudioController, player: Player): () => void {
  let timer: ReturnType<typeof setTimeout> | null = null;
  const write = () => {
    timer = null;
    const st = controller.state;
    const q = new URLSearchParams(location.search);
    const set = (k: string, v: string | null) => (v === null ? q.delete(k) : q.set(k, v));
    const pid = st.project?.id ?? null;
    if (!pid || pid.startsWith("mock:")) return; // mock projects are not addressable
    const frame = player.frame.get();
    set("project", pid);
    const snap = st.project?.snapshot as { video_id?: string; videos?: unknown[] } | undefined;
    set("video", snap?.videos && snap.videos.length > 1 && snap.video_id ? snap.video_id : null);
    set("mode", st.mode === "direct" ? null : st.mode);
    set("t", Number.isFinite(frame) && frame > 0 ? String(frame) : null);
    set("sel", st.selection?.elementId ?? null);
    const next = `${location.pathname}?${q.toString().replace(/%2F/g, "/")}${location.hash}`;
    if (next !== `${location.pathname}${location.search}${location.hash}`) history.replaceState(history.state, "", next);
  };
  const schedule = () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(write, 300);
  };
  const offs = [
    controller.store.select((s) => s.project?.id ?? null, schedule),
    controller.store.select((s) => (s.project?.snapshot as { video_id?: string } | undefined)?.video_id ?? null, schedule),
    controller.store.select((s) => s.mode, schedule),
    controller.store.select((s) => s.selection?.elementId ?? null, schedule),
    player.frame.subscribe(schedule),
  ];
  return () => {
    if (timer) clearTimeout(timer);
    offs.forEach((off) => off());
  };
}
