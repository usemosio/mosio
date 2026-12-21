import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));
// The real Agent Host (mosio-agent serve). Proxied so the browser stays same-origin (no CORS on the host).
const host = process.env.MOSIO_AGENT_HOST ?? "http://127.0.0.1:7421";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: {
      "@mosio/agent-protocol": r("../../packages/agent-protocol/src/index.ts"),
      "@mosio/agent-react/styles.css": r("../../packages/agent-react/src/styles.css"),
      "@mosio/agent-react": r("../../packages/agent-react/src/index.ts"),
    },
  },
  server: { proxy: { "/api": { target: host, ws: true } } },
  preview: { proxy: { "/api": { target: host, ws: true } } },
});
