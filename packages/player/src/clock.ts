/**
 * Playback clock. Position is always an integer frame derived in ONE step from an anchor:
 *   frame = anchorFrame + floor((now - anchorTime) * speed * num / den)
 * so there is no accumulated drift however long playback runs. Ticks are driven by requestAnimationFrame;
 * the time source is performance.now() by default and can be swapped for a media/audio clock.
 * Looping and playback ranges are applied here, once, for every provider.
 */
import type { FrameRange, FrameRate } from "@mosio/protocol";

export interface ClockEnv {
  now(): number; // ms
  raf(cb: (t: number) => void): number;
  caf(id: number): void;
}

const browserEnv = (): ClockEnv => ({
  now: () => performance.now(),
  raf: (cb) => requestAnimationFrame(cb),
  caf: (id) => cancelAnimationFrame(id),
});

export interface ClockState {
  playing: boolean;
  frame: number;
}

export type TickListener = (frame: number, info: { playing: boolean; wrapped: boolean; ended: boolean }) => void;

export class PlaybackClock {
  rate: FrameRate = { num: 30, den: 1 };
  totalFrames = 1;
  speed = 1;
  loop = false;
  range: FrameRange | null = null;
  private playing = false;
  private frame = 0;
  private anchorTime = 0;
  private anchorFrame = 0;
  private rafId: number | null = null;
  private listeners = new Set<TickListener>();
  /** optional external time source in ms (e.g. media element / AudioContext clock) */
  timeSource: (() => number) | null = null;
  /**
   * Optional master position in composition SECONDS (audio-master playback). When it returns a number the frame is
   * taken from it directly; null falls back to wall-clock timing.
   */
  positionSource: (() => number | null) | null = null;
  constructor(private env: ClockEnv = browserEnv()) {}

  private now() {
    return this.timeSource ? this.timeSource() : this.env.now();
  }
  get isPlaying() {
    return this.playing;
  }
  get position() {
    return this.frame;
  }
  private bounds(): FrameRange {
    const r = this.range;
    if (r && r.end > r.start) return { start: Math.max(0, r.start), end: Math.min(this.totalFrames, r.end) };
    return { start: 0, end: this.totalFrames };
  }
  onTick(fn: TickListener) {
    this.listeners.add(fn);
    return () => void this.listeners.delete(fn);
  }
  private emit(f: number, wrapped = false, ended = false) {
    this.listeners.forEach((l) => l(f, { playing: this.playing, wrapped, ended }));
  }

  play() {
    if (this.playing) return;
    const b = this.bounds();
    if (this.frame < b.start || this.frame >= b.end - 1) this.frame = b.start; // play from start of range when parked at its end
    this.playing = true;
    this.anchor();
    this.emit(this.frame);
    this.schedule();
  }
  pause() {
    if (!this.playing) return;
    this.playing = false;
    if (this.rafId !== null) this.env.caf(this.rafId);
    this.rafId = null;
    this.emit(this.frame);
  }
  seek(frame: number) {
    const f = Math.max(0, Math.min(this.totalFrames - 1, Math.trunc(frame)));
    this.frame = f;
    this.anchor();
    this.emit(f);
  }
  setSpeed(s: number) {
    if (!(s > 0) || !Number.isFinite(s)) throw new RangeError("speed must be > 0");
    this.speed = s;
    this.anchor();
  }
  private anchor() {
    this.anchorTime = this.now();
    this.anchorFrame = this.frame;
  }
  private schedule() {
    this.rafId = this.env.raf(() => this.tick());
  }
  /** exposed for tests and for media-driven providers that push their own time */
  tick() {
    if (!this.playing) return;
    const b = this.bounds();
    const len = b.end - b.start;
    const pos = this.positionSource?.() ?? null;
    let f: number;
    let wrapped = false;
    let ended = false;
    if (pos !== null) {
      const exactPos = (pos * this.rate.num) / this.rate.den;
      // keep the wall-clock anchor on the master's position, so a fallback (audio reloading, autoplay blocked)
      // continues from here instead of jumping to where the old anchor would be
      this.anchorTime = this.now();
      this.anchorFrame = exactPos;
      f = Math.floor(exactPos + 1e-7);
      if (f >= b.end) {
        if (this.loop) {
          f = b.start; // the master (audio) is restarted at the range start by the Player on `wrapped`
          wrapped = true;
        } else {
          f = b.end - 1;
          ended = true;
        }
      }
    } else {
      const fpm = (this.speed * this.rate.num) / (1000 * this.rate.den); // frames per ms
      const exact = this.anchorFrame + (this.now() - this.anchorTime) * fpm; // fractional position
      const candidate = Math.floor(exact + 1e-7); // the same quantity decides "wrap" and "which frame"
      if (candidate >= b.end) {
        if (this.loop && len > 0) {
          // keep the fractional phase across wraps: subtract whole loops, re-anchor at range start
          const k = Math.floor((exact + 1e-7 - b.start) / len);
          let phase = exact - b.start - k * len;
          if (phase < 0) phase = 0; // float residue must not floor to the frame before the range
          if (phase >= len) phase -= len;
          this.anchorFrame = b.start;
          this.anchorTime = this.now() - phase / fpm;
          f = Math.min(b.end - 1, b.start + Math.floor(phase + 1e-7));
          wrapped = true;
        } else {
          f = b.end - 1;
          ended = true;
        }
      } else {
        f = Math.max(b.start, candidate);
      }
    }
    if (f !== this.frame || wrapped) {
      this.frame = f;
      this.emit(f, wrapped, ended);
    }
    if (ended) {
      this.playing = false;
      this.emit(f, false, true);
      return;
    }
    this.schedule();
  }
  /** media providers own playback; they report what they presented and the clock follows */
  follow(frame: number) {
    if (frame === this.frame) return;
    this.frame = frame;
    this.anchor();
    this.emit(frame);
  }
  dispose() {
    this.pause();
    this.listeners.clear();
  }
}
