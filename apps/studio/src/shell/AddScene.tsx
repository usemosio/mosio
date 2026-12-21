/** "Add scene" menu: inserts a scene made from one of the 20 GSAP primitives (host runs prim tooling, the Studio commits a revision). */
import { useEffect } from "react";
import { IconButton, Menu, type MenuEntry } from "@mosio/ui";
import { ActionsPlus } from "@mosio/ui/icons";
import { useStudio, useStudioContext } from "../state/react.ts";

const KIND_ORDER = ["structure", "text", "motion", "data", "transition"];

export function AddSceneMenu() {
  const { controller } = useStudioContext();
  const primitives = useStudio((s) => s.primitives);
  const local = useStudio((s) => s.connection.kind === "local" && s.host.available);
  const busy = useStudio((s) => !!s.busy);
  useEffect(() => {
    if (local && !primitives) void controller.loadPrimitives().catch(() => {});
  }, [controller, local, primitives]);
  const items: MenuEntry[] = [];
  for (const kind of KIND_ORDER) {
    const group = (primitives ?? []).filter((p) => p.kind === kind);
    if (!group.length) continue;
    items.push({ kind: "label", id: `k-${kind}`, label: kind });
    for (const p of group) items.push({ id: `add-${p.id}`, testId: `add-scene-${p.id}`, label: p.title, hint: `${p.frames}f`, onSelect: () => void controller.addSceneFromPrimitive(p.id).catch(() => {}) });
  }
  if (!items.length) items.push({ id: "none", label: local ? "Loading primitives…" : "Needs the Studio host and a local project", disabled: true, onSelect: () => {} });
  return <Menu side="bottom" align="end" items={items} trigger={<IconButton aria-label="Add scene from a primitive" data-testid="add-scene" tooltip={false} title="Add scene from a primitive" icon={<ActionsPlus size={14} />} disabled={!local || busy} />} />;
}
