// Vite-side wiring: the generated examples and pinned libraries (scripts/bundle-examples.mjs) and the page runtime source.
import runtimeJs from "../../../crates/mosio/src/runtime.js?raw";
import { createPlaygroundRuntime, type Example, type PlaygroundRuntime } from "./lib/engine.ts";

// generated files are gitignored: a glob keeps the workspace typecheck independent of whether the script has run
const gen = import.meta.glob("./generated/*.json", { eager: true, import: "default" }) as Record<string, unknown>;
const examplesJson = gen["./generated/examples.json"];
const libsJson = gen["./generated/libs.json"];
if (!examplesJson || !libsJson) throw new Error("src/generated is missing: run `npm run examples -w @mosio/playground`");

export const examples = examplesJson as Example[];
export const fontsEmbedded = (libsJson as { fontsEmbedded: boolean }).fontsEmbedded;
export const makeRuntime = (): PlaygroundRuntime => createPlaygroundRuntime({ runtimeJs, examples, libs: libsJson as { libs: Record<string, string>; fonts: Record<string, string> } });
