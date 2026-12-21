import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { MosioClient } from "@mosio/sdk";
import { buildSceneDoc, resolveRef } from "../../apps/playground/src/lib/srcdoc.ts";
import { crc32, makeZip } from "../../apps/playground/src/lib/zip.ts";
import { createPlaygroundRuntime, projectId, type Example } from "../../apps/playground/src/lib/engine.ts";

const root = new URL("../../", import.meta.url);
const runtimeJs = readFileSync(new URL("crates/mosio/src/runtime.js", root), "utf8");

function walk(dir: string, base = dir, out: Record<string, string> = {}) {
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, base, out);
    else if (/\.(html|css|js|json)$/.test(name)) out[p.slice(base.length + 1)] = readFileSync(p, "utf8");
  }
  return out;
}
const files = walk(new URL("showcase/product-launch", root).pathname);
const libs = { libs: { "gsap@3.15.1": "/* gsap stand-in */ window.gsap = window.gsap || {};" }, fonts: {} };

describe("scene documents for the browser preview", () => {
  it("resolves absolute, relative and external references", () => {
    expect(resolveRef("/shared/prim.css", "scenes/01.html")).toBe("shared/prim.css");
    expect(resolveRef("../shared/prim.css?v=1", "scenes/01.html")).toBe("shared/prim.css");
    expect(resolveRef("x.js", "scenes/01.html")).toBe("scenes/x.js");
    expect(resolveRef("https://example.com/a.js", "scenes/01.html")).toBeNull();
    expect(resolveRef("data:text/css,a{}", "scenes/01.html")).toBeNull();
  });

  it("inlines the project's stylesheets and scripts and the pinned library, with no network references left", () => {
    const { html, warnings } = buildSceneDoc(files, "scenes/01-title.html", libs);
    expect(html).not.toMatch(/<link\b[^>]*stylesheet/i);
    expect(html).not.toMatch(/<script[^>]*\ssrc=/i);
    expect(html).toContain('data-src="shared/prim.css"');
    expect(html).toContain('data-src="_lib/gsap@3.15.1/gsap.min.js"');
    expect(html).toContain("Write less.");
    // Inter is not stored in the repo: the @font-face rules are dropped (fallback font) and that is reported
    expect(html).not.toContain("/assets/fonts/");
    expect(warnings.some((w) => /Inter-Regular\.otf is not bundled/.test(w))).toBe(true);
  });

  it("embeds fonts when they were bundled, and never loads external scripts", () => {
    const withFonts = { libs: libs.libs, fonts: { "assets/fonts/Inter-Regular.otf": "data:font/otf;base64,AAAA", "assets/fonts/Inter-Bold.otf": "data:font/otf;base64,BBBB", "assets/fonts/Inter-ExtraBold.otf": "data:font/otf;base64,CCCC" } };
    const a = buildSceneDoc(files, "scenes/01-title.html", withFonts);
    expect(a.html).toContain("data:font/otf;base64,AAAA");
    expect(a.warnings.filter((w) => /font/.test(w))).toEqual([]);
    const b = buildSceneDoc({ "s.html": '<head><script src="https://cdn.example.com/x.js"></script><script src="/_lib/three@0.187.0/build/three.module.js"></script></head>' }, "s.html", libs);
    expect(b.html).not.toContain("cdn.example.com");
    expect(b.warnings).toHaveLength(2);
  });
});

describe("zip", () => {
  it("writes stored entries with correct sizes and CRCs, deterministically", () => {
    const zip = makeZip({ "p/b.txt": "hello", "p/a.json": '{"é":1}' });
    expect(makeZip({ "p/a.json": '{"é":1}', "p/b.txt": "hello" })).toEqual(zip);
    const dv = new DataView(zip.buffer);
    expect(dv.getUint32(zip.length - 22, true)).toBe(0x06054b50);
    expect(dv.getUint16(zip.length - 22 + 10, true)).toBe(2);
    expect(crc32(new TextEncoder().encode("123456789"))).toBe(0xcbf43926);
  });

  it("is readable by unzip when it is installed", () => {
    try {
      execFileSync("unzip", ["-v"], { stdio: "ignore" });
    } catch {
      return; // no unzip on this machine: the structure checks above stand
    }
    const dir = mkdtempSync(join(tmpdir(), "mosio-zip-"));
    try {
      writeFileSync(join(dir, "t.zip"), makeZip({ "proj/mosio.json": "{}\n", "proj/scenes/a.html": "<p>é</p>" }));
      expect(execFileSync("unzip", ["-t", join(dir, "t.zip")]).toString()).toContain("No errors detected");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

describe("playground runtime", () => {
  const manifest = JSON.parse(files["mosio.json"]!);
  const ex: Example = {
    id: "product-launch", title: "t", description: "d", kind: "showcase", tags: [], source: "s", width: 1920, height: 1080, fps: 30, frames: 735, poster: 0, cli: [], files, previewable: true,
  };

  it("serves the real scene HTML through preview.live, runs on the page runtime, and hot-reloads on edit", async () => {
    const pr = createPlaygroundRuntime({ runtimeJs, examples: [ex], libs });
    const client = new MosioClient(pr.runtime);
    await client.connect();
    const snap = await pr.runtime.call("project.snapshot", { project_id: projectId("product-launch") });
    expect(snap.composition.width).toBe(1920);
    expect(snap.scenes.map((s: { id: string }) => s.id)).toEqual(manifest.scenes.map((s: { id: string }) => s.id));
    const doc = await pr.runtime.call("preview.live", { project_id: projectId("product-launch"), scene_id: "title", revision_id: null });
    expect(doc.srcdoc).toContain("Meeting notes that write themselves");
    expect(doc.srcdoc).toContain("__MOSIO_CFG");
    expect(doc.srcdoc).toContain("default-src 'none'");
    expect(doc.config.fps).toBe(30);

    const events: unknown[] = [];
    pr.runtime.server.emit = ((orig) => (e: { type: string }) => (events.push(e), orig.call(pr.runtime.server, e as never)))(pr.runtime.server.emit);
    pr.runtime.engine.emit = (e) => pr.runtime.server.emit(e);
    pr.edit("product-launch", "scenes/01-title.html", files["scenes/01-title.html"]!.replace("Meeting notes that write themselves", "Edited"));
    expect(events).toContainEqual(expect.objectContaining({ type: "project.changed", project_id: projectId("product-launch") }));
    const doc2 = await pr.runtime.call("preview.live", { project_id: projectId("product-launch"), scene_id: "title", revision_id: null });
    expect(doc2.srcdoc).toContain("Edited");
    expect(doc2.srcdoc).not.toContain("Meeting notes that write themselves");
    pr.reset("product-launch");
    expect((await pr.runtime.call("preview.live", { project_id: projectId("product-launch"), scene_id: "title", revision_id: null })).srcdoc).toContain("Meeting notes that write themselves");
    await client.close();
  });

  it("refuses exact frames honestly and states that previews are live", async () => {
    const pr = createPlaygroundRuntime({ runtimeJs, examples: [ex], libs });
    const client = new MosioClient(pr.runtime);
    await client.connect();
    expect(client.capabilities.get()!.features["preview.frame"]!.supported).toBe(false);
    await expect(pr.runtime.call("preview.frame", { project_id: projectId("product-launch"), scene_id: "title", frame: 0, revision_id: null })).rejects.toMatchObject({ code: "E_UNSUPPORTED" });
    await client.close();
  });
});
