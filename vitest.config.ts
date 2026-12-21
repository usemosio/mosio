import { defineConfig } from "vitest/config";
import { fileURLToPath } from "node:url";

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));

export default defineConfig({
  resolve: {
    alias: [
      { find: /^@mosio\/runtime\/(.*)$/, replacement: r("./packages/runtime/src/$1") },
      { find: /^@mosio\/player\/(.*)$/, replacement: r("./packages/player/src/$1") },
      { find: "@mosio/protocol", replacement: r("./packages/protocol/src/index.ts") },
      { find: "@mosio/runtime", replacement: r("./packages/runtime/src/index.ts") },
      { find: "@mosio/sdk", replacement: r("./packages/sdk/src/index.ts") },
      { find: "@mosio/player-react", replacement: r("./packages/player-react/src/index.ts") },
      { find: "@mosio/player", replacement: r("./packages/player/src/index.ts") },
      { find: /^@mosio\/media\/(.*)$/, replacement: r("./packages/media/src/$1") },
      { find: "@mosio/media-react", replacement: r("./packages/media-react/src/index.ts") },
      { find: "@mosio/media", replacement: r("./packages/media/src/index.ts") },
    ],
  },
  test: {
    include: ["tests/{protocol,sdk,player,media,playground,host-contract}/**/*.test.ts", "tests/{protocol,sdk,player,media}/**/*.test.tsx"],
    environment: "node",
  },
});
