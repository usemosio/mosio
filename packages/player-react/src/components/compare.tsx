/** Revision comparison view (design: "Studio Final Review": Split / Wipe / Difference, v13 approved vs v14 pending). */
import { useEffect, useRef, useState } from "react";
import { SAFE_AREA_PRESETS, intersectsUnsafe } from "@mosio/protocol";
import { rectToStage, type ComparePlayer, type ElementBoxData, type Player, type PlayerState } from "@mosio/player";
import { MosioPlayerProvider, useMosioPlayer } from "../context.tsx";
import { usePlayerState, usePresentedFrame, useRevisionComparison, useViewport } from "../hooks.ts";
import { UnsafeTag, friendlyPreviewError, useDelayedFlag, type StageLang } from "./stage.tsx";
import { cn } from "@mosio/ui";

export interface RevisionLabel {
  version: string;
  author: string;
  /** "unknown": a status added by a newer runtime (open enum, protocol v2) */
  status: "working" | "proposed" | "approved" | "historical" | "unknown";
  /** the words after the version, in place of "author · status" (a host in another language) */
  text?: string;
}

/**
 * A Compare pane is loading while its player has no frame of its version yet (idle or loading) or a scene of it is still
 * loading its document and assets. A pane with an error is not loading: the error box says what happened instead.
 */
export function comparePaneLoading(s: Pick<PlayerState, "status" | "error" | "buffering" | "loadingScenes">): boolean {
  if (s.error || s.status === "error") return false;
  return s.status === "idle" || s.status === "loading" || (s.buffering && s.loadingScenes.length > 0);
}
const loadingVersion: Record<StageLang, string> = { en: "Loading version…", id: "Memuat versi…" };

const statusText: Record<RevisionLabel["status"], string> = { working: "working", proposed: "pending", approved: "approved", historical: "history", unknown: "unknown" };

export function CompareStage({ compare, labels, showPending = true, className, lang = "en" }: { compare: ComparePlayer; labels: { a: RevisionLabel; b: RevisionLabel }; showPending?: boolean; className?: string; /** the language of a pane's error ("id": the Indonesian Review) */ lang?: StageLang }) {
  const host = useRef<HTMLDivElement>(null);
  const { state } = useRevisionComparison(compare);
  useEffect(() => {
    host.current!.appendChild(compare.root);
    return () => compare.root.remove();
  }, [compare]);
  const split = state?.mode === "split";
  return (
    <div className={cn("mosio-stage-grid relative min-h-0 flex-1 overflow-hidden", className)} data-testid="compare-stage">
      <div ref={host} className="absolute inset-0" />
      <div className={cn("pointer-events-none absolute inset-0", split ? "grid grid-cols-2" : "")}>
        <MosioPlayerProvider player={compare.a}>
          <PaneOverlay label={labels.a} side="a" stacked={!split} lang={lang} />
        </MosioPlayerProvider>
        <MosioPlayerProvider player={compare.b}>
          <PaneOverlay label={labels.b} side="b" changes={showPending ? (state?.changes ?? null) : null} stacked={!split} lang={lang} />
        </MosioPlayerProvider>
      </div>
    </div>
  );
}

function useBoxes(player: Player) {
  const frame = usePresentedFrame();
  const playing = usePlayerState((s) => s.playing);
  const [boxes, setBoxes] = useState<ElementBoxData[]>([]);
  useEffect(() => {
    if (playing) return;
    let live = true;
    void player.boxes().then((b) => live && setBoxes(b), () => {});
    return () => {
      live = false;
    };
  }, [player, frame, playing]);
  return boxes;
}

/** "captionY 1560→1480" → "captionY −80"; non-numeric values stay "before→after" */
function shortChange(c: string) {
  const m = /^(\S+) (-?[\d.]+)→(-?[\d.]+)$/.exec(c);
  if (!m) return c;
  const d = Number(m[3]) - Number(m[2]);
  return `${m[1]} ${d > 0 ? "+" : d < 0 ? "−" : ""}${Math.abs(Math.round(d * 100) / 100)}`;
}

type ChangeList = { changes: { id?: string; pointer?: string; before?: unknown; after?: unknown }[] } | null;

function PaneOverlay({ label, side, changes, stacked, lang }: { label: RevisionLabel; side: "a" | "b"; changes?: ChangeList; stacked: boolean; lang: StageLang }) {
  const vp = useViewport();
  const safe = usePlayerState((s) => s.safeArea);
  // a pane that cannot show its version says so instead of staying black (an older revision that will not load)
  const error = usePlayerState((s) => s.error);
  const words = error ? (friendlyPreviewError(error.code, lang) ?? (lang === "id" ? "Versi ini tidak bisa ditampilkan." : "This version cannot be shown.")) : null;
  // and one still loading says so instead of staying black (an older version loads its scenes from scratch)
  const loading = useDelayedFlag(usePlayerState(comparePaneLoading));
  return (
    <div className="relative h-full">
      {loading && !error && (
        <div data-testid={`compare-loading-${side}`} role="status" className="absolute left-1/2 top-1/2 flex -translate-x-1/2 -translate-y-1/2 items-center gap-2 rounded-lg border border-border-strong bg-surface-card px-3 py-2 font-sans text-xs text-text-primary shadow-[0_10px_15px_var(--effect-drop-shadow)]">
          <span aria-hidden className="size-3 animate-spin rounded-full border-2 border-text-secondary border-t-transparent" />
          {loadingVersion[lang]}
        </div>
      )}
      {error && words && (
        <div data-testid={`compare-error-${side}`} role="status" className="absolute inset-x-4 top-1/2 -translate-y-1/2 rounded-lg border border-status-error bg-[color-mix(in_srgb,var(--status-error)_8%,var(--surface-card))] px-3 py-2 font-sans text-xs text-text-primary">
          <span className="font-medium">{words}</span>
          <span className="mt-1 block break-words text-[11px] text-text-secondary">{error.code}</span>
        </div>
      )}
      <div className={cn("absolute top-3 flex items-center gap-2", stacked && side === "b" ? "right-4" : "left-4")}>
        <span className="font-sans text-[13px] font-semibold text-text-primary">{label.version}</span>
        <span className={cn("font-sans text-xs", label.status === "proposed" ? "text-accent-amber" : "text-text-secondary")}>
          {label.text ?? `${label.author} · ${statusText[label.status]}`}
        </span>
      </div>
      <ElementMarks side={side} changes={changes ?? null} safe={safe} vp={vp} />
    </div>
  );
}

function ElementMarks({ side, changes, safe, vp }: { side: "a" | "b"; changes: ChangeList; safe: string | null; vp: ReturnType<typeof useViewport> }) {
  const p = useMosioPlayer();
  const boxes = useBoxes(p);
  const preset = SAFE_AREA_PRESETS.find((x) => x.id === safe);
  const changed = new Map<string, string[]>();
  for (const c of changes?.changes ?? []) if (c.id) changed.set(c.id, [...(changed.get(c.id) ?? []), `${c.pointer ?? "value"} ${String(c.before)}→${String(c.after)}`]);
  return (
    <>
      {boxes.map((b) => {
        const r = rectToStage(vp, b.rect);
        const isChanged = side === "b" && changed.has(b.id);
        const unsafe = side === "a" && preset && b.id.includes("caption") && intersectsUnsafe(b.rect, preset, vp.compW, vp.compH);
        if (!isChanged && !unsafe) return null;
        return (
          <div key={b.id}>
            {isChanged && (
              <>
                <div data-testid="pending-change" className="absolute rounded-md border-2 border-accent-amber" style={{ left: r.x, top: r.y, width: r.width, height: r.height }} />
                <div className="absolute flex h-5 -translate-x-full items-center whitespace-nowrap rounded-sm bg-accent-amber px-1.5" style={{ left: r.x + r.width, top: r.y - 22 }}>
                  <span className="font-sans text-[11px] font-semibold text-surface-ground">{changed.get(b.id)!.map(shortChange).join(" · ")}</span>
                </div>
              </>
            )}
            {unsafe && <UnsafeTag x={r.x + r.width} y={r.y - 22} />}
          </div>
        );
      })}
    </>
  );
}

