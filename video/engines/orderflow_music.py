#!/usr/bin/env -S uv run --quiet --script
# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "scipy", "soundfile"]
# ///
"""The Order flow video's music: an original electronic track on the edit's grid.

    video/engines/orderflow_music.py OUT_DIR

Writes OUT_DIR/music.wav (48 kHz, 24-bit, stereo, mastered to -14 LUFS) and
OUT_DIR/grid.json, the frame of every bar and of every accent, which the edit
reads. The instruments are drum_engine.py's (the Trading trailer's), all
synthesised; the arrangement is this video's own. Deterministic from seed 11.

60 fps, 26 frames a beat (138.46 BPM), 4/4 bars of 104 frames from frame 0.

  bars 0-3    intro: a muffled pad and the motif behind a closed filter that
              opens, soft hats, a riser; a beat of silence
  bar 4       DROP: the footprint appears. Kick, bass, claps, the motif bright
  bar 6       the cover: impact, crash
  bar 8       Footprint      bars 8-15, stabs, the motif, a fill
  bar 16      Large orders   bars 16-23, rolling bass, a stutter
  bar 24      Cumulative delta
  bar 28      Volume delta   then the build: filter closes, snare roll, riser
  bar 32      DROP 2: everything together, the supersaw lead, four bars
  bar 36      the end card: one hit on F ringing out to silence
"""

import json
import struct
import subprocess
import sys
import zlib
from pathlib import Path

import numpy as np
import soundfile as sf
from scipy.signal import butter, oaconvolve, resample_poly, sosfilt

SR = 48000
FPS = 60
SPF = SR // FPS  # samples per frame
FRAMES_PER_BEAT = 26
BAR_FRAMES = 4 * FRAMES_PER_BEAT
END_BAR = 36  # the end card's hit
TAIL_FRAMES = 250
FRAMES = END_BAR * BAR_FRAMES + TAIL_FRAMES
LENGTH = FRAMES * SPF
SIXTEENTH = FRAMES_PER_BEAT * SPF // 4
FIRST_BAR = 0  # bar 0's downbeat is the first frame
SEED = 11

FADE_SECONDS = 0.3  # a safety fade over the last, already silent, moment
TARGET_I, TARGET_TP = -14.0, -1.0
KNEE = -7.0  # dBFS, where the master's soft knee starts


def db(x):
    return 10 ** (x / 20)


def seconds(n):
    return np.arange(int(n * SR)) / SR


def band(lo, hi, order=2):
    return butter(order, [lo, hi], btype="bandpass", fs=SR, output="sos")


def lowpass(x, fc, order=2):
    return sosfilt(butter(order, min(fc, 20000), btype="lowpass", fs=SR, output="sos"), x, axis=0)


def highpass(x, fc, order=2):
    return sosfilt(butter(order, fc, btype="highpass", fs=SR, output="sos"), x, axis=0)


def ramp(x, ms):
    """A raised-cosine onset, so nothing starts on a step."""
    n = max(1, int(ms * SR / 1000))
    x[:n] *= (0.5 - 0.5 * np.cos(np.pi * np.arange(n) / n)).reshape((-1,) + (1,) * (x.ndim - 1))
    return x


def tail_off(x, ms=20):
    n = min(len(x), int(ms * SR / 1000))
    x[-n:] *= np.linspace(1, 0, n).reshape((-1,) + (1,) * (x.ndim - 1))
    return x


def peak_to(x, level=1.0):
    return x * (level / np.max(np.abs(x)))


def noise(rng, n, sos=None):
    x = rng.standard_normal(n + 1024)
    return (sosfilt(sos, x) if sos is not None else x)[1024:]


def swept(x, cutoffs, kind="lowpass", chunk=240):
    """A filter whose cutoff moves: run in 5 ms steps, the state carried over."""
    out = np.empty_like(x)
    zi = None
    for i in range(0, len(x), chunk):
        fc = float(np.clip(cutoffs[min(i, len(cutoffs) - 1)], 40, 18000))
        sos = butter(2, [fc / 1.5, min(fc * 1.5, 22000)] if kind == "bandpass" else fc, btype=kind, fs=SR, output="sos")
        if zi is None:
            zi = np.zeros((sos.shape[0], 2))
        out[i : i + chunk], zi = sosfilt(sos, x[i : i + chunk], zi=zi)
    return out


def loud(x, level_db=-12):
    """Every sound leaves its maker equally loud: the RMS of its first 60 ms
    (or of all of it, if shorter) at -12 dB."""
    head = x[: int(0.06 * SR)]
    return x * (db(level_db) / np.sqrt(np.mean(head**2) + 1e-20))


def hz(m):
    return 440.0 * 2 ** ((m - 69) / 12)


def midi(name):
    """'F#5' -> 78, 'Bb4' -> 70."""
    pc = "C D EF G A B".index(name[0])
    rest = name[1:]
    while rest[0] in "#b":
        pc += 1 if rest[0] == "#" else -1
        rest = rest[1:]
    return 12 * (int(rest) + 1) + pc


# --- Oscillators and synths -------------------------------------------------------------------


def saw(f, n, phase=0.0):
    """A band-limited sawtooth (polyBLEP), at a fixed or moving frequency."""
    dt = np.broadcast_to(np.asarray(f, float) / SR, (n,))
    ph = (phase + np.cumsum(dt)) % 1.0
    y = 2 * ph - 1
    a = ph < dt
    x = ph[a] / dt[a]
    y[a] -= x + x - x * x - 1
    b = ph > 1 - dt
    x = (ph[b] - 1) / dt[b]
    y[b] -= x * x + x + x + 1
    return y


def envelope(n, attack, decay=None, sustain=1.0, length=None, release=0.05):
    """Attack, an exponential fall to the sustain level, and a release after length."""
    t = np.arange(n) / SR
    env = np.clip(t / max(attack, 1e-4), 0, 1)
    if decay:
        env = env * (sustain + (1 - sustain) * np.exp(-np.maximum(t - attack, 0) / decay))
    if length is not None:
        env = env * np.where(t < length, 1.0, np.exp(-(t - length) / release))
    return env


def pluck(rng, m, length, bright=1.0):
    """Two detuned saws through a low-pass whose cutoff snaps shut: the motif's voice."""
    n = int((length + 0.35) * SR)
    f = hz(m)
    x = saw(f * 2 ** (6 / 1200), n, rng.random()) + saw(f * 2 ** (-6 / 1200), n, rng.random())
    x += 0.5 * np.sin(2 * np.pi * f * np.arange(n) / SR)
    t = np.arange(n) / SR
    cutoff = f * 1.5 + 5200 * bright * np.exp(-t / 0.085)
    x = swept(x, cutoff)
    x *= envelope(n, 0.002, 0.32, 0.0, length, 0.06)
    return tail_off(loud(ramp(x, 1)), 10)


def supersaw(rng, m, length, cutoff=5000, attack=0.008, release=0.25, voices=7, spread=0.6):
    """Seven saws spread in pitch and across the stereo field."""
    n = int((length + release * 5) * SR)
    f = hz(m)
    out = np.zeros((n, 2))
    for i in range(voices):
        d = (i - (voices - 1) / 2) / ((voices - 1) / 2) if voices > 1 else 0
        y = saw(f * 2 ** (d * 18 / 1200), n, rng.random())
        pan = d * spread
        out[:, 0] += y * np.cos((pan + 1) * np.pi / 4)
        out[:, 1] += y * np.sin((pan + 1) * np.pi / 4)
    out = lowpass(highpass(out, 120), cutoff)
    out *= envelope(n, attack, None, 1, length, release)[:, None]
    held = out[int(attack * SR) : int(attack * SR) + int(0.1 * SR)]  # measured once the attack is over
    return tail_off(ramp(out, 2) * db(-12) / np.sqrt(np.mean(held**2)), 30)


def pad(rng, m, length, cutoff=1800):
    """A warm pad note: four slow saws, a soft attack and a long release."""
    return supersaw(rng, m, length, cutoff=cutoff, attack=0.35, release=0.5, voices=4, spread=0.9)


def bass(rng, m, length, cutoff=700):
    """A warm bass: a saw with a filter blip over a sine an octave down."""
    n = int((length + 0.2) * SR)
    f = hz(m)
    t = np.arange(n) / SR
    x = saw(f, n, 0.5) * 0.6
    x = swept(x, cutoff * (1 + 2.5 * np.exp(-t / 0.05)))
    x += np.sin(2 * np.pi * f / 2 * t) * 0.9 + np.sin(2 * np.pi * f * t) * 0.3
    x *= envelope(n, 0.004, None, 1, length, 0.03)
    return tail_off(loud(ramp(x, 2)), 10)


# --- Drums and effects ------------------------------------------------------------------------


def kick(rng, big=False):
    t = seconds(0.9 if big else 0.55)
    f = 46 + 120 * np.exp(-t / 0.028) + 300 * np.exp(-t / 0.0035)
    phase = 2 * np.pi * np.cumsum(f) / SR
    body = np.sin(phase) * np.exp(-t / (0.42 if big else 0.26))
    body = np.tanh(1.8 * body) / np.tanh(1.8)
    click = np.zeros_like(t)
    n = int(0.003 * SR)
    click[:n] = noise(rng, n, band(1500, 8000)) * np.hanning(n)
    return tail_off(loud(ramp(body + 0.25 * click / np.max(np.abs(click)), 0.2)), 15)


def clap(rng):
    """Three hands just apart, a bit of snare under them, and their tail."""
    t = seconds(0.4)
    x = np.zeros_like(t)
    for k, at in enumerate((0.0, 0.009, 0.019)):
        i = int(at * SR)
        n = len(t) - i
        x[i:] += noise(rng, n, band(900, 3200)) * np.exp(-t[:n] / (0.007 if k < 2 else 0.11))
    body = np.sin(2 * np.pi * 195 * t) * np.exp(-t / 0.05) * 0.5
    snap = noise(rng, len(t), butter(2, 5000, btype="highpass", fs=SR, output="sos")) * np.exp(-t / 0.04) * 0.4
    return tail_off(loud(ramp(x / np.std(x[:2000]) * 0.5 + body + snap, 0.3)), 20)


def snare(rng):
    t = seconds(0.3)
    body = (np.sin(2 * np.pi * 185 * t) + 0.6 * np.sin(2 * np.pi * 330 * t)) * np.exp(-t / 0.05)
    wires = noise(rng, len(t), band(1200, 9000)) * np.exp(-t / 0.09)
    return tail_off(loud(ramp(0.6 * body + wires / np.std(wires[:1000]) * 0.5, 0.3)), 20)


def hat(rng, open_=False):
    t = seconds(0.45 if open_ else 0.09)
    metal = sum(np.sign(np.sin(2 * np.pi * f * t + rng.random() * 6)) for f in (317, 461, 587, 769, 853, 1213))
    x = sosfilt(band(6500, 11500, 3), metal * 0.15 + rng.standard_normal(len(t)))
    x *= np.exp(-t / (0.16 if open_ else 0.022))
    return tail_off(loud(ramp(x, 0.3)), 10)


def shaker(rng):
    t = seconds(0.08)
    x = noise(rng, len(t), band(4000, 11000)) * np.where(t < 0.008, t / 0.008, np.exp(-(t - 0.008) / 0.018))
    return tail_off(loud(x), 10)


def tom(rng, f):
    t = seconds(0.5)
    phase = 2 * np.pi * np.cumsum(f * (1 + 0.6 * np.exp(-t / 0.03))) / SR
    x = np.sin(phase) * np.exp(-t / 0.2) + 0.2 * noise(rng, len(t), band(800, 5000)) * np.exp(-t / 0.01)
    return tail_off(loud(ramp(x, 0.3)), 20)


def crash(rng):
    t = seconds(2.2)
    metal = sum(np.sin(2 * np.pi * f * t + rng.random() * 6) for f in (3170, 4410, 5260, 6790, 8120, 9450))
    x = sosfilt(band(3000, 12000), rng.standard_normal(len(t)) + 0.3 * metal) * np.exp(-t / 0.65)
    x = np.stack([x, sosfilt(band(3000, 12000), rng.standard_normal(len(t))) * np.exp(-t / 0.65)], axis=1)
    return tail_off(loud(ramp(x, 0.5)), 50)


def impact(rng, length=1.6):
    """A deep boom with a dusty thump on top: the card's slam."""
    t = seconds(length)
    f = 38 + 40 * np.exp(-t / 0.08)
    boom = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t / (length / 3))
    thump = noise(rng, len(t), band(60, 900)) * np.exp(-t / 0.05)
    air = noise(rng, len(t), band(400, 4000)) * np.exp(-t / 0.35) * 0.15
    return tail_off(loud(ramp(boom + 0.4 * thump / np.std(thump[:2000]) + air, 0.5)), 50)


def riser(rng, length):
    """White noise through a rising band, and a sine sliding up an octave and a half."""
    n = int(length * SR)
    t = np.arange(n) / SR
    u = t / length
    x = swept(rng.standard_normal(n), 400 * (8000 / 400) ** u, "bandpass")
    x = x / np.std(x) * 0.5 + 0.25 * np.sin(2 * np.pi * np.cumsum(220 * 2 ** (1.5 * u)) / SR)
    x *= u**2
    x = tail_off(ramp(x, 5), 6)
    return x * db(-18) / np.sqrt(np.mean(x[-SR // 10 :] ** 2))  # ends 6 dB under a kick


def reverse_crash(rng, length):
    c = crash(rng)[: int(length * SR)][::-1].copy()
    return tail_off(c, 6)


def downlifter(rng, length=1.7):
    n = int(length * SR)
    t = np.arange(n) / SR
    u = t / length
    x = swept(rng.standard_normal(n), 7000 * (250 / 7000) ** u, "bandpass") * (1 - u) ** 2
    return ramp(x / np.std(x[: SR // 10]), 20) * db(-14)


def room(rng, rt60, pre=0.015, lp=6000):
    """Decaying noise, different left and right, a pre-delay, low-passed."""
    t = seconds(rt60 * 1.3)
    env = np.exp(-6.908 * t / rt60)
    channels = []
    for _ in range(2):
        ir = ramp(highpass(lowpass(rng.standard_normal(len(t)), lp), 150) * env, 2)
        ir = np.concatenate([np.zeros(int(pre * SR)), tail_off(ir, 50)])
        channels.append(ir / np.sqrt(np.sum(ir**2)))
    return np.stack(channels, axis=1)


# --- Harmony and melody -----------------------------------------------------------------------

CHORDS = {  # pitch classes, root first, as written
    "Dm9": "D F A C E", "Bbmaj7": "Bb D F A", "Gm9": "G Bb D F A", "A7sus4": "A D E G", "Fmaj7": "F A C E",
    "C": "C E G D", "Csus4": "C F G D", "Fadd9": "F A C G",
}


def pcs(symbol):
    return [midi(n + "0") % 12 for n in CHORDS[symbol].split()]


def voicing(symbol, lo, hi, previous=None, size=4):
    """Close voice leading: of the chord's tones, the set in range nearest the last chord."""
    tones = pcs(symbol)[1:] if len(pcs(symbol)) > size else pcs(symbol)
    tones = tones[:size]
    options = [[m for m in range(lo, hi + 1) if m % 12 == pc] for pc in tones]
    best, cost = None, None
    for combo in np.array(np.meshgrid(*options)).T.reshape(-1, len(tones)):
        notes = sorted(int(n) for n in combo)
        if notes[-1] - notes[0] > 16:
            continue
        c = sum(abs(a - b) for a, b in zip(notes, previous)) if previous else abs(np.mean(notes) - (lo + hi) / 2)
        if cost is None or c < cost:
            best, cost = notes, c
    return best


# The motif: sixteenths in the bar and their lengths, the same tresillo every time;
# the notes follow the chord.
RHYTHM = [(0, 3), (3, 3), (6, 2), (8, 2), (10, 3), (13, 3)]
MOTIF = {
    "Dm9": "D5 A5 F5 E5 D5 A4", "Bbmaj7": "D5 A5 F5 E5 D5 Bb4", "Gm9": "D5 A5 F5 E5 D5 G4",
    "A7sus4": "E5 A5 G5 E5 D5 A4", "Fmaj7": "C5 A5 F5 E5 C5 A4", "C": "E5 G5 E5 D5 C5 G4",
    "Csus4": "F5 G5 F5 D5 C5 G4",
}
ANSWER = {  # the motif's answer, a third higher: block 8
    "Dm9": "F5 C6 A5 G5 F5 C5", "Bbmaj7": "F5 D6 A5 G5 F5 D5", "Fmaj7": "A5 C6 A5 G5 F5 C5",
    "C": "G5 C6 G5 E5 D5 C5",
}
COUNTER = {  # long notes under the motif: blocks 6 and 9
    "Dm9": "A4", "Bbmaj7": "F4", "Gm9": "Bb4", "A7sus4": "G4", "Csus4": "F4", "C": "E4",
}
ROOTS = {"Dm9": "D2", "Bbmaj7": "Bb1", "Gm9": "G1", "A7sus4": "A1", "Fmaj7": "F2", "C": "C2", "Csus4": "C2",
         "Fadd9": "F1"}

BLOCKS = {
    0: "Dm9 Dm9",
    1: "Dm9 Bbmaj7 Gm9 A7sus4",
    2: "Dm9 Bbmaj7 Gm9 A7sus4",
    3: "Gm9 Bbmaj7 Dm9 A7sus4",
    4: "Dm9 Bbmaj7 Fmaj7 C",
    5: "Bbmaj7 C Dm9 A7sus4",
    6: "Dm9 Bbmaj7 Gm9 A7sus4",
    7: "Dm9 Bbmaj7 Fmaj7 C",
    8: "Dm9 Bbmaj7 Fmaj7 C",
    9: "Gm9 Bbmaj7 Csus4 C",
}


# --- Score ------------------------------------------------------------------------------------


def at(t16):
    return FIRST_BAR + int(t16 * SIXTEENTH)


S16 = SIXTEENTH / SR
BAR = 16 * S16

ACCENTS = {4: "drop", 6: "cover", 8: "footprint", 16: "large", 24: "cvd", 28: "vd", 32: "drop2", 36: "end"}
PROGRESSION = ["Dm9", "Bbmaj7", "Gm9", "A7sus4"]
LIFT = ["Dm9", "Bbmaj7", "Fmaj7", "C"]


def chord_of(bar):
    if bar >= 32:
        return LIFT[(bar - 32) % 4]
    if 24 <= bar < 28:
        return ["Gm9", "Bbmaj7", "Dm9", "A7sus4"][bar % 4]
    if 28 <= bar < 32:
        return LIFT[bar % 4]
    return PROGRESSION[bar % 4]


class Score:
    def __init__(self):
        self.events = []
        self.kicks = []
        self.gates = []
        self.drum_gates = []
        self.sweeps = []  # (start, end, from Hz, to Hz)
        self.closed = []  # (start, end, Hz): the band held behind a filter

    def add(self, t16_or_sample, maker, args=(), level=0.0, pan=0.0, bus="drums", sample=False):
        s = int(t16_or_sample) if sample else at(t16_or_sample)
        self.events.append((s, maker, tuple(args), level, pan, bus))


def compose(rng):
    sc = Score()
    prev = {"pad": None, "saw": None}

    def kick_at(t16, level=0.0, big=False, duck=0.5):
        sc.add(t16, "kick", (big,), level, 0, "drums")
        sc.kicks.append((at(t16), duck))

    # Intro, bars 0-3: everything behind a filter that opens; the drop at bar 4.
    sc.sweeps.append((at(0), at(64), 380, 5200))
    for bar in range(4):
        b, symbol = bar * 16, chord_of(bar)
        prev["pad"] = voicing(symbol, 57, 76, prev["pad"])
        sc.add(b, "pad", (tuple(prev["pad"]), BAR, 2400), -11, 0, "music")
        motif(sc, b, symbol, 0.5 + 0.12 * bar, -6)
        for k in (2, 6, 10, 14):
            sc.add(b + k, "bass", (midi(ROOTS[symbol]) + 12, 1.5 * S16, 500 + 150 * bar), -11 + bar, 0, "music")
        if bar >= 1:
            for k in range(0, 16, 2 if bar < 3 else 1):
                sc.add(b + k, "hat", (False,), -22 + 2 * bar + (2 if k % 4 == 2 else 0), 0.3 - 0.6 * (k % 2), "drums")
        if bar == 3:
            for i, k in enumerate((0, 4, 8, 10, 12, 13, 14, 15)):
                sc.add(b + k, "snare", (), -22 + 1.6 * i, 0, "drums")
    sc.add(at(64) - int(2 * BAR * SR), "riser", (2 * BAR - 4 * S16,), -4, 0, "fx", sample=True)
    sc.gates.append((at(60), at(64) - 1))
    sc.drum_gates.append((at(62), at(64) - 1))

    for bar in range(4, 36):
        b, symbol = bar * 16, chord_of(bar)
        section = max(a for a in ACCENTS if a <= bar)
        big = bar >= 32
        build = bar in (30, 31)
        last_of_block = (bar + 1) in ACCENTS
        if bar in ACCENTS:
            accent(sc, bar, b, symbol, kick_at)
        # Kick, four to the floor.
        if not build:
            for k in (0, 4, 8, 12):
                if k == 0 and bar in ACCENTS:
                    continue
                if last_of_block and k == 12 and bar in (23,):
                    continue
                kick_at(b + k, 0, duck=0.5 if not big else 0.65)
            if bar % 2 == 1 and not last_of_block:
                kick_at(b + 14, -9, duck=0.2)
        # Claps on 2 and 4.
        if not build:
            for k in (4, 12):
                if not (bar == 23 and k == 12):
                    sc.add(b + k, "clap", (), -5, 0, "drums")
        # Hats.
        if not build:
            for k in range(16):
                if bar == 23 and k >= 12:
                    continue
                sc.add(b + k, "hat", (False,), -15 + (2 if k % 4 == 2 else 0) + (1 if big else 0), 0.3 - 0.6 * (k % 2), "drums")
            if bar >= 6:
                for k in (2, 6, 10, 14):
                    sc.add(b + k, "hat", (True,), -15 if not big else -13, -0.25, "drums")
        if section == 16 and not build:
            for k in range(16):
                sc.add(b + k, "shaker", (), -21 + (2 if k % 2 else 0), 0.55, "drums")
        # Bass.
        root = midi(ROOTS[symbol])
        if build:
            pass
        elif section == 16:
            for k in range(16):
                if not (bar == 23 and k >= 12):
                    sc.add(b + k, "bass", (root + (12 if k % 4 == 3 else 0), 0.9 * S16, 800), -7 + (1 if k % 4 == 2 else 0), 0, "music")
        else:
            for k in (2, 6, 10, 14):
                sc.add(b + k, "bass", (root + 12, 1.7 * S16, 900 if big else 700), -6, 0, "music")
            if big or bar < 8:
                sc.add(b, "bass", (root, BAR - 0.05, 300), -9, 0, "music")
        # Pads, saws, stabs.
        prev["pad"] = voicing(symbol, 57, 76, prev["pad"])
        if big:
            prev["saw"] = voicing(symbol, 62, 81, prev["saw"])
            sc.add(b, "chord", (tuple(prev["saw"]), BAR - 0.03, 6500), -12, 0, "music")
            sc.add(b, "pad", (tuple(n - 12 for n in prev["pad"]), BAR, 2200), -16, 0, "music")
        else:
            sc.add(b, "pad", (tuple(prev["pad"]), BAR, 2200 + 60 * bar), -15, 0, "music")
        if section in (8, 24, 28) and not build:
            sv = voicing(symbol, 62, 79, None)
            for k in (2, 6, 10, 14):
                sc.add(b + k, "stab", (tuple(sv), 1.2 * S16, 4000), -15, 0, "music")
        # The motif, and what goes over it.
        if not build:
            if section == 24 or section == 28:
                motif(sc, b, symbol, 0.95, -5, ANSWER if symbol in ANSWER else MOTIF)
            elif not (bar == 23):
                motif(sc, b, symbol, 0.75 if not big else 1.0, -6 if not big else -5)
            if section in (16,) or big:
                motif(sc, b, symbol, 0.9, -12, octave=12)
            if big or section == 4 and bar == 5:
                for (k, length), name in zip(RHYTHM, MOTIF[symbol].split()):
                    sc.add(b + k, "lead", (midi(name), length * S16 - 0.02), -9 if big else -14, 0, "music")
            if section in (16, 32) or (section == 8 and bar >= 12):
                tones = voicing(symbol, 69, 86, None)
                for k in range(16):
                    sc.add(b + k, "pluck", (tones[[0, 1, 2, 3, 2, 1, 3, 2][k % 8] % len(tones)], 0.8 * S16, 0.5),
                           -17, 0.45 if k % 2 else -0.45, "pluck")
            if section == 24:
                sc.add(b, "pluck", (midi(COUNTER[symbol]), BAR - 0.05, 0.25), -12, -0.3, "pluck")
        # Fills into the next accent.
        if bar == 7:
            for i, k in enumerate((8, 10, 12, 14)):
                sc.add(b + k, "snare", (), -14 + 2 * i, 0, "drums")
        if bar == 15:
            sc.add(at(b + 16) - int(BAR * SR), "riser", (BAR - 0.02,), -6, 0, "fx", sample=True)
            for i, (k, f) in enumerate(((8, 220), (10, 185), (11, 160), (12, 140), (14, 120), (15, 100))):
                sc.add(b + k, "tom", (f,), -10 + i, 0.4 - 0.15 * i, "drums")
        if bar == 23:
            sc.gates.append((at(b + 12), at(b + 16) - 1))
            for i, k in enumerate(range(12, 16)):
                sc.add(b + k, "clap", (), -12 + 2 * i, 0, "drums")
        if bar == 27:
            sc.add(at(b + 16) - int(BAR * SR), "revcrash", (BAR,), -10, 0, "fx", sample=True)
            for i, k in enumerate(range(12, 16)):
                sc.add(b + k, "snare", (), -12 + 1.5 * i, 0, "drums")
        if bar == 30:
            sc.sweeps.append((at(b - 16), at(b + 28), 14000, 900))
            sc.closed.append((at(b + 28), at(b + 32), 900))
            roll = [4 * i for i in range(4)] + [16 + 2 * i for i in range(4)] + [24 + i for i in range(4)]
            for i, k in enumerate(roll):
                sc.add(b + k, "snare", (), -18 + 0.9 * i, 0, "drums")
            sc.add(at(b), "riser", (2 * BAR - 4 * S16 - 0.01,), -2, 0, "fx", sample=True)
            sc.gates.append((at(b + 28), at(b + 32) - 1))
            kick_at(b, -4, duck=0.3)
            kick_at(b + 8, -4, duck=0.3)
            # the band, quiet, through the build
            for bb in (b, b + 16):
                sc.add(bb, "pad", (tuple(prev["pad"]), BAR, 1200), -14, 0, "music")
                motif(sc, bb, chord_of(bb // 16), 0.6, -9)
        if bar == 35:
            roll = [8, 10, 12, 13, 14, 15]
            for i, k in enumerate(roll):
                sc.add(b + k, "snare", (), -13 + 1.2 * i, 0, "drums")
    final(sc, 36 * 16, prev, kick_at)
    for a in ACCENTS:
        if a in (4, 32):
            continue  # the drops have their own silence before them
        hit = at(a * 16)
        sc.drum_gates.append((hit - SIXTEENTH, hit - 1))
    return sc


def motif(sc, b, symbol, bright, level, table=MOTIF, octave=0):
    table = table if symbol in table else MOTIF
    for (k, length), name in zip(RHYTHM, table[symbol].split()):
        sc.add(b + k, "pluck", (midi(name) + octave, length * S16 - 0.01, bright), level - (2 if k in (6, 8) else 0),
               0.15 if octave else 0.0, "pluck")


def accent(sc, bar, t, symbol, kick_at):
    drop = bar in (4, 32)
    kick_at(t, 1.0 if drop else 0.0, big=True, duck=0.85)
    sc.add(t, "impact", (2.2 if drop else 1.4,), 0 if drop else -3, 0, "hits")
    sc.add(t, "crash", (), -7 if drop else -10, 0, "hits")
    sv = voicing(symbol, 62, 79, None)
    sc.add(t, "stab", (tuple(sv), 3 * S16, 6000), -6 if drop else -8, 0, "hits")
    if drop:
        sc.add(t, "downlifter", (), -6, 0, "fx")
    sc.add(t + 8, "clap", (), -3, 0, "hits")
    sv = voicing(symbol, 64, 81, None)
    sc.add(t + 8, "stab", (tuple(sv), 1.5 * S16, 3000), -13, 0.1, "hits")


def final(sc, t, prev, kick_at):
    kick_at(t, 1.5, big=True, duck=0.0)
    sc.add(t, "impact", (3.0,), 0, 0, "end")
    sc.add(t, "crash", (), -6, 0, "end")
    chord = voicing("Fadd9", 60, 81, prev["saw"])
    sc.add(t, "chord", (tuple(chord), 2.2, 5000), -8, 0, "end")
    sc.add(t, "pad", (tuple(voicing("Fadd9", 53, 72, prev["pad"])), 2.6, 2000), -12, 0, "end")
    sc.add(t, "bass", (midi("F1"), 2.4, 400), -4, 0, "end")
    sc.add(t, "pluck", (midi("A5"), 1.0, 1.0), -4, 0, "endpluck")
    sc.add(t, "pluck", (midi("F5"), 1.0, 1.0), -8, 0, "endpluck")
    sc.add(t, "clap", (), -2, 0, "end")
    sc.add(t + 8, "pluck", (midi("C6"), 0.5, 0.6), -14, 0.3, "endpluck")


# --- Rendering --------------------------------------------------------------------------------


class Maker:
    def __init__(self, rng):
        self.rng, self.cache = rng, {}

    def take(self, name, args, takes=4):
        key = (name, args, int(self.rng.integers(takes)))
        if key not in self.cache:
            self.cache[key] = self.make(name, args)
        return self.cache[key]

    def make(self, name, args):
        r = self.rng
        if name in ("chord", "pad", "stab"):
            notes, length, cutoff = args
            maker = pad if name == "pad" else supersaw
            kw = {} if name == "pad" else {"release": 0.05 if name == "stab" else 0.3}
            out = sum(maker(r, m, length, cutoff=cutoff, **kw) for m in notes)
            return out / np.sqrt(len(notes))
        if name == "lead":
            return supersaw(r, args[0], args[1], cutoff=7000, release=0.08, voices=5, spread=0.3)
        return {
            "kick": lambda: kick(r, *args), "clap": lambda: clap(r), "snare": lambda: snare(r), "hat": lambda: hat(r, *args),
            "shaker": lambda: shaker(r), "tom": lambda: tom(r, *args), "crash": lambda: crash(r),
            "impact": lambda: impact(r, *args), "riser": lambda: riser(r, *args), "revcrash": lambda: reverse_crash(r, *args),
            "downlifter": lambda: downlifter(r), "pluck": lambda: pluck(r, *args), "bass": lambda: bass(r, *args),
        }[name]()


def place(bus, at_, x, pan=0.0):
    if at_ >= len(bus):
        return
    end = min(len(bus), at_ + len(x))
    x = x[: end - at_]
    if x.ndim == 1:
        left, right = np.cos((pan + 1) * np.pi / 4), np.sin((pan + 1) * np.pi / 4)
        bus[at_:end, 0] += x * left * np.sqrt(2)
        bus[at_:end, 1] += x * right * np.sqrt(2)
    else:
        bus[at_:end] += x


def sidechain(kicks):
    """The pump: every kick ducks the band and lets it swell back over 150 ms."""
    t = seconds(0.45)
    shape = np.minimum(1, t / 0.004) * np.exp(-t / 0.11)
    duck = np.zeros(LENGTH)
    for s, depth in kicks:
        end = min(LENGTH, s + len(shape))
        duck[s:end] = np.maximum(duck[s:end], depth * shape[: end - s])
    return 1 - duck


def delay(x, beats=0.75, feedback=0.38, repeats=6):
    """A ping-pong delay, a dotted eighth, each repeat darker."""
    d = int(beats * 4 * SIXTEENTH)
    out = np.zeros((len(x), 2))
    y = x.copy()
    for r in range(1, repeats + 1):
        y = lowpass(y, 5000 - 500 * r)
        s = d * r
        if s >= len(x):
            break
        out[s:, r % 2] += y[: len(x) - s] * feedback**r
    return out


def mix(rng):
    sc = compose(rng)
    maker = Maker(rng)
    buses = {name: np.zeros((LENGTH, 2)) for name in ("drums", "music", "pluck", "hits", "fx", "end", "endpluck")}
    for s, name, args, level, pan, bus in sc.events:
        place(buses[bus], s, maker.take(name, args) * db(level), pan)

    pump = sidechain(sc.kicks)[:, None]
    band_ = buses["music"] * pump + buses["pluck"] * (0.5 + 0.5 * pump)
    for s, e, f0, f1 in sc.sweeps:  # the band's filter closing before the drop
        n = e - s
        cut = f0 * (f1 / f0) ** (np.arange(n) / n)
        for c in range(2):
            band_[s:e, c] = swept(band_[s:e, c], cut)
    for s, e, f in sc.closed:
        for c in range(2):
            band_[s:e, c] = lowpass(band_[s:e, c], f)
    def gate(x, s, e):
        n = e - s
        g = np.zeros(n)
        g[:240] = np.linspace(1, 0, 240)  # 5 ms out
        g[-48:] = np.linspace(0, 1, 48)  # and back in for the hit
        x[s:e] *= g[:, None]

    for s, e in sc.gates:
        gate(band_, s, e)
    for s, e in sc.drum_gates:
        gate(buses["drums"], s, e)

    hall = room(rng, 2.0, 0.02, 7000)
    drum_room = room(rng, 0.6, 0.008, 9000)
    end_hall = room(rng, 2.6, 0.02, 6000)
    wet = np.zeros((LENGTH, 2))

    def send(x, ir, level):
        mono = x.mean(axis=1)
        for c in range(2):
            wet[:, c] += oaconvolve(mono, ir[:, c])[:LENGTH] * db(level)

    send(buses["drums"], drum_room, -16)
    send(band_, hall, -15)
    band_ *= db(-2.5)  # the band sits under the cards
    send(buses["hits"] + buses["fx"], hall, -10)
    echoes = delay((buses["pluck"] + buses["endpluck"]).mean(axis=1))
    send(buses["end"] + buses["endpluck"], end_hall, -7)
    out = buses["drums"] + band_ + buses["hits"] + buses["fx"] + wet + echoes * db(-9)
    arc = np.zeros(LENGTH)
    for bar, gain in [(0, -4.0), (4, -1.0), (8, -1.0), (16, -0.4), (24, 0.0), (28, 0.2), (32, 1.0)]:
        arc[at(bar * 16) :] = gain
    arc = np.convolve(arc, np.ones(2400) / 2400, mode="same")  # 50 ms glides, hidden under the cards
    out = out * db(arc)[:, None] + buses["end"] + buses["endpluck"]
    out = highpass(out, 25)
    fade = int(FADE_SECONDS * SR)
    out[-fade:] *= np.cos(np.linspace(0, np.pi / 2, fade))[:, None] ** 2
    return out / np.max(np.abs(out)) * db(-3)


def grid():
    return {"fps": FPS, "frames": FRAMES, "frames_per_beat": FRAMES_PER_BEAT, "bar_frames": BAR_FRAMES,
            "bars": [b * BAR_FRAMES for b in range(END_BAR + 1)],
            "accents": {name: bar * BAR_FRAMES for bar, name in ACCENTS.items()}}


# --- Mastering ----------------------------------------------------------------------------


def measure(path):
    err = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-i", str(path), "-af",
                          f"loudnorm=I={TARGET_I}:TP={TARGET_TP}:LRA=20:print_format=json", "-f", "null", "-"],
                         capture_output=True, text=True, check=True).stderr
    return json.loads(err[err.rindex("{") : err.rindex("}") + 1])


def true_peak_envelope(x):
    """The 4x oversampled peak of every sample, both channels."""
    up = np.abs(resample_poly(x, 4, 1, axis=0)).max(axis=1)
    return up[: len(x) * 4].reshape(-1, 4).max(axis=1)


def saturate(x, knee, ceiling):
    """A soft knee, run at 4x so its harmonics do not fold back: untouched
    under the knee, bending smoothly towards the ceiling over it."""
    up = resample_poly(x, 4, 1, axis=0)
    over = np.abs(up) > knee
    span = ceiling - knee
    up[over] = np.sign(up[over]) * (knee + span * np.tanh((np.abs(up[over]) - knee) / span))
    return resample_poly(up, 1, 4, axis=0)[: len(x)]


def limit(x, ceiling, release_ms=30):
    """A lookahead peak limiter on 1 ms blocks: the gain is down before a peak
    arrives, so attacks keep their time, and it lets go quickly."""
    block = SR // 1000
    n = -(-len(x) // block)
    peaks = np.pad(true_peak_envelope(x), (0, n * block - len(x))).reshape(n, block).max(axis=1)
    want = np.minimum(1.0, ceiling / np.maximum(peaks, 1e-12))
    g = np.empty(n)
    held, release = 1.0, np.exp(-1 / release_ms)
    for i in range(n):
        held = min(want[i], 1 - (1 - held) * release)
        g[i] = held
    # Min over +-3 blocks, then a 5-block average: smooth, and never above
    # what any block in reach needs.
    padded = np.pad(g, 3, constant_values=1.0)
    g = np.min(np.stack([padded[k : k + n] for k in range(7)]), axis=0)
    g = np.convolve(np.pad(g, 2, mode="edge"), np.ones(5) / 5, mode="valid")
    centres = np.arange(n) * block + block / 2
    gain = np.interp(np.arange(len(x)), centres, g)
    print(f"  limiter: deepest gain reduction {-20 * np.log10(g.min()):.1f} dB")
    return x * gain[:, None]


def master(raw, out):
    first = measure(raw)
    chain = (f"loudnorm=I={TARGET_I}:TP={TARGET_TP}:LRA=20:measured_I={first['input_i']}:measured_TP={first['input_tp']}"
             f":measured_LRA={first['input_lra']}:measured_thresh={first['input_thresh']}:offset={first['target_offset']}"
             f":linear=true:print_format=json,aresample={SR}")
    err = subprocess.run(["ffmpeg", "-hide_banner", "-nostats", "-y", "-i", str(raw), "-af", chain,
                          "-c:a", "pcm_s24le", str(out)], capture_output=True, text=True, check=True).stderr
    applied = json.loads(err[err.rindex("{") : err.rindex("}") + 1])
    print(f"loudnorm pass 1: I {first['input_i']} LUFS, TP {first['input_tp']} dBTP, "
          f"pass 2 mode: {applied['normalization_type']}")
    if applied["normalization_type"] == "linear":
        x, _ = sf.read(out)
    else:
        # loudnorm gave up on linear (the PA peaks would pass the ceiling) and
        # went dynamic, which pumps and smears attacks. Instead: plain gain, a
        # soft knee that rounds the PA's stacked surdo peaks (they carry little
        # loudness), and a fast lookahead limiter as the true-peak guard.
        x, _ = sf.read(raw)
        gain_db = TARGET_I - float(first["input_i"])
        for _ in range(8):
            used = gain_db
            y = x * db(used)
            before = 20 * np.log10(np.abs(y).max())
            y = saturate(y, db(KNEE), db(TARGET_TP - 0.2))
            print(f"  gain {used:+.2f} dB: peak {before:+.1f} dBFS into the knee, "
                  f"{20 * np.log10(np.abs(y).max()):+.1f} out")
            y = limit(y, db(TARGET_TP - 0.4))
            sf.write(out, y, SR, subtype="PCM_24")
            got = float(measure(out)["input_i"])
            if abs(got - TARGET_I) < 0.05:
                break
            gain_db += TARGET_I - got
        x = y
        print(f"fallback: gain {used:+.2f} dB, knee at {KNEE} dBFS, lookahead limiter")
    x = x[:LENGTH] if len(x) >= LENGTH else np.pad(x, ((0, LENGTH - len(x)), (0, 0)))
    sf.write(out, x, SR, subtype="PCM_24")
    final = measure(out)
    print(f"mastered: I {final['input_i']} LUFS, TP {final['input_tp']} dBTP, LRA {final['input_lra']} LU")
    return x, final


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(SEED)
    raw = mix(rng)
    sf.write(out / "music-raw.wav", raw.astype(np.float32), SR, subtype="FLOAT")
    x, final = master(out / "music-raw.wav", out / "music.wav")
    (out / "grid.json").write_text(json.dumps(grid(), indent=1) + "\n")
    print(f"{len(x)} samples, {len(x) / SR:.4f} s")
    if float(final["input_tp"]) > TARGET_TP or abs(float(final["input_i"]) - TARGET_I) > 0.5:
        sys.exit("loudness or true peak off target")


if __name__ == "__main__":
    main()
