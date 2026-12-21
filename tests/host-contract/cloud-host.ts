/** CloudHost factory for the contract kit: the real CloudHost client over real HTTP + WebSocket, against the fake Cloud API. */
import WebSocket from "ws";
import { createCloudHost } from "../../apps/studio/src/host/cloud.ts";
import type { ContractEnv } from "../../packages/runtime/test-kit/index.ts";
import { FAKE_COOKIE, startFakeCloud, type FakeCloud } from "./fake-cloud.ts";

/** the browser sends its session cookie on same-origin calls; Node has no cookie jar, so the test adds it */
export const withCookie = (f: typeof fetch = fetch): typeof fetch => (input, init) => f(input, { ...init, headers: { ...(init?.headers as Record<string, string>), cookie: FAKE_COOKIE } });
export class CookieWebSocket extends WebSocket {
  constructor(url: string, protocols?: string | string[]) {
    super(url, protocols as never, { headers: { cookie: FAKE_COOKIE } });
  }
}

export function cloudDeps(fake: FakeCloud) {
  return { fetch: withCookie(), WebSocketImpl: CookieWebSocket as never, eventsTransport: "websocket" as const, origin: fake.url, runtime: { reconnect: { attempts: 6, baseDelayMs: 20 }, retry: { attempts: 3, baseDelayMs: 10 } } } as const;
}

export async function cloudHostEnv(): Promise<ContractEnv & { fake: FakeCloud }> {
  const fake = await startFakeCloud();
  const host = createCloudHost({ kind: "cloud", api: "/api/studio/host" }, cloudDeps(fake));
  const project = await host.lifecycle.open("mock:ac-16c");
  return {
    host,
    project,
    fake,
    fixture: { text: { element_id: "hook/headline", original: "" }, missing_element_id: "nope/title", unknown_project_id: "mock:nope" },
    close: () => fake.close(),
  };
}
