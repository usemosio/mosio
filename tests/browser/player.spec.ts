import { test, expect } from "@playwright/test";
import { AgentContextSelection } from "../../packages/protocol/src/index.ts";
import { openApp, frame, presented, seekAndWait, state, toClient } from "./helpers.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
test.describe("React playground · live HTML provider (mock runtime)", () => {
  test("loads, plays, steps frame-accurately, loops a range", async ({ page }) => {
    const errors = await openApp(page);
    expect((await state(page)).totalFrames).toBe(450);
    await seekAndWait(page, 200);
    await page.getByRole("button", { name: "Next frame" }).click();
    await expect.poll(() => presented(page)).toBe(201);
    await page.getByRole("button", { name: "Previous frame" }).click();
    await page.getByRole("button", { name: "Previous frame" }).click();
    await expect.poll(() => presented(page)).toBe(199);
    await expect(page.getByTestId("timecode")).toHaveText("00:00:06:19");
    // playback advances
    await page.getByTestId("play").click();
    await page.waitForTimeout(800);
    await page.getByTestId("play").click();
    const f = await frame(page);
    expect(f).toBeGreaterThan(205);
    // loop inside a range
    await page.evaluate(() => { const p = (window as any).__mosio.player; p.setRange({ start: 30, end: 45 }); p.setLoop(true); p.seek(30); p.play(); });
    await page.waitForTimeout(1500);
    const looped = await page.evaluate(() => { const p = (window as any).__mosio.player; const f = p.frame.get(); p.pause(); return f; });
    expect(looped).toBeGreaterThanOrEqual(30);
    expect(looped).toBeLessThan(45);
    expect(errors).toEqual([]);
  });

  test("element selection maps to data-mosio-id + source file, invariant under zoom/pan", async ({ page }) => {
    await openApp(page);
    await seekAndWait(page, 260); // kompresor scene, caption fully revealed
    const boxes = await page.evaluate(() => (window as any).__mosio.player.boxes());
    const cap = boxes.find((b: any) => b.id === "kompresor/caption-02");
    expect(cap).toBeTruthy();
    // scan the caption's middle row for a glyph/highlight hit
    const hitAt = async () => {
      for (let i = 1; i < 20; i++) {
        const cx = cap.rect.x + (cap.rect.width * i) / 20;
        const cy = cap.rect.y + 40;
        const c = await toClient(page, cx, cy);
        await page.mouse.click(c.x, c.y);
        await page.waitForTimeout(150);
        const s = await state(page);
        if (s.selection?.pick.element_id) return { s, cx, cy };
      }
      throw new Error("no element hit on caption");
    };
    const { s, cx, cy } = await hitAt();
    expect(s.selection.pick).toMatchObject({ element_id: "kompresor/caption-02", mapping: "element", source_reference: { file: "scenes/kompresor.html", confidence: "attribute" } });
    await expect(page.getByTestId("selection-outline")).toBeVisible();
    const rectBefore = s.selection.pick.rect;
    // zoom in around a point and pan, then pick the same composition point again
    await page.evaluate(() => { const p = (window as any).__mosio.player; p.zoomBy(2.5, 300, 300); p.panTo(-120, -900); });
    const c2 = await toClient(page, cx, cy);
    await page.mouse.click(c2.x, c2.y);
    await page.waitForTimeout(150);
    const s2 = await state(page);
    expect(s2.viewport.scale).toBeGreaterThan(s.viewport.scale * 2);
    expect(s2.selection.pick.element_id).toBe("kompresor/caption-02");
    expect(s2.selection.pick.rect).toEqual(rectBefore); // composition-space geometry unchanged
    // the overlay follows the new transform
    const ol = await page.getByTestId("selection-outline").boundingBox();
    const exp = await toClient(page, rectBefore.x, rectBefore.y);
    expect(Math.abs(ol!.x - exp.x)).toBeLessThan(2);
  });

  test("annotations (pin, box, freehand) are stored in composition px and produce a valid agent payload", async ({ page }) => {
    await openApp(page);
    await seekAndWait(page, 282);
    await page.keyboard.press("p");
    const a = await toClient(page, 900, 1200);
    await page.mouse.click(a.x, a.y);
    await expect(page.getByTestId("pin-marker")).toHaveCount(1);
    await page.getByLabel("Annotation note").fill("Ketutup caption & tombol Reels.");
    await page.getByLabel("Annotation note").blur();
    await page.keyboard.press("b");
    const b1 = await toClient(page, 40, 1500);
    const b2 = await toClient(page, 1040, 1900);
    await page.mouse.move(b1.x, b1.y); await page.mouse.down(); await page.mouse.move(b2.x, b2.y, { steps: 6 }); await page.mouse.up();
    await page.keyboard.press("d");
    const d1 = await toClient(page, 100, 400);
    await page.mouse.move(d1.x, d1.y); await page.mouse.down();
    for (let i = 1; i <= 10; i++) { const q = await toClient(page, 100 + i * 40, 400 + (i % 2) * 60); await page.mouse.move(q.x, q.y); }
    await page.mouse.up();
    // annotations commit after an async element pick over the MessagePort
    await expect.poll(async () => (await state(page)).annotations.map((x: any) => x.shape.kind)).toEqual(["point", "rect", "freehand"]);
    const s = await state(page);
    const pin = s.annotations[0];
    expect(Math.abs(pin.shape.at.x - 900)).toBeLessThan(2);
    expect(Math.abs(pin.shape.at.y - 1200)).toBeLessThan(2);
    expect(pin.note).toBe("Ketutup caption & tombol Reels.");
    const rect = s.annotations[1].shape.rect;
    expect(Math.abs(rect.x - 40)).toBeLessThan(2);
    expect(Math.abs(rect.width - 1000)).toBeLessThan(3);
    // payload for the rect annotation with a time range
    await page.getByTestId("set-range").click();
    const payload = await page.evaluate((id) => (window as any).__mosio.player.interaction.context("Naikkan caption", { annotationId: id }), s.annotations[1].id);
    const v = AgentContextSelection.safeParse(payload);
    expect(v.success, JSON.stringify(v.success ? "" : v.error.issues)).toBe(true);
    expect(payload).toMatchObject({ schema: "mosio.selection/1", project_id: "mock:ac-16c", frame: 282, composition_id: "kompresor", scene_frame: 162, time_range: { start: 237, end: 327 }, preview: { provider: "live-html", exact: false } });
    expect(payload.annotation.shape.kind).toBe("rect");
    // the pin annotation's payload through the UI button
    await page.getByTestId("build-context").click();
    const shown = JSON.parse((await page.getByTestId("context-payload").textContent())!);
    expect(AgentContextSelection.safeParse(shown).success).toBe(true);
  });

  test("opaque canvas composition falls back to coordinates, never invents an element id", async ({ page }) => {
    await openApp(page, "?project=mock:opaque-canvas");
    await seekAndWait(page, 40);
    const c = await toClient(page, 540, 540);
    await page.mouse.click(c.x, c.y);
    await expect.poll(async () => (await state(page)).selection?.pick ?? null).toMatchObject({ element_id: null, mapping: "coordinates", source_reference: null, tag: "canvas" });
    const payload = await page.evaluate(() => (window as any).__mosio.player.interaction.context("make this bigger"));
    expect(payload.mapping).toBe("coordinates");
    expect(payload.element_id).toBeNull();
    expect(AgentContextSelection.safeParse(payload).success).toBe(true);
  });

  test("exact-frame provider: declares capabilities, picks from boxes, contact sheet", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("provider-exact-frame").click();
    await expect.poll(async () => (await state(page)).provider).toBe("exact-frame");
    await seekAndWait(page, 400); // aturan scene (330..449)
    // the mock labels its frames exact=false, so the Player must not claim Core-exact pixels
    await expect(page.getByTestId("frame-label")).toContainText("frame 400 · exact (mock)");
    expect((await page.evaluate(() => (window as any).__mosio.player.capabilities.exact))).toBe(false);
    const pick = await page.evaluate(() => (window as any).__mosio.player.pick(500, 1520));
    expect(pick.element_id).toBe("aturan/caption-03");
    await page.getByTestId("contact-sheet").click();
    const img = page.getByTestId("contact-sheet-img");
    await expect(img).toBeVisible({ timeout: 20_000 });
    expect(await img.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBeGreaterThan(500);
  });

  test("contact sheet from the live provider uses runtime stills (host cannot read live pixels)", async ({ page }) => {
    await openApp(page);
    await page.getByTestId("contact-sheet").click();
    await expect(page.getByTestId("contact-sheet-img")).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(/Looked at 8 frames/)).toBeVisible();
  });

  test("hot reload after an agent edit keeps the frame and swaps without blanking", async ({ page }) => {
    await openApp(page);
    await seekAndWait(page, 250);
    await page.getByTestId("edit-caption").click();
    await expect(page.getByTestId("edit-msg")).toContainText("reloaded in", { timeout: 15_000 });
    expect(await presented(page)).toBe(250);
    expect((await state(page)).error).toBeNull();
  });

  test("invalid compositions surface structured errors and keep the last good frame", async ({ page }) => {
    await openApp(page, "?project=mock:invalid");
    // scene "throws": script error at load
    await expect(page.getByTestId("player-error")).toContainText("E_SCENE_SCRIPT_ERROR", { timeout: 20_000 });
    // the chip stays inside the stage, its first line in view, however long the stack trace
    const [chip, stage] = await Promise.all([page.getByTestId("player-error").boundingBox(), page.getByTestId("player-stage").boundingBox()]);
    expect(chip!.y).toBeGreaterThanOrEqual(stage!.y);
    // scene "stuck": barrier never resolves → E_BARRIER_TIMEOUT (or attach timeout), still structured
    await page.evaluate(() => (window as any).__mosio.player.seek(70));
    await expect(page.getByTestId("player-error")).toContainText(/E_BARRIER_TIMEOUT|E_PREVIEW_TIMEOUT/, { timeout: 30_000 });
  });

  test("last good frame stays on screen when a later frame fails", async ({ page }) => {
    await openApp(page);
    // break the runtime for this provider: make preview.live fail for the last scene (aturan, 330-450), before frame 200
    // (kompresor) is shown: a paused frame loads the next scene ahead, and a scene already loaded would not fail
    await page.evaluate(() => { const rt = (window as any).__mosio.runtime; const orig = rt.engine.handlers["preview.live"]; rt.engine.handlers["preview.live"] = (p: any, c: any) => (p.scene_id === "aturan" ? Promise.reject(new Error("E_INJECTED: preview origin down at https://preview.example.test/v1/projects/prj_x/scenes/kompresor/index.html?rev=abc\n    at draw (https://preview.example.test/v1/projects/prj_x/scenes/kompresor/scene.js:12:3)\n    at tick (https://preview.example.test/v1/projects/prj_x/scenes/kompresor/scene.js:40:1)")) : orig(p, c)); });
    await seekAndWait(page, 200);
    await page.evaluate(() => (window as any).__mosio.player.seek(400));
    await expect(page.getByTestId("player-error")).toContainText("E_INJECTED");
    await expect(page.getByTestId("player-error")).toContainText("showing last good frame 200");
    // one line: the message with URLs cut to file names; the stack stays behind Details (and Copy)
    await expect(page.getByTestId("player-error-headline")).toContainText("preview origin down at index.html");
    await expect(page.getByTestId("player-error")).not.toContainText("https://");
    await expect(page.getByTestId("player-error")).not.toContainText("at draw");
    await page.getByTestId("player-error-details-toggle").click();
    await expect(page.getByTestId("player-error-details")).toContainText("at draw (https://preview.example.test/v1/projects/prj_x/scenes/kompresor/scene.js:12:3)");
    await page.getByTestId("player-error-details-toggle").click();
    await expect(page.getByTestId("player-error-details")).toHaveCount(0);
    await expect(page.getByTestId("player-error-retry")).toBeVisible();
    await expect(page.getByTestId("player-error-copy")).toBeVisible();
    // the chip is opaque, so the frame behind it cannot wash its text out
    expect(await page.getByTestId("player-error").evaluate((el) => getComputedStyle(el).backgroundColor)).not.toMatch(/rgba|\/ 0\.|color\(srgb [^)]*\/ /);
    expect(await presented(page)).toBe(200);
    const visible = await page.evaluate(() => [...document.querySelectorAll(".mosio-player__composition iframe")].filter((f) => (f as HTMLElement).style.opacity === "1").length);
    expect(visible).toBe(1);
  });

  test("React re-renders: only the timecode re-renders per frame during playback", async ({ page }) => {
    await openApp(page);
    await page.evaluate(() => ((window as any).__mosioRenders = {}));
    await page.evaluate(() => (window as any).__mosio.player.play());
    await page.waitForTimeout(3000);
    await page.evaluate(() => (window as any).__mosio.player.pause());
    const r = await page.evaluate(() => (window as any).__mosioRenders);
    expect(r.TimecodeReadout).toBeGreaterThan(40);
    for (const k of ["TransportBar", "TransportControls", "PlayerStage", "MarkupTools", "StageOverlays", "QualityToggle"]) expect(r[k] ?? 0, k).toBeLessThanOrEqual(6);
  });

  test("runtime switching: an unreachable local runtime fails visibly, mock recovers", async ({ page }) => {
    await openApp(page);
    await page.getByRole("radio", { name: "Local Core" }).or(page.getByText("Local Core")).first().click();
    await expect(page.getByText(/cannot connect|E_TRANSPORT/).first()).toBeVisible({ timeout: 20_000 });
    await page.getByText("Mock", { exact: true }).click();
    await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  });

  test("live compositions run isolated: sandboxed, opaque origin, no host DOM access", async ({ page }) => {
    await openApp(page);
    const info = await page.evaluate(() => [...document.querySelectorAll(".mosio-player__composition iframe")].map((f) => ({ sandbox: f.getAttribute("sandbox"), allow: f.getAttribute("allow"), doc: (f as HTMLIFrameElement).contentDocument === null })));
    expect(info.length).toBeGreaterThan(0);
    for (const i of info) expect(i).toEqual({ sandbox: "allow-scripts", allow: "", doc: true });
  });
});
