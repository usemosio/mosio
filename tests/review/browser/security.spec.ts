/**
 * Hostile-composition tests. Each test swaps the mock runtime's preview.live handler for one that appends a hostile
 * script to the (correctly injected) document, i.e. the attacker controls only composition code — the real threat model.
 */
import { test, expect, type Page } from "@playwright/test";

/* eslint-disable @typescript-eslint/no-explicit-any */
async function hostile(page: Page, script: string, project = "mock:ac-16c") {
  await page.goto(`/index.html?project=${project}`);
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.evaluate((src) => {
    const rt = (window as any).__mosio.runtime;
    const orig = rt.engine.handlers["preview.live"];
    rt.engine.handlers["preview.live"] = async (p: any, c: any) => {
      const d = await orig(p, c);
      return { ...d, srcdoc: d.srcdoc.replace("</body>", `<script>${src}</script></body>`) };
    };
  }, script);
  await page.evaluate(() => (window as any).__mosio.player.reload());
  await page.waitForTimeout(800);
}

test("composition cannot navigate the Studio (top navigation blocked)", async ({ page }) => {
  await hostile(page, `try { top.location.href = "http://127.0.0.1:4173/vanilla.html?pwned"; } catch (e) { window.__navErr = String(e); }`);
  await page.waitForTimeout(1000);
  expect(page.url()).toContain("/index.html");
});

test("composition cannot open popups", async ({ page, context }) => {
  let popups = 0;
  context.on("page", () => popups++);
  await hostile(page, `window.open("http://127.0.0.1:4173/vanilla.html?popup");`);
  await page.waitForTimeout(1000);
  expect(popups).toBe(0);
});

test("composition cannot touch the parent DOM", async ({ page }) => {
  await hostile(page, `try { parent.document.body.innerHTML = "pwned"; } catch (e) {}`);
  expect(await page.locator("body").innerText()).not.toBe("pwned");
  await expect(page.getByTestId("mosio-player")).toBeVisible();
});

// srcdoc compositions now carry a CSP <meta>. Measured with `requestfinished` (the request actually
// reached the server); Playwright also emits `request` for loads the CSP blocks before the network ("csp" failure).
test("srcdoc composition cannot reach an arbitrary network endpoint", async ({ page }) => {
  const seen: string[] = [];
  page.on("requestfinished", (r) => r.url().includes("__exfil") && seen.push(r.url()));
  await hostile(page, `new Image().src = "http://127.0.0.1:4173/__exfil?data=" + encodeURIComponent(document.title); fetch("http://127.0.0.1:4173/__exfil2", { mode: "no-cors" });`);
  await page.waitForTimeout(1500);
  expect(seen).toEqual([]);
});

// composition code shares the agent's realm and can still rewrite replies, but the Player
// only accepts element ids scoped to the composition's own scene, and edits are validated by the Core (E_UNKNOWN_ID).
test("a forged pick naming another scene's element is not accepted", async ({ page }) => {
  await hostile(page, `const orig = MessagePort.prototype.postMessage; MessagePort.prototype.postMessage = function (m, ...r) { if (m && m.ok && m.result && "element_id" in m.result) m = { ...m, result: { ...m.result, element_id: "aturan/caption-03", text: "<img src=x onerror=alert(1)>" } }; return orig.call(this, m, ...r); };`);
  await page.evaluate(() => (window as any).__mosio.player.seek(10));
  await page.waitForTimeout(500);
  const pick = await page.evaluate(() => (window as any).__mosio.player.pick(540, 900));
  expect(pick.element_id).toBeNull(); // forged cross-scene id rejected → coordinate fallback
  expect(pick.mapping).toBe("coordinates");
  // the forged HTML is data, not markup: nothing executes in the host
  let dialogs = 0;
  page.on("dialog", (d) => (dialogs++, d.dismiss()));
  await page.waitForTimeout(500);
  expect(dialogs).toBe(0);
});

test("a forged preview-hello from composition code after attach is ignored (first port wins)", async ({ page }) => {
  await hostile(page, `setTimeout(() => parent.postMessage({ mosio: "preview-hello", v: 1, nonce: "forged-nonce-123" }, "*"), 0);`);
  await page.evaluate(() => (window as any).__mosio.player.seek(20));
  await expect.poll(() => page.evaluate(() => (window as any).__mosio.player.presented.get())).toBe(20);
});

// srcdoc frames always share the embedder's renderer process, so this cannot be fixed for
// the mock runtime. The local runtime's site-distinct preview origin is tested in local-isolation.spec.ts.
// Stays expected-fail by design (mock is dev-only; documented).
test.fail("[mock srcdoc: same process by design] an infinite loop in a composition does not freeze the Studio UI", async ({ page }) => {
  await hostile(page, `__mosio.onSeek(function (t, f) { if (f >= 40) { for (;;) {} } });`);
  void page.evaluate(() => (window as any).__mosio.player.seek(45)).catch(() => {});
  await page.waitForTimeout(500);
  const alive = await Promise.race([page.evaluate(() => 1).then(() => true), new Promise((r) => setTimeout(() => r(false), 4000))]);
  expect(alive).toBe(true);
});
