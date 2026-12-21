/**
 * Studio in remote mode (host started with --public-url / --public-subdomain-pattern / --no-login) behind a local
 * reverse proxy, full Chromium, REAL Core: the normal flow through the public names:
 * the bridge WebSocket on wss-style `ws://p<port>.<base>`, every preview origin and scene document on its own `p<port>[-<n>].<base>`.
 */
import { test, expect, type APIRequestContext, type Page } from "@playwright/test";
import { cpSync, mkdirSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const W3 = join(WS, "fixtures-remote", "w3-promo");
/** straight to the proxy's socket with a public Host (the sandbox resolver may not know *.localhost; Chromium does) */
const viaProxy = (request: APIRequestContext, host: string, path = "/") => request.get(`http://127.0.0.1:8443${path}`, { headers: { host }, maxRedirects: 0 });
const BASE = "studio.localhost:8443";
const DOC_ORIGIN = /^http:\/\/p(43\d\d)(?:-(\d+))?\.studio\.localhost:8443$/;

test.skip(!process.env.MOSIO_BIN, "MOSIO_BIN not set (needs the built Core)");

test.beforeAll(() => {
  rmSync(join(WS, "fixtures-remote"), { recursive: true, force: true });
  mkdirSync(join(WS, "fixtures-remote"), { recursive: true });
  cpSync(join(ROOT, "fixtures/w3-promo"), W3, { recursive: true });
});

async function waitReady(page: Page) {
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
}

test("the host answers only to its public names: no loopback Host, no unrouted bridge name", async ({ page, request }) => {
  const res = await page.goto("/");
  expect(res?.status()).toBe(200);
  expect(await page.content()).toContain("mosio-studio-token");
  // a bridge name that is not routed (outside the port range), and the loopback address, are not Studio
  expect((await viaProxy(request, "p4399.studio.localhost:8443")).status()).toBe(404);
  expect((await request.get("http://127.0.0.1:4310/", { headers: { host: "127.0.0.1:4310" } })).status()).toBe(421);
  expect((await viaProxy(request, BASE, "/__studio/health")).status()).toBe(200);
});

test("open a project through the public names with per-origin / per-document subdomains", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto("/");
  await expect(page.getByTestId("dashboard")).toBeVisible();

  await page.getByTestId("home-open-folder").click(); // the folder field lives in the "Open a folder" dialog
  await page.getByTestId("open-dir-input").fill(W3);
  await page.getByTestId("open-dir-submit").click();
  await waitReady(page);
  await expect(page.getByTestId("runtime-tag")).toContainText("Local Core");

  // the bridge and the scene documents are reached by their public names, never by 127.0.0.1
  // poll: the preview iframe is attached and navigated some time after the Player reports ready (slower runners: later)
  const previewOrigins = () => page.frames().map((f) => f.url()).filter((u) => u.startsWith("http")).map((u) => new URL(u).origin).filter((o) => o !== "http://studio.localhost:8443");
  await expect.poll(() => previewOrigins().some((o) => /^http:\/\/p43\d\d-\d+\./.test(o)), { timeout: 60_000, message: "a scene document frame on a per-document subdomain" }).toBe(true);
  const origins = previewOrigins();
  for (const o of origins) expect(o).toMatch(DOC_ORIGIN);
  expect(new Set(origins.map((o) => o.replace(/^http:\/\/p(\d+)-?.*$/, "$1"))).size, "documents share one preview port").toBe(1);
  const wsUrl = await page.evaluate(() => performance.getEntriesByType("resource").map((e) => e.name).filter((n) => n.includes("/rpc")));
  expect(JSON.stringify(wsUrl)).not.toContain("127.0.0.1");

  // the page works: seek through the Player
  await page.evaluate(() => (window as any).__studio.player.seek(30));
  await expect.poll(() => page.evaluate(() => (window as any).__studio.player.presented.get()), { timeout: 60_000 }).toBe(30);
  expect(errors).toEqual([]);
});
