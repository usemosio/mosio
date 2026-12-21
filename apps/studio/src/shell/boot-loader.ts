/**
 * The boot screen in index.html (`#mosio-loader`: the logo, a scanning playhead, one line of status): it says what is
 * loading (the project, then the scenes the preview is waiting for, by name) and closes when the preview shows its first
 * frame. An error closes it too, so the Studio's own error is what the person reads. If nothing has mounted after
 * {@link GIVE_UP_MS}, it says so and offers a reload.
 */
import type { Player } from "@mosio/player";
import type { StudioController } from "../state/controller.ts";

const GIVE_UP_MS = 12_000;
/** with no project to show (the local Studio's start, a failed open), the Studio itself is what to see */
const NO_PROJECT_MS = 1500;

/** the status line for the state the Studio is in (pure, for tests) */
export function bootMessage(s: { busy: string | null; projectLoading: boolean; status: string; loadingScenes: readonly string[]; sceneNames: Record<string, string> }): string {
  if (s.loadingScenes.length) {
    const names = s.loadingScenes.map((id) => s.sceneNames[id] ?? id);
    return names.length === 1 ? `Memuat scene ${names[0]}…` : `Memuat ${names.length} scene: ${names.slice(0, 3).join(", ")}…`;
  }
  if (s.projectLoading || s.busy) return "Membuka proyek…";
  if (s.status === "loading") return "Menyiapkan preview…";
  return "Membuka editor…";
}

export function watchBoot(controller: StudioController, player: Player, doc: Document = document) {
  const loader = doc.getElementById("mosio-loader");
  if (!loader) return;
  const root = doc.getElementById("root");
  const message = loader.querySelector<HTMLElement>(".ml-message");
  const started = performance.now();
  const reduced = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  root?.setAttribute("inert", "");
  let timer: ReturnType<typeof setTimeout> | null = null;
  let done = false;

  const reveal = () => {
    if (done) return;
    done = true;
    if (timer) clearTimeout(timer);
    root?.removeAttribute("inert");
    loader.setAttribute("data-closing", "");
    loader.setAttribute("aria-hidden", "true");
    if (reduced) return loader.remove();
    const fallback = setTimeout(() => loader.remove(), 320);
    loader.addEventListener("transitionend", (e) => {
      if (e.target === loader && e.propertyName === "opacity") (clearTimeout(fallback), loader.remove());
    });
  };

  const tick = () => {
    const st = controller.state;
    const ps = player.store.get();
    const elapsed = performance.now() - started;
    const scenes = st.project?.snapshot?.scenes ?? [];
    const sceneNames = Object.fromEntries(scenes.map((s) => [s.id, s.title?.trim() || s.id]));
    const mounted = !!root?.children.length;
    if (player.stats.presented > 0 || ps.error || st.project?.error || st.connection.status === "error") return reveal();
    if (mounted && elapsed > NO_PROJECT_MS && !st.project && !st.busy) return reveal();
    if (mounted && elapsed >= GIVE_UP_MS) return reveal();
    if (elapsed >= GIVE_UP_MS) {
      if (message) message.textContent = "Studio belum bisa dibuka.";
      loader.querySelector<HTMLElement>(".ml-timeline")?.setAttribute("hidden", "");
      const retry = loader.querySelector<HTMLButtonElement>(".ml-retry");
      if (retry) (retry.hidden = false), (retry.onclick = () => location.reload());
      return;
    }
    const text = bootMessage({ busy: st.busy, projectLoading: !!st.project?.loading, status: ps.status, loadingScenes: ps.loadingScenes, sceneNames });
    if (message && message.textContent !== text) message.textContent = text;
    timer = setTimeout(tick, 60);
  };
  tick();
}
