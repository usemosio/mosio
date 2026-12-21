import { defineConfig, devices } from "@playwright/test";

// Benchmarks: same harness, one worker, raw samples written to out/sdk-player/raw/.
// in-test Node code (bridge, SDK) resolves workspace packages to their TS sources; workers inherit this
process.env.NODE_OPTIONS = [process.env.NODE_OPTIONS, "--conditions=source"].filter(Boolean).join(" ");
export default defineConfig({
  testDir: "tests/bench",
  testMatch: /.*\.bench\.ts/,
  timeout: 600_000,
  workers: 1,
  reporter: [["list"]],
  use: { baseURL: "http://127.0.0.1:4173", ...devices["Desktop Chrome"], viewport: { width: 1600, height: 1000 } },
  webServer: { command: "npm run preview -w @mosio/player-playground", url: "http://127.0.0.1:4173", reuseExistingServer: true, timeout: 60_000 },
});
