import { defineConfig } from "@playwright/test";

/**
 * Agent UI browser tests. `agent-showcase` runs on the deterministic in-browser host (vite preview); the
 * playground test drives a real `mosio-agent serve` (with the Core CLI and the mock ACP agent) that serves the
 * built playground itself (globalSetup starts it on 127.0.0.1:7431).
 */
export default defineConfig({
  testDir: "tests/agent-browser",
  timeout: 60_000,
  workers: 1,
  reporter: [["list"], ["json", { outputFile: "test-results/agent-browser-results.json" }]],
  globalSetup: "./tests/agent-browser/global-setup.ts",
  use: { viewport: { width: 1440, height: 900 }, colorScheme: "dark" },
  webServer: {
    command: "npm run preview -w @mosio/agent-showcase",
    url: "http://127.0.0.1:5181",
    reuseExistingServer: false,
    timeout: 60_000,
  },
});
