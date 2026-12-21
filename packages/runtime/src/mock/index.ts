import { ChannelAdapter, type RuntimeAdapter } from "../adapter.ts";
import { loopbackPair } from "../channel.ts";
import { RuntimeServer } from "../server.ts";
import { MockEngine, type MockOptions } from "./engine.ts";

export { MockEngine, builtinProjects, type MockOptions, type MockProject, type MockRevision } from "./engine.ts";
export { MOCK_SCENE_LIB, mockLib, mockSceneHtml } from "./scene-lib.ts";

export interface MockRuntime extends RuntimeAdapter {
  readonly engine: MockEngine;
  readonly server: RuntimeServer;
}

/**
 * Functional mock runtime: the real ChannelAdapter client talking to the real RuntimeServer dispatcher over an
 * in-process loopback channel, so validation, cancellation, conflicts and resume behave like a remote runtime.
 */
export function createMockRuntime(o: MockOptions & { latencyMs?: number }): MockRuntime {
  const engine = new MockEngine(o);
  const server = new RuntimeServer(engine);
  engine.emit = (e) => server.emit(e);
  const adapter = new ChannelAdapter({
    kind: "mock",
    open: async () => {
      const [client, srv] = loopbackPair({ latencyMs: o.latencyMs });
      server.accept(srv);
      return client;
    },
    client: { name: "mock-client", version: "0.1.0" },
  });
  return Object.assign(adapter, { engine, server });
}
