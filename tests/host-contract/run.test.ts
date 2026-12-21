/**
 * Runs the host contract kit (packages/runtime/test-kit) against every host available here:
 *   - the in-process mock, always;
 *   - LocalHost over the real Core, when MOSIO_BIN points at a built `mosio` (skipped otherwise, like tests/sdk/local-core);
 *   - any host named by MOSIO_CONTRACT_FACTORY (path to a module whose default export is `{ name, make, options? }`),
 *     which is how the cloud repo runs the same suite against CloudHost.
 */
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { describe, it } from "vitest";
import { mockHostEnv, runHostContract, type ContractOptions, type MakeHostEnv } from "../../packages/runtime/test-kit/index.ts";
import { localHostEnv } from "./local-host.ts";

runHostContract("mock", mockHostEnv, { timeoutMs: 20_000 });

const BIN = process.env.MOSIO_BIN;
if (BIN) {
  let hostPaths: string[] = [];
  runHostContract("LocalHost (real Core)", async () => {
    const env = await localHostEnv(BIN);
    hostPaths = env.hostPaths;
    return env;
  }, { timeoutMs: 180_000, get hostPaths() { return hostPaths; } });
} else {
  describe("host contract: LocalHost (real Core)", () => it.skip("needs MOSIO_BIN", () => {}));
}

const FACTORY = process.env.MOSIO_CONTRACT_FACTORY;
if (FACTORY) {
  const mod = (await import(pathToFileURL(resolve(FACTORY)).href)) as { default: { name: string; make: MakeHostEnv; options?: ContractOptions } };
  runHostContract(mod.default.name, mod.default.make, mod.default.options);
}
