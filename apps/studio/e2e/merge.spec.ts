/**
 * Merging a take in the Studio against the REAL Core (Studio host → `mosio take list` / `mosio merge`), full Chromium.
 * Flow: a project with two takes that moved on from the current one → "Merge take" on the take that touched another
 * element merges at once and the project refreshes → "Merge take" on the take that changed the same title opens the
 * conflict view with its three panes → answered, applied, the file holds the chosen text and the history has the merge.
 */
import { test, expect, type Page } from "@playwright/test";
import { cpSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const P = join(WS, "merge-fixtures", "w3-merge");
const HOOK = join(P, "scenes/01-hook.html");
const PRODUCT = join(P, "scenes/02-product.html");
const KEY = "scenes/01-hook.html#hook/title.text";

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
test.describe.configure({ mode: "serial" });

const core = (...args: string[]) => {
  try {
    return JSON.parse(execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), ...args], { encoding: "utf8", env: process.env })) as any;
  } catch (e) {
    throw new Error(`mosio ${args.slice(0, 2).join(" ")} failed: ${String((e as any).stdout ?? "")}${String((e as any).stderr ?? "")}`);
  }
};

test.beforeAll(() => {
  rmSync(P, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  mkdirSync(join(WS, "merge-fixtures"), { recursive: true });
  cpSync(join(ROOT, "fixtures/w3-promo"), P, { recursive: true });
  core("commit", P, "--message=base");
  core("take", "new", P, "clean-take");
  core("take", "new", P, "conflict-take");
  core("take", "switch", P, "clean-take");
  core("edit", P, "text", "--", "product/title", "Theirs product title");
  core("commit", P, "--message=product title");
  core("take", "switch", P, "conflict-take");
  core("edit", P, "text", "--", "hook/title", "Theirs hook title");
  core("commit", P, "--message=hook title (theirs)");
  core("take", "switch", P, "main");
  core("edit", P, "text", "--", "hook/title", "Ours hook title");
  core("commit", P, "--message=hook title (ours)");
});

async function waitReady(page: Page) {
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
}

test("merge take: a clean one merges at once; a conflicting one opens the conflict view and is resolved", async ({ page }) => {
  test.setTimeout(600_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));

  await page.goto("/?create&layout=classic");
  await page.getByTestId("home-open-folder").click();
  await page.getByTestId("open-dir-input").fill(P);
  await page.getByTestId("open-dir-submit").click();
  await waitReady(page);

  // the takes are listed; the current one has no merge button
  await expect(page.getByTestId("nav-takes")).toBeVisible({ timeout: 60_000 });
  await expect(page.getByTestId("take-main")).toContainText("current");
  await expect(page.getByTestId("merge-take-main")).toHaveCount(0);

  // clean: the other take touched another element, so it merges without a dialog and the project moves on
  const before = core("log", P).revisions?.length ?? null;
  await page.getByTestId("merge-take-clean-take").click();
  await expect.poll(() => readFileSync(PRODUCT, "utf8"), { timeout: 60_000 }).toContain("Theirs product title");
  await expect(page.getByTestId("conflict-view")).toHaveCount(0);
  expect(readFileSync(HOOK, "utf8")).toContain("Ours hook title");
  // the merge writes the working tree before it records the revision, so wait for the log too
  if (before !== null) await expect.poll(() => core("log", P).revisions.length, { timeout: 30_000 }).toBeGreaterThan(before);

  // conflict: both changed hook/title
  await page.getByTestId("merge-take-conflict-take").click();
  const view = page.getByTestId("conflict-view");
  await expect(view).toBeVisible({ timeout: 60_000 });
  const block = page.getByTestId(`conflict-${KEY}`);
  await expect(block).toBeVisible();
  await expect(block.getByTestId("pane-base")).toBeVisible();
  await expect(block.getByTestId("pane-ours")).toContainText("Ours hook title");
  await expect(block.getByTestId("pane-theirs")).toContainText("Theirs hook title");
  await expect(page.getByTestId("conflict-apply")).toBeDisabled();

  // the shortcut answers everything, one conflict can still be changed
  await page.getByTestId("resolve-all-ours").click();
  await expect(page.getByTestId("conflict-apply")).toBeEnabled();
  await page.getByTestId(`choose-edit-${KEY}`).check();
  await page.getByTestId(`edit-value-${KEY}`).fill("Merged hook title");
  await page.getByTestId("conflict-apply").click();

  await expect(view).toHaveCount(0, { timeout: 60_000 });
  const hook = readFileSync(HOOK, "utf8");
  expect(hook).toContain("Merged hook title");
  expect(hook).not.toMatch(/<<<<<<<|>>>>>>>/);
  expect(errors).toEqual([]);
});
