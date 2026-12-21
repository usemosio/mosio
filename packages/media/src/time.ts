// Clip time math, identical to the Rust Core (crates/mosio/src/media.rs, hybrid.rs). BigInt-exact rationals so a
// browser preview picks the same source frame as the export. Parity is tested against Core output in
// tests/media/parity.test.ts.
import type { Clip, FrameIndex, Rational } from "./types.ts";

const gcd = (a: bigint, b: bigint): bigint => {
  a = a < 0n ? -a : a;
  b = b < 0n ? -b : b;
  while (b) [a, b] = [b, a % b];
  return a || 1n;
};

export class Q {
  readonly n: bigint;
  readonly d: bigint;
  constructor(n: bigint, d: bigint = 1n) {
    if (d === 0n) throw new Error("E_RATIONAL: zero denominator");
    if (d < 0n) [n, d] = [-n, -d];
    const g = gcd(n, d);
    this.n = n / g;
    this.d = d / g;
  }
  static of(v: number | string | Rational | undefined, fallback: Q): Q {
    if (v === undefined || v === null) return fallback;
    if (typeof v === "object") return new Q(BigInt(v.num), BigInt(v.den));
    const s = String(v).trim();
    if (s.includes("/")) {
      const [a, b] = s.split("/");
      return new Q(BigInt(a!.trim()), BigInt(b!.trim()));
    }
    const neg = s.startsWith("-");
    const body = s.replace(/^[-+]/, "");
    const [ip, fp = ""] = body.split(".");
    if (!/^\d*$/.test(ip!) || !/^\d*$/.test(fp) || fp.length > 9) throw new Error(`E_RATIONAL: cannot parse '${s}'`);
    const num = BigInt((ip || "0") + fp);
    return new Q(neg ? -num : num, 10n ** BigInt(fp.length));
  }
  add(o: Q) {
    return new Q(this.n * o.d + o.n * this.d, this.d * o.d);
  }
  sub(o: Q) {
    return new Q(this.n * o.d - o.n * this.d, this.d * o.d);
  }
  mul(o: Q) {
    return new Q(this.n * o.n, this.d * o.d);
  }
  div(o: Q) {
    return new Q(this.n * o.d, this.d * o.n);
  }
  floor(): bigint {
    const q = this.n / this.d;
    return this.n % this.d !== 0n && this.n < 0n ? q - 1n : q;
  }
  toNumber() {
    return Number(this.n) / Number(this.d);
  }
  toRational(): Rational {
    return { num: Number(this.n), den: Number(this.d) };
  }
}

/** Last frame whose pts <= t (sample-and-hold; what a `<video>` shows after seeking to t). */
export function frameAt(index: FrameIndex, t: Q): number {
  const tb = new Q(BigInt(index.time_base.num), BigInt(index.time_base.den));
  const target = Number(t.div(tb).floor()) + index.pts[0]!;
  let lo = 0;
  let hi = index.pts.length - 1;
  if (target < index.pts[0]!) return 0;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (index.pts[mid]! <= target) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** Source media time sampled for clip-local frame k: middle of the output frame interval (same rule as the
 * page runtime's `<video>` seek and the SDK protocol's `mediaSeekSeconds`). */
export function clipSourceTime(clip: Pick<Clip, "source_in" | "speed">, k: number, fps: number): Q {
  const sin = Q.of(clip.source_in, new Q(0n));
  const speed = Q.of(clip.speed, new Q(1n));
  return sin.add(new Q(BigInt(2 * k + 1), BigInt(2 * fps)).mul(speed));
}

export function clipSourceFrame(clip: Pick<Clip, "source_in" | "speed">, k: number, fps: number, index: FrameIndex): number {
  return frameAt(index, clipSourceTime(clip, k, fps));
}

/** Source seconds consumed by the whole clip. */
export function clipSourceSpan(clip: Pick<Clip, "source_in" | "speed" | "frames">, fps: number): { in: number; out: number } {
  const sin = Q.of(clip.source_in, new Q(0n));
  const out = sin.add(new Q(BigInt(clip.frames), BigInt(fps)).mul(Q.of(clip.speed, new Q(1n))));
  return { in: sin.toNumber(), out: out.toNumber() };
}

/** First sample (48 kHz) of project frame f — the Core's audio clock. */
export const frameToSample = (f: number, fps: number) => Math.floor((f * 48000) / fps);

export function formatTimecode(frame: number, fps: number, compact = false) {
  const s = Math.floor(frame / fps);
  const ff = String(frame % fps).padStart(2, "0");
  const mm = String(Math.floor(s / 60) % 60).padStart(2, "0");
  const ss = String(s % 60).padStart(2, "0");
  return compact ? `${mm}:${ss}` : `${String(Math.floor(s / 3600)).padStart(2, "0")}:${mm}:${ss}:${ff}`;
}

export function formatDuration(us: number | null | undefined) {
  if (us == null) return "—";
  const s = us / 1e6;
  if (s < 60) return `${s.toFixed(1)} s`;
  return `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
}

export function formatRate(r: Rational) {
  if (!r.den) return "—";
  const v = r.num / r.den;
  return Number.isInteger(v) ? `${v}` : v.toFixed(3).replace(/0+$/, "");
}
