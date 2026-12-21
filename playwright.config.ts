import { defineConfig, devices } from "@playwright/test";

// Browser integration tests against the built playground (vite preview). Chromium only (the Studio's target engine).
// in-test Node code (bridge, SDK) resolves workspace packages to their TS sources; workers inherit this
process.env.NODE_OPTIONS = [process.env.NODE_OPTIONS, "--conditions=source"].filter(Boolean).join(" ");
export default defineConfig({
  testDir: "tests/browser",
  testMatch: /.*\.spec\.ts/,
  timeout: 60_000,
  retries: 0,
  workers: 1,
  reporter: [["list"], ["json", { outputFile: "out/sdk-player/raw/browser-tests.json" }]],
  use: { baseURL: "http://127.0.0.1:4173", ...devices["Desktop Chrome"], viewport: { width: 1600, height: 1000 }, trace: "retain-on-failure" },
  webServer: { command: "npm run preview -w @mosio/player-playground", url: "http://127.0.0.1:4173", reuseExistingServer: true, timeout: 60_000 },
});
