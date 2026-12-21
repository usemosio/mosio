/**
 * The project's videos (feature `videos`): one row per video with its size, length and scene count; the active one is
 * marked. Clicking a row makes it the active video (no revision); "+" copies the active video into another shape
 * (one revision). The Core owns the layout in mosio.json; this only calls videos.* and reloads.
 */
import { userMessage } from "../state/errors.ts";
import { useState } from "react";
import { formatShort } from "@mosio/protocol";
import { IconButton, Menu, Tag, cn, type MenuEntry } from "@mosio/ui";
import { ActionsPlus } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";

type Videos = { setActive(id: string, expect?: string): Promise<unknown>; duplicate(id: string, newId: string, p?: { name?: string; ratio?: string }): Promise<unknown> };
const SHAPES = [
  { ratio: "16:9", label: "Landscape 16:9", suffix: "16x9" },
  { ratio: "9:16", label: "Vertical 9:16", suffix: "9x16" },
  { ratio: "1:1", label: "Square 1:1", suffix: "1x1" },
];

export function VideosSection() {
  const { controller, player, toasts } = useStudioContext();
  const videos = useStudio((s) => s.project?.snapshot?.videos ?? null);
  const shown = useStudio((s) => s.project?.snapshot?.video_id ?? null);
  const supported = useStudio((s) => s.connection.capabilities?.features["videos"]?.supported === true);
  const [busy, setBusy] = useState(false);
  if (!supported || !videos?.length) return null;
  const api = (controller.handle as unknown as { videos?: Videos } | null)?.videos ?? null;
  // the video the snapshot (and so the Player and timeline) describes; older runtimes: the recorded active one
  const active = videos.find((v) => v.id === shown) ?? videos.find((v) => v.active) ?? videos.find((v) => v.default) ?? videos[0]!;
  const run = async (what: string, f: () => Promise<unknown>) => {
    if (!api) return;
    setBusy(true);
    try {
      controller.markOwnWrite();
      await f();
      await controller.refresh();
      await player.reload().catch(() => {});
    } catch (e) {
      toasts.show({ tone: "error", message: `${what} failed. ${userMessage(e)}` });
    }
    setBusy(false);
  };
  const freeId = (base: string) => {
    let id = base.slice(0, 32);
    for (let i = 2; videos.some((v) => v.id === id); i++) id = `${base.slice(0, 28)}-${i}`;
    return id;
  };
  const items: MenuEntry[] = [
    { kind: "label", id: "l", label: `Copy "${active.name ?? active.id}" as` },
    ...SHAPES.map((sh) => ({
      id: `dup-${sh.suffix}`,
      testId: `video-duplicate-${sh.suffix}`,
      label: sh.label,
      onSelect: () => void run("Copying the video", () => api!.duplicate(active.id, freeId(`${active.id}-${sh.suffix}`), { ratio: sh.ratio, name: `${active.name ?? active.id} ${sh.ratio}` })),
    })),
  ];
  return (
    <div className="flex flex-col pb-1.5" data-testid="nav-videos">
      <div className="flex h-8 items-center gap-2 px-2 text-text-secondary">
        <span className="flex-1 px-1 text-[11px] font-medium tracking-(--tracking-label) uppercase">Videos</span>
        <span className="text-xs tabular-nums">{videos.length}</span>
        <Menu side="bottom" align="end" items={items} trigger={<IconButton aria-label="Copy this video into another size" title="Copy this video into another size" tooltip={false} disabled={!api || busy} icon={<ActionsPlus size={14} />} data-testid="video-duplicate" />} />
      </div>
      <div role="list" aria-label="Videos" className="flex flex-col px-1.5">
        {videos.map((v) => {
          const on = v.id === active.id;
          const fps = typeof v.fps === "number" ? { num: v.fps, den: 1 } : v.fps;
          return (
            <button
              key={v.id}
              type="button"
              role="listitem"
              aria-current={on || undefined}
              disabled={busy || on || !api}
              onClick={() => void run("Switching video", () => api!.setActive(v.id))}
              className={cn("flex h-8 items-center gap-2 rounded-md px-2 text-left outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge disabled:cursor-default", on ? "bg-surface-card ring-1 ring-border-default" : "hover:bg-surface-hover")}
              title={`${v.name ?? v.id} · ${v.width}×${v.height} · ${v.scenes} scenes`}
              data-testid={`video-${v.id}`}
            >
              <span className="flex h-4 w-5 shrink-0 items-center justify-center">
                <span className={cn("rounded-[2px] border", on ? "border-accent-blue" : "border-text-secondary")} style={v.width >= v.height ? { width: 16, height: Math.max(6, (16 * v.height) / v.width) } : { width: Math.max(6, (14 * v.width) / v.height), height: 14 }} />
              </span>
              <span className="min-w-0 flex-1 truncate text-[13px] text-text-primary">{v.name ?? v.id}</span>
              {v.primary && <Tag tone="neutral">main</Tag>}
              <span className="shrink-0 text-[11px] text-text-secondary tabular-nums">{formatShort(v.frames, fps)}</span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
