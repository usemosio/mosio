/** "?" (or the palette): every keyboard shortcut and pointer gesture in one place. */
import { Dialog, Kbd } from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";
import { SHORTCUTS } from "../state/shortcuts.ts";

const GROUPS: { title: string; rows: [string, string][] }[] = [
  {
    title: "Playback",
    rows: [
      ["Space", "Play / pause"],
      ["L · K · J", "Play (again: 2×, 4×) · pause · slower / back 1 s"],
      ["← · →", "Previous / next frame (Shift: 10 frames)"],
      ["Home · End", "First / last frame"],
      ["I · O · X", "Mark in / mark out / clear the range"],
      ["Shift L · M", "Loop · mute"],
    ],
  },
  {
    title: "Editing",
    rows: [
      [SHORTCUTS.undo, "Undo the last edit"],
      [SHORTCUTS.redo, "Redo"],
      ["Click an element", "Select it (Direct). In Review, the note tools mark a spot, area, arrow or drawing"],
      ["Double-click text", "Edit it in place (Enter saves, Esc cancels)"],
      ["Drag a scene block", "Reorder scenes; drag its right edge to change its length"],
      ["Drag a clip", "Move it (snaps to the playhead and other clips; Alt: no snap)"],
      ["Drag the playhead", "Scrub"],
      ["Ctrl / ⌘ + scroll", "Zoom the timeline around the cursor (plain scroll moves it sideways)"],
    ],
  },
  {
    title: "Workspace",
    rows: [
      [SHORTCUTS.palette, "Search or run any command"],
      [SHORTCUTS.toggleNavigator, "Show / hide the left panel"],
      [SHORTCUTS.toggleInspector, "Show / hide the right panel"],
      [`${SHORTCUTS.modeDirect} · ${SHORTCUTS.modeReview}`, "Direct / Review"],
      [SHORTCUTS.render, "Render MP4"],
      [SHORTCUTS.openProject, "Open a project folder"],
      ["?", "This list"],
    ],
  },
];

/** rows that are pointer gestures, written as words rather than key caps */
const GESTURE = /^(Click|Double-click|Drag|Ctrl \/ ⌘ \+ scroll)/;

export function ShortcutsDialog() {
  const { controller } = useStudioContext();
  const open = useStudio((s) => s.dialog === "shortcuts");
  return (
    <Dialog open={open} onOpenChange={(o) => !o && controller.setDialog(null)} title="Keyboard shortcuts" className="w-[560px]" testId="dialog-shortcuts">
      <div className="flex flex-col gap-4">
        {GROUPS.map((g) => (
          <section key={g.title} className="flex flex-col gap-1.5">
            <h3 className="text-[11px] font-medium uppercase tracking-(--tracking-label) text-text-secondary">{g.title}</h3>
            {/* one key column for every section (same width everywhere), keys left-aligned; gestures are words, not keys */}
            <dl className="grid grid-cols-[150px_1fr] items-baseline gap-x-4 gap-y-2 text-xs">
              {g.rows.map(([k, what]) => (
                <div key={k + what} className="contents">
                  <dt className="flex flex-wrap gap-1">
                    {GESTURE.test(k) ? <span className="text-text-secondary">{k}</span> : k.split(" · ").map((part) => <Kbd key={part}>{part}</Kbd>)}
                  </dt>
                  <dd className="text-text-primary">{what}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
