/** Ctrl K command palette and the shell keyboard shortcuts: one command table drives both. */
import { userMessage } from "../state/errors.ts";
import { useEffect, useMemo, useState } from "react";
import { CommandPalette, Dialog, Button, TextField, type CommandGroup } from "@mosio/ui";
import { ActionsPlus, ActionsRefreshCw, LayoutColumns, LayoutLayout, LayoutMessageSquare, LayoutSidebar, LayoutSliders, MediaBox, MediaFilm, MediaFolder, MediaPlay, StatusXCircle, LayoutBookmark, MediaCode, LayoutCrosshair } from "@mosio/ui/icons";
import { copyForAgent, useStudio, useStudioContext } from "../state/react.ts";
import { STUDIO_CREATE } from "../state/features.ts";
import { MODES, MODE_LABEL, isTerminal } from "../state/model.ts";
import { SHORTCUTS, findShortcut, type ShortcutId } from "../state/shortcuts.ts";
import { takeDrawUndo } from "../notes/DrawToolbar.tsx";

function useCommands(openSaveLayout: () => void): { groups: CommandGroup[]; byShortcut: Partial<Record<ShortcutId, () => void>> } {
  const { controller, player, workspace, layouts, toasts } = useStudioContext();
  const hasProject = useStudio((s) => !!s.project?.snapshot);
  const mode = useStudio((s) => s.mode);
  const recents = useStudio((s) => s.host.info?.recents ?? []);
  const hostOk = useStudio((s) => s.host.available);
  const folders = useStudio((s) => s.host.info?.ui?.openFolder ?? true);
  const activeJob = useStudio((s) => s.renders.find((j) => !isTerminal(j.job.state))?.job.job_id ?? null);
  const lastFailed = useStudio((s) => s.renders.find((j) => j.job.state === "failed" || j.job.state === "cancelled")?.job.job_id ?? null);
  const customizing = useStudio((s) => s.customizingLayout);
  const [named, setNamed] = useState(() => layouts.named());
  useEffect(() => controller.store.select((s) => s.paletteOpen, (o) => o && setNamed(layouts.named())), [controller, layouts]);
  return useMemo(() => {
    const render = () => void controller.startRender().catch(() => {});
    const byShortcut: Partial<Record<ShortcutId, () => void>> = {
      palette: () => controller.setPalette(!controller.state.paletteOpen),
      modeDirect: () => controller.setMode("direct"),
      modeReview: () => controller.setMode("review"),
      modeStoryboard: () => controller.setMode("storyboard"),
      openProject: () => hostOk && folders && controller.setDialog("open-project"),
      newProject: () => STUDIO_CREATE && hostOk && controller.setDialog("new-project"),
      render: () => hasProject && !activeJob && render(),
      toggleNavigator: () => workspace.current?.toggle("navigator"),
      toggleAgent: () => workspace.current?.toggle("agent"),
      toggleInspector: () => workspace.current?.toggle("inspector"),
      saveLayout: () => hasProject && openSaveLayout(),
      // no canUndo/canRedo here: presses queue behind the ones still running, and each checks on the state it gets
      undo: () => hasProject && void controller.undo().catch((e: unknown) => toasts.show({ tone: "error", message: `Undo failed. ${userMessage(e)}` })),
      redo: () => hasProject && void controller.redo().catch((e: unknown) => toasts.show({ tone: "error", message: `Redo failed. ${userMessage(e)}` })),
      shortcuts: () => controller.setDialog("shortcuts"),
    };
    const groups: CommandGroup[] = [
      {
        heading: "Actions",
        items: [
          { id: "undo", label: "Undo last edit", hint: "restores the previous revision", shortcut: SHORTCUTS.undo, icon: <ActionsRefreshCw size={13} />, disabled: !hasProject, run: () => byShortcut.undo?.() },
          { id: "redo", label: "Redo", shortcut: SHORTCUTS.redo, icon: <ActionsRefreshCw size={13} />, disabled: !hasProject, run: () => byShortcut.redo?.() },
          { id: "shortcuts", label: "Keyboard shortcuts", shortcut: SHORTCUTS.shortcuts, icon: <LayoutSliders size={13} />, run: () => controller.setDialog("shortcuts") },
          { id: "render", label: "Render MP4", hint: "Core export", shortcut: SHORTCUTS.render, icon: <MediaFilm size={13} />, disabled: !hasProject || !!activeJob, run: render },
          ...(activeJob ? [{ id: "render-cancel", label: `Cancel render ${activeJob}`, icon: <StatusXCircle size={13} />, run: () => void controller.cancelRender(activeJob).catch(() => {}) }] : []),
          ...(lastFailed && !activeJob ? [{ id: "render-retry", label: `Retry render ${lastFailed}`, icon: <ActionsRefreshCw size={13} />, run: () => void controller.retryRender(lastFailed).catch(() => {}) }] : []),
          { id: "play", label: "Play / pause", hint: "Space", icon: <MediaPlay size={13} />, disabled: !hasProject, run: () => void player.toggle() },
          { id: "exact", label: "Preview: exact frames (Core)", icon: <MediaFilm size={13} />, disabled: !hasProject, run: () => void player.setProvider("exact-frame").catch(() => {}) },
          { id: "live", label: "Preview: live (proxy)", icon: <MediaPlay size={13} />, disabled: !hasProject, run: () => void player.setProvider("live-html").catch(() => {}) },
          { id: "camera-view", label: "Camera view: the stage without the camera, its frame, path and stops", icon: <LayoutCrosshair size={13} />, disabled: !hasProject, run: () => player.setCameraView(!player.store.get().camera.on) },
          { id: "check", label: "Run project check", icon: <LayoutSliders size={13} />, disabled: !hasProject, run: () => { controller.setInspectorTab("diagnostics"); void controller.runCheck().catch(() => {}); } },
          { id: "copy-for-agent", label: "Copy for your agent", hint: "selection context → Claude Code, Codex…", icon: <LayoutMessageSquare size={13} />, run: () => void copyForAgent(controller.state.project?.id ?? null, controller.state.selection, toasts, player) },
        ],
      },
      {
        heading: "Mode",
        items: MODES.map((m, i) => ({ id: `mode-${m}`, label: `${MODE_LABEL[m]} mode`, hint: m === mode ? "current" : undefined, shortcut: `Ctrl Shift ${i + 1}`, icon: <LayoutColumns size={13} />, run: () => controller.setMode(m) })),
      },
      {
        heading: "Project",
        items: [
          ...(folders ? [{ id: "open-project", label: "Open project directory…", shortcut: SHORTCUTS.openProject, icon: <MediaFolder size={13} />, disabled: !hostOk, run: () => controller.setDialog("open-project") }] : []),
          ...(STUDIO_CREATE ? [{ id: "new-video", label: "New video…", icon: <ActionsPlus size={13} />, disabled: !hostOk, run: () => controller.setDialog("new-video") }] : []),
          { id: "settings", label: "Settings…", icon: <LayoutSliders size={13} />, run: () => controller.setDialog("settings") },
          ...(STUDIO_CREATE ? [{ id: "new-project", label: "New project from template…", shortcut: SHORTCUTS.newProject, icon: <ActionsPlus size={13} />, disabled: !hostOk, run: () => controller.setDialog("new-project") }] : []),
          ...(folders ? recents : []).slice(0, 6).map((r) => ({ id: `recent-${r.projectId}`, label: `Open recent: ${r.name}`, hint: r.projectId, keywords: [r.projectId], icon: <MediaFolder size={13} />, run: () => void controller.openProject(r.projectId).catch(() => {}) })),
          { id: "mock", label: "Open mock project (simulated)", icon: <MediaCode size={13} />, run: () => void controller.openMock().catch(() => {}) },
          { id: "inspector-renders", label: "Open Renders tab", hint: "Inspector", icon: <LayoutSliders size={13} />, run: () => controller.setInspectorTab("renders") },
          { id: "inspector-history", label: "Open History tab", hint: "Inspector", icon: <LayoutSliders size={13} />, run: () => controller.setInspectorTab("history") },
        ],
      },
      {
        heading: "Workspace",
        items: [
          { id: "toggle-navigator", label: "Toggle navigator", shortcut: SHORTCUTS.toggleNavigator, icon: <LayoutSidebar size={13} />, run: () => workspace.current?.toggle("navigator") },
          { id: "toggle-agent", label: "Toggle agent panel (optional)", shortcut: SHORTCUTS.toggleAgent, icon: <LayoutMessageSquare size={13} />, run: () => workspace.current?.toggle("agent") },
          { id: "toggle-inspector", label: "Toggle inspector", shortcut: SHORTCUTS.toggleInspector, icon: <LayoutSliders size={13} />, run: () => workspace.current?.toggle("inspector") },
          { id: "toggle-timeline", label: "Toggle timeline", icon: <LayoutLayout size={13} />, run: () => workspace.current?.toggle("timeline") },
          { id: "toggle-code", label: "Toggle code editor", icon: <MediaCode size={13} />, disabled: !hasProject, run: () => workspace.current?.toggle("code") },
          { id: "toggle-problems", label: "Toggle problems", icon: <LayoutLayout size={13} />, disabled: !hasProject, run: () => workspace.current?.toggle("problems") },
          { id: "toggle-3d", label: "Toggle 3D inspector", icon: <MediaBox size={13} />, run: () => workspace.current?.toggle("inspector3d") },
          { id: "customize-layout", label: customizing ? "Finish customizing layout" : "Customize layout (show panel tabs)", icon: <LayoutLayout size={13} />, run: () => controller.setCustomizingLayout(!customizing) },
          { id: "save-layout", label: "Save workspace layout…", shortcut: SHORTCUTS.saveLayout, icon: <LayoutBookmark size={13} />, run: openSaveLayout },
          ...named.map((n) => ({ id: `restore-${n.name}`, label: `Restore layout: ${n.name}`, hint: MODE_LABEL[n.mode], icon: <LayoutBookmark size={13} />, run: () => workspace.current?.restoreNamed(n.name) })),
          { id: "reset-layout", label: `Reset ${MODE_LABEL[mode]} layout`, icon: <ActionsRefreshCw size={13} />, run: () => workspace.current?.reset() },
        ],
      },
    ];
    return { groups, byShortcut };
  }, [controller, player, workspace, hasProject, mode, recents, hostOk, folders, activeJob, lastFailed, customizing, named, openSaveLayout]);
}

export function Palette() {
  const { controller, workspace, toasts } = useStudioContext();
  const open = useStudio((s) => s.paletteOpen);
  const [saveOpen, setSaveOpen] = useState(false);
  const [name, setName] = useState("");
  const openSave = useMemo(() => () => setSaveOpen(true), []);
  const { groups, byShortcut } = useCommands(openSave);
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const id = findShortcut(e);
      if (!id) return;
      const t = e.target as HTMLElement | null;
      if (id !== "palette" && t?.closest("input,textarea,[contenteditable=true]")) return;
      // a drawing on the note being written is taken back before the project's last edit
      if (id === "undo" && takeDrawUndo()) return e.preventDefault();
      const f = byShortcut[id];
      if (!f) return;
      e.preventDefault();
      e.stopPropagation();
      f();
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [byShortcut]);
  return (
    <>
      <CommandPalette open={open} onOpenChange={(o) => controller.setPalette(o)} groups={groups} />
      <Dialog
        open={saveOpen}
        onOpenChange={setSaveOpen}
        title="Save workspace layout"
        description="Saves the current panel arrangement of this mode in this browser."
        footer={
          <Button
            variant="primary"
            size="md"
            disabled={!name.trim()}
            data-testid="save-layout-submit"
            onClick={() => {
              workspace.current?.saveNamed(name.trim());
              toasts.show({ tone: "success", message: `Layout “${name.trim()}” saved` });
              setSaveOpen(false);
              setName("");
            }}
          >
            Save
          </Button>
        }
      >
        <TextField label="Name" value={name} onChange={setName} testId="save-layout-name" />
      </Dialog>
    </>
  );
}
