// SSR / Node import check against the BUILT packages (npm run build:libs first): every browser entry must import in
// plain Node without DOM globals, and the React bindings must refuse server rendering with a clear message.
// Runs without the "source" condition, i.e. exactly what a consumer resolves (types/default → dist/).
import assert from "node:assert/strict";
assert.equal(typeof globalThis.window, "undefined");
assert.equal(typeof globalThis.HTMLElement, "undefined");
const entries = ["@mosio/protocol", "@mosio/runtime", "@mosio/runtime/mock", "@mosio/sdk", "@mosio/player", "@mosio/player/element", "@mosio/ui", "@mosio/ui/icons", "@mosio/player-react"];
const out = {};
for (const e of entries) {
  const url = import.meta.resolve(e);
  assert.match(url, /\/dist\//, `${e} must resolve to dist/ for consumers, got ${url}`);
  const m = await import(e);
  out[e] = Object.keys(m).length;
}
const { MosioPlayerElement, defineMosioPlayer } = await import("@mosio/player/element");
assert.equal(typeof MosioPlayerElement, "function");
defineMosioPlayer(); // no customElements on the server: must be a no-op, not a throw
const React = await import("react");
const { renderToString } = await import("react-dom/server");
const { MosioPlayer } = await import("@mosio/player-react");
// the Player is DOM-based: server rendering must fail with a clear, actionable message (not a ReferenceError)
assert.throws(() => renderToString(React.createElement(MosioPlayer, { runtime: null, projectId: null })), /client only/);
console.log(JSON.stringify({ ok: true, exports: out, serverRender: "refused with a client-only message" }));
