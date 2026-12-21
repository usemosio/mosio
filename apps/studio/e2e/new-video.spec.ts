/**
 * New video + Settings against the REAL Core (Studio host → prim tooling → SDK bridge → Core CLI).
 * Flow: Home → New video → Blank → project opens → Player shows frame 0 → add scene from a
 * primitive → the revision is visible → render MP4 succeeds. Plus a second blank video, wizard validation and Settings
 * (persisted by the host in the state dir). Screenshots go to out/studio/new-video/.
 */
import { test, expect, type Page } from "@playwright/test";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SHOTS = join(ROOT, "out/studio/new-video");
const results: Record<string, unknown> = { commit: process.env.STUDIO_COMMIT ?? "unknown" };

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
test.describe.configure({ mode: "serial" });
test.beforeAll(() => mkdirSync(SHOTS, { recursive: true }));
test.afterAll(() => writeFileSync(join(SHOTS, "results.json"), JSON.stringify(results, null, 2)));

// a Player reload (after a save or a rollback) cancels calls in flight with E_CANCELLED: ask again once it has settled
const player = async (page: Page, expr: string): Promise<any> => {
  for (let i = 0; ; i++) {
    try {
      return await page.evaluate(`(() => { const p = window.__studio.player; return ${expr}; })()`);
    } catch (e) {
      if (i >= 5 || !/E_CANCELLED/.test(String(e))) throw e;
      await page.waitForTimeout(500);
    }
  }
};
async function waitReady(page: Page) {
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
}
async function seek(page: Page, f: number) {
  // A seek sent during a Player reload (after Add scene) is dropped, so it is re-sent when a reload finished or the
  // playhead is not at the target. It is NOT re-sent on every poll: each seek supersedes the frame still loading behind
  // it, so re-seeking every 0.5-2 s starves a slow cold scene document on a loaded runner and `presented` stays at 0.
  let sentAtReloads = -1;
  await expect
    .poll(async () => {
      const cur = (await page.evaluate(
        () => ({ reloads: (window as any).__studio.player.store.get().reloads, frame: (window as any).__studio.player.frame.get(), presented: (window as any).__studio.player.presented.get() }),
      )) as { reloads: number; frame: number; presented: number };
      if (cur.presented !== f && (cur.reloads !== sentAtReloads || cur.frame !== f)) {
        sentAtReloads = cur.reloads;
        await page.evaluate((f) => (window as any).__studio.player.seek(f), f);
      }
      return player(page, "p.presented.get()");
    }, { timeout: 120_000, intervals: [500, 1000, 2000] })
    .toBe(f);
}
const state = (page: Page) => page.evaluate(() => (window as any).__studio.controller.state);

test("Home → New video → blank → opens at frame 0 → add scene → revision → render MP4", async ({ page }) => {
  test.setTimeout(900_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto("/?create&layout=classic"); // creation UI is behind ?create in this phase (projects come from the agent or the CLI)
  await expect(page.getByTestId("dashboard")).toBeVisible();
  await page.screenshot({ path: join(SHOTS, "01-home.png") });
  await page.getByTestId("home-new-video").click();
  await expect(page.getByTestId("dialog-new-video")).toBeVisible();

  // a blank video is the only kind: no source picker, no recipe cards
  await expect(page.locator('[data-testid^="recipe-"]')).toHaveCount(0);
  await page.getByTestId("ratio-16:9").click();

  // validation: a duration outside the blank range is refused before anything is created (frame rate and duration
  // sit under "More options")
  await page.getByTestId("new-video-more").click();
  await page.getByTestId("duration").fill("0");
  await page.getByTestId("new-video-create").click();
  await expect(page.getByTestId("dialog-new-video")).toBeVisible();
  await page.getByTestId("duration").fill("8");
  await page.getByTestId("video-name").fill("e2e-new-ad");
  await page.screenshot({ path: join(SHOTS, "02-wizard-blank.png") });
  await page.getByTestId("new-video-create").click();

  await waitReady(page);
  await expect(page.getByTestId("dialog-new-video")).toHaveCount(0);
  await expect(page.getByTestId("project-switcher")).toContainText("e2e-new-ad");
  const dir = join(WS, "projects", "e2e-new-ad");
  expect(existsSync(join(dir, "mosio.json"))).toBe(true);
  const snap = (await player(page, "({ scenes: p.snapshot.scenes.length, w: p.store.get().width, h: p.store.get().height })")) as any;
  expect(snap).toEqual({ scenes: 1, w: 1920, h: 1080 });
  await seek(page, 0); // frame 0 presented by the Player
  expect(await player(page, "p.store.get().error")).toBeNull();
  await page.waitForTimeout(800);
  await page.screenshot({ path: join(SHOTS, "03-opened-frame0.png") });

  // add a scene from a primitive: a new revision, a new scene in the navigator, the Player presents it
  const before = ((await state(page)).project.revisions as any[]).length;
  await page.getByTestId("add-scene").click();
  await page.getByTestId("add-scene-title-card").click();
  await expect(page.getByTestId("scene-title-card")).toBeVisible({ timeout: 60_000 });
  await expect.poll(async () => ((await state(page)).project.revisions as any[]).length, { timeout: 60_000 }).toBe(before + 1);
  const rev = ((await state(page)).project.revisions as any[])[0];
  expect(rev.message).toContain("Add scene title-card");
  results.add_scene_revision = rev;
  await expect(page.getByTestId("revision-chip")).toContainText(/v\d+/); // versions read as v1, v2 … (the id is in History)
  expect(JSON.parse(readFileSync(join(dir, "mosio.json"), "utf8")).scenes.map((s: any) => s.id)).toEqual(["intro", "title-card"]);
  const added = ((await state(page)).project.snapshot.scenes as any[]).find((s) => s.id === "title-card");
  await expect.poll(() => player(page, "p.snapshot.scenes.length"), { timeout: 60_000 }).toBe(2);
  await waitReady(page);
  await seek(page, added.start_frame + 30);
  expect(await player(page, "p.store.get().error")).toBeNull();
  await page.waitForTimeout(800);
  await page.screenshot({ path: join(SHOTS, "04-scene-added.png") });
  await page.getByTestId("revision-chip").click(); // History is the version menu
  await expect(page.getByRole("dialog")).toContainText("Add scene title-card");
  await page.screenshot({ path: join(SHOTS, "05-history-revision.png") });
  await page.keyboard.press("Escape");

  // render MP4 succeeds (includes the added scene)
  await page.getByTestId("topbar-render").click();
  // the top bar offers Download once the MP4 is done (the inspector with the render card is off at this width)
  await expect(page.getByTestId("topbar-download")).toBeVisible({ timeout: 780_000 });
  const job = (await state(page)).renders[0].job;
  expect(job.output).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/files\//);
  expect((await page.request.head(job.output)).status()).toBe(200);
  await page.screenshot({ path: join(SHOTS, "06-render-succeeded.png") });
  results.render = { id: job.job_id, state: job.state, output: job.output };
  expect(errors).toEqual([]);
});

test("blank video: 1:1 at 24 fps opens with one scene; an existing name keeps the wizard open", async ({ page }) => {
  test.setTimeout(300_000);
  await page.goto("/?create"); // creation UI is behind ?create in this phase (projects come from the agent or the CLI)
  await page.getByTestId("home-new-video").click();
  await page.getByTestId("ratio-1:1").click();
  await page.getByTestId("new-video-more").click();
  await page.getByTestId("fps").click();
  await page.getByRole("menuitem", { name: "24 fps" }).click();
  await page.getByTestId("duration").fill("4");
  await page.getByTestId("video-name").fill("e2e-blank");
  // an existing name is refused by the host and the dialog stays open with the error
  await page.getByTestId("video-name").fill("e2e-new-ad");
  await page.getByTestId("new-video-create").click();
  await expect(page.getByTestId("new-video-error")).toContainText("already exists");
  await page.getByTestId("video-name").fill("e2e-blank");
  await page.getByTestId("new-video-create").click();
  await waitReady(page);
  const m = JSON.parse(readFileSync(join(WS, "projects", "e2e-blank", "mosio.json"), "utf8"));
  expect([m.width, m.height, m.fps, m.scenes.length, m.scenes[0].frames]).toEqual([1080, 1080, 24, 1, 96]);
  await seek(page, 0);
  expect(await player(page, "p.store.get().error")).toBeNull();
  await page.waitForTimeout(800);
  await page.screenshot({ path: join(SHOTS, "07-blank.png") });
});

test("settings: Core status, preset, theme and agent host URL persist in the Studio state dir", async ({ page }) => {
  await page.goto("/?create"); // creation UI is behind ?create in this phase (projects come from the agent or the CLI)
  await page.getByTestId("home-settings").click();
  await expect(page.getByTestId("dialog-settings")).toBeVisible();
  await expect(page.getByTestId("core-status")).toContainText("ok");
  await page.getByTestId("settings-preset").fill("default");
  await page.getByTestId("theme-light").click();
  await page.getByTestId("settings-agent-url").fill("http://127.0.0.1:4999");
  await page.getByTestId("settings-save").click();
  await expect(page.getByTestId("dialog-settings")).toHaveCount(0);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.screenshot({ path: join(SHOTS, "08-light-theme.png") });
  const saved = JSON.parse(readFileSync(join(WS, "state", "settings.json"), "utf8"));
  expect(saved).toMatchObject({ theme: "light", renderPreset: "default", agentHostUrl: "http://127.0.0.1:4999" });
  await page.reload(); // survives a reload: read from the host, not from the browser
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.getByTestId("home-settings").click();
  await expect(page.getByTestId("settings-agent-url")).toHaveValue("http://127.0.0.1:4999");
  // a bad URL and a missing Core are refused (the Core is checked statically, nothing is executed)
  await page.getByTestId("settings-agent-url").fill("ftp://x");
  await expect(page.getByTestId("settings-save")).toBeDisabled();
  await page.getByTestId("settings-agent-url").fill("");
  await page.getByTestId("settings-core").fill("/nonexistent/mosio");
  await page.getByTestId("settings-save").click();
  await expect(page.getByTestId("settings-error")).toContainText("Core binary refused");
  // a Core override needs an explicit confirmation that names the canonical path
  await page.getByTestId("settings-core").fill(BIN!);
  await page.getByTestId("settings-save").click();
  await expect(page.getByTestId("core-confirm")).toBeVisible();
  await page.screenshot({ path: join(SHOTS, "09-core-confirm.png") });
  expect(JSON.parse(readFileSync(join(WS, "state", "settings.json"), "utf8")).coreBin).toBeNull(); // not saved yet
  await page.getByTestId("settings-core-confirm").click();
  await expect(page.getByTestId("dialog-settings")).toHaveCount(0);
  expect(JSON.parse(readFileSync(join(WS, "state", "settings.json"), "utf8")).coreBin).toMatch(/\/mosio$/);
  await page.getByTestId("home-settings").click();
  await expect(page.getByTestId("core-status")).toContainText("ok");
  await page.getByTestId("settings-core").fill("");
  // restore the dark theme and the host's own Core for later suites sharing this state dir
  await page.getByTestId("theme-dark").click();
  await page.getByTestId("settings-save").click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});
