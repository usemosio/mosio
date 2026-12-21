/**
 * The Studio's 3D inspector slot: @mosio/ui-3d (object tree + Object/Material/Camera/Lights/Clips inspector) fed by
 * the ONE Player's live 3D reads. Data flow, all real runtime data:
 *   - stages: `player.inspect3d()` (preview agent → mosio-three `__mosio3d.inspect`, sanitised by @mosio/player);
 *     re-read when the frame settles, when the Player reloads (new tree) and after an edit;
 *   - selection: a click in the Player selects a point; when it lands on a 3D stage, `player.pick3d(at)` resolves it
 *     to the semantic object id. The object tree selects directly;
 *   - edits: Object tab → `editTransform` (SDK `edit.transform3d`, then a commit), so every change is a revision.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Callout, PanelHeader, Tag } from "@mosio/ui";
import { MediaBox } from "@mosio/ui/icons";
import { layoutTimeline, resolveFrame } from "@mosio/protocol";
import { Inspector3DPanel, ObjectTree, type StageInspection } from "@mosio/ui-3d";
import type { Inspector3DSlotProps } from "./types.ts";

type Prop = "position" | "rotation" | "scale";

export function Studio3DInspector({ player, snapshot, canEdit, editTransform }: Inspector3DSlotProps) {
  const [stages, setStages] = useState<StageInspection[] | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const [pickScene, setPickScene] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  // single flight: one inspect3d call at a time; requests that arrive meanwhile collapse into one follow-up read
  const busy = useRef(false);
  const again = useRef(false);
  const inspect = useCallback(async () => {
    if (busy.current) return void (again.current = true);
    busy.current = true;
    try {
      do {
        again.current = false;
        try {
          const st = (await player.inspect3d()) as unknown as StageInspection[];
          setStages(st);
          setError(null);
        } catch (e) {
          setError(String((e as Error)?.message ?? e).slice(0, 300));
        }
      } while (again.current);
    } finally {
      busy.current = false;
    }
  }, [player]);

  // frame settles / Player becomes ready (new tree after a hot reload) / project content changed
  useEffect(() => {
    let t: ReturnType<typeof setTimeout> | null = null;
    const soon = (ms = 200) => {
      if (t) clearTimeout(t);
      t = setTimeout(() => {
        const s = player.store.get();
        if (s.status === "ready" && !s.playing) void inspect();
      }, ms);
    };
    soon(0);
    const offs = [
      player.frame.subscribe(() => soon()),
      player.store.select((s) => s.status, () => soon(50)),
      player.store.select((s) => s.playing, () => soon()),
    ];
    return () => {
      if (t) clearTimeout(t);
      offs.forEach((o) => o());
    };
  }, [player, inspect, snapshot.tree]);

  // a click in the Player → the 3D object under that point (if any)
  useEffect(
    () =>
      player.store.select(
        (s) => s.selection,
        (sel) => {
          if (!sel?.at) return;
          void player.pick3d(sel.at.x, sel.at.y).then(
            (hit) => {
              if (hit) (setSelected(hit.id), setPickScene(hit.scene_id));
            },
            () => {},
          );
        },
      ),
    [player],
  );

  const stage = stages?.[0] ?? null;
  // the scene to edit: the one the pick came from, else the top scene at the current frame
  const sceneAtFrame = useMemo(() => {
    try {
      const layout = layoutTimeline(snapshot.scenes, snapshot.transitions, snapshot.composition.total_frames);
      return resolveFrame(layout, Math.min(player.frame.get(), Math.max(0, layout.totalFrames - 1))).layers.at(-1)?.sceneId ?? null;
    } catch {
      return null;
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snapshot, stages]);
  const scene = pickScene ?? sceneAtFrame;

  const onEdit = useCallback(
    async (objectId: string, prop: Prop, value: [number, number, number]) => {
      if (!scene) throw new Error("no scene at this frame");
      await editTransform(scene, objectId, prop, value);
      // the Player hot-reloads the new tree; read again once it has
      for (const ms of [300, 1200]) setTimeout(() => void inspect(), ms);
    },
    [scene, editTransform, inspect],
  );

  return (
    <div className="flex h-full min-h-0 flex-col bg-surface-raised font-sans" data-testid="panel-inspector3d" data-3d-selected={selected ?? ""}>
      <PanelHeader
        icon={<MediaBox size={14} className="text-text-secondary" />}
        title="3D inspector"
        meta={stage ? <Tag tone="info">{`${stage.capabilities.backend} · three r${stage.capabilities.three} · frame ${stage.frame}`}</Tag> : <Tag tone="neutral">No 3D stage</Tag>}
      />
      {error && (
        <div className="p-3">
          <Callout tone="error">{error}</Callout>
        </div>
      )}
      {!stage ? (
        <div className="p-3.5" data-testid="inspector3d-empty">
          <Callout tone="info">
            {stages === null
              ? "Reading the live 3D stage…"
              : "This frame has no live mosio-three stage. The 3D inspector reads the live preview; exact frames and cached Blender renders carry no live scene."}
          </Callout>
        </div>
      ) : (
        // stacked: the Studio's inspector column is ~300 px (Penguin Inspector Panel width), too narrow for side by side
        <div className="flex min-h-0 flex-1 flex-col">
          <div className="flex max-h-[38%] min-h-24 shrink-0 flex-col overflow-auto border-b border-border-default" data-testid="inspector3d-tree">
            <ObjectTree objects={stage.objects} selected={selected} onSelect={(id) => (setSelected(id), setPickScene(null))} live />
          </div>
          <div className="flex min-h-0 min-w-0 flex-1 flex-col [&_.m3d-panel]:w-full [&_.m3d-panel]:border-l-0">
            <Inspector3DPanel stage={stage} selected={selected} onEdit={canEdit && scene ? onEdit : undefined} />
          </div>
        </div>
      )}
    </div>
  );
}
