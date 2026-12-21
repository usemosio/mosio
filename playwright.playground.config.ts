import { defineConfig, devices } from "@playwright/test";

// Browser smoke test of the static playground (apps/playground, built into dist/ and served by vite preview).
// Build first: `npm run build -w @mosio/playground`; then `npm run test:playground-browser`.
export default defineConfig({
  testDir: "tests/browser-playground",
  testMatch: /.*\.spec\.ts/,
  timeout: 60_000,
  retries: 0,
  workers: 1,
  reporter: [["list"]],
  use: { baseURL: "http://127.0.0.1:4190", ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 }, trace: "retain-on-failure", launchOptions: { executablePath: process.env.MOSIO_CHROME || undefined } },
  webServer: { command: "npm run preview -w @mosio/playground", url: "http://127.0.0.1:4190", reuseExistingServer: true, timeout: 60_000 },
});
