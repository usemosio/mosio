/**
 * <mosio-player> Web Component: the framework-free embedding interface (third-party apps, vanilla pages).
 * Each element owns its own Player (no shared state between instances).
 *
 *   <mosio-player project="mock:ac-16c" provider="live-html" fit="fit" loop controls></mosio-player>
 *   el.runtime = createMockRuntime({...})   // runtimes are objects, so they are set as a property
 *
 * Events (bubbling, composed): mosio-ready, mosio-frame {frame}, mosio-play, mosio-pause, mosio-error {code,message},
 * mosio-selection, mosio-annotation.
 */
import { Player } from "./player.ts";
import type { PlayerRuntime, ProviderKind } from "./providers/types.ts";
import type { FitMode } from "./viewport.ts";

const CSS = `:host{display:block;position:relative;contain:content;background:#0a0a0f;color:#fafafa;font:12px Inter,system-ui,sans-serif;aspect-ratio:var(--mosio-aspect,auto)}
.wrap{position:absolute;inset:0;display:flex;flex-direction:column}.stage{position:relative;flex:1;min-height:0}
.bar{display:flex;gap:4px;align-items:center;padding:6px 8px;background:#12121a;border-top:1px solid #ffffff14}
button{all:unset;cursor:pointer;padding:4px 8px;border-radius:6px;color:#a1a1aa}button:hover{background:#22222e;color:#fafafa}
.tc{font-variant-numeric:tabular-nums;margin-left:auto;color:#fafafa}.err{position:absolute;left:8px;bottom:8px;background:#1a1a24;border:1px solid #f87171;padding:6px 8px;border-radius:6px;display:none}`;

// SSR-safe: importing this module on a server (no DOM) must not throw; the element only works in a browser
const ElementBase = (typeof HTMLElement === "undefined" ? class {} : HTMLElement) as typeof HTMLElement;

export class MosioPlayerElement extends ElementBase {
  static observedAttributes = ["project", "revision", "provider", "fit", "loop"];
  player: Player | null = null;
  private _runtime: PlayerRuntime | null = null;
  private stageEl: HTMLDivElement;
  private tcEl: HTMLSpanElement;
  private errEl: HTMLDivElement;
  private offs: (() => void)[] = [];

  constructor() {
    super();
    const root = this.attachShadow({ mode: "open" });
    root.innerHTML = `<style>${CSS}</style><div class="wrap"><div class="stage"></div><div class="bar" part="controls"><button data-a="back" aria-label="Previous frame">‹</button><button data-a="toggle" aria-label="Play/pause">▶</button><button data-a="fwd" aria-label="Next frame">›</button><button data-a="loop" aria-label="Loop">loop</button><span class="tc">00:00:00:00</span></div><div class="err" role="status"></div></div>`;
    this.stageEl = root.querySelector(".stage")!;
    this.tcEl = root.querySelector(".tc")!;
    this.errEl = root.querySelector(".err")!;
    root.querySelector(".bar")!.addEventListener("click", (e) => {
      const a = (e.target as HTMLElement).dataset.a;
      const p = this.player;
      if (!p) return;
      if (a === "toggle") void p.toggle();
      else if (a === "back") p.step(-1);
      else if (a === "fwd") p.step(1);
      else if (a === "loop") p.setLoop(!p.store.get().loop);
    });
  }

  get runtime() {
    return this._runtime;
  }
  set runtime(r: PlayerRuntime | null) {
    this._runtime = r;
    void this.reload();
  }

  connectedCallback() {
    (this.shadowRoot!.querySelector(".bar") as HTMLElement).style.display = this.hasAttribute("controls") ? "flex" : "none";
    if (!this.player) {
      this.player = new Player(this.stageEl, { provider: (this.getAttribute("provider") as ProviderKind) || "live-html", fit: (this.getAttribute("fit") as FitMode) || "fit", loop: this.hasAttribute("loop") });
      const p = this.player;
      const fire = (type: string, detail: unknown) => this.dispatchEvent(new CustomEvent(type, { detail, bubbles: true, composed: true }));
      this.offs.push(
        p.frame.subscribe((f) => {
          this.tcEl.textContent = p.timecode(f);
          fire("mosio-frame", { frame: f });
        }),
        p.events.on("ready", (d) => {
          this.style.setProperty("--mosio-aspect", `${d.snapshot.composition.width} / ${d.snapshot.composition.height}`);
          fire("mosio-ready", { projectId: p.projectId });
        }),
        p.events.on("play", (d) => ((this.shadowRoot!.querySelector('[data-a="toggle"]') as HTMLElement).textContent = "❚❚", fire("mosio-play", d))),
        p.events.on("pause", (d) => ((this.shadowRoot!.querySelector('[data-a="toggle"]') as HTMLElement).textContent = "▶", fire("mosio-pause", d))),
        p.events.on("ended", (d) => ((this.shadowRoot!.querySelector('[data-a="toggle"]') as HTMLElement).textContent = "▶", fire("mosio-pause", d))),
        p.events.on("error", (d) => {
          this.errEl.textContent = `${d.code}: ${d.message}`.slice(0, 200);
          this.errEl.style.display = "block";
          fire("mosio-error", d);
        }),
        p.store.select((s) => s.error, (e) => (this.errEl.style.display = e ? "block" : "none")),
        p.events.on("selection", (d) => fire("mosio-selection", d)),
        p.events.on("annotation", (d) => fire("mosio-annotation", d)),
      );
    }
    void this.reload();
  }

  attributeChangedCallback(name: string, old: string | null, val: string | null) {
    if (!this.player || old === val) return;
    if (name === "provider" && val) void this.player.setProvider(val as ProviderKind).catch(() => {});
    else if (name === "fit" && val) this.player.setFit(val as FitMode);
    else if (name === "loop") this.player.setLoop(val !== null);
    else void this.reload();
  }

  private async reload() {
    const project = this.getAttribute("project");
    if (!this.player || !this._runtime || !project) return;
    await this.player.load({ runtime: this._runtime, projectId: project, revisionId: this.getAttribute("revision") || null });
  }

  disconnectedCallback() {
    this.offs.forEach((f) => f());
    this.offs = [];
    this.player?.dispose();
    this.player = null;
  }
}

export function defineMosioPlayer(tag = "mosio-player") {
  if (typeof customElements === "undefined") return; // server: nothing to define
  if (!customElements.get(tag)) customElements.define(tag, class extends MosioPlayerElement {});
}
