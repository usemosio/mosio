/**
 * <MosioPlayer>: the Studio Viewer (toolbar + stage + transport) as one embeddable component. Every part is also
 * exported, so Web Studio, Local Studio and Desktop can recompose it (e.g. move the compare toggle elsewhere)
 * without forking the Player. The core Player instance is reachable via `onPlayer` or useMosioPlayer().
 */
import { useEffect, type ReactNode } from "react";
import type { Player, PlayerOptions, PlayerRuntime } from "@mosio/player";
import { MosioPlayerProvider, useMosioPlayer } from "../context.tsx";
import { MarkupTools, QualityToggle, SafeZoneToggle, ToolbarSpacer, ViewerToolbar, CompareButton } from "./toolbar.tsx";
import { CameraToggle } from "./camera.tsx";
import { PlayerStage } from "./stage.tsx";
import { TransportBar } from "./transport.tsx";
import { TooltipProvider, cn } from "@mosio/ui";

export interface MosioPlayerProps {
  runtime: PlayerRuntime | null;
  projectId: string | null;
  revisionId?: string | null;
  options?: PlayerOptions;
  /** adopt an existing core Player (e.g. created by vanilla code) */
  player?: Player;
  onPlayer?: (p: Player) => void;
  onCompare?: () => void;
  proxyProvider?: "live-html" | "media-proxy";
  toolbarEnd?: ReactNode;
  className?: string;
  keyboard?: boolean;
  /** host overlays drawn over the stage, inside the Player context (e.g. the Studio's inline text editor) */
  stageChildren?: ReactNode;
  /** a host strip between the stage and the transport (e.g. the Studio's scene jump bar) */
  belowStage?: ReactNode;
  /** show the Player's own markup tools (select / pin / box / draw); off when the host brings its own (review notes) */
  markup?: boolean;
}

export function MosioPlayer(props: MosioPlayerProps) {
  return (
    <TooltipProvider delay={400}>
      <MosioPlayerProvider player={props.player} options={props.options}>
        <PlayerShell {...props} />
      </MosioPlayerProvider>
    </TooltipProvider>
  );
}

function PlayerShell({ runtime, projectId, revisionId = null, onPlayer, onCompare, proxyProvider, toolbarEnd, className, keyboard = true, stageChildren, belowStage, markup = true }: MosioPlayerProps) {
  const p = useMosioPlayer();
  useEffect(() => onPlayer?.(p), [p, onPlayer]);
  useEffect(() => {
    if (runtime && projectId) void p.load({ runtime, projectId, revisionId });
  }, [p, runtime, projectId, revisionId]);
  useKeyboard(keyboard, { markup });
  return (
    <div className={cn("flex h-full min-h-0 flex-col bg-surface-ground font-sans text-text-primary", className)} data-testid="mosio-player">
      <ViewerToolbar>
        {markup && <MarkupTools />}
        <ToolbarSpacer />
        <SafeZoneToggle />
        <CameraToggle />
        <QualityToggle proxyProvider={proxyProvider} />
        {onCompare && <CompareButton onClick={onCompare} />}
        {toolbarEnd}
      </ViewerToolbar>
      <PlayerStage>{stageChildren}</PlayerStage>
      {belowStage}
      <TransportBar />
    </div>
  );
}

/** Editor shortcuts scoped to the focused player document (not inputs). */
export function useKeyboard(enabled = true, opts: { markup?: boolean } = {}) {
  const markup = opts.markup ?? true;
  const p = useMosioPlayer();
  useEffect(() => {
    if (!enabled) return;
    const h = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement;
      // never while typing or composing (IME), and never steal keys from a focused control, menu or dialog:
      // Space on a button reached with the keyboard presses that button, arrows move inside menus, sliders and tabs.
      // A button that only holds focus because it was clicked (Note, Play) does not keep Space: Space plays, as in editors
      if (e.isComposing || e.keyCode === 229) return;
      if (t.closest("input,textarea,select,[contenteditable=true],[contenteditable=''],.cm-editor")) return;
      const control = t.closest("button,a[href],[role=menu],[role=menuitem],[role=listbox],[role=option],[role=slider],[role=tab],[role=radio],[role=combobox]");
      // (:focus-visible cannot tell: the browser turns it on for the focused button as soon as any key is pressed)
      if (e.key === "Tab") clicked = null;
      const clickedButton = e.key === " " && !!control && control === clicked && !control.hasAttribute("role");
      if (control && !clickedButton && (e.key === " " || e.key.startsWith("Arrow") || e.key === "Home" || e.key === "End")) return;
      if (document.querySelector("[role=dialog][data-open],[role=alertdialog][data-open]")) return;
      // key auto-repeat steps; it never toggles (holding Space must not flicker play/pause)
      if (e.repeat && !e.key.startsWith("Arrow")) return;
      const map: Record<string, () => void> = {
        " ": () => void p.toggle(),
        ArrowLeft: () => p.step(e.shiftKey ? -10 : -1),
        ArrowRight: () => p.step(e.shiftKey ? 10 : 1),
        Home: () => p.seek(0),
        End: () => p.seek(p.store.get().totalFrames - 1),
        v: () => p.interaction.setTool("select"),
        // the markup tools' keys only where their toolbar shows
        ...(markup ? { p: () => p.interaction.setTool("pin"), b: () => p.interaction.setTool("box"), d: () => p.interaction.setTool("pen") } : {}),
        // editor transport: L plays (again: faster, 1x → 2x → 4x), K pauses, J slows down or steps back a second
        l: () => {
          const st = p.store.get();
          if (!st.playing) {
            if (st.speed !== 1) p.setSpeed(1);
            void p.play();
          } else p.setSpeed(Math.min(4, st.speed * 2));
        },
        k: () => p.pause(),
        j: () => {
          const st = p.store.get();
          if (st.playing && st.speed > 1) return p.setSpeed(st.speed / 2);
          p.pause();
          p.seek(p.frame.get() - Math.round(st.rate.num / st.rate.den));
        },
        L: () => p.setLoop(!p.store.get().loop),
        m: () => p.setMuted(!p.store.get().muted),
        // in/out: mark the range at the playhead (the other end stays, or defaults to the start/end); X clears it
        i: () => {
          const st = p.store.get();
          const f = p.frame.get();
          p.setRange({ start: f, end: Math.max(f + 1, st.range?.end ?? st.totalFrames - 1) });
        },
        o: () => {
          const st = p.store.get();
          const f = p.frame.get();
          p.setRange({ start: Math.max(0, Math.min(f - 1, st.range?.start ?? 0)), end: f });
        },
        x: () => p.setRange(null),
        Escape: () => p.interaction.clearSelection(),
      };
      const f = map[e.key];
      if (f && !e.metaKey && !e.ctrlKey && !e.altKey) {
        e.preventDefault();
        if (clickedButton) spaceTaken = true;
        f();
      }
    };
    // a button is pressed by Space on keyup: when Space played instead, the keyup must not click that button too
    let spaceTaken = false;
    /** the button or link last pressed with a pointer (focus it kept by being clicked, not reached with Tab) */
    let clicked: Element | null = null;
    const down = (e: PointerEvent) => (clicked = (e.target as Element | null)?.closest?.("button,a[href]") ?? null);
    const up = (e: KeyboardEvent) => {
      if (e.key === " " && spaceTaken) (e.preventDefault(), (spaceTaken = false));
    };
    window.addEventListener("keydown", h);
    window.addEventListener("keyup", up, true);
    window.addEventListener("pointerdown", down, true);
    return () => (window.removeEventListener("keydown", h), window.removeEventListener("keyup", up, true), window.removeEventListener("pointerdown", down, true));
  }, [p, enabled, markup]);
}
