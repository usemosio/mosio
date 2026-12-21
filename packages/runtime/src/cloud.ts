/**
 * CloudRuntime: a `RuntimeAdapter` for a project served by the Cloud API (docs/STUDIO-CLOUD-HOST.md 3.1).
 * Routing by method: a method with a `browser` handler runs in the page (snapshot derive, inspection, stills ...: added
 * by later PRs), every other method is forwarded to the host over `httpChannel`. Capabilities are the host's plus what
 * the page itself provides, so the UI offers exactly what works. With no browser handlers this is the plain client.
 */
import { METHODS, MosioError, featureOf, type CapabilitiesData, type FeatureName, type MethodName, type MethodParams, type MethodResult } from "@mosio/protocol";
import type { z } from "zod";
import type { HelloResult } from "@mosio/protocol";
import { ChannelAdapter, type CallOptions, type ConnectionState, type RuntimeAdapter } from "./adapter.ts";
import { openHttpChannel, type HttpChannelOptions, type SeqCursor } from "./http.ts";

/** runs a method in the page; `forward` calls the host for the same method family (e.g. to read the manifest) */
export type BrowserHandler<M extends MethodName> = (
  params: MethodParams<M>,
  ctx: { opts: CallOptions; forward: RuntimeAdapter["call"] },
) => Promise<MethodResult<M>> | MethodResult<M>;

export interface BrowserMethods {
  /** features the page provides, merged into the host's capability map (`supported: true`) */
  features?: Partial<Record<FeatureName, { note?: string }>>;
  handlers?: { [M in MethodName]?: BrowserHandler<M> };
}

export interface CloudRuntimeOptions extends Omit<HttpChannelOptions, "seq"> {
  browser?: BrowserMethods;
  client?: { name: string; version: string };
  defaultTimeoutMs?: number;
  /** event-stream reconnect: attempts and the first delay (doubles each time) */
  reconnect?: { attempts: number; baseDelayMs: number } | false;
}

export class CloudRuntime implements RuntimeAdapter {
  readonly kind = "cloud" as const;
  private inner: ChannelAdapter;
  private merged: { from: CapabilitiesData; out: CapabilitiesData } | null = null;
  constructor(private o: CloudRuntimeOptions) {
    const seq: SeqCursor = { value: 0 };
    this.inner = new ChannelAdapter({
      kind: "cloud",
      client: o.client,
      defaultTimeoutMs: o.defaultTimeoutMs,
      reconnect: o.reconnect ?? { attempts: 8, baseDelayMs: 500 },
      open: () => openHttpChannel({ ...o, seq }),
    });
  }

  get state(): ConnectionState {
    return this.inner.state;
  }

  /** the host's capabilities plus the page's */
  get capabilities(): CapabilitiesData | null {
    const from = this.inner.capabilities;
    if (!from) return null;
    if (this.merged?.from === from) return this.merged.out;
    const add = this.o.browser?.features ?? {};
    const features = { ...from.features };
    for (const [name, v] of Object.entries(add)) features[name] = { supported: true, provisional: false, ...(v?.note ? { note: v.note } : {}) };
    const out = { ...from, features };
    this.merged = { from, out };
    return out;
  }

  async connect(): Promise<z.output<typeof HelloResult>> {
    const hello = await this.inner.connect();
    return { ...hello, capabilities: this.capabilities ?? hello.capabilities };
  }

  supports(feature: FeatureName) {
    return this.capabilities?.features[feature]?.supported === true;
  }

  async call<M extends MethodName>(method: M, params: MethodParams<M>, opts: CallOptions = {}): Promise<MethodResult<M>> {
    const handler = this.o.browser?.handlers?.[method] as BrowserHandler<M> | undefined;
    if (!handler) return this.inner.call(method, params, opts);
    if (this.inner.state !== "open") await this.inner.connect();
    const feature = featureOf(method, params);
    if (feature && !this.supports(feature)) throw new MosioError("E_UNSUPPORTED", `${method} is not supported by the cloud runtime`, { details: { feature } });
    const v = METHODS[method].params.safeParse(params);
    if (!v.success) throw new MosioError("E_BAD_REQUEST", `${method}: ${v.error.issues.map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`);
    const result = await handler(v.data as MethodParams<M>, { opts, forward: (m, p, op) => this.inner.call(m, p, op) });
    const parsed = METHODS[method].result.safeParse(result);
    if (!parsed.success) throw new MosioError("E_BAD_RESPONSE", `${method} result failed validation: ${parsed.error.issues.slice(0, 3).map((i) => `${i.path.join(".")}: ${i.message}`).join("; ")}`);
    return parsed.data as MethodResult<M>;
  }

  subscribe(fn: Parameters<RuntimeAdapter["subscribe"]>[0]) {
    return this.inner.subscribe(fn);
  }

  onState(fn: (s: ConnectionState) => void) {
    return this.inner.onState(fn);
  }

  close() {
    return this.inner.close();
  }

  /** test hook: drop the transport without closing (simulates a network failure) */
  _dropTransport() {
    this.inner._dropTransport();
  }
}
