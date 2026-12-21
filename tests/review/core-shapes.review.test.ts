/** Review: deriver fidelity against the Core's ACTUAL output shapes (crates/mosio/src/inspect.rs:28). */
import { expect, it } from "vitest";
import { boxFromCore } from "@mosio/protocol";

// inspect.rs emits `rect: [x, y, width, height]`; the deriver now parses it.
it("boxFromCore parses the Core's array rect", () => {
  const b = boxFromCore({ id: "hook/title", rect: [140, 329, 1100, 269.3], visible: true });
  expect(b.rect).toEqual({ x: 140, y: 329, width: 1100, height: 269.3 });
});

it("boxFromCore rejects a rect it cannot interpret instead of inventing a 0×0 box", () => {
  expect(() => boxFromCore({ id: "x/y", rect: "nonsense" })).toThrow(/E_BAD_RESPONSE/);
  expect(() => boxFromCore({ id: "x/y", rect: [1, 2, 3] })).toThrow(/E_BAD_RESPONSE/);
});
