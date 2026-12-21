import { expect, test } from "@playwright/test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const shots = resolve(import.meta.dirname, "../../docs/agent/screens");
const live = () => JSON.parse(readFileSync(resolve(import.meta.dirname, "../../test-results-agent-host.json"), "utf8")) as { token: string; project: string; url: string };

test.describe("production showcase (deterministic host)", () => {
  test("Direct: refinement options with context chips", async ({ page }) => {
    await page.goto("http://127.0.0.1:5181/?flow=direct&step=30");
    const panel = page.getByTestId("agent-panel");
    await expect(panel.getByTestId("artifact-scene-alternatives")).toBeVisible();
    await expect(panel.getByTestId("user-turn")).toContainText("caption-02 · 09:12 · 1 box");
    await expect(panel.getByTestId("agent-status")).toHaveText("Your turn");
    await expect(panel.getByRole("button", { name: "Apply A" })).toBeVisible();
    await expect(panel.getByRole("button", { name: "Preview in player" })).toBeVisible();
    await expect(panel.getByRole("button", { name: "Collapse agent panel" })).toBeVisible();
    await panel.screenshot({ path: `${shots}/direct-agent-panel.png` });
    await page.screenshot({ path: `${shots}/direct-showcase.png` });
  });

  test("Review: pending changes, approve, revert", async ({ page }) => {
    await page.goto("http://127.0.0.1:5181/?flow=review&step=30");
    const panel = page.getByTestId("agent-panel");
    const card = panel.getByTestId("revision-proposal");
    await expect(card).toHaveAttribute("data-status", "pending");
    await expect(panel.getByTestId("agent-status")).toHaveText("In review");
    await expect(card.getByRole("button", { name: "Open in History" })).toBeVisible();
    await expect(panel.getByText("Kecilkan grafik 4%")).toBeVisible();
    await panel.screenshot({ path: `${shots}/review-agent-panel.png` });
    await card.getByRole("button", { name: "Approve" }).click();
    await expect(card).toHaveAttribute("data-status", "applied");
    await card.getByRole("button", { name: "Revert" }).click();
    await expect(card).toHaveAttribute("data-status", "reverted");
  });

  test("Storyboard: approval row, asset choice and editable board", async ({ page }) => {
    await page.goto("http://127.0.0.1:5181/?flow=storyboard&step=30");
    const panel = page.getByTestId("agent-panel");
    await expect(panel.getByTestId("artifact-storyboard")).toBeVisible();
    await expect(panel.getByTestId("artifact-scene-alternatives")).toContainText("Hero shot for beat 03");
    await expect(panel.getByTestId("composer-chips")).toContainText("Beat 04 · comment");
    await panel.screenshot({ path: `${shots}/storyboard-agent-panel.png` });
    const board = page.getByTestId("storyboard-board");
    await board.getByLabel("Frame 1 title").fill("Hook (edited)");
    await board.getByRole("button", { name: "Save version" }).click();
    await expect(board).toContainText("v2 · edited by you");
    await board.getByRole("button", { name: "Approve" }).click();
    await expect(panel.getByTestId("artifact-storyboard")).toHaveAttribute("data-status", "approved");
    await page.screenshot({ path: `${shots}/storyboard-showcase.png` });
  });

  test("keyboard: Enter sends, Stop cancels a running turn", async ({ page }) => {
    await page.goto("http://127.0.0.1:5181/?flow=direct&step=400");
    const panel = page.getByTestId("agent-panel");
    await expect(panel.getByTestId("stop")).toBeVisible();
    await panel.getByTestId("stop").click();
    await expect(panel.locator('[data-testid="agent-turn"][data-stop="cancelled"]')).toBeVisible();
    await panel.getByLabel("Message the agent").fill("hello there");
    await panel.getByLabel("Message the agent").press("Enter");
    await expect(panel.getByTestId("user-turn").last()).toContainText("hello there");
  });
});

test.describe("playground against a real Agent Host + Core + mock ACP agent", () => {
  test("prompt → MCP tools → proposal → approve writes the project; journal and ACP traffic visible", async ({ page, request }) => {
    const h = live();
    await page.goto(`${h.url}/?token=${h.token}`);
    const panel = page.getByTestId("agent-panel");
    await expect(panel).toBeVisible();
    await panel.getByLabel("Message the agent").fill('Change the kicker to "BROWSER TEST"');
    await panel.getByTestId("send").click();
    const card = panel.getByTestId("revision-proposal");
    await expect(card).toHaveAttribute("data-status", "pending", { timeout: 30_000 });
    await expect(card).toContainText("BROWSER TEST");
    await expect(page.getByTestId("event-count")).toContainText(/\d+ events/);
    await page.screenshot({ path: `${shots}/playground-live.png` });
    await card.getByRole("button", { name: "Approve" }).click();
    await expect(card).toHaveAttribute("data-status", "applied");
    expect(readFileSync(resolve(h.project, "scenes/01-hook.html"), "utf8")).toContain("BROWSER TEST");
    await page.getByRole("button", { name: "protocol" }).click();
    await expect(page.getByTestId("protocol-log")).toContainText("initialize");
    await page.getByRole("button", { name: "tools" }).click();
    await expect(page.getByTestId("tools")).toContainText("propose_project_patch");
    // the API refuses a foreign origin even with the token
    const r = await request.get(`${h.url}/api/sessions`, { headers: { Authorization: `Bearer ${h.token}`, Origin: "https://evil.example" } });
    expect(r.status()).toBe(403);
  });

  test("an injected script is listed and flagged before approval", async ({ page }) => {
    const h = live();
    await page.goto(`${h.url}/?token=${h.token}`);
    const panel = page.getByTestId("agent-panel");
    // Own session: the injected script must not leak into the other tests' workspace.
    await page.getByRole("button", { name: "New mock session" }).click();
    await expect(panel.getByTestId("user-turn")).toHaveCount(0);
    await panel.getByLabel("Message the agent").fill("inject");
    await panel.getByTestId("send").click();
    const card = panel.getByTestId("revision-proposal").last();
    await expect(card).toHaveAttribute("data-status", "pending", { timeout: 30_000 });
    const file = card.getByTestId("proposal-file").filter({ hasText: "scenes/01-hook.html" });
    await expect(file).toHaveAttribute("data-code", "1");
    await expect(file.getByTestId("proposal-flag").filter({ hasText: "script" })).toBeVisible();
    await expect(card.getByTestId("proposal-risk")).toBeVisible();
    await file.locator("summary").click();
    await expect(file.locator("pre")).toContainText("<script");
    await panel.screenshot({ path: `${shots}/flagged-proposal.png` });
    await card.getByRole("button", { name: "Discard run" }).click();
    await expect(card).toHaveAttribute("data-status", "rejected");
  });

  test("permission flow from a real host: approve an agent apply", async ({ page }) => {
    const h = live();
    await page.goto(`${h.url}/?token=${h.token}`);
    const panel = page.getByTestId("agent-panel");
    await panel.getByLabel("Message the agent").fill('apply "APPROVED IN BROWSER"');
    await panel.getByTestId("send").click();
    const req = panel.getByTestId("permission-request").last();
    await expect(req).toHaveAttribute("data-outcome", "open", { timeout: 30_000 });
    await expect(panel.getByTestId("agent-status")).toHaveText("Needs approval");
    await expect(req.getByRole("button", { name: "Always allow in this session" })).toHaveCount(0);
    await panel.screenshot({ path: `${shots}/permission-agent-panel.png` });
    await req.getByRole("button", { name: "Allow once" }).click();
    await expect(req).toHaveAttribute("data-outcome", "allowed");
    await expect.poll(() => readFileSync(resolve(h.project, "scenes/01-hook.html"), "utf8")).toContain("APPROVED IN BROWSER");
  });
});
