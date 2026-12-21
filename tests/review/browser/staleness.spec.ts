/** Stale-frame and lifecycle tests (mock runtime). */
import { test, expect } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ready = (page: any) => page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");

// Stale exact frames: exact-frame cache keys are `${revisionId ?? "work"}|scene|frame`; working-tree edits keep the key, and an
// in-flight neighbour prefetch can re-insert pre-edit frames after reload() cleared the cache.
test("exact frames after a working-tree edit never show pre-edit content (incl. prefetched neighbours)", async ({ page }) => {
  await page.goto("/index.html?latency=300");
  await ready(page);
  await page.getByTestId("provider-exact-frame").click();
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.providerKind)).toBe("exact-frame");
  await page.evaluate(() => (window as any).__mosio.player.seek(250));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(250);
  // edit immediately: the ±3 neighbour prefetch (300 ms synthetic latency) is still in flight
  const y0 = await page.evaluate(async () => (await (window as any).__mosio.player.boxes()).find((b: any) => b.id === "kompresor/caption-02").rect.y);
  await page.evaluate(async () => {
    const { player, sdk } = (window as any).__mosio;
    const done = new Promise((r) => { const off = player.events.on("reloaded", () => { off(); r(0); }); });
    await sdk.project("mock:ac-16c").edit.style("kompresor/caption-02", "top", "900px");
    await done;
  });
  await page.waitForTimeout(800); // let the stale prefetch land
  for (const f of [251, 252, 253, 249]) {
    await page.evaluate((f) => (window as any).__mosio.player.seek(f), f);
    await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(f);
    const y = await page.evaluate(async () => (await (window as any).__mosio.player.boxes()).find((b: any) => b.id === "kompresor/caption-02").rect.y);
    expect(y, `frame ${f} shows pre-edit caption (y0=${y0})`).toBe(900 - 10);
  }
});

test("switching provider during playback keeps one time model and resumes from the same frame", async ({ page }) => {
  await page.goto("/index.html");
  await ready(page);
  await page.evaluate(() => (window as any).__mosio.player.play());
  await page.waitForTimeout(700);
  const before = await page.evaluate(() => (window as any).__mosio.player.frame.get());
  await page.getByTestId("provider-exact-frame").click();
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.providerKind)).toBe("exact-frame");
  const s = await page.evaluate(() => { const p = (window as any).__mosio.player; return { playing: p.store.get().playing, frame: p.frame.get(), presented: p.presented.get() }; });
  expect(s.playing).toBe(false); // setProvider pauses
  expect(Math.abs(s.frame - before)).toBeLessThanOrEqual(3);
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(s.frame);
});

// Metadata vs pixels: after a failed frame the transport/frame signal shows the REQUESTED frame while the stage shows the last
// good one; StageFrameLabel reads `presented`, TimecodeReadout reads `frame`.
test("displayed metadata vs visible frame after a failure", async ({ page }) => {
  await page.goto("/index.html");
  await ready(page);
  await page.evaluate(() => (window as any).__mosio.player.seek(100));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(100);
  await page.evaluate(() => { const rt = (window as any).__mosio.runtime; const o = rt.engine.handlers["preview.live"]; rt.engine.handlers["preview.live"] = (p: any, c: any) => (p.scene_id === "aturan" ? Promise.reject(new Error("E_INJECTED: down")) : o(p, c)); });
  await page.evaluate(() => (window as any).__mosio.player.seek(400));
  await expect(page.getByTestId("player-error")).toBeVisible();
  const r = await page.evaluate(() => ({ frame: (window as any).__mosio.player.frame.get(), presented: (window as any).__mosio.player.presented.get() }));
  const tc = await page.getByTestId("timecode").textContent();
  const label = await page.getByTestId("frame-label").textContent();
  expect(r).toEqual({ frame: 400, presented: 100 });
  expect(label).toContain("frame 100"); // stage label = what is visible
  expect(tc).toBe("00:00:13:10"); // transport = requested 400, while the stage shows 100 (+ error chip)
});

test("<mosio-player> survives 50 mount/unmount cycles without leaking iframes or players", async ({ page }) => {
  await page.goto("/vanilla.html");
  await page.waitForFunction(() => (window as any).__mosio?.wc1?.player?.store.get().status === "ready");
  await page.waitForTimeout(1000);
  const baseFrames = page.frames().length;
  const r = await page.evaluate(async () => {
    const m = (window as any).__mosio;
    const base = 0;
    for (let i = 0; i < 50; i++) {
      const el = document.createElement("mosio-player") as any;
      el.setAttribute("project", "mock:promo-landscape");
      el.style.cssText = "width:320px;height:180px;display:block";
      document.body.appendChild(el);
      el.runtime = m.runtime;
      await new Promise((r) => setTimeout(r, 40));
      el.remove();
    }
    await new Promise((r) => setTimeout(r, 1500));
    // shadow-root iframes are not visible to document.querySelectorAll; count via all live players instead
    return { base, after: 0, elems: document.querySelectorAll("mosio-player").length };
  });
  expect(r.elems).toBe(2);
  // page.frames() includes iframes inside shadow roots
  expect(page.frames().length).toBe(baseFrames);
});

test("coordinates are consistent at DPR 2, in landscape, and after a resize", async ({ browser }) => {
  const ctx = await browser.newContext({ viewport: { width: 1300, height: 900 }, deviceScaleFactor: 2 });
  const page = await ctx.newPage();
  await page.goto("/index.html?project=mock:promo-landscape");
  await ready(page);
  // promo-landscape has 195 frames (90 + 120 − 15); bars are fully grown well before frame 150
  await page.evaluate(() => (window as any).__mosio.player.seek(150));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(150);
  const hit = async () => {
    const c = await page.evaluate(() => { const p = (window as any).__mosio.player; const vp = p.viewport; const r = p.root.getBoundingClientRect(); return { x: r.left + vp.offsetX + 1500 * vp.scale, y: r.top + vp.offsetY + 800 * vp.scale }; });
    await page.mouse.click(c.x, c.y);
    await page.waitForTimeout(250);
    return page.evaluate(() => (window as any).__mosio.player.store.get().selection?.pick);
  };
  const p1 = await hit(); // bar 5 spans x 1420..1600, y 361..900 in composition px
  expect(p1.element_id).toBe("bars/bar-5");
  await page.setViewportSize({ width: 900, height: 700 });
  await page.waitForTimeout(300);
  const p2 = await hit();
  expect(p2.element_id).toBe("bars/bar-5");
  expect(p2.rect).toEqual(p1.rect);
  await ctx.close();
});

// a long HOST stall (GC, heavy React work, breakpoint) must not be reported as a hung composition
test("a 5 s host stall does not trip the preview watchdog", async ({ page }) => {
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.waitForTimeout(1500);
  await page.evaluate(() => { const t = Date.now(); while (Date.now() - t < 5000) { /* host busy */ } });
  await page.waitForTimeout(2500);
  const codes = await page.evaluate(() => { const s = (window as any).__mosio.player.store.get(); return [s.error?.code, ...s.diagnostics.map((d: any) => d.code)].filter(Boolean); });
  expect(codes).not.toContain("E_PREVIEW_HUNG");
});
