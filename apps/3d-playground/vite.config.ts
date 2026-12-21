import { defineConfig, defaultClientConditions } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// @mosio/ui-3d is a workspace package (exports its sources and styles.css); its tokens and primitives come from @mosio/ui
export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: { conditions: ["source", ...defaultClientConditions], dedupe: ["react", "react-dom"] },
  build: { rollupOptions: { input: { playground: "index.html", showcase: "showcase.html" } } },
});
