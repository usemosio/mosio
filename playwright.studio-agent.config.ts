import { defineConfig } from "@playwright/test";

// Studio Agent panel end-to-end: the REAL Core through the Studio host's bridge, plus a real `mosio-agent serve`
// (started by globalSetup on STUDIO_E2E_AGENT_PORT with the deterministic mock ACP agent) that the Studio host proxies.
// Needs: built Studio (npm run build:studio), MOSIO_BIN (built Core), target/release/mosio-agent (or MOSIO_AGENT_BIN),
// MOSIO_HOME (pinned libs), STUDIO_E2E_WORKSPACE.
const port = Number(process.env.STUDIO_E2E_PORT ?? 4311);
const agentPort = Number(process.env.STUDIO_E2E_AGENT_PORT ?? 7432);
const ws = process.env.STUDIO_E2E_WORKSPACE ?? "out/studio/e2e/workspace";
export default defineConfig({
  testDir: "apps/studio/e2e-agent",
  testMatch: /.*\.spec\.ts/,
  globalSetup: "./apps/studio/e2e-agent/global-setup.ts",
  timeout: 300_000,
  retries: 0,
  workers: 1,
  outputDir: "out/studio/e2e-agent/test-results",
  reporter: [["list"], ["json", { outputFile: "out/studio/e2e-agent/results.json" }]],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    channel: "chromium",
    viewport: { width: 1440, height: 1080 },
    deviceScaleFactor: 1,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  webServer: {
    command: `"${process.env.MOSIO_BIN ?? "target/release/mosio"}" studio --port ${port} -- --workspace "${ws}/projects" --state "${ws}/state" --agent-url http://127.0.0.1:${agentPort} --token e2e-agent-${process.pid}`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 120_000,
    stdout: "pipe",
    stderr: "pipe",
  },
});
