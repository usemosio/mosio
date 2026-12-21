// Runtime factories for the browser: the SDK `local` runtime (bridge → Core CLI) and the labelled mock.
import runtimeJs from "../../../../crates/mosio/src/runtime.js?raw";
import inspectorJs from "../../../../crates/mosio/src/inspect/inspector.js?raw";
import unidentifiedJs from "../../../../crates/mosio/src/inspect/unidentified_text.js?raw";
import { createWebSocketRuntime, type RuntimeAdapter } from "@mosio/runtime";
import { createMockRuntime } from "@mosio/runtime/mock";
import type { OpenedProject } from "./host-api.ts";

export const connectLocal = (p: OpenedProject): RuntimeAdapter => createWebSocketRuntime({ url: p.ws, token: p.token, kind: "local", defaultTimeoutMs: 600_000 });

/** in-process mock (simulated data: the UI labels it "Mock runtime" everywhere it shows project state) */
export const connectMock = (): RuntimeAdapter => createMockRuntime({ runtimeJs, inspectorJs, unidentifiedJs, exactLatencyMs: 80, barrierTimeoutMs: 2500 });
