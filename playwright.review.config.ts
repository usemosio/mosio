import { defineConfig, devices } from "@playwright/test";
// Cross-checking browser tests (security, staleness, coordinates, lifecycle). Same built playground.
// in-test Node code (bridge, SDK) resolves workspace packages to their TS sources; workers inherit this
process.env.NODE_OPTIONS = [process.env.NODE_OPTIONS, "--conditions=source"].filter(Boolean).join(" ");
export default defineConfig({
  testDir: "tests/review/browser",
  testMatch: /.*\.spec\.ts/,
  timeout: 120_000,
  workers: 1,
  reporter: [["list"], ["json", { outputFile: "out/review/review-browser.json" }]],
  use: { baseURL: "http://127.0.0.1:4173", ...devices["Desktop Chrome"], viewport: { width: 1600, height: 1000 } },
  webServer: { command: "npm run preview -w @mosio/player-playground", url: "http://127.0.0.1:4173", reuseExistingServer: true, timeout: 60_000 },
});
