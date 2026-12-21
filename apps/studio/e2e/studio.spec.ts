/**
 * Studio acceptance against the REAL Core through the Studio host's SDK bridge (SDK `local` runtime → mosio CLI).
 * Full Chromium (channel "chromium", site isolation on). No mock runtime anywhere in this file.
 *
 * Flow: open the w3-promo fixture → play → select an element → inspector shows it → switch modes (Review compare,
 * Storyboard, back to Direct: the Player is re-parented and keeps presenting) → Render MP4 → progress → cancel →
 * retry → completes. Plus the lifecycle MVP (dashboard, recents, new from template) and the palette/shortcuts.
 * Screenshots of the three modes go to out/studio/screens/ for the Wonder pixel diff.
 */
import { test, expect, type Page } from "@playwright/test";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SCREENS = join(ROOT, "out/studio/screens");
const W3 = join(WS, "studio-fixtures", "w3-promo");
const results: Record<string, unknown> = { commit: process.env.STUDIO_COMMIT ?? "unknown" };

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
test.describe.configure({ mode: "serial" });

const core = (...args: string[]) => execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), ...args], { encoding: "utf8", env: process.env });

test.beforeAll(() => {
  mkdirSync(SCREENS, { recursive: true });
  rmSync(join(WS, "studio-fixtures"), { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  mkdirSync(join(WS, "studio-fixtures"), { recursive: true });
  cpSync(join(ROOT, "fixtures/w3-promo"), W3, { recursive: true });
  // two Core revisions so Review has a real comparison (made with the Core CLI, like any external edit)
  core("commit", W3, "--message=base");
  core("edit", W3, "text", "--", "hook/title", "Smarter videos, zero waiting.");
  core("commit", W3, "--message=sharper hook");
});

test.afterAll(() => {
  mkdirSync(join(ROOT, "out/studio"), { recursive: true });
  writeFileSync(join(ROOT, "out/studio/e2e-results.json"), JSON.stringify(results, null, 2));
});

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
const presented = (page: Page) => player(page, "p.presented.get()") as Promise<number>;
async function waitReady(page: Page) {
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
}
async function seek(page: Page, f: number) {
  await page.evaluate((f) => (window as any).__studio.player.seek(f), f);
  await expect.poll(() => presented(page), { timeout: 60_000 }).toBe(f);
}
async function toClient(page: Page, x: number, y: number) {
  return page.evaluate(([x, y]) => {
    const p = (window as any).__studio.player;
    const vp = p.viewport;
    const r = p.root.getBoundingClientRect();
    return { x: r.left + vp.offsetX + x * vp.scale, y: r.top + vp.offsetY + y * vp.scale };
  }, [x, y] as const);
}
const errorsOf = (page: Page) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  return errors;
};

test("lifecycle: dashboard → open a project directory → recents", async ({ page }) => {
  const errors = errorsOf(page);
  await page.goto("/?create");
  await expect(page.getByTestId("dashboard")).toBeVisible();
  await expect(page.getByText("Video kamu")).toBeVisible();
  await page.getByTestId("home-open-folder").click();
  await page.getByTestId("open-dir-input").fill(W3);
  await page.getByTestId("open-dir-submit").click();
  await waitReady(page);
  await expect(page.getByTestId("project-switcher")).toContainText("w3-promo");
  await expect(page.getByTestId("runtime-tag")).toContainText("Local Core");
  await expect(page.getByTestId("mock-badge")).toHaveCount(0);
  await page.goto("/?create");
  await expect(page.getByTestId("recent-item").first()).toContainText("w3-promo");
  await page.getByTestId("recent-item").first().click();
  await waitReady(page);
  expect(errors).toEqual([]);
});

test("lifecycle: new project from a fixture template", async ({ page }) => {
  await page.goto("/?create");
  await page.getByTestId("template-w1-kinetic").click();
  await page.getByTestId("new-name-input").fill("e2e-from-template");
  await page.getByTestId("new-submit").click();
  await waitReady(page);
  await expect(page.getByTestId("project-switcher")).toContainText("w1-kinetic");
  expect(existsSync(join(WS, "projects", "e2e-from-template", "mosio.json"))).toBe(true);
  results.template_project = join(WS, "projects", "e2e-from-template");
});

/** processes still matching a pattern (pgrep exits 1 when none) */
const survivors = (pattern: string) => {
  try {
    return execFileSync("pgrep", ["-af", pattern], { encoding: "utf8" }).trim();
  } catch {
    return "";
  }
};
const titleText = async (page: Page) => ((await player(page, "p.boxes()")) as any[]).find((b) => b.id === "hook/title")?.text as string | undefined;

test("acceptance: play → select → inspector → modes → render with progress → cancel → retry → completes", async ({ page }) => {
  test.setTimeout(900_000);
  const errors = errorsOf(page);
  const t: Record<string, number> = {};
  let t0 = Date.now();
  // this walk covers the panel workspace (Direct / Review / Storyboard modes), kept behind ?layout=classic
  await page.goto(`/?project=${encodeURIComponent(W3)}&layout=classic`);
  await waitReady(page);
  t.open_ms = Date.now() - t0;
  const snap = (await player(page, "({ scenes: p.snapshot.scenes.length, w: p.store.get().width, h: p.store.get().height })")) as any;
  expect(snap).toEqual({ scenes: 6, w: 1920, h: 1080 });
  await expect(page.getByTestId("scene-hook")).toBeVisible(); // composition navigator from the snapshot
  await expect(page.getByTestId("revision-chip")).not.toContainText("no revision");

  // play
  const startF = await presented(page);
  await page.getByTestId("play").click();
  await expect.poll(() => presented(page), { timeout: 30_000 }).toBeGreaterThan(startF + 15);
  await page.getByTestId("play").click();
  expect(await player(page, "p.store.get().playing")).toBe(false);
  results.played_to_frame = await presented(page);

  // select an element on the stage with the select tool (real pointer events through the Player surface)
  await seek(page, 120);
  const boxes = (await player(page, "p.boxes()")) as any[];
  const title = boxes.find((b) => b.id === "hook/title");
  expect(title, "hook/title box").toBeTruthy();
  const c = await toClient(page, title.rect.x + title.rect.width / 2, title.rect.y + title.rect.height / 2);
  await page.mouse.click(c.x, c.y);
  await expect(page.getByTestId("inspector-element-id")).toHaveText("hook/title", { timeout: 15_000 });
  await expect(page.getByTestId("inspector-source-file")).toContainText("scenes/01-hook.html");
  await expect(page.getByTestId("inspector-text")).toHaveValue(/Smarter videos/);
  // the agent works outside Studio: the inspector offers the selection as a ready-to-paste request
  await expect(page.getByTestId("inspector-copy-for-agent")).toBeVisible();
  results.selection = await page.evaluate(() => (window as any).__studio.controller.state.selection.payload);
  await page.screenshot({ path: join(SCREENS, "direct.png") });

  // modes: Review (History + real revision comparison), Storyboard (beats), back to Direct
  await page.keyboard.press("Control+Shift+2");
  await expect(page.getByTestId("studio")).toHaveAttribute("data-mode", "review");
  await expect(page.getByTestId("tab-history")).toHaveAttribute("aria-selected", "true");
  await expect(page.getByTestId("history-list")).toContainText("sharper hook");
  await expect(page.getByTestId("compare-view")).toBeVisible();
  await page.waitForFunction(() => { const c = (window as any).__studioCompare; return c && c.a.store.get().status === "ready" && c.b.store.get().status === "ready" && c.store.get().changes; }, null, { timeout: 120_000 });
  await expect(page.getByTestId("navigator-rail")).toHaveCount(0); // Review has no navigator rail
  await expect(page.getByTestId("inspector-element-id")).toHaveCount(0); // History tab shown
  await page.evaluate(() => (window as any).__studioCompare.seek(120));
  await expect.poll(() => page.evaluate(() => { const c = (window as any).__studioCompare; return [c.a.presented.get(), c.b.presented.get()]; }), { timeout: 60_000 }).toEqual([120, 120]);
  const texts = await page.evaluate(async () => { const c = (window as any).__studioCompare; const f = async (p: any) => (await p.boxes()).find((b: any) => b.id === "hook/title")?.text; return [await f(c.a), await f(c.b)]; });
  expect(texts[1]).toContain("Smarter"); // HEAD; the base revision has the fixture's original title
  expect(texts[0]).not.toContain("Smarter");
  results.review_compare_titles = texts;
  await page.waitForTimeout(1000);
  await page.screenshot({ path: join(SCREENS, "review.png") });

  await page.keyboard.press("Control+Shift+3"); // modes have no top-bar switch any more (keep it simple)
  await expect(page.getByTestId("studio")).toHaveAttribute("data-mode", "storyboard");
  await expect(page.getByTestId("beat-grid").locator("[data-testid^=beat-]")).toHaveCount(6);
  await expect(page.getByTestId("panel-inspector")).toBeVisible();
  await page.screenshot({ path: join(SCREENS, "storyboard.png") });

  // palette switches back; the same Player is re-parented into the new viewer panel and keeps presenting
  await page.keyboard.press("Control+k");
  await expect(page.getByTestId("command-palette")).toBeVisible();
  await page.getByTestId("command-input").fill("Direct mode");
  await page.getByTestId("command-mode-direct").click();
  await expect(page.getByTestId("studio")).toHaveAttribute("data-mode", "direct");
  await seek(page, 200);
  expect(await player(page, "p.store.get().error")).toBeNull();
  // the ONE Player's root is attached inside the visible viewer panel again (not just presenting while detached)
  const attached = await page.evaluate(() => { const r = (window as any).__studio.player.root as HTMLElement; const panel = document.querySelector("[data-testid=panel-viewer]"); const b = r.getBoundingClientRect(); return { inPanel: !!panel?.contains(r), w: b.width, h: b.height }; });
  expect(attached.inPanel).toBe(true);
  expect(attached.w).toBeGreaterThan(100);
  expect(attached.h).toBeGreaterThan(100);
  await page.getByTestId("tab-props").click(); // Review switched the inspector to History
  await expect(page.getByTestId("inspector-element-id")).toHaveText("hook/title"); // one state model: selection survived

  // lifecycle shortcuts open their dialogs
  await page.keyboard.press("Control+o");
  await expect(page.getByTestId("dialog-open")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByTestId("dialog-open")).toHaveCount(0);
  // creating projects is the agent's or the CLI's job in this phase: the new-project shortcut opens nothing
  await page.keyboard.press("Control+Alt+n");
  await expect(page.getByTestId("dialog-new")).toHaveCount(0);

  // Diagnostics: project.check through the Core
  await page.getByTestId("tab-diagnostics").click();
  await page.getByTestId("run-check").click();
  await expect(page.getByTestId("panel-inspector")).toContainText(/No problems found|\d+ problems? · /, { timeout: 120_000 });
  results.check = await page.evaluate(() => (window as any).__studio.controller.state.project.check);

  // render: start → progress (queued/running, elapsed) → cancel → retry → succeeded
  await page.keyboard.press("Control+Shift+e"); // Render MP4 shortcut
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", "running", { timeout: 60_000 });
  await expect(page.getByTestId("render-status-line")).toContainText("elapsed");
  await expect(page.locator("[role=progressbar]").first()).toBeVisible();
  results.first_job = await page.evaluate(() => (window as any).__studio.controller.state.renders[0].job.job_id);
  // no fixed sleep: the Core process appearing while the job is still "running" proves the render is mid-flight, then cancel at once
  await expect.poll(() => survivors(`^\\S*mosio .*\\brender ${W3}`), { timeout: 30_000, message: "the render's Core process is running" }).not.toBe("");
  t0 = Date.now();
  // cancel can only legitimately lose to a render that finished first; that is reported, not hidden, and fails below with a clear message
  await page.getByTestId("render-cancel").click({ timeout: 15_000 });
  t.cancel_click_to_cancelled_ms = Date.now() - t0;
  // no Core render process and no Core browser survive the cancel
  await expect.poll(() => survivors(`^\\S*mosio .*\\brender ${W3}`), { timeout: 15_000 }).toBe("");
  // the Core's pinned browser binary only (anchored: other command lines merely mention its path, e.g. env vars)
  await expect.poll(() => survivors("^\\S*/chrome-headless-shell-linux64/chrome-headless-shell( |$)"), { timeout: 15_000 }).toBe("");
  t.cancel_click_to_no_survivors_ms = Date.now() - t0;
  t0 = Date.now();
  await page.getByTestId("render-retry").click();
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", /queued|running/, { timeout: 60_000 });
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", "succeeded", { timeout: 720_000 });
  t.retry_render_ms = Date.now() - t0;
  const jobs = (await page.evaluate(() => (window as any).__studio.controller.state.renders.map((j: any) => ({ id: j.job.job_id, state: j.job.state, retryOf: j.retryOf, output: j.job.output, revision: j.job.revision_id })))) as any[];
  expect(jobs.map((j) => j.state)).toEqual(["succeeded", "cancelled"]);
  expect(jobs[0].retryOf).toBe(jobs[1].id);
  expect(jobs[0].output).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/files\//);
  await expect(page.getByTestId("render-history")).toContainText("retry of");
  await expect(page.getByTestId("render-output")).toBeVisible();
  const head = await page.request.head(jobs[0].output);
  expect(head.status()).toBe(200);
  results.jobs = jobs;

  // Restore (rollback through the confirm dialog) to the base revision: the Player shows the original title again
  const base = await page.evaluate(() => (window as any).__studio.controller.state.project.revisions.find((r: any) => r.message === "base").id as string);
  await page.getByTestId("tab-history").click();
  await page.getByTestId("history-restore").click();
  await expect(page.getByTestId("confirm-rollback")).toBeVisible();
  await page.getByTestId("confirm-rollback-submit").click();
  // C-04 v2: the rollback is a NEW head revision holding base's files; the version chip moves on to it
  await expect.poll(() => page.evaluate(() => (window as any).__studio.controller.state.project.revisions[0]?.message as string), { timeout: 60_000 }).toMatch(new RegExp(`^rollback to ${base.slice(0, 7)}`));
  const rolled = await page.evaluate(() => (window as any).__studio.controller.state.project.snapshot.revision_id as string);
  expect(rolled).not.toBe(base);
  await expect(page.getByTestId("revision-chip")).toContainText(/v\d+/);
  const log = JSON.parse(core("log", W3)) as { revisions: { id: string; tree: string; parent?: string }[] };
  const treeOf = (id: string) => log.revisions.find((r) => r.id === id)?.tree;
  expect(treeOf(rolled)).toBe(treeOf(base));
  expect(JSON.parse(core("status", W3)).head_tree).toBe(treeOf(base));
  await expect.poll(() => titleText(page), { timeout: 60_000 }).toContain("Faster videos");
  results.restored_to = base;
  results.rollback_revision = rolled;

  // inspector text edit through the Core (edit.text): select the title again, edit, apply, the Player reloads
  await page.getByTestId("tab-props").click();
  await seek(page, 120);
  const box2 = ((await player(page, "p.boxes()")) as any[]).find((b) => b.id === "hook/title");
  const c2 = await toClient(page, box2.rect.x + box2.rect.width / 2, box2.rect.y + box2.rect.height / 2);
  await page.mouse.click(c2.x, c2.y);
  await expect(page.getByTestId("inspector-text")).toHaveValue(/Faster videos/, { timeout: 15_000 });
  await page.getByTestId("inspector-text").fill("Edited in Studio.");
  await page.getByTestId("inspector-apply-text").click();
  await expect.poll(() => titleText(page), { timeout: 60_000 }).toContain("Edited in Studio.");
  expect(readFileSync(join(W3, "scenes/01-hook.html"), "utf8")).toContain("Edited in Studio.");
  results.timings_ms = t;
  expect(errors).toEqual([]);
});

test("workspace: layout toggles, save and restore a named layout, Storyboard stills from the Core", async ({ page }) => {
  await page.goto(`/?project=${encodeURIComponent(W3)}&layout=classic`);
  await waitReady(page);
  // the agent panel is opt-in (the agent works from Claude Code, Codex, ...): not in the preset, opened on demand
  await expect(page.getByTestId("panel-agent")).toHaveCount(0);
  await page.keyboard.press("Control+Alt+a");
  await expect(page.getByTestId("panel-agent")).toBeVisible();
  await page.keyboard.press("Control+Alt+s");
  await page.getByTestId("save-layout-name").fill("with-agent");
  await page.getByTestId("save-layout-submit").click();
  await page.keyboard.press("Control+Alt+a");
  await expect(page.getByTestId("panel-agent")).toHaveCount(0);
  await page.keyboard.press("Control+k");
  await page.getByTestId("command-input").fill("Restore layout");
  await page.getByTestId("command-restore-with-agent").click();
  await expect(page.getByTestId("panel-agent")).toBeVisible();
  // a reload restores the per-mode layout from storage
  await page.reload();
  await waitReady(page);
  await expect(page.getByTestId("panel-agent")).toBeVisible();
  await page.keyboard.press("Control+k");
  await page.getByTestId("command-input").fill("Reset");
  await page.getByTestId("command-reset-layout").click();
  await expect(page.getByTestId("panel-agent")).toHaveCount(0);
  await page.keyboard.press("Control+Alt+a");
  await expect(page.getByTestId("panel-agent")).toBeVisible();
  // the agent slot is filled (agent panel over the Studio host's agent proxy); with no host running it says so
  await expect(page.getByTestId("agent-host-down")).toContainText("mosio-agent serve");
  await expect(page.getByTestId("slot-placeholder-agent")).toHaveCount(0);
  // the timeline slot is filled on the local Core (media.*): the media timeline, not a placeholder
  await expect(page.getByTestId("studio-media-timeline")).toBeVisible({ timeout: 60_000 });
  await expect(page.getByTestId("slot-placeholder-timeline")).toHaveCount(0);
  await expect(page.getByTestId("plan-summary")).not.toContainText("undefined");
  // Storyboard: Core-rendered still of the first beats
  await page.keyboard.press("Control+Shift+3");
  await page.getByTestId("storyboard-stills").click();
  await expect(page.getByTestId("beat-hook").locator("img")).toBeVisible({ timeout: 300_000 });
  await expect(page.getByTestId("beat-hook")).toContainText("exact (Core)");
});

test("security: a cross-site link with ?project= outside recents does not open it (Open dialog prefilled instead)", async ({ page }) => {
  const studio = test.info().project.use.baseURL!;
  const dir = join(WS, "studio-fixtures", "not-in-recents");
  rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  cpSync(join(ROOT, "fixtures/w1-kinetic"), dir, { recursive: true });
  const evil = createServer((_req, res) => void res.writeHead(200, { "content-type": "text/html" }).end(`<a id="go" href="${studio}/?project=${encodeURIComponent(dir)}">go</a>`));
  await new Promise<void>((r) => evil.listen(0, "127.0.0.1", r));
  const port = (evil.address() as { port: number }).port;
  try {
    await page.goto(`http://evil.localhost:${port}/`);
    await page.click("#go");
    await expect(page.getByTestId("dialog-open")).toBeVisible();
    await expect(page.getByTestId("dialog-open").getByTestId("open-dir-input")).toHaveValue(dir);
    await page.waitForTimeout(1000);
    expect(await page.evaluate(() => (window as any).__studio.controller.state.project)).toBeNull();
    const info = await page.evaluate(async () => {
      const t = document.querySelector('meta[name="mosio-studio-token"]')!.getAttribute("content")!;
      return (await fetch("/__studio/api/info", { headers: { "x-mosio-studio-token": t } })).json();
    });
    expect(info.open.map((o: any) => o.projectId)).not.toContain(dir);
    expect(info.recents.map((r: any) => r.projectId)).not.toContain(dir);
    // an explicit click opens it
    await page.getByTestId("dialog-open").getByTestId("open-dir-submit").click();
    await waitReady(page);
    await expect(page.getByTestId("project-switcher")).toContainText("w1-kinetic");
  } finally {
    evil.close();
  }
});
