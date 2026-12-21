import { expect, test, type Page } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
const P = "window.__playground.player";

async function openPlayground(page: Page, hash = "#/play/product-launch") {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  // no third-party request may leave the page: only the app's own origin (and data/blob/about) is allowed
  const external: string[] = [];
  page.on("request", (r) => {
    const u = r.url();
    if (!/^(http:\/\/127\.0\.0\.1:4190|data:|blob:|about:)/.test(u)) external.push(u);
  });
  await page.goto(`/${hash}`);
  await page.waitForFunction(() => (window as any).__playground?.player?.store.get().status === "ready", null, { timeout: 30_000 });
  return { errors, external };
}

/** text of the preview document that is on screen for the scene at `frame` */
async function sceneText(page: Page, selector: string) {
  const texts = await Promise.all(page.frames().map((f) => f.evaluate((s) => document.querySelector(s)?.textContent ?? null, selector).catch(() => null)));
  return texts.find((t) => t !== null) ?? null;
}

async function seekAndWait(page: Page, f: number) {
  await page.evaluate((f) => (window as any).__playground.player.seek(f), f);
  await expect.poll(() => page.evaluate(`${P}.presented.get()`), { timeout: 15_000 }).toBe(f);
}

test("the playground loads an example and renders a frame in the player", async ({ page }) => {
  const { errors, external } = await openPlayground(page);
  const s = await page.evaluate(`(() => { const s = ${P}.store.get(); return { provider: s.provider, total: s.totalFrames, w: s.width, h: s.height, error: s.error }; })()`) as any;
  expect(s).toMatchObject({ provider: "live-html", w: 1920, h: 1080, error: null });
  expect(s.total).toBeGreaterThan(600);
  await expect(page.getByTestId("editor")).toHaveValue(/Northwind Notes/);
  await seekAndWait(page, 60);
  // the real scene ran under the real page runtime: the title scene's headline is in the document, and the GSAP timeline moved it
  expect(await sceneText(page, '[data-mosio-id="title/headline"]')).toContain("Write less.");
  const opacity = await Promise.all(page.frames().map((f) => f.evaluate(() => { const e = document.querySelector('[data-mosio-id="title/headline"]'); return e ? getComputedStyle(e).opacity : null; }).catch(() => null)));
  expect(Number(opacity.find((o) => o !== null))).toBeGreaterThan(0.5);
  expect(errors).toEqual([]);
  expect(external).toEqual([]);
});

test("play, pause and the scrubber move the playhead", async ({ page }) => {
  await openPlayground(page);
  const scrubber = page.getByTestId("scrubber");
  await scrubber.fill("200");
  await expect.poll(() => page.evaluate(`${P}.frame.get()`)).toBe(200);
  await page.getByTestId("play").click();
  await expect.poll(() => page.evaluate(`${P}.store.get().playing`)).toBe(true);
  await expect.poll(() => page.evaluate(`${P}.frame.get()`), { timeout: 10_000 }).toBeGreaterThan(205);
  await page.getByTestId("play").click();
  await expect.poll(() => page.evaluate(`${P}.store.get().playing`)).toBe(false);
});

test("editing the scene HTML updates the preview", async ({ page }) => {
  await openPlayground(page);
  const editor = page.getByTestId("editor");
  const html = await editor.inputValue();
  expect(html).toContain("Meeting notes that write themselves");
  await seekAndWait(page, 60);
  expect(await sceneText(page, '[data-mosio-id="title/subtitle"]')).toContain("Meeting notes that write themselves");
  await editor.fill(html.replace("Meeting notes that write themselves", "Edited in the playground"));
  await expect.poll(() => page.evaluate(`${P}.store.get().reloads`), { timeout: 15_000 }).toBeGreaterThan(0);
  await expect.poll(() => sceneText(page, '[data-mosio-id="title/subtitle"]'), { timeout: 15_000 }).toContain("Edited in the playground");
  expect(await page.evaluate(`${P}.store.get().error`)).toBeNull();
});

test("an example picked from the list loads and plays", async ({ page }) => {
  await openPlayground(page);
  await page.getByTestId("example-select").selectOption("count-up");
  await expect(page).toHaveURL(/#\/play\/count-up$/);
  await page.waitForFunction(() => (window as any).__playground.player.store.get().projectId === "play:count-up" && (window as any).__playground.player.store.get().status === "ready");
  await seekAndWait(page, 60);
  const value = await sceneText(page, '[data-mosio-id="count-up/value"]');
  expect(value).toMatch(/\d/);
});

test("the gallery shows one card per example with a preview, the source command and a link", async ({ page }) => {
  await page.goto("/#/gallery");
  const cards = page.getByTestId("gallery").locator("> li");
  await expect(cards).toHaveCount(6);
  // a card that is in view plays its poster frame in the in-browser player
  const still = page.getByTestId("still-product-launch");
  await expect(still).toHaveAttribute("data-state", "ready", { timeout: 30_000 });
  await expect.poll(() => page.evaluate(() => (window as any).__gallery["product-launch"].presented.get()), { timeout: 15_000 }).toBe(60);
  await expect(page.getByTestId("cli-product-launch")).toContainText("git clone");
  await expect(page.getByTestId("nopreview-speaker-qris")).toContainText("Blender");
  await page.getByTestId("open-text-kinetic").click();
  await expect(page).toHaveURL(/#\/play\/text-kinetic$/);
  await page.waitForFunction(() => (window as any).__playground?.player?.store.get().projectId === "play:text-kinetic");
});

test("Download project gives a zip with the current files", async ({ page }) => {
  await openPlayground(page);
  const editor = page.getByTestId("editor");
  await editor.fill((await editor.inputValue()).replace("Write less.", "Write more."));
  const [dl] = await Promise.all([page.waitForEvent("download"), page.getByTestId("download").click()]);
  expect(dl.suggestedFilename()).toBe("product-launch.zip");
  const path = await dl.path();
  const { readFileSync } = await import("node:fs");
  const buf = readFileSync(path);
  expect(buf.readUInt32LE(0)).toBe(0x04034b50);
  const text = buf.toString("latin1");
  for (const name of ["product-launch/mosio.json", "product-launch/scenes/01-title.html", "product-launch/shared/prim.css", "product-launch/README.txt"]) expect(text).toContain(name);
  expect(text).toContain("Write more.");
});
