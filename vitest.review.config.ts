// Config for the SDK/Player suites plus the cross-checking tests in tests/review.
import { defineConfig, mergeConfig } from "vitest/config";
import base from "./vitest.config.ts";

export default mergeConfig(base, defineConfig({ test: { include: ["tests/{protocol,sdk,player,review}/**/*.test.ts"], testTimeout: 120_000 } }));
