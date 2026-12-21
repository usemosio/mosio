import { Player } from "@mosio/player";
import { defineMosioPlayer, type MosioPlayerElement } from "@mosio/player/element";
import { makeRuntime } from "./runtime.ts";

defineMosioPlayer();
const runtime = makeRuntime("mock");
for (const id of ["wc1", "wc2"]) (document.getElementById(id) as MosioPlayerElement).runtime = runtime;

const core = new Player(document.getElementById("core")!, { provider: "live-html", loop: true });
void core.load({ runtime, projectId: "mock:opaque-canvas" });
const $ = (id: string) => document.getElementById(id)!;
core.frame.subscribe(() => ($("tc").textContent = core.timecode()));
core.events.on("error", (e) => ($("log").textContent = `${e.code}: ${e.message}`));
core.events.on("selection", (s) => ($("log").textContent = JSON.stringify(s?.pick ?? null)));
$("play").onclick = () => void core.toggle();
$("back").onclick = () => core.step(-1);
$("fwd").onclick = () => core.step(1);
$("exact").onclick = () => void core.setProvider("exact-frame");
$("live").onclick = () => void core.setProvider("live-html");
Object.assign(window, { __mosio: { core, runtime, wc1: $("wc1"), wc2: $("wc2") } });
