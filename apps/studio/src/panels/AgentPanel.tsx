/**
 * Agent panel slot (Wonder "Agent Panel"). Filled by @mosio/agent-react when it lands; until then a labelled
 * placeholder that shows only real data: the `mosio.selection/1` context the agent would receive.
 */
import { Card, CardBody, CardHeader, IconButton, PanelHeader, Tag } from "@mosio/ui";
import { ArrowsArrowUp, ArrowsChevronsLeft, MediaCode } from "@mosio/ui/icons";
import { formatShort } from "@mosio/protocol";
import { SlotPlaceholder } from "../slots/placeholder.tsx";
import { useStudio, useStudioContext } from "../state/react.ts";

export function AgentPanel() {
  const { slots, controller, player, workspace } = useStudioContext();
  const projectId = useStudio((s) => s.project?.id ?? null);
  const selection = useStudio((s) => s.selection);
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? null);
  const Slot = slots.agent;
  if (Slot && controller.runtime && controller.sdk && projectId) {
    return (
      <Slot
        runtime={controller.runtime}
        sdk={controller.sdk}
        projectId={projectId}
        selection={selection?.payload ?? null}
        context={(i) => player.interaction.context(i)}
        contactSheet={(count) => player.contactSheet({ count })}
        openRevision={() => controller.setMode("review")}
      />
    );
  }
  return (
    <div className="flex h-full flex-col border-r border-border-default bg-surface-raised font-sans" data-testid="panel-agent">
      <PanelHeader
        icon={
          <span className="flex size-6 items-center justify-center rounded-full border border-accent-blue text-accent-blue-text">
            <MediaCode size={12} />
          </span>
        }
        title="Agent"
        meta={<Tag tone="warning">Placeholder</Tag>}
        actions={<IconButton aria-label="Hide agent panel" icon={<ArrowsChevronsLeft size={14} />} onClick={() => workspace.current?.toggle("agent")} />}
      />
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <SlotPlaceholder slot="agent">
          <Card tone={selection ? "blue" : "default"} testId="agent-context">
            <CardHeader title="Context the agent would receive" kind="mosio.selection/1" />
            <CardBody>
              {selection?.payload ? (
                <span>
                  <span className="text-text-primary">{selection.elementId ?? "coordinates only"}</span>
                  {" · "}
                  {selection.payload.composition_id} · {rate ? formatShort(selection.frame, rate) : `frame ${selection.frame}`} · mapping {selection.mapping}
                  {selection.sourceFile ? ` · ${selection.sourceFile}` : ""}
                </span>
              ) : (
                "Select an element in the Player to attach it."
              )}
            </CardBody>
          </Card>
        </SlotPlaceholder>
        <div className="flex-1" />
        <div className="p-3">
          <div className="flex flex-col gap-2 rounded-xl border border-border-default bg-surface-card p-2.5 opacity-60">
            {selection?.elementId && (
              <Tag tone="info" className="self-start">
                {selection.elementId}
              </Tag>
            )}
            <span className="text-[13px] text-text-secondary">Direct the agent… (available when the Agent panel is hosted)</span>
            <div className="flex items-center justify-between">
              <span className="text-xs text-text-secondary">{selection ? "Selection is attached" : "Nothing selected"}</span>
              <IconButton aria-label="Send (disabled: no agent)" tone="primary" icon={<ArrowsArrowUp size={14} />} disabled tooltip={false} />
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
