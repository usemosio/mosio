/**
 * Viewer (Wonder "Viewer"). Direct: the real <MosioPlayer> around the ONE shell-owned Player (runtime/projectId are
 * passed as null so the component never reloads it; the controller loads it once per project). Review: a
 * ComparePlayer of the previous revision vs HEAD from the runtime's revision log (Wonder "Studio Master Review").
 */
import { useCallback, useEffect, useState } from "react";
import { StageLoader } from "../shell/StageLoader.tsx";
import { ComparePlayer } from "@mosio/player";
import { watchPreviewErrors } from "../state/preview-errors.ts";
import {
  CompareModeToggle, CompareStage, MosioPlayer, MosioPlayerProvider, PendingChangesToggle, PlayerStage, SafeZoneToggle, ToolbarLabel, ToolbarSpacer,
  TransportBar, ViewerToolbar, useKeyboard, usePresentedFrame, useRevisionComparison, type RevisionLabel,
} from "@mosio/player-react";
import type { RevisionInfoData } from "@mosio/protocol";
import { Callout, Tag } from "@mosio/ui";
import type { RuntimeAdapter } from "@mosio/runtime";
import { useStudio, useStudioContext } from "../state/react.ts";
import { InlineTextEdit } from "./InlineTextEdit.tsx";
import { SceneStrip } from "./SceneStrip.tsx";
import { FirstRunTip } from "./FirstRunTip.tsx";
import { reviewPair, shortRev, versionNumber, versionsOf } from "../state/model.ts";
import { versionAt } from "./VersionList.tsx";
import { NotesLayer } from "../notes/NotesLayer.tsx";
import { DrawLayer } from "../notes/DrawLayer.tsx";
import { DrawToolbar } from "../notes/DrawToolbar.tsx";
import { PlayerControls } from "./PlayerControls.tsx";
import { Seg } from "./Seg.tsx";
import { useNotesStore } from "../notes/use-notes.ts";
import { CLASSIC_LAYOUT } from "../state/features.ts";
import { sceneName } from "./ScenesRail.tsx";

export function ViewerPanel() {
  const mode = useStudio((s) => s.mode);
  return (
    <div className="relative flex h-full flex-col bg-surface-ground" data-testid="panel-viewer" data-viewer-mode={mode}>
      {mode === "review" ? (
        <ReviewViewer />
      ) : !CLASSIC_LAYOUT ? (
        <SimpleViewer />
      ) : (
        <>
          <DirectViewer />
          {/* notes right where you work: a pen and a box; no tool on = select and edit */}
          {mode === "direct" && <NotesLayer tools={["stroke", "box"]} />}
        </>
      )}
    </div>
  );
}

function RuntimeBadge() {
  const kind = useStudio((s) => s.connection.kind);
  return kind === "mock" ? <Tag tone="warning" testId="mock-badge">Mock runtime · simulated</Tag> : null;
}

/**
 * Direct is for editing: no markup tools (select is always on; double-click text to edit). Marking and notes live in
 * Review, whose notes layer brings its own tools; the agent reads those notes.
 */
function DirectViewer({ markup = false }: { markup?: boolean }) {
  const { player: pl } = useStudioContext();
  // a tool left on in Review (or by a shortcut) must not linger here: Direct always selects
  useEffect(() => {
    if (!markup && pl.interaction.state.tool !== "select") pl.interaction.setTool("select");
  }, [pl, markup]);
  const { player, controller } = useStudioContext();
  const canCompare = useStudio((s) => versionsOf(s.project?.revisions ?? []).length >= 2);
  return <MosioPlayer player={player} runtime={null} projectId={null} onCompare={canCompare ? () => controller.setMode("review") : undefined} toolbarEnd={<RuntimeBadge />} markup={markup} stageChildren={<><InlineTextEdit /><StageLoader /></>} belowStage={<><SceneStrip /><FirstRunTip /></>} />;
}

const AUTHOR: Record<string, string> = { user: "You", agent: "Agent", system: "System", unknown: "—" };
const AUTHOR_ID: Record<string, string> = { user: "oleh kamu", agent: "oleh agent", system: "oleh Mosio" };
const toLabel = (r: RevisionInfoData): RevisionLabel => ({ version: shortRev(r.id), author: AUTHOR[r.author.kind] ?? "—", status: r.status });

function ReviewViewer() {
  const { controller } = useStudioContext();
  const projectId = useStudio((s) => s.project?.id ?? null);
  const revisions = useStudio((s) => s.project?.revisions ?? []);
  const compareWith = useStudio((s) => s.compareWith);
  const pair = reviewPair(revisions, compareWith);
  if (!projectId || !controller.runtime || !pair) {
    return (
      <>
        <DirectViewer markup={false} />
        <NotesLayer />
        {/* small and out of the way (top right), so it never covers the note tools or a note being written */}
        <div className="pointer-events-none absolute top-14 right-4 flex justify-end">
          <Callout tone="info" className="pointer-events-auto max-w-[300px]" testId="review-needs-revisions">
            {CLASSIC_LAYOUT
              ? `Side-by-side compare needs 2 revisions (this project has ${versionsOf(revisions).length}). Notes work now.`
              : `Bandingkan butuh minimal 2 versi (baru ada ${versionsOf(revisions).length}). Catatan tetap bisa dipakai.`}
          </Callout>
        </div>
      </>
    );
  }
  // the simple Studio names versions as the Versions menu does (v14 against Now), not by revision id
  const labels = CLASSIC_LAYOUT
    ? { a: toLabel(pair.a), b: toLabel(pair.b) }
    : { a: { ...toLabel(pair.a), version: `v${versionNumber(revisions, pair.a.id) ?? versionAt(revisions, pair.a.id) ?? "?"}`, text: AUTHOR_ID[pair.a.author.kind] ?? "" }, b: { ...toLabel(pair.b), version: "Sekarang", text: "versi terbaru" } };
  return <CompareView key={`${pair.a.id}:${pair.b.id}`} runtime={controller.runtime} projectId={projectId} a={pair.a} b={pair.b} labels={labels} />;
}

function CompareView({ runtime, projectId, a, b, labels }: { runtime: RuntimeAdapter; projectId: string; a: RevisionInfoData; b: RevisionInfoData; labels: { a: RevisionLabel; b: RevisionLabel } }) {
  const [host] = useState(() => document.createElement("div"));
  const [compare] = useState(() => new ComparePlayer(host, { mode: "split", provider: "live-html", player: { overlay: false, padding: 24 } }));
  const { state, setMode } = useRevisionComparison(compare);
  const [pending, setPending] = useState(true);
  const { player } = useStudioContext();
  // Compare only shows notes: a Note tool left on in Review is switched off here
  const { store: notes } = useNotesStore();
  useEffect(() => {
    if (!CLASSIC_LAYOUT) notes.setTool("off");
  }, [notes]);
  useEffect(() => {
    // open on the frame you were looking at, not the first one
    const at = player.frame.get();
    void compare.load({ runtime, projectId, a: a.id, b: b.id }).then(() => at > 0 && compare.seek(at));
    const offErrors = [watchPreviewErrors(compare.a, "compare"), watchPreviewErrors(compare.b, "compare")];
    (window as unknown as { __studioCompare?: ComparePlayer }).__studioCompare = compare;
    return () => offErrors.forEach((off) => off());
  }, [compare, runtime, projectId, a.id, b.id]); // eslint-disable-line react-hooks/exhaustive-deps -- the frame at open only
  // the timeline drives the Studio's main Player; in Review the comparison follows it, and the timeline's playhead
  // follows the comparison (every frame when paused, every 250 ms while it plays) so scrubbing works in both
  useEffect(() => {
    const a = compare.a;
    const offMain = player.frame.subscribe((f) => {
      if (!a.store.get().playing && a.frame.get() !== f) compare.seek(f);
    });
    let last = 0;
    const offA = a.frame.subscribe((f) => {
      const playing = a.store.get().playing;
      const now = Date.now();
      if (player.frame.get() === f || (playing && now - last < 250)) return;
      last = now;
      player.seek(f);
    });
    return () => (offMain(), offA());
  }, [compare, player]);
  // StrictMode-safe dispose (a dev double-mount cancels the pending dispose)
  useEffect(() => {
    const c = compare as ComparePlayer & { __t?: ReturnType<typeof setTimeout> };
    clearTimeout(c.__t);
    return () => {
      c.__t = setTimeout(() => c.dispose(), 0);
    };
  }, [compare]);
  return (
    <MosioPlayerProvider player={compare.a}>
      <CompareKeys />
      <div className="flex h-full min-h-0 flex-col" data-testid="compare-view">
        {CLASSIC_LAYOUT ? (
          <ViewerToolbar>
            <CompareModeToggle value={state?.mode ?? "split"} onChange={setMode} />
            <CompareFrameLabel />
            <ToolbarSpacer />
            <SafeZoneToggle />
            <PendingChangesToggle on={pending} onChange={setPending} />
          </ViewerToolbar>
        ) : (
          <SimpleCompareBar compare={compare} labels={labels} mode={state?.mode ?? "split"} wipe={state?.wipe ?? 0.5} changed={state?.changes ? state.changes.affected_scenes.length : null} setMode={setMode} />
        )}
        <CompareStage compare={compare} labels={labels} showPending={CLASSIC_LAYOUT && pending} lang={CLASSIC_LAYOUT ? "en" : "id"} />
        <TransportBar />
        {/* the simple Review marks notes on the preview (Note button); Compare only shows them */}
        {CLASSIC_LAYOUT ? <NotesLayer player={compare.b} seek={(f) => compare.seek(f)} toolbar tools={undefined} /> : <DrawLayer player={compare.b} />}
      </div>
    </MosioPlayerProvider>
  );
}

/**
 * Compare in the simple Review: "v2 ⇄ v3 · 2 scene berubah", Berdampingan / Geser, Selesai. Esc leaves; in Geser the
 * arrow keys move the divider. The timeline above marks the clips that changed.
 */
function SimpleCompareBar({ compare, labels, mode, wipe, changed, setMode }: { compare: ComparePlayer; labels: { a: RevisionLabel; b: RevisionLabel }; mode: string; wipe: number; changed: number | null; setMode: (m: "split" | "wipe") => void }) {
  const { controller } = useStudioContext();
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
      if (e.key === "Escape") controller.compare(null);
      else if (mode === "wipe" && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
        e.preventDefault();
        e.stopPropagation();
        compare.setWipe(Math.max(0, Math.min(1, wipe + (e.key === "ArrowLeft" ? -0.05 : 0.05))));
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [controller, compare, mode, wipe]);
  return (
    <div className="rv-cmpbar" data-testid="compare-bar">
      <span>
        {labels.a.version} ⇄ {labels.b.version}
        {changed !== null && changed > 0 && <span className="ml-2 font-normal text-text-secondary">· {changed} scene berubah</span>}
      </span>
      <div className="mx-auto">
        <Seg small label="Mode bandingkan" value={mode === "wipe" ? "wipe" : "split"} onChange={setMode} items={[{ value: "split", label: "Berdampingan", testId: "compare-side" }, { value: "wipe", label: "Geser", testId: "compare-wipe" }]} />
      </div>
      {mode === "wipe" && <span className="rv-wipe-hint">← → menggeser</span>}
      <button type="button" className="rv-pill sm" onClick={() => controller.compare(null)} data-testid="compare-done">
        Selesai
      </button>
    </div>
  );
}

function CompareKeys() {
  useKeyboard(true);
  return null;
}

function CompareFrameLabel() {
  const f = usePresentedFrame();
  return (
    <span className="whitespace-nowrap">
      <ToolbarLabel>Frame {f} · live</ToolbarLabel>
    </span>
  );
}

/**
 * The simple Review's centre: the drawing toolbar, the preview (where you are, top left) with the notes' drawings over
 * it, then the player row (time, 5 s back / play / 5 s forward, volume and the view tiles). Double-click text still edits it.
 */
function SimpleViewer() {
  const { player } = useStudioContext();
  const comp = useStudio((s) => s.project?.snapshot?.composition ?? null);
  const [fx, setFx] = useState<{ id: number; s: number } | null>(null);
  useEffect(() => {
    if (player.interaction.state.tool !== "select") player.interaction.setTool("select");
  }, [player]);
  useEffect(() => {
    if (!fx) return;
    const t = setTimeout(() => setFx(null), 520);
    return () => clearTimeout(t);
  }, [fx]);
  return (
    <MosioPlayerProvider player={player}>
      <SimpleKeys />
      <div className="flex h-full min-h-0 flex-col" data-testid="mosio-player" style={{ ["--rv-ar" as string]: comp ? `${comp.width} / ${comp.height}` : "16 / 9", ["--rv-ar-n" as string]: comp ? comp.width / comp.height : 16 / 9 }}>
        {/* the frame sits straight on the background: the toolbar over it, nothing around it */}
        <div className="rv-stagewrap">
          <DrawToolbar />
          <div className="rv-stage">
            <PlayerStage showFrameLabel={false} showExpand={false} className="rv-frame [background-image:none]" sceneLabel={useSceneLabel()} lang="id">
              <InlineTextEdit />
            </PlayerStage>
            {fx && (
              <div key={fx.id} className="rv-seekfx" style={fx.s < 0 ? { left: "8%" } : { right: "8%" }}>
                {fx.s < 0 ? "−" : "+"}
                {Math.abs(fx.s)} dtk
              </div>
            )}
          </div>
        </div>
        <PlayerControls onSeekFx={(s) => setFx({ id: Date.now(), s })} />
      </div>
      <DrawLayer />
    </MosioPlayerProvider>
  );
}

/** scene id → its display name, for the stage's "Loading scene …" chip */
function useSceneLabel() {
  const scenes = useStudio((s) => s.project?.snapshot?.scenes ?? NO_SCENES);
  return useCallback((id: string) => {
    const s = scenes.find((x) => x.id === id);
    return s ? sceneName(s as typeof s & { title?: string | null }) : id;
  }, [scenes]);
}

function SimpleKeys() {
  useKeyboard(true, { markup: false });
  const { player } = useStudioContext();
  const { store, support } = useNotesStore();
  // I / O: the start and the end of a time-range note at the playhead (the Player's own in/out would shade the lanes, not
  // write a note). A frame or transition note turns into a range; O before I swaps the two ends.
  useEffect(() => {
    if (!support.write) return;
    const key = (e: KeyboardEvent) => {
      const k = e.key.toLowerCase();
      if (k !== "i" && k !== "o") return;
      const t = e.target as HTMLElement | null;
      if (e.altKey || e.ctrlKey || e.metaKey || t?.closest?.("input,textarea,select,[contenteditable]")) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      const f = player.frame.get();
      const fps = (player.store.get().rate.num || 30) / (player.store.get().rate.den || 1);
      const c = store.get().compose;
      const ranged = c.kind === "range" || c.kind === "audio";
      const start = c.frame ?? f;
      const end = ranged ? c.endFrame : null;
      if (k === "i") {
        const next = end !== null && end > f ? end : Math.min(player.store.get().totalFrames - 1, f + Math.round(3 * fps));
        store.startNote(ranged ? c.kind : "range", { frame: f, endFrame: next });
      } else {
        const a = f > start ? start : f;
        const b = f > start ? f : start;
        store.startNote(ranged ? c.kind : "range", { frame: a, endFrame: b > a ? b : Math.min(player.store.get().totalFrames - 1, a + Math.round(3 * fps)) });
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [player, store, support.write]);
  return null;
}

const NO_SCENES: never[] = [];
