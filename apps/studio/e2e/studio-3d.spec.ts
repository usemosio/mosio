/**
 * Studio 3D inspector against the REAL Core (SDK `local` runtime → mosio CLI), full Chromium, no mock.
 *
 * Flow on the t2-exploded fixture (mosio-three speaker): open → 3D inspector (Ctrl K) → click an object in the
 * Player → the inspector shows that semantic object → edit its local position X → the Core writes the scene's
 * data-mosio3d-overrides block and Studio commits a revision → the Player reloads and the live stage shows the pinned
 * value → `mosio check` passes → Render MP4 completes on that revision.
 * Needs fixtures/3d/t2-exploded/assets/speaker.glb (scripts/gen-3d-assets.sh, pinned Blender).
 */
import { test, expect, type Page } from "@playwright/test";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SRC = join(ROOT, "fixtures/3d/t2-exploded");
const T2 = join(WS, "fixtures3d", "t2-exploded");
const SCREENS = join(ROOT, "out/studio/screens");
const results: Record<string, unknown> = { commit: process.env.STUDIO_COMMIT ?? "unknown" };

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
// no GPU in CI: WebGL through ANGLE's SwiftShader (Chromium no longer falls back to it implicitly)
test.use({ launchOptions: { args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] } });
test.skip(!existsSync(join(SRC, "assets/speaker.glb")), "fixtures/3d assets not generated (scripts/gen-3d-assets.sh)");

const core = (...args: string[]) => JSON.parse(execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), ...args], { encoding: "utf8", env: process.env }));
const player = (page: Page, expr: string) => page.evaluate(`(async () => { const p = window.__studio.player; return ${expr}; })()`);
const presented = (page: Page) => player(page, "p.presented.get()") as Promise<number>;

test.beforeAll(() => {
  mkdirSync(SCREENS, { recursive: true });
  rmSync(join(WS, "fixtures3d"), { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  mkdirSync(join(WS, "fixtures3d"), { recursive: true });
  cpSync(SRC, T2, { recursive: true });
  rmSync(join(T2, ".mosio"), { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  core("commit", T2, "--message=base");
});

test.afterAll(() => {
  mkdirSync(join(ROOT, "out/studio"), { recursive: true });
  writeFileSync(join(ROOT, "out/studio/e2e-3d-results.json"), JSON.stringify(results, null, 2));
});

test("3D inspector: pick in the Player → inspector → transform edit → revision → render", async ({ page }) => {
  test.setTimeout(900_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  const consoleErrors: string[] = [];
  page.on("console", (m) => { if (m.type() === "error" || m.type() === "warning") consoleErrors.push(m.text().slice(0, 300)); });
  results.console = consoleErrors;
  const failed: string[] = [];
  page.on("response", (r) => { if (r.status() >= 400) failed.push(`${r.status()} ${r.url().replace(/^https?:\/\/[^/]+/, "")}`); });
  page.on("requestfailed", (r) => failed.push(`failed ${r.url().replace(/^https?:\/\/[^/]+/, "")} ${r.failure()?.errorText ?? ""}`));
  results.failed_requests = failed;

  await page.goto("/?create&layout=classic");
  await page.getByTestId("home-open-folder").click(); // the folder field lives in the "Open a folder" dialog
  await page.getByTestId("open-dir-input").fill(T2);
  await page.getByTestId("open-dir-submit").click();
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
  await expect(page.getByTestId("project-switcher")).toContainText("t2-exploded");

  // open the 3D inspector from the command palette (not in the default layout)
  await page.keyboard.press("Control+k");
  await page.getByTestId("command-input").fill("3D inspector");
  await page.getByTestId("command-toggle-3d").click();
  await expect(page.getByTestId("panel-inspector3d")).toBeVisible();
  await expect(page.getByTestId("slot-placeholder-inspector3d")).toHaveCount(0);

  // frame 15: parts still assembled, model facing the camera
  await page.evaluate(() => (window as any).__studio.player.seek(15));
  await expect.poll(() => presented(page), { timeout: 60_000 }).toBe(15);
  await expect(page.getByTestId("inspector3d-tree")).toBeVisible({ timeout: 60_000 });

  // choose an object the live stage reports on screen, and the point where pick3d resolves to it
  const target = (await player(page, `(async () => {
    const st = (await p.inspect3d())[0];
    const cands = st.objects.filter((o) => o.id && o.id.startsWith("speaker/") && o.screen && o.screen.onscreen && o.screen.w > 20 && o.screen.h > 20)
      .sort((a, b) => b.screen.w * b.screen.h - a.screen.w * a.screen.h);
    for (const o of cands) {
      const x = o.screen.x + o.screen.w / 2, y = o.screen.y + o.screen.h / 2;
      const hit = await p.pick3d(x, y);
      if (hit) return { id: hit.id, x, y, scene: hit.scene_id, local: st.objects.find((q) => q.id === hit.id)?.local ?? null };
    }
    return null;
  })()`)) as { id: string; x: number; y: number; scene: string; local: { position: number[] } | null } | null;
  if (!target) {
    results.pick_debug = await player(page, `(async () => {
      const st = (await p.inspect3d())[0];
      const objs = st ? st.objects.filter((o) => o.id).slice(0, 8).map((o) => ({ id: o.id, screen: o.screen })) : null;
      const size = st ? st.size : null;
      const centre = st ? await p.pick3d(st.size[0] / 2, st.size[1] / 2).catch((e) => "ERR " + e.message) : null;
      return { stages: st ? 1 : 0, n: st ? st.objects.length : 0, size, objs, centre, frame: p.frame.get(), provider: p.store.get().capabilities };
    })()`);
  }
  expect(target, "an on-screen 3D object under its own centre").toBeTruthy();
  expect(target!.local, "picked object is in the inspection").toBeTruthy();
  results.target = target;

  // click it on the stage with the select tool (real pointer events through the Player surface)
  const c = await page.evaluate(([x, y]) => {
    const p = (window as any).__studio.player;
    const vp = p.viewport;
    const r = p.root.getBoundingClientRect();
    return { x: r.left + vp.offsetX + x * vp.scale, y: r.top + vp.offsetY + y * vp.scale };
  }, [target!.x, target!.y] as const);
  await page.mouse.click(c.x, c.y);
  await expect(page.getByTestId("panel-inspector3d")).toHaveAttribute("data-3d-selected", target!.id, { timeout: 15_000 });
  await page.getByTestId("m3d-tab-object").click();
  await expect(page.getByTestId("m3d-object-id")).toHaveText(target!.id);
  await page.screenshot({ path: join(SCREENS, "inspector3d.png") });

  // edit local position X → revision
  const x0 = target!.local!.position[0]!;
  const x1 = Math.round((x0 + 0.05) * 1000) / 1000;
  const revsBefore = (await page.evaluate(() => (window as any).__studio.controller.state.project.revisions.length)) as number;
  const input = page.getByTestId("m3d-edit-position-x");
  await expect(input).toBeEnabled();
  await input.fill(String(x1));
  await input.press("Enter");
  await expect
    .poll(() => page.evaluate(() => (window as any).__studio.controller.state.project.revisions.length), { timeout: 60_000 })
    .toBe(revsBefore + 1);
  const head = (await page.evaluate(() => (window as any).__studio.controller.state.project.revisions[0])) as any;
  expect(head.message).toContain(`Pin ${target!.id} position`);
  results.revision = head;
  const html = readFileSync(join(T2, "scenes/exploded.html"), "utf8");
  const block = /<script type="application\/json" data-mosio3d-overrides>(.*?)<\/script>/.exec(html);
  expect(block, "override block written into the scene").toBeTruthy();
  const ov = JSON.parse(block![1]!);
  expect(ov[target!.id].position[0]).toBeCloseTo(x1, 6);
  results.overrides = ov;

  // the Player reloads the new tree; the live stage reports the pinned value
  await expect
    .poll(
      async () => {
        const o = ((await player(page, "p.inspect3d()")) as any[])[0]?.objects.find((q: any) => q.id === target!.id);
        return o?.pinned?.position ? o.local.position[0] : null;
      },
      { timeout: 60_000 },
    )
    .toBeCloseTo(x1, 4);
  await expect(page.getByTestId("m3d-pinned-position")).toBeVisible();

  // the Core validates the block
  const check = core("check", T2);
  expect(check.ok, JSON.stringify(check.reports?.[0]?.errors)).toBe(true);

  // render that revision
  // the 3D inspector opens as a tab in the Inspector group: close it so the Renders tab is visible again
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+k");
  await page.getByTestId("command-input").fill("3D inspector");
  await page.getByTestId("command-toggle-3d").click();
  await expect(page.getByTestId("panel-inspector3d")).toHaveCount(0);
  await page.getByTestId("topbar-render").click();
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", /queued|running/, { timeout: 60_000 });
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", "succeeded", { timeout: 720_000 });
  const job = (await page.evaluate(() => (window as any).__studio.controller.state.renders[0].job)) as any;
  expect(job.state).toBe("succeeded");
  const res = await page.request.head(job.output);
  expect(res.status()).toBe(200);
  results.render = { job_id: job.job_id, revision: job.revision_id, output: job.output };
  expect(errors).toEqual([]);
});
