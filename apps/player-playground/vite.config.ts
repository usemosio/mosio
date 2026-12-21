import { defineConfig, defaultClientConditions } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { resolve } from "node:path";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  // workspace packages resolve to their TS sources ("source" export condition); consumers get dist/
  resolve: { conditions: ["source", ...defaultClientConditions] },
  server: { host: "127.0.0.1", port: 5173, strictPort: true },
  preview: { host: "127.0.0.1", port: 4173, strictPort: true },
  build: {
    target: "es2023",
    rollupOptions: { input: { main: resolve(import.meta.dirname, "index.html"), vanilla: resolve(import.meta.dirname, "vanilla.html") } },
  },
});
