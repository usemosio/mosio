#!/usr/bin/env python3
"""The film's music bed, synthesised from nothing (no samples, no licence): 30 bars at 120 bpm, F minor to A flat, 60 s, 48 kHz stereo.
   python3 tools/music.py assets/audio/bed.flac      needs numpy and ffmpeg; same seed, same samples."""
import subprocess, sys
import numpy as np

SR, BPM = 48000, 120
BEAT = 60 / BPM
BAR = 4 * BEAT
BARS = 30
N = int(SR * BAR * BARS)
rng = np.random.default_rng(20)
mix = np.zeros((N, 2))
wet = np.zeros((N, 2))


def hz(m):
    return 440 * 2 ** ((m - 69) / 12)


def lowpass(x, fc):
    """One-pole pair (12 dB/oct), done in the frequency domain so it has no state."""
    f = np.fft.rfftfreq(len(x), 1 / SR)
    return np.fft.irfft(np.fft.rfft(x) / (1 + (f / fc) ** 2), len(x))


def highpass(x, fc):
    return x - lowpass(x, fc)


def put(sig, t, gain=1.0, pan=0.0, send=0.0):
    i = int(round(t * SR))
    if i >= N:
        return
    sig = sig[: N - i]
    st = np.stack([sig * np.cos((pan + 1) * np.pi / 4), sig * np.sin((pan + 1) * np.pi / 4)], 1) * gain * 1.414
    mix[i : i + len(sig)] += st
    if send:
        wet[i : i + len(sig)] += st * send


def env(n, a, d, curve=5.0):
    t = np.arange(n) / SR
    return np.minimum(1, t / max(a, 1e-4)) * np.exp(-np.maximum(0, t - a) * curve / d)


def saw(f, n, det=0.0):
    t = np.arange(n) / SR
    out = np.zeros(n)
    for c in (-det, 0, det):
        ph = f * (1 + c)
        for k in range(1, int(min(40, 9000 / ph)) + 1):
            out += np.sin(2 * np.pi * ph * k * t + k * 0.7 * (1 + c * 100)) / k
    return out / 3


def pluck(m, length=0.34, bright=2600):
    n = int(SR * 0.6)
    return lowpass(saw(hz(m), n, 0.002), bright) * env(n, 0.003, length)


def kick():
    n = int(SR * 0.34)
    t = np.arange(n) / SR
    ph = 2 * np.pi * (47 * t + 95 * (1 - np.exp(-t * 34)) / 34)
    return np.sin(ph) * np.exp(-t * 9.5) + 0.25 * np.exp(-t * 400) * rng.uniform(-1, 1, n)


def clap():
    n = int(SR * 0.22)
    t = np.arange(n) / SR
    x = highpass(lowpass(rng.uniform(-1, 1, n), 7000), 1100)
    e = sum(np.where(t >= d, np.exp(-(t - d) * (170 if d < 0.02 else 24)), 0) for d in (0, 0.009, 0.021))
    return x * e


def hat(open_=False):
    n = int(SR * (0.2 if open_ else 0.05))
    t = np.arange(n) / SR
    return highpass(rng.uniform(-1, 1, n), 7600) * np.exp(-t * (18 if open_ else 95))


def bass(m, length):
    n = int(SR * length)
    t = np.arange(n) / SR
    x = np.sin(2 * np.pi * hz(m) * t) + 0.42 * lowpass(saw(hz(m), n), 520)
    return x * np.minimum(1, t / 0.004) * np.minimum(1, (length - t) / 0.02)


KICK, CLAP, HAT, OHAT = kick(), clap(), hat(), hat(True)
# chords: Fm9  Dbmaj9  Ab  Eb(add4)
CH = [(29, [56, 60, 63, 67]), (25, [56, 60, 63, 65]), (32, [55, 60, 63, 68]), (27, [55, 58, 63, 68])]
ARP = [0, 2, 1, 3, 2, 0, 3, 1]

# sections in bars, on the film's scene changes: 0 title, 3 speed, 7.75 edit, 12.5 agents, 19.75 engine, 22 the sheets meet, 25 outro, 28 logo
for b in range(BARS):
    t0 = b * BAR
    root, notes = CH[b % 4] if b < 28 else (32, [56, 60, 63, 68])
    full = 3 <= b < 12 or 22 <= b < 27
    light = 12 <= b < 21 or b == 27
    # pad
    if b < 28:
        n = int(SR * (BAR + 0.5))
        t = np.arange(n) / SR
        pad = sum(saw(hz(m), n, 0.0035) for m in notes) / 4
        fc = 700 + 90 * b if b < 3 else (1500 if full else 1000)
        pad = lowpass(pad, fc) * np.minimum(1, t / 0.08) * np.minimum(1, np.maximum(0, (BAR + 0.5 - t) / 0.5))
        if full or light:  # ducks under the kick
            pad *= 1 - 0.6 * np.exp(-((t % BEAT)) * 9)
        put(pad, t0, 0.17 if full else 0.2, 0, 0.35)
    # arp
    if b < 28:
        for i in range(16 if (full or b >= 21) else 8):
            step = BEAT / 4 if (full or b >= 21) else BEAT / 2
            m = notes[ARP[i % 8] % 4] + (12 if (i // 4) % 2 else 0)
            put(pluck(m, 0.3, 1500 + (1700 if full else 600)), t0 + i * step, 0.15 if full else 0.13, 0.55 * (-1) ** i, 0.5)
    # bass
    if full:
        for i, l in ((0, 0.4), (1.5, 0.22), (2, 0.4), (3, 0.22), (3.5, 0.22)):
            put(bass(root + 12 if i == 3.5 else root, l), t0 + i * BEAT, 0.3)
    elif light:
        put(bass(root, 0.9), t0, 0.26)
        put(bass(root, 0.4), t0 + 2.5 * BEAT, 0.24)
    # drums
    if full or (light and b < 21):
        for q in range(4):
            if full or q % 2 == 0:
                put(KICK, t0 + q * BEAT, 0.62)
            if q % 2 == 1:
                put(CLAP, t0 + q * BEAT, 0.3 if full else 0.2, 0, 0.3)
            put(HAT, t0 + (q + 0.5) * BEAT, 0.16 if full else 0.1, 0.25)
            if full:
                put(HAT, t0 + (q + 0.25) * BEAT, 0.06, -0.3)
                put(HAT, t0 + (q + 0.75) * BEAT, 0.08, -0.3)
        if full:
            put(OHAT, t0 + 3.5 * BEAT, 0.12, 0.3)

# the title: one hit on each beat 1 of the first bars, then a riser into every new part
for t0 in (0.0, 3.0, 4.0):
    put(KICK, t0, 0.6, 0, 0.3)
    put(bass(29, 0.5), t0, 0.24)


def riser(end, length, gain):
    n = int(SR * length)
    t = np.arange(n) / n
    x = highpass(rng.uniform(-1, 1, n), 900) * t ** 2.4
    y = np.sin(2 * np.pi * np.cumsum(180 * 2 ** (2.2 * t)) / SR) * t ** 2 * 0.35
    put((x + y) * np.minimum(1, (1 - t) * 60), end - length, gain, 0, 0.3)


riser(3 * BAR, 1.6, 0.16)
riser(22 * BAR, 2.4, 0.2)
riser(28 * BAR, 1.8, 0.18)


def crash(t0, gain, d=1.7):
    n = int(SR * 2.4)
    t = np.arange(n) / SR
    put(highpass(rng.uniform(-1, 1, n), 4200) * np.exp(-t * 5 / d), t0, gain, 0, 0.4)


for b, g in ((3, 0.12), (7.75, 0.08), (22, 0.16), (25, 0.09), (28, 0.16)):
    crash(b * BAR, g)

# the last chord, on the logo, rings to the end
n = int(SR * 4)
t = np.arange(n) / SR
last = sum(lowpass(saw(hz(m), n, 0.003), 2400) for m in (44, 56, 60, 63, 68, 72)) / 6
put(last * np.minimum(1, t / 0.006) * np.exp(-t * 0.95) * np.minimum(1, (4 - t) / 0.7), 28 * BAR, 0.55, 0, 0.4)
put(bass(32, 2.2) * np.exp(-np.arange(int(SR * 2.2)) / SR * 1.4), 28 * BAR, 0.36)
put(KICK, 28 * BAR, 0.7)
for i, m in enumerate((68, 72, 75, 80)):
    put(pluck(m, 0.5, 4200), 28 * BAR + 0.5 + i * 0.125, 0.16, 0.3 * (-1) ** i, 0.7)

# a small room: noise with an exponential tail, one per side
rn = int(SR * 1.5)
rt = np.arange(rn) / SR
for c in range(2):
    ir = lowpass(highpass(rng.standard_normal(rn), 250), 5200) * np.exp(-rt * 4.4)
    ir /= np.sqrt(np.sum(ir ** 2))
    L = 1 << int(np.ceil(np.log2(N + rn)))
    mix[:, c] += np.fft.irfft(np.fft.rfft(wet[:, c], L) * np.fft.rfft(ir, L), L)[:N] * 0.34

mix = np.stack([highpass(mix[:, c], 28) for c in range(2)], 1)
mix *= 0.9 / np.max(np.abs(mix))
mix = np.tanh(mix * 1.7) / np.tanh(1.7) * 0.8
mix[-int(0.25 * SR) :] *= np.linspace(1, 0, int(0.25 * SR))[:, None]
pcm = np.round(mix * 32767).astype("<i2").tobytes()
subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "s16le", "-ar", str(SR), "-ac", "2", "-i", "-", "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:a", "+bitexact", "-c:a", "flac", sys.argv[1]], input=pcm, check=True)
