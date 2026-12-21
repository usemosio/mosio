# Host contract kit

One suite for "where the project lives". `runHostContract(name, make, options)` drives a host through
`host.connect(project)` (a `RuntimeAdapter`: the protocol envelope) and `host.lifecycle` (`info`, `open`).

Covered: session and capabilities (every unsupported feature answers `E_UNSUPPORTED`), reads (snapshot, timeline,
assets, log, check, text runs), error codes (`E_NOT_FOUND`, `E_BAD_REQUEST`, no host paths), mutations with
`base_revision` / `base_tree` (`E_REVISION_CONFLICT`, nothing written) and idempotency replay, commit / diff / rollback,
files read/write with a stale base, event order (`project.changed`, `revision.created`), lifecycle.
Not yet: dropped-channel resume and `session.resynced`, notes, videos, takes/merge (added with the HTTP channel).

## In this repo

`tests/host-contract/run.test.ts` runs the mock always and LocalHost over the real Core when `MOSIO_BIN` is set
(CI: the `sdk-vitest` shard). `npx vitest run tests/host-contract`.

## From another repo (CloudHost)

Check out `usemosio/mosio` at a pinned rev, `npm ci`, and write a factory module in your repo:

```ts
// cloud-host-contract.ts
import type { MakeHostEnv } from "<mosio>/packages/runtime/test-kit/index.ts";
const make: MakeHostEnv = async () => ({
  host,      // a StudioHost (kind "cloud"): lifecycle + connect(project) -> RuntimeAdapter over the test environment
  project,   // the opened fixture project (upload fixtures/w3-promo first)
  fixture: { text: { element_id: "hook/title", original: "Faster videos, zero waiting." }, missing_element_id: "hook/nope", unknown_project_id: "..." },
  close: async () => {},
});
export default { name: "CloudHost", make, options: { timeoutMs: 30_000, hostPaths: ["/var/lib/mosio"] } };
```

Run it with the same file the mosio CI uses:

```
MOSIO_CONTRACT_FACTORY=/path/to/cloud-host-contract.ts npx vitest run tests/host-contract
```

A host passes by being honest: unsupported features must say `E_UNSUPPORTED`; their sections skip.
