/**
 * Dockview workspace. One layout per mode (presets from state/layouts.ts, user arrangements persisted per mode),
 * group headers hidden unless "Customize layout" is on (panels draw their own Wonder headers). The Player panel uses
 * renderer "always" and the Player itself is one long-lived instance owned by the shell, so moving or remounting the
 * panel only re-parents its root (see README).
 */
import { useEffect, useRef } from "react";
import { DockviewReact, type DockviewApi, type DockviewReadyEvent, type DockviewTheme, type SerializedDockview } from "dockview-react";
import { useStudioContext, type WorkspaceApi } from "../state/react.ts";
import { listenCameraDrops } from "../state/camera-drop.ts";
import { PANEL_TITLES, PRESETS, presetSpec, type PanelId, type PanelSpec } from "../state/layouts.ts";
import type { Mode } from "../state/model.ts";
import { NavigatorPanel } from "../panels/NavigatorPanel.tsx";
import { AgentPanel } from "../panels/AgentPanel.tsx";
import { ViewerPanel } from "../panels/ViewerPanel.tsx";
import { StoryboardPanel } from "../panels/StoryboardPanel.tsx";
import { InspectorPanel } from "../panels/InspectorPanel.tsx";
import { TimelinePanel } from "../panels/TimelinePanel.tsx";
import { Inspector3DPanel } from "../panels/Inspector3DPanel.tsx";
import { CodePanel } from "../panels/CodePanel.tsx";
import { ProblemsPanel } from "../panels/ProblemsPanel.tsx";
import { NotesPanel } from "../notes/NotesPanel.tsx";

const THEME: DockviewTheme = { name: "mosio", className: "dockview-theme-mosio", colorScheme: "dark", gap: 0 };

const COMPONENTS = {
  navigator: NavigatorPanel,
  agent: AgentPanel,
  viewer: ViewerPanel,
  storyboard: StoryboardPanel,
  inspector: InspectorPanel,
  timeline: TimelinePanel,
  inspector3d: Inspector3DPanel,
  code: CodePanel,
  problems: ProblemsPanel,
  notes: NotesPanel,
};

function addSpec(api: DockviewApi, spec: PanelSpec) {
  const pos = spec.position;
  const panel = api.addPanel({
    id: spec.id,
    component: spec.id,
    title: PANEL_TITLES[spec.id],
    renderer: spec.keepAlive ? "always" : "onlyWhenVisible",
    ...(pos ? { position: "ref" in pos && api.getPanel(pos.ref) ? { referencePanel: pos.ref, direction: pos.direction } : { direction: pos.direction === "within" ? "right" : pos.direction } } : {}),
    ...(spec.width ? { initialWidth: spec.width } : {}),
    ...(spec.height ? { initialHeight: spec.height } : {}),
    ...(spec.minWidth ? { minimumWidth: spec.minWidth } : {}),
  });
  if (spec.minWidth) panel.group.api.setConstraints({ minimumWidth: spec.minWidth });
  if (spec.width) panel.group.api.setSize({ width: spec.width });
  if (spec.height) panel.group.api.setSize({ height: spec.height });
  return panel;
}

function buildPreset(api: DockviewApi, mode: Mode) {
  api.clear();
  for (const spec of PRESETS[mode]) addSpec(api, spec);
}

/** below this width (a phone, a narrow window) the side panels start closed so the preview gets the screen */
const NARROW = 768;
const SIDE_PANELS = ["navigator", "inspector", "agent", "notes", "code"];
// a phone zooms out when the page is wider than the screen, so its innerWidth can read wider than the screen itself
const narrow = () => typeof window !== "undefined" && Math.min(window.innerWidth, window.screen?.width || Infinity) < NARROW;
/** close the side panels without saving that as the person's layout (the wide layout comes back on a wide screen) */
function closeSides(api: DockviewApi) {
  for (const id of SIDE_PANELS) {
    const p = api.getPanel(id);
    if (p) api.removePanel(p);
  }
}

export function Workspace() {
  const { controller, layouts, workspace, media, player, toasts } = useStudioContext();
  const apiRef = useRef<DockviewApi | null>(null);
  const modeRef = useRef<Mode>(controller.state.mode);
  const building = useRef(false);

  const applyHeaders = () => {
    const api = apiRef.current;
    if (!api) return;
    const show = controller.state.customizingLayout;
    for (const g of api.groups) g.header.hidden = !show;
  };

  const build = (mode: Mode) => {
    const api = apiRef.current;
    if (!api) return;
    building.current = true;
    try {
      const saved = layouts.forMode(mode);
      let restored = false;
      if (saved) {
        try {
          api.fromJSON(saved as SerializedDockview);
          restored = api.getPanel(PRESETS[mode][0]!.id) !== undefined; // the mode's main panel (viewer / storyboard) must exist
        } catch {
          restored = false;
        }
        if (!restored) layouts.clearMode(mode);
      }
      if (!restored) buildPreset(api, mode);
      if (narrow()) closeSides(api);
    } finally {
      building.current = false;
    }
    applyHeaders();
  };

  const onReady = (e: DockviewReadyEvent) => {
    const api = e.api;
    apiRef.current = api;
    build(modeRef.current);
    api.onDidLayoutChange(() => {
      // a narrow screen's layout is not the person's layout: it is never saved over the wide one
      if (!building.current && !narrow()) layouts.saveMode(modeRef.current, api.toJSON());
    });
    api.onDidAddGroup(() => queueMicrotask(applyHeaders));
  };

  useEffect(() => {
    const offMode = controller.store.select(
      (s) => s.mode,
      (mode) => {
        const api = apiRef.current;
        if (api && !narrow()) layouts.saveMode(modeRef.current, api.toJSON());
        modeRef.current = mode;
        build(mode);
      },
    );
    const offCustom = controller.store.select((s) => s.customizingLayout, applyHeaders);
    // Direct has no inspector until it is needed: selecting an element opens it (closing it again is the user's call)
    const offSelect = controller.store.select(
      (s) => s.selection?.elementId ?? null,
      (id) => {
        const api = apiRef.current;
        if (!id || !api || modeRef.current !== "direct" || api.getPanel("inspector")) return;
        ws.toggle("inspector");
      },
    );
    // a stop dragged in the camera view edits the scene's camera block
    const offCamera = listenCameraDrops(player, controller, toasts);
    // a clip picked on the media timeline opens it the same way (its props live in the inspector)
    let clip: string | null = null;
    const offClip = media.subscribe(() => {
      const id = media.get().selected?.clip.id ?? null;
      const api = apiRef.current;
      const fresh = id !== clip;
      clip = id;
      if (!id || !fresh || !api || modeRef.current !== "direct" || api.getPanel("inspector")) return;
      ws.toggle("inspector");
    });
    const ws: WorkspaceApi = {
      toggle(id) {
        const api = apiRef.current;
        if (!api) return;
        // showing or hiding one side panel must not resize the others: remember their widths and give them back,
        // so only the centre (Player / comparison / storyboard) takes up or gives the space
        const SIDES = ["navigator", "inspector", "agent", "code", "notes"].filter((x) => x !== id);
        const keep = SIDES.map((x) => [x, api.getPanel(x)?.group.api.width] as const).filter(([, w]) => typeof w === "number" && w > 0);
        const p = api.getPanel(id);
        if (p) api.removePanel(p);
        else addSpec(api, presetSpec(modeRef.current, id as PanelId));
        const restore = () => {
          for (const [x, w] of keep) {
            const g = api.getPanel(x)?.group;
            if (g && w && Math.abs(g.api.width - w) > 1) g.api.setSize({ width: w });
          }
        };
        restore();
        requestAnimationFrame(restore); // Dockview settles its split view a frame later
        applyHeaders();
      },
      isOpen: (id) => !!apiRef.current?.getPanel(id),
      reset() {
        layouts.clearMode(modeRef.current);
        if (apiRef.current) buildPreset(apiRef.current, modeRef.current);
        applyHeaders();
      },
      saveNamed(name) {
        if (apiRef.current) layouts.saveNamed(name, modeRef.current, apiRef.current.toJSON());
      },
      restoreNamed(name) {
        const n = layouts.named().find((x) => x.name === name);
        const api = apiRef.current;
        if (!n || !api) return;
        if (n.mode !== modeRef.current) {
          layouts.saveMode(n.mode, n.layout);
          controller.setMode(n.mode);
          return;
        }
        try {
          api.fromJSON(n.layout as SerializedDockview);
        } catch {
          buildPreset(api, modeRef.current);
        }
        applyHeaders();
      },
      current: () => apiRef.current?.toJSON() ?? null,
    };
    workspace.current = ws;
    // getting narrow (a phone turned, a window made small) closes the side panels once; getting wide again rebuilds
    // the saved layout
    let wasNarrow = narrow();
    const onResize = () => {
      const now = narrow();
      if (now === wasNarrow) return;
      wasNarrow = now;
      build(modeRef.current);
    };
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("resize", onResize);
      offMode();
      offCustom();
      offSelect();
      offClip();
      offCamera();
      workspace.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [controller, layouts, workspace, media, player, toasts]);

  return (
    <div className="min-h-0 flex-1" data-testid="workspace">
      <DockviewReact className="dockview-theme-mosio h-full w-full" theme={THEME} components={COMPONENTS} onReady={onReady} />
    </div>
  );
}
