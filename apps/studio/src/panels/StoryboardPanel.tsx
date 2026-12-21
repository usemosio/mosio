/**
 * Decision workspace (Wonder "Studio Master Storyboard"): one beat card per scene of the runtime snapshot, with
 * Core-rendered stills on request (`preview.frame`, exact). Beat decisions (approve / revise) belong to the workflow
 * service and are not invented here: the decision row is a labelled placeholder.
 */
import { useState } from "react";
import { formatShort, type MethodResult } from "@mosio/protocol";
import { Button, Callout, Tag, cn } from "@mosio/ui";
import { ArrowsChevronLeft, MediaImage } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";
import { stillUrl } from "../state/stills.ts";

type Still = MethodResult<"preview.frame">;

export function StoryboardPanel() {
  const { controller } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const kind = useStudio((s) => s.connection.kind);
  const [stills, setStills] = useState<Record<string, Still | string>>({});
  const [busy, setBusy] = useState(false);
  const [selected, setSelected] = useState<string | null>(null);
  const rate = snap?.composition.rate ?? { num: 30, den: 1 };

  const renderStills = async () => {
    const h = controller.handle;
    if (!h || !snap) return;
    setBusy(true);
    for (const s of snap.scenes) {
      try {
        const f = await h.preview.frame({ scene_id: s.id, frame: Math.floor(s.frames / 2), revision_id: null });
        setStills((x) => ({ ...x, [s.id]: f }));
      } catch (e) {
        setStills((x) => ({ ...x, [s.id]: e instanceof Error ? e.message : String(e) }));
      }
    }
    setBusy(false);
  };

  return (
    <div className="mosio-stage-grid flex h-full flex-col bg-surface-ground font-sans" data-testid="panel-storyboard">
      <div className="flex h-14 shrink-0 items-center gap-3 border-b border-border-default px-4">
        <Button variant="ghost" size="sm" onClick={() => controller.setMode("direct")}>
          <ArrowsChevronLeft size={14} />
          Player
        </Button>
        <div className="h-6 w-px bg-border-default" />
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="text-xs text-accent-blue-text">Storyboard · beats from the project's scenes</span>
          <span className="truncate text-base font-semibold text-text-primary" data-testid="storyboard-title">
            {snap ? `${snap.name} · ${formatShort(snap.composition.total_frames, rate)} · ${snap.scenes.length} beats` : "No project"}
          </span>
        </div>
        {kind === "mock" && <Tag tone="warning">Mock runtime · simulated</Tag>}
        <Button variant="outline" size="lg" disabled={busy || !snap} onClick={() => void renderStills()} data-testid="storyboard-stills">
          <MediaImage size={13} />
          {busy ? "Rendering stills…" : "Render stills (Core)"}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-4">
        <div className="grid grid-cols-[repeat(auto-fill,minmax(150px,1fr))] gap-2.5" data-testid="beat-grid">
          {snap?.scenes.map((s, i) => {
            const still = stills[s.id];
            return (
              <button
                key={s.id}
                type="button"
                data-testid={`beat-${s.id}`}
                onClick={() => {
                  setSelected(s.id);
                  controller.seekScene(s.id);
                }}
                className="flex flex-col gap-2 rounded-lg text-left outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge"
              >
                <div className={cn("relative flex aspect-[9/16] max-h-[270px] w-full items-end overflow-hidden rounded-lg border bg-surface-raised p-3", selected === s.id ? "border-2 border-accent-blue" : "border-border-default")}>
                  {typeof still === "object" ? (
                    <img src={stillUrl(still)} alt={`${s.id} frame ${still.frame}`} className="absolute inset-0 h-full w-full object-cover" />
                  ) : (
                    <div className="mosio-hatch absolute inset-0 opacity-40" />
                  )}
                  <span className="absolute left-2 top-2 rounded-sm bg-surface-ground/80 px-1.5 text-[11px] text-text-primary">{String(i + 1).padStart(2, "0")}</span>
                  <span className="relative text-sm font-semibold text-text-primary drop-shadow">{s.id}</span>
                </div>
                <span className="text-xs text-text-secondary tabular-nums">
                  {formatShort(s.start_frame, rate)}–{formatShort(s.start_frame + s.frames, rate)}
                </span>
                <span className="truncate text-[13px] text-text-primary">{s.src.split("/").pop()}</span>
                {typeof still === "string" && <span className="text-xs text-status-error">{still}</span>}
                {typeof still === "object" && <span className="text-[11px] text-text-secondary">{still.exact ? "exact (Core)" : "approximate"} · frame {still.frame}</span>}
              </button>
            );
          })}
        </div>
      </div>
      <div className="flex h-12 shrink-0 items-center gap-3 border-t border-border-default px-4">
        <span className="text-xs text-text-secondary">Decisions</span>
        <Callout tone="info" className="py-1">
          Approve / revise per beat needs the workflow service; not shown until it exists.
        </Callout>
      </div>
    </div>
  );
}
