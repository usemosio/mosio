import { expect, type Page } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
export const P = "window.__mosio.player";

export async function openApp(page: Page, query = "") {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(`/index.html${query}`);
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready", null, { timeout: 30_000 });
  return errors;
}

export const state = (page: Page) => page.evaluate(() => { const s = (window as any).__mosio.player.store.get(); return { status: s.status, playing: s.playing, error: s.error, provider: s.provider, revisionId: s.revisionId, totalFrames: s.totalFrames, annotations: s.annotations, selection: s.selection, viewport: s.viewport }; });
export const frame = (page: Page) => page.evaluate(() => (window as any).__mosio.player.frame.get() as number);
export const presented = (page: Page) => page.evaluate(() => (window as any).__mosio.player.presented.get() as number);

/** composition px → page client px through the live viewport transform */
export async function toClient(page: Page, x: number, y: number) {
  return page.evaluate(([x, y]) => {
    const p = (window as any).__mosio.player;
    const vp = p.viewport;
    const r = p.root.getBoundingClientRect();
    return { x: r.left + vp.offsetX + x * vp.scale, y: r.top + vp.offsetY + y * vp.scale };
  }, [x, y] as const);
}

export async function seekAndWait(page: Page, f: number) {
  await page.evaluate((f) => (window as any).__mosio.player.seek(f), f);
  await expect.poll(() => presented(page), { timeout: 15_000 }).toBe(f);
}
