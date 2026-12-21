import { test, expect, chromium, type Browser, type Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { injectPreviewScripts } from "../../packages/runtime/src/preview-agent.ts";

/* eslint-disable @typescript-eslint/no-explicit-any */
// A browser without WebGL (GPU off or blocklisted; Chrome no longer falls back to software GL): a scene that creates its
// renderer at the top of its script, the way three.js scenes do, must still run its timeline in the preview, say that the
// 3D is not shown, and tell the host once (W_WEBGL_UNAVAILABLE) instead of failing with E_SCENE_SCRIPT_ERROR.
const runtimeJs = readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8");
const NONCE = "webgloff0123";

// three.js r187's WebGLRenderer in miniature: get a context or throw, then the calls its constructor and render make
const scene = `<!doctype html><html><head></head><body style="margin:0;background:#fff">
<h1 id="title" style="opacity:0">Title</h1><canvas id="c" width="300" height="200"></canvas>
<script>
const canvas = document.getElementById("c");
const gl = canvas.getContext("webgl2", { alpha: true, antialias: true });
if (!gl) throw new Error("THREE.WebGLRenderer: Error creating WebGL context.");
if (!/^WebGL 2/.test(gl.getParameter(gl.VERSION))) throw new Error("bad version");
const vp = gl.getParameter(gl.VIEWPORT); if (vp.length !== 4) throw new Error("bad viewport");
if (!(gl.getShaderPrecisionFormat(gl.FRAGMENT_SHADER, gl.HIGH_FLOAT).precision > 0)) throw new Error("no highp");
const shader = (type, src) => { const s = gl.createShader(type); gl.shaderSource(s, src); gl.compileShader(s); return s; };
const prog = gl.createProgram();
gl.attachShader(prog, shader(gl.VERTEX_SHADER, "void main(){ gl_Position = vec4(0.0); }"));
gl.attachShader(prog, shader(gl.FRAGMENT_SHADER, "precision mediump float; uniform vec4 tint; void main(){ gl_FragColor = tint; }"));
gl.linkProgram(prog);
if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error("link failed");
const uniforms = gl.getProgramParameter(prog, gl.ACTIVE_UNIFORMS);
if (typeof uniforms !== "number") throw new Error("ACTIVE_UNIFORMS is not a count");
for (let i = 0; i < uniforms; i++) gl.getActiveUniform(prog, i).name;
const draw = () => { gl.viewport(0, 0, canvas.width, canvas.height); gl.clearColor(0, 0, 0, 0); gl.clear(gl.COLOR_BUFFER_BIT); gl.useProgram(prog); gl.drawArrays(gl.TRIANGLES, 0, 3); };
const title = document.getElementById("title");
let t = 0;
const timeline = { pause() {}, totalTime(s) { if (s === undefined) return t; t = s; title.style.opacity = t >= 1 ? "1" : "0"; draw(); return this; }, totalDuration() { return 2; }, duration() { return 2; } };
window.__timelines = { main: timeline };
window.__glKind = gl instanceof WebGL2RenderingContext ? "webgl2" : "other";
</script></body></html>`;

const html = injectPreviewScripts(scene, { runtimeJs, fps: 30, seed: 1, width: 640, height: 360, timeoutMs: 10_000, nonce: NONCE });

/** load the scene as a top-level page and take the agent's port the way the Studio does, collecting its events */
async function open(browser: Browser): Promise<{ page: Page; errors: string[] }> {
  const page = await browser.newPage();
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.addInitScript((nonce) => {
    (window as any).__events = [];
    addEventListener("message", (e) => {
      if (!e.data || e.data.mosio !== "preview-hello") return;
      const ch = new MessageChannel();
      ch.port1.onmessage = (m) => (window as any).__events.push(m.data);
      postMessage({ mosio: "preview-port", nonce }, "*", [ch.port2]);
    });
  }, NONCE);
  await page.route("http://scene.mosio.test/scene.html", (r) => r.fulfill({ body: html, contentType: "text/html" }));
  await page.goto("http://scene.mosio.test/scene.html");
  await page.waitForFunction(() => !!(window as any).__mosio);
  return { page, errors };
}

test.describe("preview in a browser without WebGL", () => {
  let browser: Browser;
  test.beforeAll(async () => {
    // what a Chrome with its GPU off or blocklisted gives a page: no WebGL at all (Playwright otherwise adds SwiftShader)
    browser = await chromium.launch({ channel: "chromium", args: ["--disable-gpu", "--disable-software-rasterizer"], ignoreDefaultArgs: ["--enable-unsafe-swiftshader"] });
  });
  test.afterAll(() => browser.close());

  test("the scene's timeline runs, the canvas says why the 3D is missing, the host is told once", async () => {
    const { page, errors } = await open(browser);
    expect(await page.evaluate(() => (document.getElementById("c") as HTMLCanvasElement).getContext("webgl2")!.getParameter(0x1f01))).toContain("WebGL unavailable");
    // a canvas that already holds a 2D context gets null for WebGL, as the browser says
    expect(await page.evaluate(() => { const c = document.createElement("canvas"); c.getContext("2d"); return c.getContext("webgl"); })).toBeNull();
    expect(errors).toEqual([]);
    expect(await page.evaluate(() => (window as any).__glKind)).toBe("webgl2");
    await page.evaluate(() => (window as any).__mosio._seek(45));
    await expect.poll(() => page.evaluate(() => getComputedStyle(document.getElementById("title")!).opacity)).toBe("1");
    // the placeholder is drawn in the 3D canvas
    const inked = await page.evaluate(() => {
      const c = document.getElementById("c") as HTMLCanvasElement, d = (c.getContext("2d") as CanvasRenderingContext2D).getImageData(0, 0, c.width, c.height).data;
      let n = 0;
      for (let i = 3; i < d.length; i += 4) if (d[i]! > 0) n++;
      return n;
    });
    expect(inked).toBeGreaterThan(100);
    await expect.poll(() => page.evaluate(() => (window as any).__events.filter((e: any) => e.event === "notice").map((e: any) => e.code))).toEqual(["W_WEBGL_UNAVAILABLE"]);
    expect(await page.evaluate(() => (window as any).__events.filter((e: any) => e.event === "error"))).toEqual([]);
  });
});

test("with WebGL the scene gets the browser's own context and no notice", async () => {
  const browser = await chromium.launch(); // SwiftShader: WebGL works
  try {
    const { page, errors } = await open(browser);
    expect(errors).toEqual([]);
    expect(await page.evaluate(() => (document.getElementById("c") as HTMLCanvasElement).getContext("webgl2")?.getParameter(0x1f01))).not.toContain("Mosio");
    await page.evaluate(() => (window as any).__mosio._seek(45));
    await page.waitForTimeout(200);
    expect(await page.evaluate(() => (window as any).__events.filter((e: any) => e.event === "notice"))).toEqual([]);
    // a canvas that already holds a 2D context still gets null for WebGL, as the browser says
    expect(await page.evaluate(() => { const c = document.createElement("canvas"); c.getContext("2d"); return c.getContext("webgl"); })).toBeNull();
  } finally {
    await browser.close();
  }
});
