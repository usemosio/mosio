import { defineConfig } from "vitest/config";
import { fileURLToPath } from "node:url";

// Studio + @mosio/ui unit tests (state model, layouts, shortcuts, token generator). Workspace packages → TS sources.
const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));

export default defineConfig({
  resolve: {
    alias: [
      { find: /^@mosio\/runtime\/(.*)$/, replacement: r("./packages/runtime/src/$1") },
      { find: /^@mosio\/player\/(.*)$/, replacement: r("./packages/player/src/$1") },
      { find: "@mosio/protocol", replacement: r("./packages/protocol/src/index.ts") },
      { find: "@mosio/runtime", replacement: r("./packages/runtime/src/index.ts") },
      { find: "@mosio/sdk", replacement: r("./packages/sdk/src/index.ts") },
      { find: "@mosio/ui/icons", replacement: r("./packages/ui/src/icons.ts") },
      { find: "@mosio/ui", replacement: r("./packages/ui/src/index.ts") },
      { find: "@mosio/player", replacement: r("./packages/player/src/index.ts") },
    ],
  },
  test: {
    include: ["apps/studio/test/**/*.test.ts", "packages/ui/test/**/*.test.ts"],
    environment: "node",
  },
});
