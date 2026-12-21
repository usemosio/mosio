import { test, expect } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
test("vanilla page: core Player + two <mosio-player> instances, no React loaded", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto("/vanilla.html");
  await page.waitForFunction(() => {
    const m = (window as any).__mosio;
    return m?.core?.store.get().status === "ready" && m.wc1.player?.store.get().status === "ready" && m.wc2.player?.store.get().status === "ready";
  }, null, { timeout: 30_000 });
  const reactLoaded = await page.evaluate(() => performance.getEntriesByType("resource").some((e) => /react|main-/.test(e.name)) || "React" in window);
  expect(reactLoaded).toBe(false);
  // independent instances: step one, the other does not move
  await page.evaluate(() => { const m = (window as any).__mosio; m.wc1.player.seek(10); m.wc2.player.seek(0); });
  await page.evaluate(() => (window as any).__mosio.wc1.player.step(5));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.wc1.player.presented.get())).toBe(15);
  expect(await page.evaluate(() => (window as any).__mosio.wc2.player.frame.get())).toBe(0);
  // web component events + controls
  const got = page.evaluate(() => new Promise((r) => (window as any).__mosio.wc2.addEventListener("mosio-frame", (e: CustomEvent) => r(e.detail.frame), { once: true })));
  await page.evaluate(() => (window as any).__mosio.wc2.player.step(1));
  expect(await got).toBe(1);
  // the core Player driven by plain buttons
  await page.click("#fwd");
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.core.presented.get())).toBe(1);
  await page.click("#exact");
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.core.providerKind)).toBe("exact-frame");
  expect(errors).toEqual([]);
});
