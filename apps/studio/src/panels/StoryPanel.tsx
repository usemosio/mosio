/**
 * Storyboard (the simple Studio's second view): the story, scene by scene. A pacing strip on top (each scene as wide
 * as it is long), then one card per scene in order: a still of the scene (Core-rendered, exact; at most 2 s in), its
 * number and name, its length and its open notes. Click a card to open that scene in Review; drag a card to reorder
 * the scenes (`media.edit` scene-move, a new version like any edit).
 */
import { sceneIndexAt } from "../state/model.ts";
import { useEffect, useRef, useState } from "react";
import { createSdkMediaClient, type SdkLike } from "@mosio/media";
import { Callout, cn } from "@mosio/ui";
import { useStudio, useStudioContext } from "../state/react.ts";
import { useNotes, useNotesStore } from "../notes/use-notes.ts";
import { sceneName, sceneRole, seconds } from "./ScenesRail.tsx";
import { useSceneStills } from "../state/stills.ts";

type Scene = { id: string; start_frame: number; frames: number; title?: string | null; role?: string | null };

export function StoryPanel() {
  const { controller, player, toasts } = useStudioContext();
  const snap = useStudio((s) => s.project?.snapshot ?? null);
  const canMove = useStudio((s) => s.connection.capabilities?.features["media.probe"]?.supported === true);
  // naming scenes is a media edit of the local Core (the mock runtime refuses it); an older Core says why in a toast
  const canMeta = useStudio((s) => s.connection.kind === "local") && canMove;
  const { support } = useNotesStore();
  const notes = useNotes((s) => s.notes);
  const scenes = (snap?.scenes ?? []) as Scene[];
  const rate = snap?.composition.rate ?? { num: 30, den: 1 };
  const still = useSceneStills(controller, scenes, snap?.revision_id ?? null);
  const [current, setCurrent] = useState<string | null>(null);
  const [drag, setDrag] = useState<{ id: string; over: number } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const moving = useRef(false);

  useEffect(() => {
    const pick = (f: number) => setCurrent(scenes.find((s) => f >= s.start_frame && f < s.start_frame + s.frames)?.id ?? null);
    pick(player.frame.get());
    return player.frame.subscribe(pick);
  }, [player, scenes]);

  if (!snap) return null;
  const total = snap.composition.total_frames;
  // a note belongs to the scene it names; an older note without one, to the scene playing at its frame
  const openIn = (s: Scene) => notes.filter((n) => n.status === "open" && (n.scene ? n.scene.id === s.id : snap.scenes[sceneIndexAt(snap.scenes, n.time.frame)]?.id === s.id)).length;
  const open = (s: Scene) => {
    controller.seekScene(s.id);
    controller.compare(null); // Review
  };
  const move = async (id: string, index: number) => {
    const sdk = controller.sdk;
    if (!sdk || moving.current) return;
    moving.current = true;
    setError(null);
    try {
      controller.markOwnWrite();
      const r = (await createSdkMediaClient(sdk as unknown as SdkLike).edit(snap.project_id, { op: "scene-move", scene: id, index })) as MoveResult;
      await controller.refresh();
      const said = moveSummary(r);
      if (said) toasts.show({ tone: said.warn ? "warning" : "success", message: said.text });
    } catch (e) {
      setError((e instanceof Error ? e.message : String(e)).replace(/^(?:[EW]_[A-Z0-9_]+:\s*)+/, ""));
    } finally {
      moving.current = false;
    }
  };
  const ratio = `${snap.composition.width} / ${snap.composition.height}`;

  return (
    <div className="flex h-full min-h-0 flex-col overflow-y-auto bg-surface-ground font-sans" data-testid="panel-storyboard">
      <div className="mx-auto flex w-full max-w-[1320px] flex-col gap-5 px-10 py-8">
        <div className="flex items-baseline">
          <h2 className="flex-1 text-[15px] font-medium text-text-primary" data-testid="storyboard-title">
            Story order
          </h2>
          <span className="text-xs text-text-secondary tabular-nums">
            {scenes.length} scenes · {seconds(total, rate)}
          </span>
        </div>

        {/* pacing: each scene as wide as it is long */}
        <div role="group" className="flex gap-1" data-testid="pacing-strip" aria-label="Pacing: each scene as wide as it is long">
          {scenes.map((s, i) => (
            <button
              key={s.id}
              type="button"
              onClick={() => open(s)}
              style={{ flexGrow: s.frames, flexBasis: 0 }}
              title={`${sceneName(s)} · ${seconds(s.frames, rate)}`}
              aria-label={`Scene ${i + 1}, ${sceneName(s)}, ${seconds(s.frames, rate)}`}
              className={cn(
                "flex h-8 min-w-0 items-center justify-between gap-2 rounded-md px-2.5 text-xs tabular-nums outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge",
                current === s.id ? "bg-accent-blue-glow text-accent-blue-text ring-1 ring-accent-blue-edge" : "bg-surface-raised text-text-secondary hover:bg-surface-hover",
              )}
            >
              <span>{String(i + 1).padStart(2, "0")}</span>
              <span className="truncate">{seconds(s.frames, rate)}</span>
            </button>
          ))}
        </div>

        {error && <Callout tone="error">{error}</Callout>}

        <div className="grid grid-cols-[repeat(auto-fill,minmax(200px,1fr))] gap-3" data-testid="beat-grid">
          {scenes.map((s, i) => {
            const src = still(s);
            const count = support.read ? openIn(s) : null;
            const dropHere = drag && drag.over === i && drag.id !== s.id;
            return (
              // the card is not a button itself (its name and role are): the picture is the keyboard way in, the
              // whole card still opens the scene with a click
              <div
                key={s.id}
                data-testid={`beat-${s.id}`}
                draggable={canMove}
                onDragStart={(e) => {
                  e.dataTransfer.effectAllowed = "move";
                  e.dataTransfer.setData("text/plain", s.id);
                  setDrag({ id: s.id, over: i });
                }}
                onDragOver={(e) => {
                  if (!drag) return;
                  e.preventDefault();
                  if (drag.over !== i) setDrag({ ...drag, over: i });
                }}
                onDragEnd={() => setDrag(null)}
                onDrop={(e) => {
                  e.preventDefault();
                  const from = drag?.id;
                  setDrag(null);
                  if (from && from !== s.id) void move(from, i);
                }}
                onClick={(e) => !(e.target as HTMLElement).closest("[data-edit]") && open(s)}
                className={cn(
                  "group flex cursor-pointer flex-col overflow-hidden rounded-xl border bg-surface-raised text-left transition-[border-color,opacity] duration-150",
                  current === s.id ? "border-accent-blue-edge" : "border-border-default hover:border-border-strong",
                  drag?.id === s.id && "opacity-50",
                  dropHere && "border-accent-blue",
                )}
              >
                <button
                  type="button"
                  aria-label={`Open scene ${i + 1} in Review${canMove ? " (Alt+arrow keys move it)" : ""}`}
                  onKeyDown={(e) => {
                    if (!canMove || !e.altKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
                    e.preventDefault();
                    const to = i + (e.key === "ArrowLeft" ? -1 : 1);
                    if (to >= 0 && to < scenes.length) void move(s.id, to);
                  }}
                  className="relative block w-full overflow-hidden bg-surface-ground outline-none focus-visible:ring-2 focus-visible:ring-accent-blue-edge focus-visible:ring-inset"
                  style={{ aspectRatio: ratio, maxHeight: 340 }}
                >
                  {src ? (
                    <img src={src} alt="" className="absolute inset-0 h-full w-full object-cover" draggable={false} />
                  ) : (
                    <div className={cn("mosio-hatch absolute inset-0 opacity-40", src === undefined && "motion-safe:animate-pulse")} />
                  )}
                </button>
                <div className={cn("flex flex-col gap-1.5 p-3", current === s.id && "bg-accent-blue-glow")}>
                  <div className="flex items-center gap-2">
                    <span className="shrink-0 text-[13px] text-text-secondary tabular-nums">{String(i + 1).padStart(2, "0")} ·</span>
                    <InlineLabel
                      value={s.title ?? ""}
                      placeholder={s.id}
                      label="Scene name"
                      editable={canMeta}
                      className="min-w-0 flex-1 text-[13px] text-text-primary"
                      onSave={(v) => controller.setSceneMeta(s.id, { title: v || null })}
                      testId={`beat-title-${s.id}`}
                    />
                    <span className="shrink-0 text-xs text-text-secondary tabular-nums">{seconds(s.frames, rate)}</span>
                  </div>
                  {(sceneRole(s) || canMeta) && (
                    <InlineLabel
                      value={sceneRole(s) ?? ""}
                      placeholder="+ role"
                      label="Scene role (hook, intro, explain, price, cta, ...)"
                      editable={canMeta}
                      suggestions={ROLES}
                      quiet
                      className="text-xs text-text-secondary"
                      onSave={(v) => controller.setSceneMeta(s.id, { role: v ? v.toLowerCase().replace(/\s+/g, "-") : null })}
                      testId={`beat-role-${s.id}`}
                    />
                  )}
                  {count !== null && (
                    <span className={cn("text-xs", count > 0 ? "text-accent-amber" : "text-text-secondary")} data-testid={`beat-notes-${s.id}`}>
                      {count === 0 ? "No notes" : count === 1 ? "1 note" : `${count} notes`}
                    </span>
                  )}
                </div>
              </div>
            );
          })}
        </div>
        {canMove && scenes.length > 1 && <p className="text-xs text-text-secondary">Drag a card to change the order. Click one to open it in Review.{canMeta ? " Click a name or a role to change it." : ""} With the keyboard: Alt+← / Alt+→ on a card.</p>}
      </div>
    </div>
  );
}

/** suggestions only: a role is any short lowercase word the project uses (story kinds and promo kinds alike) */
const ROLES = ["intro", "question", "explain", "example", "step", "compare", "recap", "answer", "hook", "problem", "product", "proof", "price", "cta", "other"];

/** a label that turns into a field on click (Enter saves, Esc cancels, empty clears); the rest of the card opens the scene */
function InlineLabel({ value, placeholder, label, editable, suggestions, quiet, className, onSave, testId }: { value: string; placeholder: string; label: string; editable: boolean; suggestions?: string[]; quiet?: boolean; className?: string; onSave: (v: string) => Promise<unknown>; testId?: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  // Enter saves and the field then loses focus: the blur must not save a second time
  const inFlight = useRef(false);
  const listId = `${testId ?? "label"}-list`;
  const commit = async () => {
    if (draft === null) return;
    const v = draft.trim();
    if (v === value) return setDraft(null);
    if (inFlight.current) return;
    inFlight.current = true;
    setSaving(true);
    try {
      await onSave(v);
      setDraft(null);
    } catch {
      /* the controller said why in a toast; keep the field so nothing typed is lost */
    } finally {
      inFlight.current = false;
      setSaving(false);
    }
  };
  if (draft !== null)
    return (
      <span data-edit className={cn("min-w-0", className)}>
        <input
          autoFocus
          value={draft}
          readOnly={saving}
          aria-label={label}
          list={suggestions ? listId : undefined}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={() => void commit()}
          onKeyDown={(e) => {
            e.stopPropagation();
            if (e.nativeEvent.isComposing) return;
            if (e.key === "Enter") void commit();
            if (e.key === "Escape") setDraft(null);
          }}
          className="h-6 w-full rounded-sm border border-accent-blue-edge bg-surface-ground px-1.5 font-sans text-text-primary outline-none"
          data-testid={testId ? `${testId}-input` : undefined}
        />
        {suggestions && (
          <datalist id={listId}>
            {suggestions.map((r) => (
              <option key={r} value={r} />
            ))}
          </datalist>
        )}
      </span>
    );
  const cls = cn("truncate text-left", className, quiet && !value && "text-text-secondary");
  if (!editable)
    return (
      <span className={cls} data-testid={testId}>
        {value || placeholder}
      </span>
    );
  return (
    // a real button: reachable with Tab, Enter starts editing; an empty role shows on hover or keyboard focus only
    <button
      type="button"
      data-edit=""
      title={`${label}: click to change`}
      onClick={() => setDraft(value)}
      onKeyDown={(e) => e.stopPropagation()}
      className={cn(cls, "min-w-0 cursor-text rounded-sm outline-none hover:underline hover:decoration-border-strong focus-visible:ring-2 focus-visible:ring-accent-blue-edge", quiet && !value && "opacity-0 group-hover:opacity-100 focus-visible:opacity-100")}
      data-testid={testId}
    >
      {value || placeholder}
    </button>
  );
}

/** what a scene move reports beyond the order (newer Cores): sounds that travelled with it, sounds that stayed */
type MoveResult = { edited?: { moved_clips?: unknown[]; unmoved_clips?: { id?: string }[]; dropped_transitions?: unknown[] } } | null | undefined;
function moveSummary(r: MoveResult): { text: string; warn: boolean } | null {
  const moved = r?.edited?.moved_clips?.length ?? 0;
  const stayed = r?.edited?.unmoved_clips ?? [];
  const dropped = r?.edited?.dropped_transitions?.length ?? 0;
  const parts: string[] = [];
  if (moved) parts.push(`${moved} ${moved === 1 ? "sound moved" : "sounds moved"} with the scene.`);
  if (stayed.length) parts.push(`${stayed.map((c) => c.id).filter(Boolean).slice(0, 3).join(", ") || `${stayed.length} clips`} ${stayed.length === 1 ? "spans" : "span"} several scenes and stayed put: check it still lines up.`);
  if (dropped) parts.push(`${dropped} ${dropped === 1 ? "transition was" : "transitions were"} removed.`);
  return parts.length ? { text: parts.join(" "), warn: stayed.length > 0 || dropped > 0 } : null;
}
