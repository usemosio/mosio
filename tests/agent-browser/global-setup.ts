import { spawn } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, existsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "../..");

export default async function setup() {
  const dir = mkdtempSync(join(tmpdir(), "mosio-agent-browser-"));
  const project = join(dir, "project");
  cpSync(join(root, "crates/mosio-agent/fixtures/agent-mini"), project, { recursive: true });
  const tokenFile = join(dir, "token");
  const bin = join(root, "target/debug/mosio-agent");
  if (!existsSync(bin)) throw new Error("build first: cargo build --workspace");
  const host = spawn(bin, ["serve", project, "--port", "7431", "--token-file", tokenFile, "--ui-dir", join(root, "apps/agent-playground/dist")], {
    env: { ...process.env, MOSIO_BIN: join(root, "target/debug/mosio"), MOCK_AGENT_DELAY_MS: "20", MOSIO_AGENT_LOG: "warn" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  await new Promise<void>((ok, fail) => {
    host.stdout!.on("data", (d: Buffer) => d.toString().includes('"ok":true') && ok());
    host.on("exit", (c) => fail(new Error(`host exited ${c}`)));
  });
  writeFileSync(join(root, "test-results-agent-host.json"), JSON.stringify({ token: readFileSync(tokenFile, "utf8"), project, url: "http://127.0.0.1:7431" }));
  return () => host.kill();
}
