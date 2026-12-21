import { defineConfig } from "vitest/config";
import { fileURLToPath } from "node:url";

const r = (p: string) => fileURLToPath(new URL(p, import.meta.url));

export default defineConfig({
  resolve: {
    alias: {
      "@mosio/agent-protocol": r("./packages/agent-protocol/src/index.ts"),
      "@mosio/agent-react": r("./packages/agent-react/src/index.ts"),
    },
  },
  test: { include: ["packages/agent-*/test/**/*.test.{ts,tsx}"], environment: "node" },
});
