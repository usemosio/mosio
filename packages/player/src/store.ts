/**
 * Tiny per-instance observable store with selector subscriptions (no globals, no framework).
 * High-frequency playback position is NOT in the store: it lives in a FrameSignal so per-frame updates never
 * wake subscribers of slower state (React re-renders only components that read the frame).
 */
export type Listener<T> = (value: T, prev: T) => void;

export class Store<S extends object> {
  private s: S;
  private subs = new Set<(s: S, prev: S) => void>();
  constructor(init: S) {
    this.s = init;
  }
  get = (): S => this.s;
  set(patch: Partial<S> | ((s: S) => Partial<S>)) {
    const p = typeof patch === "function" ? patch(this.s) : patch;
    let changed = false;
    for (const k in p) if (!Object.is(p[k], this.s[k])) changed = true;
    if (!changed) return;
    const prev = this.s;
    this.s = { ...this.s, ...p };
    this.subs.forEach((f) => f(this.s, prev));
  }
  /** whole-state subscription (useSyncExternalStore-compatible) */
  subscribe = (fn: () => void): (() => void) => {
    const f = () => fn();
    this.subs.add(f);
    return () => void this.subs.delete(f);
  };
  /** fires only when the selected slice changes (Object.is or custom equality) */
  select<T>(sel: (s: S) => T, fn: Listener<T>, eq: (a: T, b: T) => boolean = Object.is): () => void {
    let cur = sel(this.s);
    const f = (s: S) => {
      const next = sel(s);
      if (eq(next, cur)) return;
      const prev = cur;
      cur = next;
      fn(next, prev);
    };
    this.subs.add(f);
    return () => void this.subs.delete(f);
  }
}

/** Single-value signal for the presented frame. */
export class FrameSignal {
  private v = 0;
  private subs = new Set<(f: number) => void>();
  get = () => this.v;
  set(f: number) {
    if (f === this.v) return;
    this.v = f;
    this.subs.forEach((s) => s(f));
  }
  subscribe = (fn: (f: number) => void): (() => void) => {
    this.subs.add(fn);
    return () => void this.subs.delete(fn);
  };
}

export class Emitter<E extends Record<string, unknown>> {
  private m = new Map<keyof E, Set<(p: never) => void>>();
  on<K extends keyof E>(k: K, fn: (p: E[K]) => void): () => void {
    let s = this.m.get(k);
    if (!s) this.m.set(k, (s = new Set()));
    s.add(fn as (p: never) => void);
    return () => void s!.delete(fn as (p: never) => void);
  }
  emit<K extends keyof E>(k: K, p: E[K]) {
    this.m.get(k)?.forEach((f) => (f as (p: E[K]) => void)(p));
  }
}
