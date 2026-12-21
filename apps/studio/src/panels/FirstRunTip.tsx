/**
 * One line of hints under the Player for someone new to the Studio: the gestures nobody finds on their own. Closing it
 * hides it for good in this browser (a per-viewer convenience; nothing depends on it).
 */
import { useState } from "react";
import { ActionsX } from "@mosio/ui/icons";
import { useStudio } from "../state/react.ts";

const KEY = "mosio.studio.tips.v1";
const seen = () => {
  try {
    return window.localStorage.getItem(KEY) === "closed";
  } catch {
    return false;
  }
};

export function FirstRunTip() {
  const hasProject = useStudio((s) => !!s.project?.snapshot);
  const [closed, setClosed] = useState(seen);
  if (closed || !hasProject) return null;
  const close = () => {
    setClosed(true);
    try {
      window.localStorage.setItem(KEY, "closed");
    } catch {
      /* private mode: closes for this page only */
    }
  };
  return (
    <div className="flex h-7 shrink-0 items-center gap-3 border-t border-border-default bg-accent-blue-glow px-4 font-sans text-[11px] text-text-secondary" data-testid="first-run-tip">
      <span className="font-medium text-accent-blue-text">Tips</span>
      <span className="min-w-0 flex-1 truncate">
        Double-click text to edit it · drag scene blocks to reorder, their edge to retime · drag the playhead to scrub · press <span className="text-text-primary">?</span> for every shortcut
      </span>
      <button type="button" aria-label="Hide tips" onClick={close} className="rounded-sm text-text-secondary outline-none hover:text-text-primary focus-visible:ring-2 focus-visible:ring-accent-blue-edge">
        <ActionsX size={12} />
      </button>
    </div>
  );
}
