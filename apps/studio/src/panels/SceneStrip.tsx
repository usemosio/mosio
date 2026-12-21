/**
 * Scene jump bar under the Player: one band per scene, sized by its length, the current one highlighted. Click a band
 * to go to that scene's first frame, without opening the timeline. Hidden with fewer than two scenes.
 */
import { useSyncExternalStore } from "react";
import { cn } from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";

export function SceneStrip() {
  const { player, controller } = useStudioContext();
  const scenes = useStudio((s) => s.project?.snapshot?.scenes ?? null);
  const total = useStudio((s) => s.project?.snapshot?.composition.total_frames ?? 0);
  // the active scene changes a few times per video, not per frame: subscribe to its id only
  const active = useSyncExternalStore(player.frame.subscribe.bind(player.frame), () => {
    const f = player.frame.get();
    return scenes?.find((s) => f >= s.start_frame && f < s.start_frame + s.frames)?.id ?? null;
  });
  if (!scenes || scenes.length < 2 || total <= 0) return null;
  return (
    <div className="flex h-7 shrink-0 items-stretch gap-px border-t border-border-default bg-surface-raised px-4 py-1" role="toolbar" aria-label="Scenes" data-testid="scene-strip">
      {scenes.map((s, i) => (
        <button
          key={s.id}
          type="button"
          onClick={() => controller.seekScene(s.id)}
          aria-current={active === s.id || undefined}
          title={`Scene ${i + 1}: ${s.id}`}
          className={cn(
            "min-w-0 truncate rounded-sm px-1.5 text-left font-sans text-[11px] outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge",
            active === s.id ? "bg-accent-blue-glow text-text-primary ring-1 ring-accent-blue-edge" : "bg-surface-card text-text-secondary hover:bg-surface-hover hover:text-text-primary",
          )}
          style={{ flexGrow: s.frames, flexBasis: 0 }}
          data-testid={`scene-band-${s.id}`}
        >
          <span className="font-mono text-[10px] tabular-nums opacity-70">{String(i + 1).padStart(2, "0")}</span> {s.id}
        </button>
      ))}
    </div>
  );
}
