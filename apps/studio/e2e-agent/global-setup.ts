/**
 * Starts a real `mosio-agent serve` for the Studio agent e2e: the project is a copy of the agent-mini fixture with a
 * base revision (made with the Core CLI), the provider is the deterministic mock ACP agent, and the host token goes to
 * <workspace>/state/agent-token, where the Studio host reads it (the same file the "start" command names).
 */
import { spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";

const ROOT = resolve(import.meta.dirname, "../../..");

export default async function setup() {
  const bin = process.env.MOSIO_BIN;
  const agentBin = process.env.MOSIO_AGENT_BIN ?? join(ROOT, "target/release/mosio-agent");
  if (!bin) throw new Error("MOSIO_BIN not set (needs the built Core)");
  if (!existsSync(agentBin)) throw new Error(`no mosio-agent at ${agentBin}: cargo build --release --locked -p mosio-agent`);
  const ws = resolve(process.env.STUDIO_E2E_WORKSPACE ?? join(ROOT, "out/studio/e2e/workspace"));
  const lock = join(ROOT, "toolchain.lock.json");
  for (const name of ["agent-project", "other-project"]) {
    rmSync(join(ws, name), { recursive: true, force: true });
    mkdirSync(ws, { recursive: true });
    cpSync(join(ROOT, "crates/mosio-agent/fixtures/agent-mini"), join(ws, name), { recursive: true });
  }
  execFileSync(bin, ["--lock", lock, "commit", join(ws, "agent-project"), "--message=base"], { encoding: "utf8" });
  const state = join(ws, "state");
  mkdirSync(state, { recursive: true });
  rmSync(join(state, "agent-token"), { force: true });
  const port = process.env.STUDIO_E2E_AGENT_PORT ?? "7432";
  const host = spawn(agentBin, ["serve", join(ws, "agent-project"), "--port", port, "--token-file", join(state, "agent-token"), "--mosio-bin", bin, "--lock", lock, "--sandbox", process.env.STUDIO_E2E_AGENT_SANDBOX ?? "auto"], {
    env: { ...process.env, MOCK_AGENT_DELAY_MS: "20", MOSIO_AGENT_LOG: "warn", MOSIO_AGENT_STATE: join(ws, "agent-state") },
    stdio: ["ignore", "pipe", "inherit"],
  });
  await new Promise<void>((ok, fail) => {
    host.stdout!.on("data", (d: Buffer) => d.toString().includes('"ok":true') && ok());
    host.on("exit", (c) => fail(new Error(`mosio-agent exited ${c}`)));
  });
  return () => void host.kill();
}
