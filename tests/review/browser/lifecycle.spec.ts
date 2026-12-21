/** React/DOM lifecycle review. */
import { test, expect } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
// a reloaded document is detected, its calls fail fast, and the frame is retried on a new one.
test("player keeps presenting after its root is re-parented (panel move)", async ({ page }) => {
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.evaluate(() => (window as any).__mosio.player.seek(30));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(30);
  await page.evaluate(() => { const p = (window as any).__mosio.player; const parent = p.root.parentElement; const tmp = document.createElement("div"); document.body.appendChild(tmp); tmp.appendChild(p.root); parent.appendChild(p.root); tmp.remove(); });
  await page.evaluate(() => (window as any).__mosio.player.seek(60));
  // the polled value carries the Player's error/diagnostics, so a failure says why
  await expect.poll(() => page.evaluate(() => { const p = (window as any).__mosio.player; const s = p.store.get(); return `${p.presented.get()}|${s.error?.code ?? ""}|${s.diagnostics.map((d: any) => d.code).join(",")}`; }), { timeout: 15_000 }).toMatch(/^60\|/);
});

test("React StrictMode playground: 20 compare open/close cycles leave one live iframe set and no errors", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  const base = page.frames().length;
  for (let i = 0; i < 20; i++) {
    await page.getByTestId("toggle-compare").click();
    await page.waitForTimeout(250);
  }
  await page.waitForTimeout(1500);
  expect(errors).toEqual([]);
  expect(page.frames().length).toBeLessThanOrEqual(base + 1);
});

// a re-parent while PAUSED must restore the current frame without waiting for the next seek
test("re-parenting while paused re-shows the current frame on the reloaded document", async ({ page }) => {
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.evaluate(() => (window as any).__mosio.player.seek(30));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(30);
  // scene-local frame shown before the move (internal state: the host cannot read the iframe's pixels)
  const local = await page.evaluate(() => [...(window as any).__mosio.player.provider.slots.values()].map((s: any) => s.lastFrame).find((f: number) => f >= 0));
  await page.evaluate(() => { const p = (window as any).__mosio.player; const parent = p.root.parentElement; const tmp = document.createElement("div"); document.body.appendChild(tmp); tmp.appendChild(p.root); parent.appendChild(p.root); tmp.remove(); });
  // no seek: the provider itself must rebuild the document and seek it to the same frame
  await expect.poll(() => page.evaluate((lf) => {
    const prov = (window as any).__mosio.player.provider;
    return [...prov.slots.values()].some((s: any) => !s.dead && s.lastFrame === lf);
  }, local), { timeout: 15_000 }).toBe(true);
});
