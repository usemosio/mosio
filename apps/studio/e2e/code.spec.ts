/**
 * Studio code editor against the REAL Core (SDK local runtime → bridge → mosio CLI). Full Chromium, no mock.
 *
 * Flow: open a fixture project → open the Code panel (scene opens in a tab) → change a text → save → the Core records a
 * revision (History) and the Player shows the new text at the same frame → introduce `repeat:-1` in a GSAP scene → save →
 * the lint warning appears in Problems and inline at the right line. Plus: a conflict on save, and an older project with a params file still opening.
 * Screenshots go to out/studio/code/.
 */
import { test, expect, type Page } from "@playwright/test";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SHOTS = join(ROOT, "out/studio/code");
const CODE = join(WS, "code-fixtures", "w3-code");
const PARAMS = join(WS, "code-fixtures", "kinetic-params");
const results: Record<string, unknown> = { commit: process.env.STUDIO_COMMIT ?? "unknown" };

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
test.describe.configure({ mode: "serial", timeout: 240_000 });
// the Code panel sits beside the Player: a wide window keeps the inspector (History) at full width
test.use({ viewport: { width: 1920, height: 1080 } });

const core = (...args: string[]) => execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), ...args], { encoding: "utf8", env: process.env });

test.beforeAll(() => {
  mkdirSync(SHOTS, { recursive: true });
  rmSync(join(WS, "code-fixtures"), { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  mkdirSync(join(WS, "code-fixtures"), { recursive: true });
  cpSync(join(ROOT, "fixtures/w3-promo"), CODE, { recursive: true });
  core("commit", CODE, "--message=base");
  // a project with a params file (recipe.lock.json, kept for older projects): a fixture project plus an inline lock
  cpSync(join(ROOT, "fixtures/w3-promo"), PARAMS, { recursive: true });
  writeFileSync(
    join(PARAMS, "recipe.lock.json"),
    JSON.stringify(
      {
        schema: "mosio.recipe-lock/1",
        recipe: { id: "example-recipe", version: "0.1.0" },
        params_sha256: "0",
        params: { name: "kinetic-demo", format: { ratio: "9:16", duration_s: 12 }, style: { brand: { bg: "#0f172a" } } },
      },
      null,
      2,
    ) + "\n",
  );
  core("commit", PARAMS, "--message=base");
});

test.afterAll(() => {
  mkdirSync(join(ROOT, "out/studio"), { recursive: true });
  writeFileSync(join(ROOT, "out/studio/code-e2e-results.json"), JSON.stringify(results, null, 2));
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
const titleText = async (page: Page) => ((await player(page, "p.boxes()")) as any[]).find((b) => b.id === "hook/title")?.text as string | undefined;
async function waitReady(page: Page) {
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
}
async function seek(page: Page, f: number) {
  await page.evaluate((f) => (window as any).__studio.player.seek(f), f);
  await expect.poll(() => presented(page), { timeout: 60_000 }).toBe(f);
}
async function openProject(page: Page, dir: string) {
  await page.goto("/?create&layout=classic");
  await page.getByTestId("home-open-folder").click();
  await page.getByTestId("open-dir-input").fill(dir);
  await page.getByTestId("open-dir-submit").click();
  await waitReady(page);
}
async function palette(page: Page, query: string, id: string) {
  await page.keyboard.press("Control+k");
  await page.getByTestId("command-input").fill(query);
  await page.getByTestId(`command-${id}`).click();
}
/** replace text in the open editor through a CodeMirror transaction (the same path as typing) */
const replaceInEditor = (page: Page, find: string, insert: string) =>
  page.evaluate(
    ([find, insert]) => {
      const v = (document.querySelector('[data-testid="code-editor"]') as any).__cm;
      const text: string = v.state.doc.toString();
      const i = text.indexOf(find!);
      if (i < 0) throw new Error(`"${find}" not in the editor`);
      v.dispatch({ changes: { from: i, to: i + find!.length, insert } });
    },
    [find, insert] as const,
  );
const errorsOf = (page: Page) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  return errors;
};

test("code: open a scene → change a text → save → revision in History → the Player shows it at the same frame", async ({ page }) => {
  const errors = errorsOf(page);
  await openProject(page, CODE);
  await seek(page, 120);
  expect(await titleText(page)).toContain("Faster videos");
  await palette(page, "code editor", "toggle-code");
  await expect(page.getByTestId("panel-code")).toBeVisible();
  await expect(page.getByTestId("file-scenes/01-hook.html")).toBeVisible();
  await expect(page.getByTestId("file-shared/brand.css")).toBeVisible();
  await expect(page.getByTestId("code-editor")).toHaveAttribute("data-path", "scenes/01-hook.html", { timeout: 30_000 });
  await expect(page.locator(".cm-content")).toContainText("Faster videos, zero waiting.");
  // syntax highlighting: HTML tags, attributes and the embedded CSS are token spans
  expect(await page.locator(".cm-line span[class]").count()).toBeGreaterThan(10);
  await expect(page.getByTestId("code-status")).toHaveText("Saved");

  await replaceInEditor(page, "Faster videos", "Edited in code");
  await expect(page.getByTestId("code-status")).toHaveText("Unsaved");
  await expect(page.getByTestId("code-save")).toBeEnabled();
  await page.screenshot({ path: join(SHOTS, "code-unsaved.png") });
  await page.getByTestId("code-save").click();
  await expect(page.getByTestId("code-status")).toHaveText("Saved", { timeout: 60_000 });

  // the Core wrote the file and recorded a revision
  expect(readFileSync(join(CODE, "scenes/01-hook.html"), "utf8")).toContain("Edited in code, zero waiting.");
  const revs = await page.evaluate(() => (window as any).__studio.controller.state.project.revisions.map((r: any) => r.message));
  expect(revs[0]).toBe("Edit scenes/01-hook.html");
  // History lives in the version menu (the Code panel takes the inspector's place)
  await page.getByTestId("revision-chip").click();
  await expect(page.getByRole("dialog")).toContainText("Edit scenes/01-hook.html", { timeout: 30_000 });
  await page.keyboard.press("Escape");
  const log = JSON.parse(core("log", CODE));
  expect(log.revisions.length).toBeGreaterThanOrEqual(2);

  // live preview: the Player reloaded and shows the new text at the frame it was on
  await expect.poll(() => titleText(page), { timeout: 60_000 }).toContain("Edited in code");
  expect(await presented(page)).toBe(120);
  await page.screenshot({ path: join(SHOTS, "code-saved-history-player.png") });
  results.saved_revision = revs[0];
  expect(errors).toEqual([]);
});

test("code: introduce repeat:-1 → save → the lint warning shows in Problems and inline at its line", async ({ page }) => {
  await openProject(page, CODE);
  await palette(page, "code editor", "toggle-code");
  await palette(page, "problems", "toggle-problems");
  await expect(page.getByTestId("panel-problems")).toBeVisible();
  await page.getByTestId("file-scenes/03-features.html").click();
  await expect(page.getByTestId("code-editor")).toHaveAttribute("data-path", "scenes/03-features.html");
  await expect(page.locator(".cm-content")).toContainText("__mosio.timeline(tl)");
  await expect(page.getByTestId("problem-row")).toHaveCount(0);

  await replaceInEditor(page, "    __mosio.timeline(tl);", "    tl.to('[data-mosio-id=\"features/shot1\"]', { x: 10, duration: 1, repeat:-1 }, 0);\n    __mosio.timeline(tl);");
  await page.evaluate(() => (document.querySelector('[data-testid="code-editor"]') as any).__cm.focus());
  await page.keyboard.press("Control+s");
  await expect(page.getByTestId("code-status")).toHaveText("Saved", { timeout: 60_000 });

  const saved = readFileSync(join(CODE, "scenes/03-features.html"), "utf8").split("\n");
  const line = saved.findIndex((l) => l.includes("repeat:-1")) + 1;
  expect(line).toBeGreaterThan(1);
  await expect(page.locator('[data-testid="problem-row"][data-code="W_GSAP_REPEAT_INFINITE"]').first()).toBeVisible({ timeout: 120_000 });
  const found = page.locator('[data-testid="problem-row"][data-code="W_GSAP_REPEAT_INFINITE"]').first();
  await expect(found).toHaveAttribute("data-file", "scenes/03-features.html");
  await expect(found).toHaveAttribute("data-line", String(line));
  await expect(found).toContainText("Fix:");
  await expect(found).toContainText("repeat");
  // inline: the editor drew the diagnostic on that same line
  await expect(page.getByTestId("code-editor")).toHaveAttribute("data-diagnostic-lines", new RegExp(`(^|,)${line}(,|$)`));
  await expect(page.locator(".cm-lintRange-warning").first()).toBeVisible();
  await page.screenshot({ path: join(SHOTS, "code-lint-inline.png") });
  results.lint_line = line;

  // a click on the problem jumps to its line
  await found.click();
  await expect(page.locator(".cm-activeLine")).toContainText("repeat:-1");
});

test("code: a change made outside the editor is reported as a conflict with Reload, never overwritten", async ({ page }) => {
  await openProject(page, CODE);
  await palette(page, "code editor", "toggle-code");
  await page.getByTestId("file-scenes/06-cta.html").click();
  await expect(page.getByTestId("code-editor")).toHaveAttribute("data-path", "scenes/06-cta.html");
  const cta = readFileSync(join(CODE, "scenes/06-cta.html"), "utf8");
  const text = /data-mosio-id="cta\/title">([^<]+)</.exec(cta)?.[1];
  expect(text, "the cta title text").toBeTruthy();
  await replaceInEditor(page, text!, "My edit");
  // an agent or another tool edits the same file in the project
  core("edit", CODE, "text", "--", "cta/title", "External edit");
  await page.getByTestId("code-save").click();
  await expect(page.getByTestId("code-failure")).toContainText("changed", { timeout: 60_000 });
  await expect(page.getByTestId("code-reload")).toBeVisible();
  expect(readFileSync(join(CODE, "scenes/06-cta.html"), "utf8")).toContain("External edit");
  await page.screenshot({ path: join(SHOTS, "code-conflict.png") });
  await page.getByTestId("code-reload").click();
  await expect(page.getByTestId("code-failure")).toHaveCount(0);
  await expect(page.locator(".cm-content")).toContainText("External edit");
  await expect(page.getByTestId("code-status")).toHaveText("Saved");
});

test("an older project with recipe.lock.json still opens and plays; there is no params form any more", async ({ page }) => {
  await openProject(page, PARAMS);
  expect(await player(page, "p.store.get().error")).toBeNull();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("params");
  await expect(page.getByText("Toggle params")).toHaveCount(0);
  await page.keyboard.press("Escape");
});
