import { test, expect } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
const C = () => (window as any).__mosioCompare;

test("revision comparison: synced A/B, modes, changed ranges, pending-change marks", async ({ page }) => {
  await page.goto("/index.html?compare=1");
  await page.waitForFunction(() => { const c = (window as any).__mosioCompare; return c && c.a.store.get().status === "ready" && c.b.store.get().status === "ready" && c.store.get().changes; }, null, { timeout: 30_000 });
  const ch = await page.evaluate(() => (window as any).__mosioCompare.store.get().changes);
  expect(ch.from).toBe("v13");
  expect(ch.to).toBe("v14");
  expect(ch.changed_ranges).toEqual([{ start: 0, end: 450 }]);
  await expect(page.getByTestId("changed-ranges")).toContainText("hook, kompresor, aturan");
  // synchronized: both sides present the same frame after a seek
  await page.evaluate(() => (window as any).__mosioCompare.seek(282));
  await expect.poll(() => page.evaluate(() => { const c = (window as any).__mosioCompare; return [c.a.presented.get(), c.b.presented.get()]; }), { timeout: 15_000 }).toEqual([282, 282]);
  // independently verifiable data: caption box y differs by exactly the diff (v13 1560 → v14 1480)
  const ys = await page.evaluate(async () => { const c = (window as any).__mosioCompare; const a = await c.a.boxes(); const b = await c.b.boxes(); const f = (l: any[]) => l.find((x) => x.id === "kompresor/caption-02").rect.y; return [f(a), f(b)]; });
  // live boxes are measured glyph geometry (sub-pixel); the model moved the caption by exactly 80 px
  expect(Math.abs(ys[0] - ys[1] - 80)).toBeLessThan(1.5);
  await expect(page.getByTestId("pending-change").first()).toBeVisible();
  // synchronized playback
  await page.evaluate(() => (window as any).__mosioCompare.play());
  await page.waitForTimeout(1000);
  await page.evaluate(() => (window as any).__mosioCompare.pause());
  await page.waitForTimeout(400);
  const [fa, fb] = await page.evaluate(() => { const c = (window as any).__mosioCompare; return [c.a.frame.get(), c.b.frame.get()]; });
  expect(fa).toBe(fb);
  expect(fa).toBeGreaterThan(282);
  // modes
  await page.getByText("Wipe", { exact: true }).click();
  expect(await page.evaluate(() => (window as any).__mosioCompare.paneB.style.clipPath)).toBe("inset(0px 0px 0px 50%)");
  await page.evaluate(() => (window as any).__mosioCompare.setWipe(0.25));
  expect(await page.evaluate(() => (window as any).__mosioCompare.paneB.style.clipPath)).toBe("inset(0px 0px 0px 25%)");
  await page.getByText("Difference", { exact: true }).click();
  expect(await page.evaluate(() => (window as any).__mosioCompare.paneB.style.mixBlendMode)).toBe("difference");
  await page.getByText("Overlay", { exact: true }).click();
  expect(await page.evaluate(() => (window as any).__mosioCompare.paneB.style.opacity)).toBe("0.5");
  void C;
});

test("comparison with exact frames: pixel difference confined to the changed caption region", async ({ page }) => {
  await page.goto("/index.html?compare=1&cprovider=exact-frame");
  await page.waitForFunction(() => { const c = (window as any).__mosioCompare; return c && c.a.store.get().status === "ready" && c.b.store.get().status === "ready"; }, null, { timeout: 30_000 });
  await page.evaluate(() => (window as any).__mosioCompare.seek(282));
  await expect.poll(() => page.evaluate(() => { const c = (window as any).__mosioCompare; return [c.a.presented.get(), c.b.presented.get()]; }), { timeout: 15_000 }).toEqual([282, 282]);
  const diff = await page.evaluate(async () => {
    const c = (window as any).__mosioCompare;
    const [ba, bb] = await Promise.all([c.a.capture(282), c.b.capture(282)]);
    const read = async (b: Blob) => { const bm = await createImageBitmap(b); const cv = new OffscreenCanvas(bm.width, bm.height); const x = cv.getContext("2d")!; x.drawImage(bm, 0, 0); return x.getImageData(0, 0, bm.width, bm.height); };
    const [A, B] = await Promise.all([read(ba), read(bb)]);
    let minY = Infinity, maxY = -1, n = 0;
    for (let y = 0; y < A.height; y++) for (let x = 0; x < A.width; x++) { const i = (y * A.width + x) * 4; if (Math.abs(A.data[i]! - B.data[i]!) + Math.abs(A.data[i + 1]! - B.data[i + 1]!) + Math.abs(A.data[i + 2]! - B.data[i + 2]!) > 24) { n++; minY = Math.min(minY, y); maxY = Math.max(maxY, y); } }
    return { n, minY, maxY, h: A.height };
  });
  expect(diff.n).toBeGreaterThan(1000);
  // only the caption moved (v13 y 1560.., v14 y 1480..): all differing pixels lie in the caption band
  expect(diff.minY).toBeGreaterThanOrEqual(1460);
  expect(diff.maxY).toBeLessThanOrEqual(1700);
});
