/**
 * Studio media timeline against the REAL Core (Studio host → SDK `local` runtime → mosio CLI), on the hybrid demo
 * (footage, graphics, a 3D sequence, voice-over, music, captions).
 *
 * Flow: open nm-hybrid-demo → the timeline shows its tracks (filmstrips, waveforms, captions) → select a clip → the
 * inspector shows it → trim the clip by dragging its head → the edit is a new Core revision (timeline tag, History,
 * mosio.json) → play the clip's proxy in the Player and go back → render the edited project. Plus: the mock runtime
 * labels the timeline as read-only instead of simulating native media.
 */
import { test, expect, type Page } from "@playwright/test";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../../..");
const BIN = process.env.MOSIO_BIN;
const WS = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
const SCREENS = join(ROOT, "out/studio/screens");
const DEMO = join(WS, "media-fixtures", "nm-hybrid-demo");

test.skip(!BIN, "MOSIO_BIN not set (needs the built Core)");
test.skip(!existsSync(join(ROOT, "fixtures/nm-hybrid-demo/assets/phone.mp4")), "native media fixtures not generated (scripts/nm-ci.sh fixtures)");
test.describe.configure({ mode: "serial" });

const core = (...args: string[]) => execFileSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), ...args], { encoding: "utf8", env: process.env });
const manifest = () => JSON.parse(readFileSync(join(DEMO, "mosio.json"), "utf8"));
const clipOf = (id: string) => manifest().tracks.flatMap((t: any) => t.clips).find((c: any) => c.id === id);

test.beforeAll(() => {
  mkdirSync(SCREENS, { recursive: true });
  rmSync(join(WS, "media-fixtures"), { recursive: true, force: true });
  mkdirSync(join(WS, "media-fixtures"), { recursive: true });
  cpSync(join(ROOT, "fixtures/nm-hybrid-demo"), DEMO, { recursive: true });
  core("commit", DEMO, "--message=base");
});

const errorsOf = (page: Page) => {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  return errors;
};
const state = (page: Page, expr: string) => page.evaluate(`(() => { const s = window.__studio; return ${expr}; })()`);

async function openDemo(page: Page) {
  await page.goto("/?create&layout=classic");
  await expect(page.getByTestId("dashboard")).toBeVisible();
  await page.getByTestId("home-open-folder").click();
  await page.getByTestId("open-dir-input").fill(DEMO);
  await page.getByTestId("open-dir-submit").click();
  await expect(page.getByTestId("project-switcher")).toContainText("nm-hybrid-demo", { timeout: 120_000 });
}

test("timeline on the real Core: tracks → select → trim → revision → proxy → render", async ({ page }) => {
  test.setTimeout(900_000);
  const errors = errorsOf(page);
  await openDemo(page);
  await expect(page.getByTestId("runtime-tag")).toContainText("Local Core");

  // tracks and clips from media.manifest / media.assets; derivatives from media.filmstrip / media.waveform / media.cues
  const tl = page.getByTestId("studio-media-timeline");
  await expect(tl).toBeVisible({ timeout: 120_000 });
  await expect(page.getByTestId("slot-placeholder-timeline")).toHaveCount(0);
  for (const t of ["footage", "gfx", "render3d", "vo", "music", "cc:cc"]) await expect(page.getByTestId(`track-${t}`)).toBeVisible({ timeout: 60_000 });
  for (const c of ["phone", "cam", "cam-slow", "lower", "cube", "voiceover", "bed"]) await expect(page.getByTestId(`clip-${c}`)).toBeVisible();
  await expect(page.getByTestId("filmstrip-phone")).toBeVisible({ timeout: 120_000 });
  await expect(page.getByTestId("waveform-voiceover")).toBeVisible({ timeout: 120_000 });
  await expect(page.getByTestId("plan-summary")).toContainText("to render", { timeout: 120_000 });
  await page.screenshot({ path: join(SCREENS, "timeline-loaded.png") });

  // selection → inspector (the Core clip, not a copy)
  await page.getByTestId("clip-cam").click({ position: { x: 60, y: 16 } });
  await expect(page.getByTestId("inspector-media-clip")).toHaveAttribute("data-clip", "cam");

  // trim the head of `cam` by dragging: media.edit trim through the write lock → a new Core revision
  const before = clipOf("cam");
  const revsBefore = (await state(page, "s.controller.state.project.revisions.length")) as number;
  const head = page.getByTestId("trim-head-cam");
  const b = (await head.boundingBox())!;
  await page.mouse.move(b.x + 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + 40, b.y + b.height / 2, { steps: 5 });
  await expect(page.getByTestId("drag-feedback")).toContainText("trim head");
  await page.mouse.up();
  const tag = page.getByTestId("timeline-last-revision");
  await expect(tag).toBeVisible({ timeout: 120_000 });
  const shortId = ((await tag.textContent()) ?? "").replace("Revision", "").trim();
  expect(shortId).toMatch(/^[0-9a-f]{8}$/);
  const after = clipOf("cam");
  expect(after.frames).toBeLessThan(before.frames);
  expect(after.start).toBeGreaterThan(before.start);
  // the Studio projection follows: HEAD is the edit's revision and History lists it
  await expect.poll(() => state(page, "s.controller.state.project.revisions.length"), { timeout: 60_000 }).toBeGreaterThan(revsBefore);
  expect(((await state(page, "s.controller.state.project.revisions[0].id")) as string).startsWith(shortId)).toBe(true);
  await expect(page.getByTestId("inspector-media-revision")).toContainText(shortId);
  await page.getByTestId("tab-history").click();
  await expect(page.getByTestId("history-list")).toContainText(shortId.slice(0, 7));
  await page.getByTestId("tab-props").click();
  await page.screenshot({ path: join(SCREENS, "timeline-trimmed.png") });

  // proxy playback of the selected footage clip in the Player (preview.media {role: proxy, path})
  await page.getByTestId("clip-phone").click({ position: { x: 60, y: 16 } });
  await page.getByTestId("timeline-proxy").click();
  await expect.poll(() => state(page, "s.player.store.get().provider"), { timeout: 180_000 }).toBe("media-proxy");
  await expect.poll(() => state(page, "s.player.store.get().status"), { timeout: 180_000 }).toBe("ready");
  await page.getByTestId("timeline-proxy").click();
  await expect.poll(() => state(page, "s.player.store.get().provider"), { timeout: 60_000 }).toBe("live-html");

  // render the edited project through the Studio (render.start → progress → succeeded)
  await page.keyboard.press("Control+Shift+e");
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", /queued|running/, { timeout: 60_000 });
  await expect(page.getByTestId("render-active-state")).toHaveAttribute("data-state", "succeeded", { timeout: 720_000 });
  await expect(page.getByTestId("render-output")).toBeVisible();
  await page.screenshot({ path: join(SCREENS, "timeline-rendered.png") });
  expect(errors).toEqual([]);
});

test("mock runtime: the timeline says native media is not simulated", async ({ page }) => {
  await page.goto("/?runtime=mock&layout=classic");
  await expect(page.getByTestId("runtime-tag")).toContainText("Mock runtime", { timeout: 60_000 });
  await expect(page.getByTestId("slot-placeholder-timeline")).toContainText("Mock runtime");
  await expect(page.getByTestId("panel-timeline")).toContainText("native media is not simulated");
  await expect(page.getByTestId("studio-media-timeline")).toHaveCount(0);
});
