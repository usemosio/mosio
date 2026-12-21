import { test, expect } from "@playwright/test";
import { existsSync } from "node:fs";

/* eslint-disable @typescript-eslint/no-explicit-any */
const HAVE = existsSync(new URL("../../apps/player-playground/dist/media/barcode-30fps.webm", import.meta.url));

test.skip(!HAVE, "media fixture missing: run scripts/sdk-gen-media.sh before building the playground");

/** decode the frame-index barcode from what the <video> currently shows */
const decode = () => {
  const p = (window as any).__mosio.player;
  const v = p.composition.querySelector("video") as HTMLVideoElement;
  const c = document.createElement("canvas");
  c.width = v.videoWidth; c.height = v.videoHeight;
  const x = c.getContext("2d")!;
  x.drawImage(v, 0, 0);
  let n = 0;
  for (let b = 0; b < 16; b++) { const d = x.getImageData(b * 40 + 20, 20, 1, 1).data; if (d[0]! > 128) n |= 1 << b; }
  return n;
};

test("media proxy provider: frame-accurate seeks and stepping (barcode verified)", async ({ page }) => {
  await page.goto("/index.html?project=mock:ac-16c");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.getByTestId("provider-media-proxy").click();
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.providerKind)).toBe("media-proxy");
  for (const f of [0, 1, 29, 30, 31, 149, 150, 271, 299]) {
    await page.evaluate((f) => (window as any).__mosio.player.seek(f), f);
    await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(f);
    expect(await page.evaluate(decode), `frame ${f}`).toBe(f);
  }
  await page.evaluate(() => (window as any).__mosio.player.seek(100));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(100);
  for (let i = 1; i <= 5; i++) {
    await page.getByRole("button", { name: "Next frame" }).click();
    await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(100 + i);
    expect(await page.evaluate(decode), `step ${i}`).toBe(100 + i);
  }
});

test("media provider playback is driven by the media clock (rVFC)", async ({ page }) => {
  await page.goto("/index.html?project=mock:ac-16c");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.getByTestId("provider-final-export").click();
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.providerKind)).toBe("final-export");
  // the provider switch loads the video asynchronously: playing before its metadata is there seeks to a NaN time
  await page.waitForFunction(() => { const v = (window as any).__mosio.player.composition.querySelector("video"); return !!v && v.readyState >= 2 && Number.isFinite(v.duration); });
  await page.evaluate(() => { const p = (window as any).__mosio.player; p.setMuted(true); p.seek(0); });
  await page.evaluate(() => (window as any).__mosio.player.play());
  await page.waitForTimeout(1500);
  const r = await page.evaluate(() => { const p = (window as any).__mosio.player; const f = p.presented.get(); const shown = (() => { const v = p.composition.querySelector("video"); return v.currentTime; })(); p.pause(); return { f, shown }; });
  expect(r.f).toBeGreaterThan(20);
  expect(Math.abs(r.f / 30 - r.shown)).toBeLessThan(0.1);
});
