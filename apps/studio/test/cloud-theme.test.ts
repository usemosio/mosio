/** The web Studio's theme: kept in this browser under the dashboard's key, so a pick sticks and both follow it. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createCloudHost } from "../src/host/cloud.ts";

const store = new Map<string, string>();
beforeEach(() => {
  store.clear();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => store.get(k) ?? null,
    setItem: (k: string, v: string) => void store.set(k, v),
  });
  vi.stubGlobal("matchMedia", () => ({ matches: false }));
});
afterEach(() => vi.unstubAllGlobals());

const host = () =>
  createCloudHost({ kind: "cloud" } as never, {
    fetch: () => Promise.reject(new Error("no network")),
  }).lifecycle;

describe("cloud Studio theme", () => {
  it("defaults to dark and follows the dashboard's stored theme", async () => {
    expect((await host().settings()).settings.theme).toBe("dark");
    store.set("theme", "light");
    expect((await host().settings()).settings.theme).toBe("light");
  });
  it("saves a picked theme in this browser and reads it back", async () => {
    const view = await host().updateSettings({ theme: "light" });
    expect(view.settings.theme).toBe("light");
    expect(view.browserOnly).toBe(true);
    expect(store.get("theme")).toBe("light");
    expect((await host().settings()).settings.theme).toBe("light");
  });
});
