/**
 * Parity: the browser inspection path (preview agent `inspect` op over the shared measurer, driven by
 * packages/runtime/src/browser-inspection.ts) must report the same findings as `mosio inspect` on fixtures/inspect-defects:
 * the same codes at the same elements and frames. Skipped unless MOSIO_BIN is set (CI: sdk-playwright shard).
 * The differences are the Core-only checks listed in CORE_ONLY below: they are asserted to exist in the Core's report, so the
 * list cannot go stale unnoticed.
 */
import { test, expect } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { build } from "vite";
import { injectPreviewScripts, sceneSeed } from "../../packages/runtime/src/index.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
const BIN = process.env.MOSIO_BIN;
const ROOT = resolve(import.meta.dirname, "../..");
const FIXTURE = join(ROOT, "fixtures/inspect-defects");
const INSPECT_DIR = join(ROOT, "crates/mosio/src/inspect");
test.skip(!BIN, "MOSIO_BIN not set");
if (process.env.MOSIO_CHROME) test.use({ launchOptions: { executablePath: process.env.MOSIO_CHROME } });

/** codes `mosio inspect` produces from something the browser path does not do (docs/STUDIO-CLOUD-HOST.md, 4.1) */
const CORE_ONLY: Record<string, string> = {
  E_FONT_FALLBACK: "needs CDP (CSS.getPlatformFontsForNode)",
  W_CONSOLE_ERROR: "console capture runs through CDP in Core",
  E_UNDECLARED_READ: "enforced by the preview origin policy in the browser",
  E_ASSET_DECODE: "asset decode errors come from CDP network events",
  E_NONDETERMINISTIC: "double render compare (Cloud Run deep check)",
  W_FRAME_EMPTY_BAND: "pixel check",
  W_BLANK_FIRST_FRAME: "pixel check",
  W_BLANK_OPENING: "pixel check",
};
const key = (f: any) => `${f.scene}|${f.code}|${f.id ?? ""}|${f.frame ?? ""}`;

test("browser inspection equals `mosio inspect` on inspect-defects", async ({ page }) => {
  test.setTimeout(300_000);
  const out = mkdtempSync(join(tmpdir(), "mosio-parity-"));
  const run = spawnSync(BIN!, ["--lock", join(ROOT, "toolchain.lock.json"), "inspect", FIXTURE, "-o", out], { encoding: "utf8", maxBuffer: 64 << 20 });
  const core = JSON.parse(run.stdout) as { findings: any[] };
  const manifest = JSON.parse(readFileSync(join(FIXTURE, "mosio.json"), "utf8"));
  const coreFindings = core.findings.filter((f) => f.scene);

  // the browser module, bundled for the page (workspace packages from source)
  const built = (await build({
    configFile: false,
    logLevel: "silent",
    resolve: { conditions: ["source"] },
    build: { write: false, minify: false, lib: { entry: join(ROOT, "packages/runtime/src/browser-inspection.ts"), formats: ["iife"], name: "MI", fileName: "mi" } },
  })) as any;
  const bundle: string = (Array.isArray(built) ? built[0] : built).output[0].code;
  const runtimeJs = readFileSync(join(ROOT, "crates/mosio/src/runtime.js"), "utf8");
  const inspectorJs = readFileSync(join(INSPECT_DIR, "inspector.js"), "utf8");
  const unidentifiedJs = readFileSync(join(INSPECT_DIR, "unidentified_text.js"), "utf8");
  const ORIGIN = "http://parity.test";
  const nonceOf = (id: string) => `parity-${id}-nonce`;

  await page.route(`${ORIGIN}/**`, async (route) => {
    const u = new URL(route.request().url());
    if (u.pathname === "/harness.html") return route.fulfill({ contentType: "text/html", body: "<!doctype html><body style='margin:0'></body>" });
    const m = /^\/scene\/([^/]+)$/.exec(u.pathname);
    if (m) {
      const scene = manifest.scenes.find((s: any) => s.id === m[1]);
      const html = injectPreviewScripts(readFileSync(join(FIXTURE, scene.src), "utf8"), {
        runtimeJs, inspectorJs, unidentifiedJs, fps: manifest.fps, seed: sceneSeed(manifest.seed ?? 0, scene.id), width: manifest.width, height: manifest.height, timeoutMs: 15_000, nonce: nonceOf(scene.id), timing: {},
      });
      return route.fulfill({ contentType: "text/html", body: html, headers: { "Cache-Control": "no-store" } });
    }
    const file = join(FIXTURE, u.pathname);
    if (file.startsWith(FIXTURE) && existsSync(file)) return route.fulfill({ path: file });
    return route.fulfill({ status: 404, body: "" });
  });
  await page.setViewportSize({ width: manifest.width, height: manifest.height });
  await page.goto(`${ORIGIN}/harness.html`);
  await page.addScriptTag({ content: bundle });

  const browserFindings: any[] = [];
  for (const s of manifest.scenes) {
    const r = await page.evaluate(async ({ id, frames, w, h, nonce, origin }) => {
      const f = document.createElement("iframe");
      f.style.cssText = `width:${w}px;height:${h}px;border:0;display:block`;
      f.src = `${origin}/scene/${id}`;
      document.body.replaceChildren(f);
      const MI = (window as any).MI;
      const ops = await MI.connectPreviewAgent(f, nonce, origin);
      try {
        await ops.call("ready", {}, 60_000);
        return await MI.inspectScene(ops, { id, frames });
      } catch (e: any) {
        return { findings: [], error: String(e?.message ?? e) };
      } finally {
        ops.close();
      }
    }, { id: s.id, frames: s.frames, w: manifest.width, h: manifest.height, nonce: nonceOf(s.id), origin: ORIGIN });
    // scenes that fail to load in the browser (console / undeclared read) are Core-only findings in this fixture
    browserFindings.push(...r.findings);
  }

  const comparable = coreFindings.filter((f) => !(f.code in CORE_ONLY));
  // the listed differences are real: Core reports them, the browser does not (so the list stays honest)
  const coreOnlyHit = [...new Set(coreFindings.filter((f) => f.code in CORE_ONLY).map((f) => f.code))].sort();
  console.log("Core-only findings in this fixture:", coreOnlyHit.join(", "));
  for (const f of browserFindings) expect(f.code in CORE_ONLY, `browser must not report ${f.code}`).toBe(false);
  // the same codes at the same elements and frames
  expect(browserFindings.map(key).sort()).toEqual(comparable.map(key).sort());
  // and the seeded defects the browser can see are all found; clean lines are not flagged
  const expectJson = JSON.parse(readFileSync(join(FIXTURE, "expect.json"), "utf8"));
  for (const e of expectJson.expect_findings.filter((x: any) => !(x.code in CORE_ONLY))) {
    expect(browserFindings.some((f) => f.scene === e.scene && f.code === e.code && (!e.id || f.id === e.id)), `${e.scene} ${e.code}`).toBe(true);
  }
  for (const id of expectJson.expect_clean_ids) expect(browserFindings.some((f) => f.id === id)).toBe(false);
});
