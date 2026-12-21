/**
 * Review notes in the Studio against the REAL Core (Studio host → SDK bridge → `mosio notes …`), full Chromium.
 * Flow: open a project → Review → pause at 2.0 s → draw a box on the frame → comment → the note appears in the Notes
 * panel with its capture and a marker on the timeline ruler → an agent (the Core CLI, as `agent:e2e`) replies and
 * resolves it → the Studio shows it resolved, with the reply and the resolving revision.
 */
import { test, expect, type Page } from "@playwright/test";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SCREENS = join(ROOT, "out/studio/screens");
const P = join(WS, "notes-fixtures", "w3-notes");

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
test.describe.configure({ mode: "serial" });

const core = (...args: string[]) => JSON.parse(execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), ...args], { encoding: "utf8", env: process.env })) as any;

test.beforeAll(() => {
  mkdirSync(SCREENS, { recursive: true });
  rmSync(P, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  mkdirSync(join(WS, "notes-fixtures"), { recursive: true });
  cpSync(join(ROOT, "fixtures/w3-promo"), P, { recursive: true });
  // two Core revisions so Review has a real comparison
  core("commit", P, "--message=base");
  core("edit", P, "text", "--", "hook/title", "Smarter videos, zero waiting.");
  core("commit", P, "--message=sharper hook");
});

async function waitReady(page: Page) {
  await page.waitForFunction(() => (window as any).__studio?.player?.store.get().status === "ready", null, { timeout: 120_000 });
}
const compare = (page: Page, expr: string) => page.evaluate(`(() => { const c = window.__studioCompare; return ${expr}; })()`);

test("review notes: draw a box at 2.0 s, comment, see it with a marker, an agent resolves it through the CLI, the Studio shows it resolved", async ({ page }) => {
  test.setTimeout(600_000);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));

  await page.goto("/?create&layout=classic");
  await page.getByTestId("home-open-folder").click();
  await page.getByTestId("open-dir-input").fill(P);
  await page.getByTestId("open-dir-submit").click();
  await waitReady(page);

  // Review: the real revision comparison and the Notes panel
  await page.keyboard.press("Control+Shift+2");
  await expect(page.getByTestId("studio")).toHaveAttribute("data-mode", "review");
  await expect(page.getByTestId("compare-view")).toBeVisible();
  await expect(page.getByTestId("panel-notes")).toBeVisible();
  await expect(page.getByTestId("notes-empty")).toBeVisible({ timeout: 60_000 });
  await page.waitForFunction(() => { const c = (window as any).__studioCompare; return c && c.a.store.get().status === "ready" && c.b.store.get().status === "ready"; }, null, { timeout: 120_000 });
  await expect(page.getByTestId("notes-layer")).toBeVisible();

  // an audio clip click selects just that sound and seeks to it; it never opens a note range (that is the Catatan lane's)
  const clip = page.locator('[data-testid^="audio-clip-"]').first();
  if (await clip.count()) {
    await clip.click();
    await expect(clip).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByTestId("range-draft")).toHaveCount(0);
    await page.screenshot({ path: join(SCREENS, "notes-audio-select.png") });
  }

  // pause on 2.0 s (frame 60) of the video
  await page.evaluate(() => (window as any).__studioCompare.seek(60));
  await expect.poll(() => compare(page, "[c.a.presented.get(), c.b.presented.get()]"), { timeout: 60_000 }).toEqual([60, 60]);
  const title = ((await compare(page, "c.b.boxes()")) as any[]).find((b: any) => b.id === "hook/title");
  expect(title, "hook/title box at 2.0 s").toBeTruthy();
  const toClient = (x: number, y: number) =>
    page.evaluate(([x, y]) => {
      const p = (window as any).__studioCompare.b;
      const vp = p.viewport;
      const r = p.root.getBoundingClientRect();
      return { x: r.left + vp.offsetX + (x as number) * vp.scale, y: r.top + vp.offsetY + (y as number) * vp.scale };
    }, [x, y] as const);

  // draw a box around the title
  await page.getByTestId("notes-tool-box").click();
  await expect(page.getByTestId("notes-layer")).toHaveAttribute("data-note-tool", "box");
  await expect(page.getByTestId("notes-surface")).toBeVisible();
  const r = title.rect;
  const a = await toClient(r.x - 8, r.y - 8);
  const b = await toClient(r.x + r.width + 8, r.y + r.height + 8);
  await page.mouse.move(a.x, a.y);
  await page.mouse.down();
  await page.mouse.move((a.x + b.x) / 2, (a.y + b.y) / 2, { steps: 5 });
  await page.mouse.move(b.x, b.y, { steps: 5 });
  await page.mouse.up();
  await expect(page.getByTestId("note-draft")).toBeVisible();
  await page.screenshot({ path: join(SCREENS, "notes-draft.png") });

  // comment and save: the Core captures the frame with the box drawn on it
  await page.getByTestId("note-text").fill("Make the title bigger and keep it on screen longer");
  await page.getByTestId("note-text").press("Enter"); // Enter adds the note
  await expect(page.getByTestId("note-card-n1")).toBeVisible({ timeout: 120_000 });
  await expect(page.getByTestId("note-status-n1")).toHaveText("Open");
  await expect(page.getByTestId("note-text-n1")).toContainText("Make the title bigger");
  // the note is written at once; its capture (and so the element) is attached later, when the Core has shot the frame
  await expect(page.getByTestId("note-element-n1")).toHaveText("hook/title", { timeout: 60_000 });
  await expect(page.getByTestId("notes-counts")).toContainText("1 open");
  await expect(page.getByTestId("note-pin-n1")).toBeVisible();
  // the marker on the timeline ruler, and the capture thumbnail from the Core
  await expect(page.getByTestId("note-marker-n1")).toBeVisible({ timeout: 30_000 });
  await expect(page.getByTestId("note-marker-n1")).toHaveAttribute("data-status", "open");
  await expect.poll(() => page.getByTestId("note-capture-n1").evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth), { timeout: 30_000 }).toBeGreaterThan(300);
  await page.screenshot({ path: join(SCREENS, "notes-review.png") });

  // what the agent would read: the note on disk, with the frame, the region, the element, the capture and a revision
  const listed = core("notes", "list", P, "--status=open");
  expect(listed.counts.open).toBe(1);
  const shown = core("notes", "show", P, "n1");
  expect(shown.note).toMatchObject({ id: "n1", status: "open", time: { frame: 60, time_s: 2 }, scene: { id: "hook" }, element: { id: "hook/title" }, author: { kind: "human", id: "studio" } });
  expect(shown.note.shape.kind).toBe("box");
  expect(shown.note.element.at).toMatch(/^scenes\/01-hook\.html:\d+$/);
  const capture = join(P, shown.note.capture.path);
  expect(existsSync(capture) && statSync(capture).size).toBeGreaterThan(5000);
  expect(readFileSync(capture).subarray(1, 4).toString()).toBe("PNG");
  expect(core("log", P).revisions.at(-1).message).toBe("notes: add n1");

  // the agent acts (an edit and its revision), replies and resolves, all through the CLI
  core("edit", P, "text", "--", "hook/title", "Smarter videos, zero waiting. Bigger.");
  const fix = core("commit", P, "--message=bigger title", "--author=agent:e2e").revision as string;
  core("notes", "reply", P, "n1", "--text=Making the title bigger", "--author=agent:e2e");
  core("notes", "resolve", P, "n1", `--revision=${fix}`, "--text=Done in the bigger title revision", "--author=agent:e2e");

  // the Studio picks it up without a reload: the reply, the status, the marker and the resolving revision
  await page.getByTestId("notes-filter-all").click(); // the list shows open notes by default; closed ones are under All
  await expect(page.getByTestId("note-status-n1")).toHaveText("Resolved", { timeout: 60_000 });
  await expect(page.getByTestId("note-reply-n1-r1")).toContainText("Making the title bigger");
  await expect(page.getByTestId("note-reply-n1-r1")).toHaveAttribute("data-author", "agent");
  await expect(page.getByTestId("note-resolution-n1")).toContainText(fix.slice(0, 7));
  await expect(page.getByTestId("note-marker-n1")).toHaveAttribute("data-status", "resolved");
  await expect(page.getByTestId("notes-counts")).toContainText("0 open");
  await page.screenshot({ path: join(SCREENS, "notes-resolved.png") });
  expect(errors).toEqual([]);

  // the human can reply and close from the panel too. The agent's commit changed what Review compares: wait for the
  // new comparison, pause on 2.0 s again, and mark a point
  // (the Viewer remounts the comparison when the Studio learns of the agent's revision: seeking the OLD comparison and
  // marking a point on it loses both, so wait for the comparison whose B side is the agent's revision)
  await page.waitForFunction((rev) => { const c = (window as any).__studioCompare; return c && c.store.get().b === rev && c.a.store.get().status === "ready" && c.b.store.get().status === "ready"; }, fix, { timeout: 120_000 });
  await page.evaluate(() => (window as any).__studioCompare.seek(60));
  await expect.poll(() => compare(page, "[c.a.presented.get(), c.b.presented.get()]"), { timeout: 60_000 }).toEqual([60, 60]);
  await page.getByTestId("notes-tool-point").click();
  const c = await toClient(r.x + 20, r.y + r.height + 40);
  await page.mouse.click(c.x, c.y);
  await page.getByTestId("note-text").fill("Check the spacing here");
  await page.getByTestId("note-text").press("Enter"); // Enter adds the note
  await expect(page.getByTestId("note-card-n2")).toBeVisible({ timeout: 120_000 });
  await page.getByTestId("note-reply-n2").click(); // opens a one-line reply
  await page.getByTestId("note-reply-input-n2").fill("Spacing is intentional");
  await page.getByTestId("note-reply-input-n2").press("Enter");
  await expect(page.getByTestId("note-reply-n2-r1")).toContainText("Spacing is intentional");
  await page.getByTestId("note-wontfix-n2").click();
  await expect(page.getByTestId("note-status-n2")).toHaveText("Won't fix", { timeout: 60_000 });
  expect(core("notes", "show", P, "n2").note).toMatchObject({ status: "wont-fix", author: { kind: "human", id: "studio" } });
  writeFileSync(join(ROOT, "out/studio/notes-e2e.json"), JSON.stringify({ note: shown.note, fix, notes: core("notes", "list", P).counts }, null, 2));
});
