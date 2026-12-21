/**
 * What the shown version changed against the one before it, each line a jump to that scene. Shown under the version
 * list; nothing for the first version.
 */
import { formatShort } from "@mosio/protocol";
import { useStudio, useStudioContext } from "../state/react.ts";
import { versionNumber, versionsOf } from "../state/model.ts";
import { countMarks } from "../state/delta.ts";
import { sceneName } from "./ScenesRail.tsx";

const FOCUS = "outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge";

export function ChangesTab() {
  const { controller, player } = useStudioContext();
  const delta = useStudio((s) => s.delta);
  const viewing = useStudio((s) => s.viewing);
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const scenes = useStudio((s) => s.project?.snapshot?.scenes ?? []);
  const rate = useStudio((s) => s.project?.snapshot?.composition.rate ?? { num: 30, den: 1 });
  const versions = versionsOf(revisions);
  const rev = (viewing ? (viewing.rev ?? revisions.find((r) => r.id === viewing.id)) : null) ?? versions[0] ?? null;
  const label = viewing?.label ?? (rev ? `v${versionNumber(revisions, rev.id) ?? "?"}` : "");
  if (!rev || !delta) return null; // the first version, or a runtime that cannot read changes: nothing to list
  const c = countMarks(delta);
  return (
    <div className="mt-1 border-t border-border-default px-2 pt-2 pb-1" data-testid="changes-tab">
      <p className="m-0 text-xs text-text-secondary" data-testid="changes-counts">
        Berubah di {label}{c.added || c.changed ? `: ${[c.added && `${c.added} baru`, c.changed && `${c.changed} berubah`].filter(Boolean).join(" · ")}` : ""}
      </p>
      {delta.items.length > 0 && (
        <ul className="m-0 mt-2 flex list-none flex-col gap-1.5 p-0">
          {delta.items.map((it, i) => {
            const s = it.sceneId ? scenes.find((x) => x.id === it.sceneId) : null;
            return (
              <li key={i} className="grid grid-cols-[auto_1fr] items-start gap-2 text-[13px] text-text-primary">
                {it.frame !== null && it.sceneId ? (
                  <button type="button" onClick={() => (it.sceneId && controller.seekScene(it.sceneId), player.seek(it.frame!))} className={`rounded-md bg-surface-hover px-1.5 py-0.5 text-xs text-accent-blue-text tabular-nums hover:bg-surface-ground ${FOCUS}`} data-testid="change-stamp">
                    {formatShort(it.frame, rate)}
                  </button>
                ) : (
                  <span className="px-1.5 py-0.5 text-xs text-text-secondary">•</span>
                )}
                <span>
                  {it.sceneId && <b className="font-medium">{s ? sceneName(s) : it.sceneId}</b>}
                  {it.sceneId ? " · " : ""}
                  {it.text}
                </span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
