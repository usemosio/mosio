import { defineConfig } from "@playwright/test";

// Studio in REMOTE mode (no login: the proxy in front is the guard) behind a local reverse proxy (apps/studio/e2e-remote/proxy.mjs plays the TLS proxy's routing):
//   page http://studio.localhost:8443 -> Studio host :4310; bridges and preview origins p<port>[-<n>].studio.localhost:8443 -> :<port>.
// *.localhost resolves to loopback in Chromium. The public URL is http only because the test has no certificate; with https
// the cookie is Secure and `__Host-` prefixed (covered by unit tests).
// Needs the same as playwright.studio.config.ts: built Studio, MOSIO_BIN, MOSIO_HOME, STUDIO_E2E_WORKSPACE.
const ws = process.env.STUDIO_E2E_WORKSPACE ?? "out/studio/e2e/workspace";
export default defineConfig({
  testDir: "apps/studio/e2e-remote",
  testMatch: /.*\.spec\.ts/,
  timeout: 600_000,
  retries: 0,
  workers: 1,
  outputDir: "out/studio/e2e-remote/test-results",
  reporter: [["list"]],
  use: {
    baseURL: "http://studio.localhost:8443",
    channel: "chromium",
    viewport: { width: 1440, height: 1080 },
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
  },
  webServer: [
    {
      command: `"${process.env.MOSIO_BIN ?? "target/release/mosio"}" studio --port 4310 -- --workspace "${ws}/projects" --state "${ws}/state" --token e2e-remote --public-url http://studio.localhost:8443 --public-subdomain-pattern "p{port}.studio.localhost" --port-range 4311-4330 --no-login`,
      port: 4310,
      reuseExistingServer: false,
      timeout: 120_000,
      stdout: "pipe",
      stderr: "pipe",
    },
    { command: "node apps/studio/e2e-remote/proxy.mjs", port: 8443, reuseExistingServer: false, timeout: 30_000 },
  ],
});
