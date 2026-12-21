/**
 * Project audio with an AUDIO-MASTER clock.
 *
 * Previous design (slaved <audio> elements, 50 ms hard re-seeks) measured ~60 ms A/V offset and ~9 hard seeks/s, and
 * its assets were blocked by CORP. Now:
 *   - tracks are fetched from the runtime's media URL (CORS-enabled for the host) and decoded once with WebAudio;
 *   - playback schedules AudioBufferSourceNodes on the AudioContext timeline at sample-exact offsets;
 *   - the Player's clock reads `positionSec()`: the composition time being HEARD now, derived from
 *     AudioContext.getOutputTimestamp() (includes output latency), plus a small lookahead for video presentation
 *     latency (≈ one display frame), so picture and sound line up at the user's eyes and ears;
 *   - seek / pause / speed / loop restart the sources; nothing ever seeks a playing element in steady state.
 * When no track is usable the Player keeps its wall-clock timing (positionSec() returns null).
 */
import { frameToSeconds, type FrameRate, type ProjectSnapshotData } from "@mosio/protocol";

interface Track {
  id: string;
  url: string;
  startSec: number;
  gain: number;
  buffer: AudioBuffer | null;
  error: string | null;
  /** a timeline clip: where it starts in its file, how long it plays, its fades (composition seconds) and speed */
  offsetSec: number;
  durSec: number;
  fadeInSec: number;
  fadeOutSec: number;
  clipSpeed: number;
}

/** one clip of the media timeline that is heard: an audio-track clip, or a video clip's own sound */
export interface MediaAudioClip {
  id: string;
  url: string;
  startSec: number;
  durSec: number;
  /** where in the file the clip starts (source_in), seconds */
  offsetSec: number;
  /** linear gain: track gain × clip gain */
  gain: number;
  fadeInSec: number;
  fadeOutSec: number;
  speed: number;
}

export interface AudioOptions {
  /** extra lead given to the picture to compensate display latency (default 16.7 ms) */
  videoLatencyMs?: number;
  /** scheduling margin between "play" and the first audible sample (default 40 ms) */
  scheduleAheadMs?: number;
  /**
   * AudioContext latency hint (default "playback"): a larger output buffer is robust against render-thread
   * underruns on loaded machines; its latency is compensated through getOutputTimestamp(), so sync is unaffected.
   */
  latencyHint?: AudioContextLatencyCategory | number;
}

/**
 * The same file asked for as its original: a preview origin may answer a sound's URL with a lighter copy (an AAC proxy of
 * a FLAC or WAV, `preview.inline_media_proxy`), which a browser without an AAC decoder (an open-source Chromium, CEF)
 * cannot decode; `mosio_original=1` asks for the file itself.
 */
export function originalMediaUrl(url: string): string {
  if (/[?&]mosio_original=1(&|$)/.test(url)) return url;
  const at = url.indexOf("#");
  const [base, hash] = at < 0 ? [url, ""] : [url.slice(0, at), url.slice(at)];
  return `${base}${base.includes("?") ? "&" : "?"}mosio_original=1${hash}`;
}

/** `load(url)`, and once more with the original when the browser could not decode what came ([`originalMediaUrl`]). */
export function withOriginalOnDecodeError<T>(url: string, load: (url: string) => Promise<T>): Promise<T> {
  return load(url).catch((e: unknown) => {
    const original = originalMediaUrl(url);
    const name = (e as { name?: string } | null)?.name;
    if ((name !== "EncodingError" && name !== "NotSupportedError") || original === url) throw e;
    return load(original);
  });
}

export class AudioEngine {
  private ctx: AudioContext | null = null;
  private master: GainNode | null = null;
  private tracks: Track[] = [];
  private live: AudioBufferSourceNode[] = [];
  private rate: FrameRate = { num: 30, den: 1 };
  private playing = false;
  private speed = 1;
  /** composition seconds at `startAt`, and the context time at which it is heard */
  private anchorSec = 0;
  private startAt = 0;
  private muted = false;
  private volume = 1;
  private loadSeq = 0;
  /** loop range in composition seconds; wraps are scheduled sample-exactly ahead of time (no restart at the seam) */
  private loopRange: { start: number; end: number } | null = null;
  /** context time up to which loop iterations have been scheduled */
  private scheduledUntil = 0;
  private nextIter = 0;
  private pump: ReturnType<typeof setInterval> | null = null;
  /** samples of (heard position − requested position) are no longer needed; kept for the stats API */
  readonly drift: number[] = [];
  resyncs = 0;
  stalls = 0;
  /** every (re)start of the sources: user actions (play/seek/speed/loop) only; nothing restarts them on its own */
  starts = 0;
  unavailable: string[] = [];
  ready: Promise<void> = Promise.resolve();

  constructor(private o: AudioOptions = {}) {}

  /** called when a suspended context starts running while playing (autoplay unblocked): re-anchor the sources */
  onResumed: (() => void) | null = null;
  private gestureOff: (() => void) | null = null;

  private ensureCtx() {
    if (!this.ctx) {
      const ctx = new AudioContext({ latencyHint: this.o.latencyHint ?? "playback" });
      this.ctx = ctx;
      this.master = ctx.createGain();
      this.master.connect(ctx.destination);
      this.applyVolume();
      ctx.onstatechange = () => {
        if (ctx.state === "running") {
          this.gestureOff?.();
          if (this.playing) this.onResumed?.();
        }
      };
    }
    return this.ctx;
  }

  /**
   * Autoplay policy: a context created without a user gesture stays "suspended". Playback then
   * runs on the wall clock (positionSec() is null) and the first user gesture anywhere on the page resumes audio.
   */
  get blocked() {
    return !!this.ctx && this.playing && this.hasAudio && this.ctx.state !== "running";
  }
  private armGestureResume() {
    if (this.gestureOff || typeof document === "undefined") return;
    const resume = () => void this.ctx?.resume();
    const evs = ["pointerdown", "keydown", "touchend"] as const;
    for (const e of evs) document.addEventListener(e, resume, { capture: true });
    this.gestureOff = () => {
      for (const e of evs) document.removeEventListener(e, resume, { capture: true });
      this.gestureOff = null;
    };
  }

  /** the project's audio list plus the media timeline's audible clips (voice, music, sound effects, footage sound) */
  load(s: ProjectSnapshotData, clips: MediaAudioClip[] = []) {
    // decoded buffers are reused across reloads when the asset URL is unchanged (hot reload must not
    // re-download and re-decode, and must not leave a gap)
    const previous = new Map(this.tracks.filter((t) => t.buffer).map((t) => [t.url, t.buffer!]));
    this.dispose();
    const seq = ++this.loadSeq;
    this.rate = s.composition.rate;
    this.tracks = [];
    for (const a of s.audio) {
      const url = s.assets.find((x) => x.path === a.src)?.url;
      if (!url) {
        this.unavailable.push(a.id);
        continue;
      }
      this.tracks.push({ id: a.id, url, startSec: frameToSeconds(a.start_frame, this.rate), gain: 10 ** (a.gain_db / 20), buffer: previous.get(url) ?? null, error: null, offsetSec: 0, durSec: Infinity, fadeInSec: 0, fadeOutSec: 0, clipSpeed: 1 });
    }
    for (const c of clips) {
      if (!(c.durSec > 0) || !(c.speed > 0)) continue;
      this.tracks.push({ id: c.id, url: c.url, startSec: c.startSec, gain: c.gain, buffer: previous.get(c.url) ?? null, error: null, offsetSec: c.offsetSec, durSec: c.durSec, fadeInSec: c.fadeInSec, fadeOutSec: c.fadeOutSec, clipSpeed: c.speed });
    }
    if (!this.tracks.length) {
      this.ready = Promise.resolve();
      return;
    }
    const ctx = this.ensureCtx();
    // one fetch and decode per file: a sound effect used ten times is decoded once
    const decoded = new Map<string, Promise<AudioBuffer>>();
    const load = (url: string) =>
      fetch(url, { mode: "cors", credentials: "omit" }).then(async (res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return ctx.decodeAudioData(await res.arrayBuffer());
      });
    const decode = (url: string) => {
      let p = decoded.get(url);
      if (!p) {
        p = withOriginalOnDecodeError(url, load);
        decoded.set(url, p);
      }
      return p;
    };
    this.ready = Promise.all(
      this.tracks.map(async (t) => {
        if (t.buffer) return; // reused
        try {
          const buf = await decode(t.url);
          if (seq === this.loadSeq) t.buffer = buf;
        } catch (e) {
          t.error = String((e as Error).message ?? e);
          if (seq === this.loadSeq) this.unavailable.push(t.id);
        }
      }),
    ).then(() => undefined);
  }

  /** at least one decoded track: the clock follows audio */
  get hasAudio() {
    return this.tracks.some((t) => t.buffer);
  }
  get outputLatencySec() {
    return this.ctx ? (this.ctx.outputLatency || this.ctx.baseLatency || 0) : 0;
  }

  private applyVolume() {
    if (this.master) this.master.gain.value = this.muted ? 0 : this.volume;
  }
  setMuted(m: boolean) {
    this.muted = m;
    this.applyVolume();
  }
  setVolume(v: number) {
    this.volume = Math.max(0, Math.min(1, v));
    this.applyVolume();
  }

  private stopSources() {
    if (this.pump) clearInterval(this.pump);
    this.pump = null;
    for (const n of this.live) {
      n.onended = null;
      try {
        n.stop();
      } catch {
        /* not started */
      }
      n.disconnect();
    }
    this.live = [];
  }

  /** loop between two composition frames (end exclusive), or null; takes effect on the next play() */
  setLoop(range: { start: number; end: number } | null) {
    this.loopRange = range && range.end > range.start ? { start: frameToSeconds(range.start, this.rate), end: frameToSeconds(range.end, this.rate) } : null;
  }

  /** schedule composition span [fromSec, toSec) of every track to be heard from context time `at` */
  private scheduleSpan(fromSec: number, toSec: number, at: number) {
    const ctx = this.ctx!;
    for (const t of this.tracks) {
      if (!t.buffer) continue;
      // the clip's audible span in composition time: its length, or what is left of the file after its in-point
      const end = t.startSec + Math.min(t.durSec, Math.max(0, t.buffer.duration - t.offsetSec) / t.clipSpeed);
      const a = Math.max(fromSec, t.startSec);
      const b = Math.min(toSec, end);
      if (b <= a) continue;
      const src = ctx.createBufferSource();
      src.buffer = t.buffer;
      src.playbackRate.value = this.speed * t.clipSpeed;
      const g = ctx.createGain();
      const now = ctx.currentTime;
      const when = at + (a - fromSec) / this.speed;
      const ctxAt = (x: number) => Math.max(now, at + (x - fromSec) / this.speed);
      // fades (linear, as the Core mixes them): the gain at the first heard sample, then ramps on the context clock
      const env = (x: number) => Math.max(0, Math.min(1, t.fadeInSec > 0 ? (x - t.startSec) / t.fadeInSec : 1, t.fadeOutSec > 0 ? (end - x) / t.fadeOutSec : 1));
      const fadingIn = t.fadeInSec > 0 && a < t.startSec + t.fadeInSec;
      const fadingOut = t.fadeOutSec > 0 && b > end - t.fadeOutSec;
      if (!fadingIn && !fadingOut) g.gain.value = t.gain;
      else {
        g.gain.setValueAtTime(t.gain * env(a), ctxAt(a));
        if (fadingIn) g.gain.linearRampToValueAtTime(t.gain * env(Math.min(b, t.startSec + t.fadeInSec)), ctxAt(Math.min(b, t.startSec + t.fadeInSec)));
        if (fadingOut) {
          const f = Math.max(a, end - t.fadeOutSec);
          g.gain.setValueAtTime(t.gain * env(f), ctxAt(f));
          g.gain.linearRampToValueAtTime(t.gain * env(b), ctxAt(b));
        }
      }
      src.connect(g).connect(this.master!);
      src.start(Math.max(when, now), t.offsetSec + (a - t.startSec) * t.clipSpeed, (b - a) * t.clipSpeed);
      src.onended = () => {
        const i = this.live.indexOf(src);
        if (i >= 0) this.live.splice(i, 1);
        src.disconnect();
      };
      this.live.push(src);
    }
  }

  /** keep loop iterations scheduled ≥ 1 s ahead of the output */
  private fillLoop() {
    const L = this.loopRange;
    if (!this.playing || !L || !this.ctx) return;
    const len = (L.end - L.start) / this.speed;
    const now = this.ctx.currentTime;
    // after a main-thread stall: drop iterations that are already over and join the current one mid-way, instead of
    // starting every overdue iteration at once (overlap + phase error)
    while (this.scheduledUntil + len <= now) {
      this.scheduledUntil += len;
      this.nextIter++;
    }
    if (this.scheduledUntil < now) {
      const into = (now - this.scheduledUntil) * this.speed;
      this.scheduleSpan(L.start + into, L.end, now);
      this.scheduledUntil += len;
      this.nextIter++;
    }
    while (this.scheduledUntil < now + 1) {
      this.scheduleSpan(L.start, L.end, this.scheduledUntil);
      this.scheduledUntil += len;
      this.nextIter++;
    }
  }

  /** start (or restart) playback so that composition frame `frame` is heard `scheduleAhead` from now */
  play(frame: number, speed: number) {
    if (!this.hasAudio) return;
    const ctx = this.ensureCtx();
    if (ctx.state !== "running") {
      void ctx.resume().catch(() => {});
      this.armGestureResume();
    }
    this.stopSources();
    this.starts++;
    this.playing = true;
    this.speed = speed;
    this.anchorSec = frameToSeconds(frame, this.rate);
    this.startAt = ctx.currentTime + (this.o.scheduleAheadMs ?? 40) / 1000;
    const L = this.loopRange;
    if (L && this.anchorSec >= L.start && this.anchorSec < L.end) {
      this.scheduleSpan(this.anchorSec, L.end, this.startAt);
      this.scheduledUntil = this.startAt + (L.end - this.anchorSec) / speed;
      this.nextIter = 1;
      this.fillLoop();
      this.pump ??= setInterval(() => this.fillLoop(), 250);
    } else {
      this.scheduleSpan(this.anchorSec, Infinity, this.startAt);
    }
  }

  pause() {
    this.playing = false;
    this.stopSources();
  }

  seek(frame: number) {
    if (this.playing) {
      this.resyncs++; // an explicit seek, not a drift correction
      this.play(frame, this.speed);
    }
  }

  /**
   * Composition time (seconds) being heard right now, plus the video lookahead; null when not audio-driven.
   * Before the first scheduled sample is audible the position holds at the anchor (picture waits for sound).
   */
  positionSec(): number | null {
    // a suspended context does not advance: following it would freeze the picture
    if (!this.playing || !this.ctx || !this.hasAudio || this.ctx.state !== "running") return null;
    const ts = this.ctx.getOutputTimestamp?.();
    let heard: number;
    if (ts && ts.contextTime !== undefined && ts.performanceTime !== undefined && ts.performanceTime > 0) {
      // contextTime = sample at the speaker at performanceTime; extrapolate to now
      heard = ts.contextTime + (performance.now() - ts.performanceTime) / 1000;
    } else {
      heard = this.ctx.currentTime - this.outputLatencySec;
    }
    const lead = (this.o.videoLatencyMs ?? 16.7) / 1000;
    const elapsed = Math.max(0, heard + lead - this.startAt);
    const pos = this.anchorSec + elapsed * this.speed;
    const L = this.loopRange;
    if (L && this.anchorSec >= L.start && this.anchorSec < L.end && pos >= L.end) return L.start + ((pos - L.start) % (L.end - L.start));
    return pos;
  }

  dispose() {
    this.stopSources();
    this.playing = false;
    this.tracks = [];
    this.unavailable = [];
  }

  close() {
    this.gestureOff?.();
    this.dispose();
    void this.ctx?.close();
    this.ctx = null;
  }
}
