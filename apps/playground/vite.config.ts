import { defineConfig, defaultClientConditions } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// base "./" keeps every asset URL relative, so dist/ works from any path (mosio.me/play, a subfolder).
// Routing is hash-based (#/gallery) for the same reason: a static host needs no rewrite rules.
export default defineConfig({
  base: "./",
  plugins: [react(), tailwindcss()],
  // workspace packages resolve to their TS sources ("source" export condition)
  resolve: { conditions: ["source", ...defaultClientConditions] },
  server: { host: "127.0.0.1", port: 5190, strictPort: true },
  preview: { host: "127.0.0.1", port: 4190, strictPort: true },
  build: { target: "es2023" },
});
