import { PanelHeader, Tag } from "@mosio/ui";
import { MediaBox } from "@mosio/ui/icons";
import { SlotPlaceholder } from "../slots/placeholder.tsx";
import { SlotBoundary } from "../slots/boundary.tsx";
import { useStudio, useStudioContext } from "../state/react.ts";

/** 3D inspector slot (filled by @mosio/ui-3d through slots/inspector3d.tsx). Not in the default layouts; open it from Ctrl K. */
export function Inspector3DPanel() {
  const { slots, controller, player } = useStudioContext();
  const snapshot = useStudio((s) => s.project?.snapshot ?? null);
  const selection = useStudio((s) => s.selection);
  const canEdit = useStudio((s) => s.connection.capabilities?.features["edit.transform3d"]?.supported === true);
  const Slot = slots.inspector3d;
  if (Slot && controller.runtime && snapshot)
    return (
      <SlotBoundary name="3D inspector" resetKey={snapshot.tree}>
      <Slot
        runtime={controller.runtime}
        projectId={snapshot.project_id}
        snapshot={snapshot}
        selection={selection?.payload ?? null}
        player={player}
        canEdit={canEdit}
        editTransform={(scene, id, prop, value) => controller.editTransform3d(scene, id, prop, value)}
      />
      </SlotBoundary>
    );
  return (
    <div className="flex h-full flex-col bg-surface-raised font-sans" data-testid="panel-inspector3d">
      <PanelHeader icon={<MediaBox size={14} className="text-text-secondary" />} title="3D inspector" meta={<Tag tone="warning">Placeholder</Tag>} />
      <SlotPlaceholder slot="inspector3d" />
    </div>
  );
}
