/**
 * Studio Agent panel against the REAL Core (Studio host bridge) and a REAL `mosio-agent serve` with the deterministic
 * mock ACP agent, reached through the Studio host's agent proxy (see global-setup.ts). No mock runtime, no mock host.
 */
import { test, expect, type Page } from "@playwright/test";
import { readFileSync, mkdirSync } from "node:fs";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SCREENS = join(ROOT, "out/studio/agent-screens");
test.skip(!process.env.MOSIO_BIN, "MOSIO_BIN not set (needs the built Core)");
test.describe.configure({ mode: "serial" });
test.beforeAll(() => mkdirSync(SCREENS, { recursive: true }));

async function openProject(page: Page, dir: string) {
  await page.goto("/?agentProvider=mock&layout=classic");
  await expect(page.getByTestId("dashboard")).toBeVisible();
  await page.getByTestId("home-open-folder").click(); // the folder field lives in the "Open a folder" dialog
  await page.getByTestId("open-dir-input").fill(dir);
  await page.getByTestId("open-dir-submit").click();
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
  // the agent panel is opt-in: open it
  await page.keyboard.press("Control+Alt+a");
}
const revisions = (page: Page) => page.evaluate(() => (window as any).__studio.controller.state.project.revisions.length as number);

test("open project → instruction → proposal card → approve → new revision in History", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  const project = join(WS, "agent-project");
  await openProject(page, project);
  const panel = page.getByTestId("panel-agent");
  await expect(panel).toHaveAttribute("data-agent-host", "running", { timeout: 30_000 });
  const agent = page.getByTestId("agent-panel");
  await expect(agent).toBeVisible();
  const before = await revisions(page);
  expect(before).toBeGreaterThan(0);

  // the instruction streams a turn: tool activity, then a proposal with its diff
  await agent.getByLabel("Message the agent").fill('Change the kicker to "STUDIO TEST"');
  await agent.getByTestId("send").click();
  await expect(agent.getByTestId("user-turn")).toContainText("STUDIO TEST");
  const card = agent.getByTestId("revision-proposal");
  await expect(card).toHaveAttribute("data-status", "pending", { timeout: 60_000 });
  await expect(card).toContainText("STUDIO TEST");
  await agent.getByTestId("agent-turn").last().locator("button[aria-expanded]").first().click(); // the collapsed steps line
  await expect(agent.getByTestId("tool-call").first()).toBeVisible();
  await page.screenshot({ path: join(SCREENS, "agent-proposal.png") });
  expect(await revisions(page)).toBe(before); // nothing is applied before approval
  expect(readFileSync(join(project, "scenes/01-hook.html"), "utf8")).not.toContain("STUDIO TEST");

  // approve: the host applies exactly the reviewed digest, the Studio refreshes its history
  await card.getByRole("button", { name: "Approve" }).click();
  await expect(card).toHaveAttribute("data-status", "applied", { timeout: 60_000 });
  expect(readFileSync(join(project, "scenes/01-hook.html"), "utf8")).toContain("STUDIO TEST");
  await expect.poll(() => revisions(page), { timeout: 30_000 }).toBe(before + 1);
  await page.getByTestId("tab-history").click();
  await expect(page.getByTestId("history-list").locator('[data-testid^="revision-"]')).toHaveCount(before + 1);
  await page.screenshot({ path: join(SCREENS, "agent-approved-history.png") });

  // "Open in History" on the applied card shows the revision in Review
  await card.getByRole("button", { name: "Open in History" }).click();
  await expect(page.getByTestId("tab-history")).toHaveAttribute("aria-selected", "true");

  // the Player contact sheet: "Looked at N frames"
  await page.keyboard.press("Control+Shift+1").catch(() => undefined);
  await page.getByTestId("agent-contact-sheet-open").click();
  await expect(page.getByTestId("agent-contact-sheet-img")).toBeVisible({ timeout: 60_000 });
  await expect(page.getByTestId("agent-frames-label")).toContainText(/Looked at \d+ frames?/);
  await page.screenshot({ path: join(SCREENS, "agent-contact-sheet.png") });
  expect(errors).toEqual([]);
});

test("a project the running host does not serve shows the labelled not-running state", async ({ page }) => {
  await openProject(page, join(WS, "other-project"));
  const down = page.getByTestId("agent-host-down");
  await expect(down).toBeVisible({ timeout: 30_000 });
  await expect(down).toContainText("Agent host serves another project");
  await expect(page.getByTestId("agent-host-command")).toContainText("mosio-agent serve");
  await expect(page.getByTestId("agent-host-command")).toContainText("other-project");
  await expect(page.getByTestId("agent-panel")).toHaveCount(0);
  await page.screenshot({ path: join(SCREENS, "agent-host-down.png") });
});
