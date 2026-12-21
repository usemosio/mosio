/**
 * The project's versions (revisions of a take), newest first: number, message, who made it, when. Picking one shows it
 * in the preview read-only; the latest is the one you edit. A take filter appears when the project has more than one
 * take. Used by the header's version menu and the Versi tab.
 */
import { useEffect, useState } from "react";
import { Tag, cn } from "@mosio/ui";
import type { RevisionInfoData } from "@mosio/protocol";
import { useStudio, useStudioContext } from "../state/react.ts";
import { agoId, versionNumber, versionsOf } from "../state/model.ts";
import type { TakesView } from "../state/merge.ts";

const FOCUS = "outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge";

export const authorName = (a: RevisionInfoData["author"]) => (a.kind === "agent" ? "Agen" : a.kind === "user" ? "Kamu" : a.kind === "system" ? "Mosio" : "");

/** the version a revision id belongs to: itself, or (for a notes write) the newest real version before it */
export function versionAt(list: RevisionInfoData[], idPrefix: string): number | null {
  const i = list.findIndex((r) => r.id.startsWith(idPrefix.toLowerCase()));
  if (i < 0) return null;
  for (const r of list.slice(i)) {
    const n = versionNumber(list, r.id);
    if (n !== null) return n;
  }
  return null;
}

const secs = (d: string, fps: number) => {
  const f = /^(\d+)f$/.exec(d);
  return f ? `${Math.round((Number(f[1]) / fps) * 10) / 10} dtk` : d.replace(/s$/, " dtk");
};

/** a version's message in words people read: the Core's own ones ("rollback to 1a2b…", "scene-retime hook to 90f") are
 * said in Indonesian with v-numbers; an agent's or person's own message is kept */
export function versionText(message: string | undefined, list: RevisionInfoData[], fps = 30) {
  const msg = message ?? "";
  let m = /^rollback to ([0-9a-f]{7,64})\b/i.exec(msg);
  if (m) {
    const n = versionAt(list, m[1]!);
    return n ? `Kembali ke v${n}` : "Kembali ke versi lama";
  }
  m = /^pre-(?:rollback|undo) snapshot(?: \(before rollback to ([0-9a-f]{7,64})\))?/i.exec(msg);
  if (m) return "Cadangan otomatis sebelum kembali ke versi lama";
  m = /^scene-retime (\S+) to (\S+)$/.exec(msg);
  if (m) return `Durasi ${m[1]} jadi ${secs(m[2]!, fps)}`;
  m = /^scene-move (\S+) to (\d+)$/.exec(msg);
  if (m) return `${m[1]} dipindah ke urutan ${Number(m[2]) + 1}`;
  m = /^scene-meta (\S+)$/.exec(msg);
  if (m) return `Judul ${m[1]} diubah`;
  return msg || "Disimpan";
}

export function VersionList({ onPicked }: { onPicked?: () => void }) {
  const { controller } = useStudioContext();
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const head = useStudio((s) => s.project?.snapshot?.revision_id ?? null);
  const viewing = useStudio((s) => s.viewing?.id ?? null);
  const projectId = useStudio((s) => s.project?.id ?? null);
  const kind = useStudio((s) => s.connection.kind);
  const fps = useStudio((s) => (s.project?.snapshot ? s.project.snapshot.composition.rate.num / s.project.snapshot.composition.rate.den : 30));
  const [takes, setTakes] = useState<TakesView | null>(null);
  const [take, setTake] = useState<string | null>(null); // null: the current take
  const [other, setOther] = useState<RevisionInfoData[] | null>(null);

  useEffect(() => {
    if (kind === "mock" || !head) return setTakes(null);
    let alive = true;
    controller.takes().then((v) => alive && setTakes(v), () => alive && setTakes(null));
    return () => {
      alive = false;
    };
  }, [controller, head, kind]);
  useEffect(() => setTake(null), [projectId]);
  useEffect(() => {
    if (!take || take === takes?.current) return setOther(null);
    let alive = true;
    controller.takeVersions(take).then((l) => alive && setOther(l), () => alive && setOther([]));
    return () => {
      alive = false;
    };
  }, [controller, take, takes?.current, head]);

  const list = other ?? revisions;
  const versions = versionsOf(list);
  const latestId = versions[0]?.id ?? null;
  const showing = viewing ?? latestId;
  const latestN = versionNumber(list, latestId);
  const names = takes && takes.takes.length > 1 ? takes.takes.map((t) => t.name) : [];
  return (
    <div className="flex flex-col gap-2" data-testid="version-list">
      {names.length > 0 && (
        <div className="flex flex-wrap gap-1.5" role="group" aria-label="Take">
          {names.map((n) => {
            const on = (take ?? takes?.current) === n;
            return (
              <button key={n} type="button" aria-pressed={on} onClick={() => setTake(n)} data-testid={`take-filter-${n}`} className={cn("h-7 rounded-md border px-2.5 text-xs", FOCUS, on ? "border-accent-blue-edge bg-accent-blue-glow text-text-primary" : "border-border-default text-text-secondary hover:bg-surface-hover")}>
                {n}
              </button>
            );
          })}
        </div>
      )}
      <ul className="m-0 flex list-none flex-col gap-0.5 p-0">
        {versions.map((r) => {
          const n = versionNumber(list, r.id) ?? "?";
          const isLatest = r.id === latestId && !other;
          const on = r.id === showing;
          const meta = [authorName(r.author), r.model, agoId(r.created_unix)].filter(Boolean).join(" · ");
          return (
            <li key={r.id} className="relative">
              <button
                type="button"
                onClick={() => {
                  void controller.viewVersion({ id: r.id, label: `v${n}`, list }).catch(() => {});
                  onPicked?.();
                }}
                aria-current={on ? "true" : undefined}
                data-testid={`version-${r.id.slice(0, 7)}`}
                className={cn("flex w-full items-start gap-3 rounded-lg px-2.5 py-2 text-left hover:bg-surface-hover", FOCUS, on && "bg-surface-hover")}
              >
                <span className="w-8 shrink-0 pt-px text-[13px] font-medium text-text-primary tabular-nums">v{n}</span>
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="line-clamp-2 text-[13px] leading-snug text-text-primary">{versionText(r.message, list, fps)}</span>
                  <span className={cn("truncate text-xs text-text-secondary", !isLatest && !other && "pr-[150px]")}>{meta}</span>
                </span>
                {isLatest ? <Tag tone="info">terbaru</Tag> : on ? <Tag tone="neutral">dilihat</Tag> : null}
              </button>
              {/* beside the row (a button cannot hold buttons), on the line of its time: compare and restore */}
              {!isLatest && !other && (
                <span className="absolute right-2 bottom-1.5 flex items-center gap-0.5">
                  {latestN && (
                    <button type="button" className={cn("rounded-md px-1.5 py-0.5 text-xs text-accent-blue-text hover:bg-accent-blue-glow", FOCUS)} aria-label={`Bandingkan v${n} dengan v${latestN}`} onClick={() => (controller.compare(r.id), onPicked?.())} data-testid={`version-compare-${r.id.slice(0, 7)}`}>
                      Bandingkan
                    </button>
                  )}
                  <button type="button" className={cn("rounded-md px-1.5 py-0.5 text-xs text-text-secondary hover:bg-surface-hover hover:text-text-primary", FOCUS)} aria-label={`Pulihkan v${n}`} onClick={() => void controller.rollback(r.id).catch(() => {})} data-testid={`version-restore-${r.id.slice(0, 7)}`}>
                    Pulihkan
                  </button>
                </span>
              )}
            </li>
          );
        })}
        {versions.length === 0 && <li className="px-2 py-2 text-xs text-text-secondary">Belum ada versi. Setiap perubahan darimu atau agenmu tersimpan di sini.</li>}
      </ul>
    </div>
  );
}
