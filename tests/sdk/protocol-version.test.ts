import { expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { RuntimeServer, loopbackPair } from "@mosio/runtime";
import { MockEngine } from "@mosio/runtime/mock";

it("refuses an incompatible protocol version with E_PROTOCOL_VERSION", async () => {
  const server = new RuntimeServer(new MockEngine({ runtimeJs: readFileSync(new URL("../../crates/mosio/src/runtime.js", import.meta.url), "utf8") }));
  const [c, s] = loopbackPair();
  server.accept(s);
  const reply = new Promise((r) => c.onMessage(r));
  c.send({ v: 9, id: "h", method: "session.hello", params: { protocol: { min: 9, max: 9 }, client: { name: "future", version: "9" } } });
  expect(await reply).toMatchObject({ id: "h", ok: false, error: { code: "E_PROTOCOL_VERSION" } });
});
