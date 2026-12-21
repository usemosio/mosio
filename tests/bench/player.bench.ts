/**
 * Player benchmarks. Raw samples → out/sdk-player/raw/bench-<name>.json; summary → bench-summary.json.
 * Mock-runtime numbers measure the Player + live-HTML path (real Core runtime.js inside real iframes) with the
 * mock's deterministic compositions; exact-frame latency in the mock is SYNTHETIC (configured delay) and is labelled.
 *  */
import { test, type Page, type CDPSession } from "@playwright/test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

/* eslint-disable @typescript-eslint/no-explicit-any */
const ROOT = resolve(import.meta.dirname, "../..");
const RAW = join(ROOT, "out/sdk-player/raw");
mkdirSync(RAW, { recursive: true });
const summary: Record<string, unknown> = { env: {} };
if (process.env.MOSIO_CHROME) test.use({ launchOptions: { executablePath: process.env.MOSIO_CHROME, args: ["--autoplay-policy=no-user-gesture-required"] } });
test.describe.configure({ mode: "serial" });

const q = (xs: number[], p: number) => {
  if (!xs.length) return null;
  const s = [...xs].sort((a, b) => a - b);
  return +s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))]!.toFixed(2);
};
const stats = (xs: number[]) => ({ n: xs.length, p50: q(xs, 50), p95: q(xs, 95), max: xs.length ? +Math.max(...xs).toFixed(2) : null, mean: xs.length ? +(xs.reduce((a, b) => a + b, 0) / xs.length).toFixed(2) : null });
/** waits until frame f is on screen (presented signal or lastGood), with a timeout; installed in every page */
const WAIT_INIT = `window.__waitFrame = (p, f, ms = 20000) => new Promise((res, rej) => {
  if (p.stats.lastGood && p.stats.lastGood.frame === f) return res();
  const done = () => { off(); clearInterval(iv); clearTimeout(to); };
  const off = p.presented.subscribe((x) => { if (x === f) { done(); res(); } });
  const iv = setInterval(() => { if (p.stats.lastGood && p.stats.lastGood.frame === f) { done(); res(); } }, 20);
  const to = setTimeout(() => { done(); rej(new Error("timeout waiting for frame " + f)); }, ms);
});`;
test.beforeEach(async ({ page, browser }) => {
  await page.addInitScript(WAIT_INIT);
  (summary.env as Record<string, unknown>).browser = browser.version();
});
const save = (name: string, data: unknown) => writeFileSync(join(RAW, `bench-${name}.json`), JSON.stringify(data, null, 1));

async function vanilla(page: Page) {
  await page.goto("/vanilla.html");
  await page.waitForFunction(() => (window as any).__mosio?.core?.store.get().status === "ready", null, { timeout: 30_000 });
  Object.assign(summary.env as object, await page.evaluate(() => ({ dpr: devicePixelRatio, cores: navigator.hardwareConcurrency, viewport: `${innerWidth}x${innerHeight}` })));
}

/** in-page helper: new Player on a fresh container, returns it */
const mkPlayer = `(async (projectId, provider) => {
  const m = window.__mosio; const P = m.core.constructor;
  const div = document.createElement('div'); div.style.cssText = 'position:fixed;left:0;top:0;width:540px;height:540px;z-index:9';
  document.body.appendChild(div);
  const p = new P(div, { provider });
  await p.load({ runtime: m.runtime, projectId });
  return p;
})`;

test("first & warm preview latency, random seeks (live HTML, mock compositions)", async ({ page }) => {
  await vanilla(page);
  const r = await page.evaluate(async (mk) => {
    const make = eval(mk);
    const waitFrame = (p: any, f: number) => (window as any).__waitFrame(p, f);
    const first: number[] = [];
    for (let i = 0; i < 8; i++) {
      const t0 = performance.now();
      const p = await make("mock:ac-16c", "live-html");
      await waitFrame(p, 0);
      first.push(performance.now() - t0);
      p.dispose();
    }
    const p = await make("mock:ac-16c", "live-html");
    await waitFrame(p, 0);
    // warm: random frames within the loaded scene (hook 0..119)
    const warm: number[] = [];
    let seed = 7;
    const rnd = (n: number) => ((seed = (seed * 1103515245 + 12345) % 2147483648), seed % n);
    for (let i = 0; i < 120; i++) { const f = 1 + rnd(118); if (f === p.presented.get()) continue; const t0 = performance.now(); p.seek(f); await waitFrame(p, f); warm.push(performance.now() - t0); }
    // random across the whole timeline (3 scenes; slots stay warm after first visit)
    const cross: number[] = [];
    for (let i = 0; i < 150; i++) { const f = rnd(450); if (f === p.presented.get()) continue; const t0 = performance.now(); p.seek(f); await waitFrame(p, f); cross.push(performance.now() - t0); }
    // stepping accuracy
    p.seek(200); await waitFrame(p, 200);
    let ok = 0; const step: number[] = [];
    for (let i = 1; i <= 100; i++) { const t0 = performance.now(); p.step(1); await waitFrame(p, 200 + i); step.push(performance.now() - t0); if (p.presented.get() === 200 + i) ok++; }
    for (let i = 1; i <= 50; i++) { p.step(-1); await waitFrame(p, 300 - i); if (p.presented.get() === 300 - i) ok++; }
    // interrupted requests: burst of 40 seeks without waiting, final frame must win
    const t0 = performance.now();
    for (let i = 0; i < 40; i++) p.seek(10 + i * 9);
    await waitFrame(p, 10 + 39 * 9);
    const burst = performance.now() - t0;
    const dropped = p.stats.dropped;
    p.dispose();
    return { first, warm, cross, step, stepOk: ok, burst, dropped };
  }, mkPlayer);
  save("seek-live", r);
  summary.live = { first_preview_ms: stats(r.first), warm_seek_ms: stats(r.warm), random_seek_all_scenes_ms: stats(r.cross), step_ms: stats(r.step), step_accuracy: `${r.stepOk}/150`, burst_40_seeks_settle_ms: +r.burst.toFixed(1) };
});

test("exact-frame provider on the mock (SYNTHETIC 80 ms renderer delay): cache + interrupted requests", async ({ page }) => {
  await vanilla(page);
  const r = await page.evaluate(async (mk) => {
    const make = eval(mk);
    const waitFrame = (p: any, f: number) => (window as any).__waitFrame(p, f);
    const p = await make("mock:ac-16c", "exact-frame");
    await waitFrame(p, 0);
    const uncached: number[] = []; const cached: number[] = [];
    for (const f of [40, 90, 160, 230, 300, 370, 420]) { const t0 = performance.now(); p.seek(f); await waitFrame(p, f); uncached.push(performance.now() - t0); }
    for (const f of [41, 89, 161]) { await new Promise((r) => setTimeout(r, 250)); const t0 = performance.now(); p.seek(f); await waitFrame(p, f); cached.push(performance.now() - t0); }
    const t0 = performance.now(); for (let i = 0; i < 30; i++) p.seek(100 + i * 7); await waitFrame(p, 100 + 29 * 7); const burst = performance.now() - t0;
    p.dispose();
    return { uncached, cached_or_prefetched: cached, burst };
  }, mkPlayer);
  save("exact-mock", r);
  summary.exact_mock_synthetic = { note: "mock renderer delay is configured (80 ms); measures Player overhead + caching, not Core speed", uncached_ms: stats(r.uncached), prefetched_neighbour_ms: stats(r.cached_or_prefetched), burst_30_seeks_settle_ms: +r.burst.toFixed(1) };
});

test("playback smoothness: live HTML 10 s at 30 fps, media proxy 5 s", async ({ page }) => {
  await vanilla(page);
  const r = await page.evaluate(async (mk) => {
    const make = eval(mk);
    const run = async (projectId: string, provider: string, seconds: number) => {
      const p = await make(projectId, provider);
      await new Promise((r) => setTimeout(r, 500));
      p.setMuted(true);
      p.seek(0);
      await new Promise((r) => setTimeout(r, 300));
      const t: number[] = []; const frames: number[] = [];
      const off = p.presented.subscribe((f: number) => { t.push(performance.now()); frames.push(f); });
      const d0 = p.stats.dropped;
      const vid = p.composition.querySelector("video");
      const q0 = vid?.getVideoPlaybackQuality?.();
      await p.play();
      await new Promise((r) => setTimeout(r, seconds * 1000));
      p.pause(); off();
      const q1 = vid?.getVideoPlaybackQuality?.();
      const quality = q0 && q1 ? { decoded: q1.totalVideoFrames - q0.totalVideoFrames, browserDropped: q1.droppedVideoFrames - q0.droppedVideoFrames } : null;
      const iv = t.slice(1).map((x, i) => x - t[i]!);
      const span = frames.length ? frames[frames.length - 1]! - frames[0]! + 1 : 0;
      const res = { presented: frames.length, frameSpan: span, skipped: Math.max(0, span - frames.length), droppedCounter: p.stats.dropped - d0, intervals: iv, mediaSeek: p.provider?.seekStats ?? null, quality };
      p.dispose();
      return res;
    };
    return { live: await run("mock:ac-16c", "live-html", 10), media: await run("mock:ac-16c", "media-proxy", 5) };
  }, mkPlayer);
  save("playback", r);
  const sm = (x: any, expected: number) => ({ expected_frames: expected, browser_video_quality: x.quality, presented: x.presented, frames_skipped: x.skipped, presented_ratio: +(x.presented / Math.max(1, x.frameSpan)).toFixed(3), interval_ms: stats(x.intervals), jank_over_50ms: x.intervals.filter((i: number) => i > 50).length });
  summary.playback = { live_html_10s: sm(r.live, 300), media_proxy_5s: sm(r.media, 150) };
});

test("React render frequency during 5 s playback", async ({ page }) => {
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.waitForTimeout(500);
  await page.evaluate(() => ((window as any).__mosioRenders = {}));
  await page.evaluate(() => (window as any).__mosio.player.play());
  await page.waitForTimeout(5000);
  const r = await page.evaluate(() => { (window as any).__mosio.player.pause(); return { renders: (window as any).__mosioRenders, presented: (window as any).__mosio.player.stats.presented }; });
  save("react-renders", r);
  summary.react_renders_5s = r.renders;
});

test("multiple instances: 4 players playing at once", async ({ page }) => {
  await vanilla(page);
  const r = await page.evaluate(async (mk) => {
    const make = eval(mk);
    const ps = await Promise.all(["mock:ac-16c", "mock:promo-landscape", "mock:opaque-canvas", "mock:long-10min"].map((id) => make(id, "live-html")));
    ps.forEach((p: any, i: number) => { p.root.parentElement.style.left = `${(i % 2) * 545}px`; p.root.parentElement.style.top = `${Math.floor(i / 2) * 545}px`; });
    await new Promise((r) => setTimeout(r, 800));
    const c0 = ps.map((p: any) => p.stats.presented);
    await Promise.all(ps.map((p: any) => p.play()));
    await new Promise((r) => setTimeout(r, 5000));
    ps.forEach((p: any) => p.pause());
    const out = ps.map((p: any, i: number) => ({ project: p.projectId, presented: p.stats.presented - c0[i], dropped: p.stats.dropped, frame: p.frame.get() }));
    ps.forEach((p: any) => p.dispose());
    return out;
  }, mkPlayer);
  save("multi-instance", r);
  summary.multi_instance_4x_5s = r;
});

test("hot reload latency (mock edit → project.changed → double-buffered swap)", async ({ page }) => {
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  await page.evaluate(() => (window as any).__mosio.player.seek(250));
  await page.waitForTimeout(800);
  const r = await page.evaluate(async () => {
    const { player: p, sdk } = (window as any).__mosio;
    const out: { total: number; provider: number }[] = [];
    for (let i = 0; i < 20; i++) {
      const t0 = performance.now();
      const done = new Promise<number>((res) => { const off = p.events.on("reloaded", (e: any) => { off(); res(e.ms); }); });
      await sdk.project("mock:ac-16c").edit.style("kompresor/caption-02", "top", `${1300 + i * 10}px`);
      const ms = await done;
      out.push({ total: performance.now() - t0, provider: ms });
    }
    return { samples: out, frameAfter: p.presented.get(), error: p.store.get().error };
  });
  save("hot-reload", r);
  summary.hot_reload_mock = { total_ms: stats(r.samples.map((s: any) => s.total)), provider_swap_ms: stats(r.samples.map((s: any) => s.provider)), frame_kept: r.frameAfter === 250 };
});

test("revision comparison: 5 s synced playback + mode switches", async ({ page }) => {
  await page.goto("/index.html?compare=1");
  await page.waitForFunction(() => { const c = (window as any).__mosioCompare; return c && c.a.store.get().status === "ready" && c.b.store.get().status === "ready"; }, null, { timeout: 30_000 });
  await page.waitForTimeout(500);
  const r = await page.evaluate(async () => {
    const c = (window as any).__mosioCompare;
    const a0 = c.a.stats.presented, b0 = c.b.stats.presented;
    const desync: number[] = [];
    const off = c.a.presented.subscribe(() => desync.push(Math.abs(c.a.presented.get() - c.b.presented.get())));
    await c.play();
    await new Promise((r) => setTimeout(r, 5000));
    c.pause(); off();
    const modes: Record<string, number> = {};
    for (const m of ["wipe", "difference", "overlay", "split"]) { const t0 = performance.now(); c.setMode(m); await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))); modes[m] = performance.now() - t0; }
    return { a: c.a.stats.presented - a0, b: c.b.stats.presented - b0, aDropped: c.a.stats.dropped, bDropped: c.b.stats.dropped, desync, modes };
  });
  save("compare", r);
  summary.compare_5s = { a_presented: r.a, b_presented: r.b, a_dropped: r.aDropped, b_dropped: r.bDropped, presented_frame_gap: stats(r.desync), mode_switch_ms: r.modes };
});

async function heap(cdp: CDPSession) {
  const m = await cdp.send("Performance.getMetrics");
  const g = (n: string) => m.metrics.find((x) => x.name === n)?.value ?? 0;
  return { heapMB: +(g("JSHeapUsedSize") / 1048576).toFixed(2), nodes: g("Nodes"), frames: g("Frames") };
}

test("memory + long session: 60 s looped playback, 20 provider switches, 20 reloads", async ({ page }) => {
  test.setTimeout(300_000);
  await page.goto("/index.html");
  await page.waitForFunction(() => (window as any).__mosio?.player?.store.get().status === "ready");
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  const samples: { t: number; heapMB: number; nodes: number; frames: number; iframes: number }[] = [];
  const sample = async (t: number) => { await cdp.send("HeapProfiler.collectGarbage"); samples.push({ t, ...(await heap(cdp)), iframes: await page.evaluate(() => document.querySelectorAll("iframe").length) }); };
  await sample(0);
  await page.evaluate(() => { const p = (window as any).__mosio.player; p.setLoop(true); p.play(); });
  for (let t = 10; t <= 60; t += 10) { await page.waitForTimeout(10_000); await sample(t); }
  await page.evaluate(() => (window as any).__mosio.player.pause());
  for (let i = 0; i < 20; i++) await page.evaluate((k) => (window as any).__mosio.player.setProvider(k).catch(() => {}), i % 2 ? "live-html" : "exact-frame");
  await page.evaluate(() => (window as any).__mosio.player.setProvider("live-html"));
  await sample(61);
  for (let i = 0; i < 20; i++) await page.evaluate(() => (window as any).__mosio.player.reload());
  await page.waitForTimeout(1000);
  await sample(62);
  const st = await page.evaluate(() => { const p = (window as any).__mosio.player; return { presented: p.stats.presented, dropped: p.stats.dropped, error: p.store.get().error }; });
  save("long-session", { samples, st });
  summary.long_session = { samples, playback: st, note: "t=61 after 20 provider switches, t=62 after 20 hot reloads; heap after forced GC" };
});

test.afterAll(() => {
  writeFileSync(join(RAW, "bench-summary.json"), JSON.stringify(summary, null, 2));
});
