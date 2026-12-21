/** LocalHost factory for the contract kit: the real Studio host (`mosio studio`, HTTP lifecycle) + the real Core, over a copy of a committed fixture. */
import { spawn } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createLocalHost } from "../../apps/studio/src/host/local.ts";
import { HostClient } from "../../apps/studio/src/state/host-client.ts";
import type { ContractEnv } from "../../packages/runtime/test-kit/index.ts";

const ROOT = resolve(import.meta.dirname, "../..");

export async function localHostEnv(mosioBin: string): Promise<ContractEnv & { hostPaths: string[] }> {
  const tmp = mkdtempSync(join(tmpdir(), "mosio-contract-"));
  const templates = join(tmp, "templates");
  mkdirSync(templates, { recursive: true });
  cpSync(join(ROOT, "fixtures/w3-promo"), join(templates, "w3-promo"), { recursive: true });
  const dist = join(tmp, "dist");
  mkdirSync(dist);
  writeFileSync(join(dist, "index.html"), "<!doctype html>");
  const token = "contract-token";
  const child = spawn(
    mosioBin,
    ["--lock", join(ROOT, "toolchain.lock.json"), "studio", "--kit", ROOT, "--port", "0", "--", "--dist", dist, "--templates", templates, "--workspace", join(tmp, "projects"), "--state", join(tmp, "state"), "--token", token, "--allow-origin", "http://127.0.0.1:4173"],
    { stdio: ["ignore", "pipe", "inherit"], env: { ...process.env, STUDIO_REPO: ROOT, MOSIO_BIN: mosioBin } },
  );
  // the host's one JSON line says where it listens
  const url = await new Promise<string>((ok, fail) => {
    let buf = "";
    child.stdout!.on("data", (d: Buffer) => {
      buf += d.toString();
      const line = buf.split("\n").find((l) => l.startsWith("{"));
      if (line) ok((JSON.parse(line) as { url: string }).url);
    });
    child.on("exit", (c) => fail(new Error(`mosio studio exited ${c}`)));
  });
  // the page's host uses same-origin URLs; here the client points at the server it started
  const host = { ...createLocalHost(token), lifecycle: new HostClient(token, url) };
  const project = await host.lifecycle.create("w3-promo", "contract");
  return {
    host,
    project,
    hostPaths: [tmp],
    fixture: {
      text: { element_id: "hook/title", original: "Faster videos, zero waiting." },
      missing_element_id: "hook/does-not-exist",
      unknown_project_id: join(tmp, "projects", "nope"),
      bad_open_dir: join(tmp, "missing"),
    },
    close: async () => {
      child.kill("SIGTERM");
      await new Promise<void>((done) => (child.exitCode !== null ? done() : child.once("exit", () => done())));
      rmSync(tmp, { recursive: true, force: true });
    },
  };
}
