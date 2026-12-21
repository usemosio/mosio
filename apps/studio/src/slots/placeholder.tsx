import type { ReactNode } from "react";
import { Callout, Tag } from "@mosio/ui";
import { SLOT_OWNERS, type SlotRegistry } from "./types.ts";

/** Labelled placeholder for an empty slot: says what is missing and who provides it; never shows invented data. */
export function SlotPlaceholder({ slot, children }: { slot: keyof SlotRegistry; children?: ReactNode }) {
  const o = SLOT_OWNERS[slot];
  return (
    <div className="flex flex-col gap-3 p-3.5" data-testid={`slot-placeholder-${slot}`} data-slot-placeholder={slot}>
      <div className="flex items-center gap-2">
        <Tag tone="warning">Placeholder slot</Tag>
        <span className="font-mono text-[11px] text-text-secondary">{o.pkg}</span>
      </div>
      <Callout tone="info">
        <span className="font-medium">{o.component}</span> ({o.area}) {o.reason}. This slot takes it without shell changes (typed props in{" "}
        <span className="font-mono">slots/types.ts</span>).
      </Callout>
      {children}
    </div>
  );
}
