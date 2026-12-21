import { defineConfig } from "@playwright/test";

// Studio end-to-end against the REAL Core through the Studio host's SDK bridge (not the mock).
// Needs: built Studio (npm run build:studio), MOSIO_BIN (built Core), MOSIO_HOME (pinned libs), STUDIO_E2E_WORKSPACE.
// Browser: full Chromium (channel "chromium") — site isolation is required for untrusted compositions;
// chrome-headless-shell has none.
const port = Number(process.env.STUDIO_E2E_PORT ?? 4310);
const ws = process.env.STUDIO_E2E_WORKSPACE ?? "out/studio/e2e/workspace";
const bin = process.env.MOSIO_BIN ?? "target/release/mosio";
const hostArgs = `--workspace "${ws}/projects" --state "${ws}/state" --token e2e-${process.pid} --allow-core-override`;
export default defineConfig({
  testDir: "apps/studio/e2e",
  testMatch: /.*\.spec\.ts/,
  timeout: 900_000,
  retries: 0,
  workers: 1,
  outputDir: "out/studio/e2e/test-results",
  reporter: [["list"], ["json", { outputFile: "out/studio/e2e/results.json" }]],
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    channel: "chromium",
    viewport: { width: 1440, height: 1080 },
    deviceScaleFactor: 1,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  webServer: {
    command: `"${bin}" studio --port ${port} -- ${hostArgs}`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 120_000,
    stdout: "pipe",
    stderr: "pipe",
    env: { MOSIO_STUDIO_TRACE: `${process.cwd()}/out/studio/host-trace.log` },
  },
});
