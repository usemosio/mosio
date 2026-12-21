import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { AppWidthProvider } from "./state/app-width.tsx";
import { ToastViewport, TooltipProvider } from "@mosio/ui";
import { StudioContext, useStudio, type StudioContextValue } from "./state/react.ts";
import { TopBar, storedTheme } from "./shell/TopBar.tsx";
import { SimpleWorkspace } from "./shell/SimpleWorkspace.tsx";
import { Dashboard, ProjectDialogs } from "./shell/Lifecycle.tsx";
import { Palette } from "./shell/Palette.tsx";
import { NewVideoDialog } from "./shell/NewVideo.tsx";
import { SettingsDialog } from "./shell/Settings.tsx";
import { ShortcutsDialog } from "./shell/Shortcuts.tsx";
import { CLASSIC_LAYOUT, STUDIO_CREATE } from "./state/features.ts";
import { applyUrlState, readUrlState, startUrlSync } from "./state/url-state.ts";
import { startTelemetry } from "./telemetry.ts";
import type { Player } from "@mosio/player";

/** the panel workspace (`?layout=classic`) carries Dockview and the code editor: loaded only when asked for */
const Workspace = lazy(() => import("./shell/Workspace.tsx").then((m) => ({ default: m.Workspace })));

/** resolves when the Player has a project on screen (or after 60 s, so a broken preview never blocks the rest) */
const playerReady = (p: Player) =>
  new Promise<void>((done) => {
    if (p.store.get().status === "ready") return done();
    const t = setTimeout(() => (off(), done()), 60_000);
    const off = p.store.select((s) => s.status, (st) => st === "ready" && (clearTimeout(t), off(), done()));
  });

/** while the page is still opening its video: a quiet placeholder, never the video list (it flashed before the video) */
function Opening({ error }: { error: string | null }) {
  const home = useStudio((s) => s.host.info?.ui?.homeUrl ?? null);
  return (
    <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 px-4 text-center font-sans" data-testid="studio-opening">
      {error ? (
        <>
          <span className="text-[15px] text-text-primary">Video ini belum bisa dibuka.</span>
          <span className="max-w-[520px] text-[13px] text-text-secondary">{error}</span>
          {home ? (
            <a className="rv-pill" href={home}>
              Kembali ke video
            </a>
          ) : null}
        </>
      ) : (
        <span className="text-[13px] text-text-secondary">Membuka video…</span>
      )}
    </div>
  );
}

function Shell({ booting }: { booting: boolean }) {
  const hasProject = useStudio((s) => !!s.project && (s.project.snapshot !== null || s.project.loading));
  const projectError = useStudio((s) => s.project?.error ?? null);
  const single = useStudio((s) => !!s.host.info?.ui?.startProject);
  const mode = useStudio((s) => s.mode);
  const busy = useStudio((s) => s.busy);
  const root = useRef<HTMLDivElement>(null);
  return (
    <div ref={root} className={`flex h-full min-w-0 flex-col bg-surface-ground font-sans text-text-primary${CLASSIC_LAYOUT ? "" : " rv"}`} data-testid="studio" data-mode={mode} aria-busy={busy ? true : undefined}>
      <AppWidthProvider root={root}>
        <TopBar />
        {hasProject ? (
          CLASSIC_LAYOUT ? <Suspense fallback={null}><Workspace /></Suspense> : <SimpleWorkspace />
        ) : booting || single ? (
          <Opening error={booting ? null : projectError} />
        ) : (
          <Dashboard />
        )}
      </AppWidthProvider>
    </div>
  );
}

/** the saved theme is applied to the document root (light overrides live in @mosio/ui light.css) */
function ThemeSync() {
  // the host's saved theme; without a host, the one this browser last picked
  const theme = useStudio((s) => s.settings?.settings.theme ?? storedTheme() ?? "dark");
  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);
  return null;
}

const booted = new WeakSet<object>();

export function App({ ctx }: { ctx: StudioContextValue }) {
  // true until the page has tried to open its video: the video list never flashes first
  const [booting, setBooting] = useState(true);
  useEffect(() => {
    const c = ctx.controller;
    const qs = new URLSearchParams(location.search);
    // open the project once per page (React's dev double-run of effects would open it twice, the first one cut off)
    if (!booted.has(c)) booted.add(c);
    else return startUrlSync(ctx.controller, ctx.player);
    void (async () => {
      await c.loadHost();
      startTelemetry(c.state.host.info?.telemetry);
      if (c.state.host.available) await c.loadSettings();
      // the web Studio is one video: its page names the project; no `?project=` and no picker
      const start = c.state.host.info?.ui?.startProject ?? null;
      const project = start ? null : qs.get("project");
      if (qs.get("runtime") === "mock") await c.openMock(qs.get("mockProject") ?? undefined).catch(() => {});
      else if (start && c.state.host.available) await c.openProject(start).catch(() => {});
      else if (project && c.state.host.available) await c.openFromUrl(project).catch(() => {});
      // no Home in this phase: the Studio reopens the last project (the dashboard stays for a first run, or with ?create)
      else if (!STUDIO_CREATE && c.state.host.available) {
        const last = c.state.host.info?.recents[0];
        if (last) await c.openProject(last.projectId).catch(() => {});
      }
      setBooting(false);
      // back to where the link pointed: mode, frame, selected element (once the Player shows the project)
      const at = readUrlState();
      if (c.state.project && (at.video || at.mode || at.frame !== null || at.sel)) {
        await playerReady(ctx.player);
        await applyUrlState(c, ctx.player, at);
      }
    })();
    return startUrlSync(ctx.controller, ctx.player);
  }, [ctx]);
  return (
    <StudioContext.Provider value={ctx}>
      <TooltipProvider delay={500} timeout={400}>
        <Shell booting={booting} />
        <Palette />
        <ProjectDialogs />
        <NewVideoDialog />
        <SettingsDialog />
        <ShortcutsDialog />
        <ThemeSync />
        <ToastViewport queue={ctx.toasts} {...(CLASSIC_LAYOUT ? {} : { label: "Pemberitahuan", dismissLabel: "Tutup" })} />
      </TooltipProvider>
    </StudioContext.Provider>
  );
}
