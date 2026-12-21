/**
 * Exact frame and timebase semantics.
 *
 * Rule (ADR-001 §3.2, PROJECT-FORMAT.md): time is the rational `t = frame / rate`. Frames are the only
 * authoritative position; seconds exist only at the edges (media element `currentTime`, display) and are
 * always derived from a frame, never accumulated. Rates are reduced rationals so NTSC rates (30000/1001)
 * are representable even though Core v0 only accepts integer fps (`{ num: fps, den: 1 }`).
 */

export interface Rational {
  /** numerator, positive safe integer */
  readonly num: number;
  /** denominator, positive safe integer */
  readonly den: number;
}

export type FrameRate = Rational;

/** Half-open frame range `[start, end)` in one rate. */
export interface FrameRange {
  readonly start: number;
  readonly end: number;
}

const isPosInt = (n: number) => Number.isSafeInteger(n) && n > 0;

function gcd(a: number, b: number): number {
  while (b) [a, b] = [b, a % b];
  return a;
}

export function rational(num: number, den = 1): Rational {
  if (!isPosInt(num) || !isPosInt(den)) throw new RangeError(`E_RATE: ${num}/${den} must be positive integers`);
  const g = gcd(num, den);
  return { num: num / g, den: den / g };
}

/** Core v0 `fps` (integer) → rate. */
export const fpsRate = (fps: number): FrameRate => rational(fps, 1);

export const rateEquals = (a: Rational, b: Rational) => a.num * b.den === b.num * a.den;

/** Nominal integer frames per second used for timecode labels (30000/1001 → 30). */
export const nominalFps = (r: FrameRate) => Math.ceil(r.num / r.den);

export const isFrame = (f: number) => Number.isSafeInteger(f) && f >= 0;

export function assertFrame(f: number, label = "frame"): number {
  if (!isFrame(f)) throw new RangeError(`E_FRAME: ${label} ${f} must be a non-negative integer`);
  return f;
}

/**
 * Seconds at the START of `frame`. Display/media only. Computed in one division from integers,
 * so there is no accumulated drift (frame 1e6 at 30000/1001 is exact to float precision).
 */
export const frameToSeconds = (frame: number, r: FrameRate) => (assertFrame(frame), (frame * r.den) / r.num);

/** Exact microseconds (integer) at the start of `frame`, using BigInt to stay exact for long timelines. */
export function frameToMicros(frame: number, r: FrameRate): bigint {
  return (BigInt(frame) * BigInt(r.den) * 1_000_000n) / BigInt(r.num);
}

/**
 * Seek target for a media element showing `frame`: the middle of the frame interval. Same rule as the
 * Core page runtime (`t / 1000 + 0.5 / fps` in runtime.js), so a decoder rounding either way lands on the
 * intended frame.
 */
export const mediaSeekSeconds = (frame: number, r: FrameRate) => ((2 * frame + 1) * r.den) / (2 * r.num);

/**
 * Frame containing time `seconds` (floor). A tiny epsilon absorbs float error from media clocks, e.g.
 * 0.1 * 30 = 3.0000000000000004 and 0.3 * 10 = 2.9999999999999996 must both map to frame 3.
 */
export function secondsToFrame(seconds: number, r: FrameRate): number {
  // NaN / ±∞ are caller bugs: fail loudly instead of silently showing frame 0. Negative times (a media
  // clock just before its start) clamp to frame 0.
  if (!Number.isFinite(seconds)) throw new RangeError(`E_FRAME: time must be a finite number of seconds, got ${seconds}`);
  if (seconds <= 0) return 0;
  return Math.floor((seconds * r.num) / r.den + 1e-7);
}

/** Exact rescale between rates (floor), BigInt so no intermediate overflow. */
export function rescaleFrame(frame: number, from: FrameRate, to: FrameRate): number {
  assertFrame(frame);
  return Number((BigInt(frame) * BigInt(to.num) * BigInt(from.den)) / (BigInt(to.den) * BigInt(from.num)));
}

export const clampFrame = (f: number, total: number) => Math.max(0, Math.min(Math.max(0, total - 1), Math.trunc(f)));

export function rangeContains(r: FrameRange, f: number) {
  return f >= r.start && f < r.end;
}

export function rangeLength(r: FrameRange) {
  return Math.max(0, r.end - r.start);
}

export function normalizeRange(a: number, b: number): FrameRange {
  return a <= b ? { start: a, end: b } : { start: b, end: a };
}

const pad = (n: number, w = 2) => String(n).padStart(w, "0");

/** SMPTE-style non-drop timecode `HH:MM:SS:FF` (drop-frame is not supported; documented limitation). */
export function formatTimecode(frame: number, r: FrameRate): string {
  const fps = nominalFps(r);
  const ff = frame % fps;
  const totalSec = Math.floor(frame / fps);
  return `${pad(Math.floor(totalSec / 3600))}:${pad(Math.floor(totalSec / 60) % 60)}:${pad(totalSec % 60)}:${pad(ff)}`;
}

/** Compact `SS:FF` (or `M:SS:FF` past a minute), the form used in the Studio transport and ranges. */
export function formatShort(frame: number, r: FrameRate): string {
  const fps = nominalFps(r);
  const ff = frame % fps;
  const totalSec = Math.floor(frame / fps);
  if (totalSec >= 60) return `${Math.floor(totalSec / 60)}:${pad(totalSec % 60)}:${pad(ff)}`;
  return `${pad(totalSec)}:${pad(ff)}`;
}

/** Parse `HH:MM:SS:FF`, `MM:SS:FF`, `SS:FF` or a bare frame number. Throws E_TIMECODE on invalid input. */
export function parseTimecode(text: string, r: FrameRate): number {
  const t = text.trim();
  if (/^\d+$/.test(t)) return Number(t);
  const parts = t.split(":").map((p) => (/^\d+$/.test(p) ? Number(p) : NaN));
  const fps = nominalFps(r);
  if (parts.length < 2 || parts.length > 4 || parts.some(Number.isNaN)) throw new RangeError(`E_TIMECODE: cannot parse '${text}'`);
  const ff = parts.pop()!;
  if (ff >= fps) throw new RangeError(`E_TIMECODE: frame field ${ff} >= ${fps}`);
  const [h = 0, m = 0, s = 0] = parts.length === 3 ? parts : parts.length === 2 ? [0, ...parts] : [0, 0, ...parts];
  return ((h * 60 + m) * 60 + s) * fps + ff;
}
