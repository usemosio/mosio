import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { Player } from "@mosio/player";
import { withCode } from "@mosio/protocol";
import { ToastQueue } from "@mosio/ui";
import "./index.css";

import { App } from "./App.tsx";
import { CLASSIC_LAYOUT } from "./state/features.ts";
import { AppErrorBoundary } from "./shell/AppErrorBoundary.tsx";
import { reportError, rootErrorHandlers } from "./telemetry.ts";
import { StudioController } from "./state/controller.ts";
import { createHost } from "./host/index.ts";
import { startFocusBridge } from "./state/focus.ts";
import { LayoutStore } from "./state/layouts.ts";
import { connectMock } from "./state/runtimes.ts";
import { SLOTS } from "./slots/registry.ts";
import { MediaSession } from "./state/media.ts";
import { watchBoot } from "./shell/boot-loader.ts";
import { setPreviewErrorReporter, watchPreviewErrors } from "./state/preview-errors.ts";

// the stored theme before anything paints (the boot screen follows it too)
try {
  const t = localStorage.getItem("mosio.studio.theme");
  if (t === "light" || t === "dark") document.documentElement.dataset.theme = t;
} catch {
  /* storage blocked: dark */
}

// The ONE Player of the Studio: created detached, re-parented by whichever panel shows it (Direct viewer).
/** error codes that answer something the person typed or picked, not a fault in Mosio: never reported */
const USER_INPUT = /^E_(NOT_FOUND|OUTSIDE_WORKSPACE|NOTE_TIME|NOTE_TEXT|BAD_NAME|NAME_TAKEN|INVALID_INPUT|EDIT_TEXT\w*|REVISION_CONFLICT|CANCELLED|NOT_A_PROJECT)$/;

const player = new Player(document.createElement("div"), { overlay: false, padding: CLASSIC_LAYOUT ? 24 : 0 });
const toasts = new ToastQueue();
const host = createHost();
const controller = new StudioController({
  host: host?.lifecycle ?? null,
  connectLocal: (p) => host!.connect(p),
  connectMock,
  player,
  notify: (n) => {
    // an error the person was shown goes to error reporting too (when this deployment has it on)
    // (not the person's own input, e.g. a folder that does not exist or a note outside the video: those are not bugs)
    const code = /\b[EW]_[A-Z0-9_]+/.exec(n.copy ?? n.message)?.[0] ?? null;
    if (n.tone === "error" && !(code && USER_INPUT.test(code))) reportError(new Error(n.copy ?? n.message), { where: "toast", code, detail: n.message });
    void toasts.show({ tone: n.tone, message: n.message, ...(n.action ? { action: n.action } : {}), ...(n.copy ? { copyText: n.copy } : {}) });
  },
});
let storage: Storage | null = null;
try {
  storage = window.localStorage;
} catch {
  storage = null;
}
const ctx = { controller, player, toasts, layouts: new LayoutStore(storage), slots: SLOTS, media: new MediaSession(), workspace: { current: null } };
// the web host's long-lived-tab situations: session ended, edited elsewhere, connection lost and back
host?.onSignal?.((s) => {
  switch (s.kind) {
    case "session_expired":
      return void toasts.show({ tone: "error", message: "Sesi kamu sudah berakhir, jadi perubahan tidak tersimpan. Masuk lagi untuk melanjutkan.", action: { label: "Masuk lagi", run: () => location.assign(s.loginUrl) } });
    case "conflict":
      void controller.refresh();
      return void toasts.show({ tone: "info", message: "Video ini baru diubah dari tempat lain (agent kamu atau tab lain). Dimuat ulang; ulangi perubahanmu." });
    case "reconnecting":
      return void toasts.show({ tone: "warning", message: "Koneksi terputus. Menyambung lagi…" });
    case "reconnected":
      return void toasts.show({ tone: "success", message: "Tersambung lagi." });
    case "offline":
      return void toasts.show({ tone: "error", message: "Tidak bisa tersambung ke Mosio. Cek internetmu, lalu muat ulang halaman.", action: { label: "Muat ulang", run: () => location.reload() } });
  }
});
// tell external agent CLIs (Claude Code, Codex, ...) what is selected and where the playhead is
if (host?.focus) startFocusBridge(controller, player, (u) => host.focus!(u));
// test and debugging hook (Playwright reads the Player and the store through it)
(window as unknown as { __studio: unknown }).__studio = { controller, player, toasts, media: ctx.media };

// the simple Studio wears its own design palette (@mosio/ui look-simple.css); the panel workspace keeps the Penguin tokens
if (!CLASSIC_LAYOUT) document.documentElement.dataset.look = "simple";

// the preview's own errors (the red chip under the frame), once per code and frame
player.store.select(
  (s) => s.error,
  (e) => e && reportError(new Error(withCode(e.code, e.message)), { where: "player", code: e.code }),
);

// and counted in PostHog by code and scene (the cloud host; a local Studio sends nothing)
if (host?.reportPreviewError) {
  const report = host.reportPreviewError.bind(host);
  setPreviewErrorReporter((e) => {
    const project = player.projectId;
    if (project) report(project, e);
  });
}
watchPreviewErrors(player, "review");

createRoot(document.getElementById("root")!, rootErrorHandlers).render(
  <StrictMode>
    <AppErrorBoundary>
      <App ctx={ctx} />
    </AppErrorBoundary>
  </StrictMode>,
);
watchBoot(controller, player);
