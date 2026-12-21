import { defineConfig, defaultClientConditions } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Studio client. Production is served by the Studio host (`mosio studio`, crates/mosio/src/studio_host), which injects the API token.
// Dev: run the host (`npm run start -w @mosio/studio -- --allow-origin http://127.0.0.1:5174`), then
// `STUDIO_TOKEN=<token printed by the host> npm run dev -w @mosio/studio`; /__studio is proxied to the host.
// Remote-mode host behind the dev server: set STUDIO_DEV_PUBLIC_HOST to the public Studio name (studio.example.com). The proxy
// then keeps the browser's Host (changeOrigin: false), since a remote-mode host answers only to its public name, and Vite
// accepts that name. Unset (local dev): the Host is rewritten to the host's loopback address, as a loopback host requires.
const publicHost = process.env.STUDIO_DEV_PUBLIC_HOST?.trim() || undefined;

export default defineConfig({
  plugins: [
    react(),
    tailwindcss(),
    {
      name: "mosio-studio-dev-token",
      apply: "serve",
      transformIndexHtml: { order: "pre", handler: (html) => (process.env.STUDIO_TOKEN ? html.replace("%MOSIO_STUDIO_TOKEN%", process.env.STUDIO_TOKEN) : html) },
    },
  ],
  // workspace packages resolve to their TS sources ("source" export condition)
  resolve: { conditions: ["source", ...defaultClientConditions] },
  server: {
    host: "127.0.0.1",
    port: 5174,
    strictPort: true,
    allowedHosts: publicHost ? [publicHost.replace(/:\d+$/, "")] : undefined,
    proxy: { "/__studio": { target: process.env.STUDIO_HOST_URL ?? "http://127.0.0.1:4310", changeOrigin: !publicHost, ws: true } },
  },
  build: { target: "es2023", outDir: "dist", emptyOutDir: true, chunkSizeWarningLimit: 2000 },
});
