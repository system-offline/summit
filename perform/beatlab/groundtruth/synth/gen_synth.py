#!/usr/bin/env python3
"""Beat Lab A: synthetic test tracks with exactly known beats.

    python gen_synth.py OUTDIR [TRUTHDIR] [only_id ...]

Writes OUTDIR/<id>.wav (44.1 kHz stereo 24-bit) and TRUTHDIR/<id>.json (beatlab.truth/1, default
../truth next to this file). Deterministic (fixed seeds). Needs numpy + scipy.

Everything is rendered at 8x the output rate with hit starts on that grid (start error <= 1.5 us),
then decimated with a zero-phase FIR, so hits start at fractional output samples like real audio.
The truth `onset` is the analytic start of the hit (convention onset_start/1).
"""
import json
import os
import sys
import wave

import numpy as np
from scipy import signal

SR = 44100
OS = 8
HR = SR * OS


# ---------------------------------------------------------------- instruments (rendered at HR)

def kick(rng, vel=1.0, attack_ms=0.4, f0=170.0, f1=48.0, sweep=0.030, decay=0.16, click=0.5):
    n = int(0.45 * HR)
    t = np.arange(n) / HR
    f = f1 + (f0 - f1) * np.exp(-t / sweep)
    ph = 2 * np.pi * np.cumsum(f) / HR
    a = attack_ms / 1000.0
    env = np.where(t < a, 0.5 - 0.5 * np.cos(np.pi * t / a), np.exp(-(t - a) / decay))
    y = np.sin(ph) * env
    if click > 0:
        nz = rng.standard_normal(int(0.006 * HR))
        nz = signal.lfilter(*signal.butter(2, [2500 / (HR / 2), 9000 / (HR / 2)], "band"), nz)
        tc = np.arange(len(nz)) / HR
        ce = np.where(tc < 0.0002, tc / 0.0002, np.exp(-(tc - 0.0002) / 0.0012))
        y[: len(nz)] += click * nz * ce / (np.abs(nz * ce).max() + 1e-9)
    return vel * y


def snare(rng, vel=1.0, attack_ms=0.3):
    n = int(0.30 * HR)
    t = np.arange(n) / HR
    a = attack_ms / 1000.0
    env = np.where(t < a, 0.5 - 0.5 * np.cos(np.pi * t / a), np.exp(-(t - a) / 0.07))
    tone = 0.5 * np.sin(2 * np.pi * 195 * t) * np.exp(-t / 0.05) + 0.3 * np.sin(2 * np.pi * 330 * t) * np.exp(-t / 0.03)
    nz = rng.standard_normal(n)
    nz = signal.lfilter(*signal.butter(2, [1200 / (HR / 2), 11000 / (HR / 2)], "band"), nz)
    return vel * (tone + 0.8 * nz / np.abs(nz).max()) * env


def hat(rng, vel=1.0, decay=0.025):
    n = int(0.12 * HR)
    t = np.arange(n) / HR
    nz = rng.standard_normal(n)
    nz = signal.lfilter(*signal.butter(2, 7000 / (HR / 2), "high"), nz)
    env = np.where(t < 0.0003, t / 0.0003, np.exp(-(t - 0.0003) / decay))
    return vel * 0.35 * nz / np.abs(nz).max() * env


def clap(rng, vel=1.0):
    """Three bursts 9 ms apart then a tail; the onset is the first burst (flagged 'flam')."""
    n = int(0.25 * HR)
    y = np.zeros(n)
    for k, g in enumerate([0.6, 0.8, 1.0]):
        m = int(0.25 * HR) - int(k * 0.009 * HR)
        t = np.arange(m) / HR
        nz = rng.standard_normal(m)
        nz = signal.lfilter(*signal.butter(2, [900 / (HR / 2), 6000 / (HR / 2)], "band"), nz)
        d = 0.008 if k < 2 else 0.06
        env = np.where(t < 0.0003, t / 0.0003, np.exp(-(t - 0.0003) / d))
        y[int(k * 0.009 * HR):] += g * nz / np.abs(nz).max() * env
    return vel * 0.8 * y


def tom(rng, vel=1.0, f=110.0):
    n = int(0.3 * HR)
    t = np.arange(n) / HR
    env = np.where(t < 0.0005, t / 0.0005, np.exp(-(t - 0.0005) / 0.09))
    return vel * np.sin(2 * np.pi * (f * t + 0.3 * f * 0.03 * (1 - np.exp(-t / 0.03)))) * env


def bass_note(dur, f, vel=0.5, attack=0.004):
    n = int(dur * HR)
    t = np.arange(n) / HR
    y = np.sin(2 * np.pi * f * t) + 0.4 * np.sin(4 * np.pi * f * t) + 0.2 * np.sin(6 * np.pi * f * t)
    env = np.minimum(1, t / attack) * np.minimum(1, (dur - t) / 0.01).clip(0, 1)
    return vel * y * env


class Mix:
    def __init__(self, dur, seed):
        self.n = int(dur * HR)
        self.x = np.zeros(self.n)
        self.rng = np.random.default_rng(seed)
        self.dur = dur

    def add(self, t, y):
        i = int(round(t * HR))
        if i < 0 or i >= self.n:
            return None
        m = min(len(y), self.n - i)
        self.x[i:i + m] += y[:m]
        return i / HR  # the exact start that was rendered

    def pad(self, chord=(220.0, 277.18, 329.63), level=0.12, duck=None):
        """Sustained detuned chord; `duck(t)` = gain curve for a sidechain pump."""
        t = np.arange(self.n) / HR
        y = np.zeros(self.n)
        for f in chord:
            for det in (-0.6, 0.0, 0.7):
                ff = f * 2 ** (det / 120)
                y += signal.sawtooth(2 * np.pi * ff * t + self.rng.uniform(0, 6.28)) / 9
        y = signal.lfilter(*signal.butter(2, 1800 / (HR / 2)), y)
        if duck is not None:
            y *= duck
        self.x += level * y

    def noise_floor(self, level=0.004):
        self.x += level * self.rng.standard_normal(self.n)

    def render(self):
        y = signal.resample_poly(self.x, 1, OS, window=("kaiser", 14.0))  # zero-phase
        y = np.tanh(y * 0.9) / 0.9 * 0.7  # gentle master saturation, memoryless (no time shift)
        return y


def duck_curve(n, beat_times, depth=0.85, release=0.18):
    g = np.ones(n)
    for bt in beat_times:
        i = int(round(bt * HR))
        m = int(release * 3 * HR)
        if i >= n or i < 0:
            continue
        t = np.arange(min(m, n - i)) / HR
        g[i:i + len(t)] = np.minimum(g[i:i + len(t)], 1 - depth * np.exp(-t / release))
    return g


# ---------------------------------------------------------------- tempo maps

def beats_const(bpm, t0, dur):
    p = 60.0 / bpm
    return t0 + p * np.arange(int((dur - t0 - 0.5) / p))


def beats_from_bpm_fn(bpm_fn, t0, dur):
    """Integrate a tempo curve bpm(t) to beat times (0.1 ms steps)."""
    out = [t0]
    t, phase, dt = t0, 0.0, 1e-4
    while t < dur - 0.6:
        phase += bpm_fn(t) / 60.0 * dt
        t += dt
        if phase >= 1.0:
            # linear back-interpolation inside the step
            over = (phase - 1.0) / (bpm_fn(t) / 60.0)
            out.append(t - over)
            phase -= 1.0
    return np.array(out)


# ---------------------------------------------------------------- truth helpers

def beat(i, pulse, onset, inst, bar_pos, flags=(), conf=1.0):
    return {"i": i, "bar_pos": int(bar_pos), "pulse": round(float(pulse), 7),
            "onset": None if onset is None else round(float(onset), 7), "inst": inst,
            "conf": conf if onset is not None else 0.0, "sigma_ms": 0.002 if onset is not None else None,
            "flags": list(flags) + ([] if onset is not None else ["interp"])}


def write(outdir, truthdir, tid, mix, beats, sections, notes, offbeat=()):
    y = mix.render()
    st = np.stack([y, y], 1)
    # small stereo decorrelation in the noise floor only (keeps mono sum exact)
    pcm = np.clip(st, -1, 1)
    q = (pcm * (2 ** 23 - 1)).astype(np.int32)
    b = np.zeros((len(q) * 2, 3), dtype=np.uint8)
    flat = q.reshape(-1)
    b[:, 0] = flat & 0xFF
    b[:, 1] = (flat >> 8) & 0xFF
    b[:, 2] = (flat >> 16) & 0xFF
    os.makedirs(outdir, exist_ok=True)
    with wave.open(os.path.join(outdir, tid + ".wav"), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(3)
        w.setframerate(SR)
        w.writeframes(b.tobytes())
    ibis = np.diff([b_["pulse"] for b_ in beats])
    truth = {"schema": "beatlab.truth/1", "id": tid, "kind": "synthetic", "path": tid + ".wav",
             "audio": {"sample_rate": SR, "frames": len(y), "codec": "pcm", "trim_start": 0},
             "convention": "onset_start/1", "bpm_median": round(float(60 / np.median(ibis)), 4),
             "beats_per_bar": 4, "beats": beats, "sections": sections,
             "offbeat_onsets": [round(float(t), 7) for t in offbeat], "notes": notes}
    os.makedirs(truthdir, exist_ok=True)
    json.dump(truth, open(os.path.join(truthdir, tid + ".json"), "w"), indent=1)
    print(f"{tid}: {len(beats)} beats, {truth['bpm_median']} BPM median, {len(y) / SR:.1f} s")


# ---------------------------------------------------------------- the tracks

def s01_const_edm(o, td):
    """128.00 BPM four-on-the-floor, offbeat hats, offbeat bass, sidechained pad. The easy case: the
    floor for any algorithm (expect < 0.05 ms)."""
    m = Mix(90, 1)
    bt = beats_const(128.0, 0.2137, m.dur)
    beats = []
    for i, t in enumerate(bt):
        on = m.add(t, kick(m.rng, 1.0))
        m.add(t + 0.5 * 60 / 128, hat(m.rng))
        m.add(t + 0.5 * 60 / 128, bass_note(0.2, 55.0))
        if i % 4 in (1, 3):
            m.add(t, clap(m.rng, 0.6))
        beats.append(beat(i, t, on, "kick", i % 4 + 1))
    m.pad(duck=duck_curve(m.n, bt))
    m.noise_floor()
    write(o, td, "s01_const_edm", m, beats, [{"t0": 0, "t1": m.dur, "kind": "steady", "note": ""}],
          "Constant 128.00 BPM. Kick on every beat, clap layered on 2 and 4, bass and hats on the offbeat.")


def s02_breakdown(o, td):
    """127.93 BPM (not snappable to a round number without 0.3 ms/beat drift... 0.07 BPM = 26 ms
    over 90 s), 32-beat breakdown with no drums, 8-beat beatless intro."""
    m = Mix(100, 2)
    bpm = 127.93
    bt = beats_const(bpm, 0.1234567, m.dur)
    beats, kicks = [], []
    for i, t in enumerate(bt):
        drums = i >= 8 and not (96 <= i < 128)
        on = None
        if drums:
            on = m.add(t, kick(m.rng, 1.0, attack_ms=0.25))
            kicks.append(t)
            m.add(t + 0.5 * 60 / bpm, hat(m.rng))
        if i % 2 == 0:
            m.add(t, bass_note(0.3, 43.65, 0.35, attack=0.02))
        beats.append(beat(i, t, on, "kick" if drums else "none", i % 4 + 1))
    m.pad(duck=duck_curve(m.n, kicks), level=0.15)
    m.noise_floor()
    sec = [{"t0": 0, "t1": float(bt[8]), "kind": "no_drums", "note": "pad + slow-attack bass intro"},
           {"t0": float(bt[8]), "t1": float(bt[96]), "kind": "steady", "note": ""},
           {"t0": float(bt[96]), "t1": float(bt[128]), "kind": "no_drums", "note": "breakdown; kick returns in phase"},
           {"t0": float(bt[128]), "t1": m.dur, "kind": "steady", "note": ""}]
    write(o, td, "s02_breakdown", m, beats, sec,
          "Constant 127.93 BPM: rounding to 128 drifts 26 ms over the track. Beatless intro, 32-beat breakdown.")


def s03_ramp(o, td):
    """Smooth accelerando 120 -> 132 BPM over the track (a transition tool / live band speeding up)."""
    m = Mix(100, 3)
    f = lambda t: 120.0 + 12.0 * min(1.0, max(0.0, (t - 5) / 85.0))
    bt = beats_from_bpm_fn(f, 0.35, m.dur)
    beats = []
    for i, t in enumerate(bt):
        on = m.add(t, kick(m.rng, 1.0))
        if i + 1 < len(bt):
            m.add(0.5 * (t + bt[i + 1]), hat(m.rng))
        if i % 4 in (1, 3):
            m.add(t, snare(m.rng, 0.7))
        beats.append(beat(i, t, on, "kick", i % 4 + 1))
    m.pad(duck=duck_curve(m.n, bt))
    m.noise_floor()
    write(o, td, "s03_ramp", m, beats, [{"t0": 0, "t1": m.dur, "kind": "drift", "note": "linear 120->132 BPM from 5 s to 90 s"}],
          "Linear tempo ramp 120 -> 132 BPM. No constant grid fits; a piecewise-constant grid with markers every N beats has a sawtooth error.")


def _live(o, td, tid, seed, bpm0, jitter_ms, drift, notes, fills=False, fermata=False):
    m = Mix(110, seed)
    rng = m.rng
    # tempo: smooth random walk (sum of slow sinusoids), +-drift
    ph = rng.uniform(0, 6.28, 4)
    per = np.array([47.0, 23.0, 11.0, 5.3])
    amp = np.array([0.5, 0.3, 0.15, 0.05]) * drift

    def f(t):
        v = bpm0 * (1 + float(np.sum(amp * np.sin(2 * np.pi * t / per + ph))))
        if fermata and 60.0 <= t < 64.0:
            v *= 1 - 0.35 * (t - 60.0) / 4.0  # ritardando into the hold
        return v

    bt = beats_from_bpm_fn(f, 0.6, m.dur)
    if fermata:
        k = int(np.searchsorted(bt, 64.0))
        bt = np.concatenate([bt[:k], bt[k:] + 1.37 * 60 / bpm0])  # a held note: 1.37 beats of nothing
    beats, off, sec = [], [], []
    for i, t in enumerate(bt):
        pos = i % 4
        ibi = (bt[i + 1] - t) if i + 1 < len(bt) else 60 / bpm0
        j = rng.normal(0, jitter_ms / 1000.0)
        vel = float(np.clip(rng.normal(0.9, 0.12), 0.4, 1.2))
        in_fill = fills and (i % 32) >= 30
        if in_fill:
            # 16th-note tom fill over two beats; the beat itself is a tom
            on = m.add(t + j, tom(rng, vel, 140 - 15 * (i % 2)))
            for q in (1, 2, 3):
                tt = m.add(t + q * ibi / 4 + rng.normal(0, jitter_ms / 1000.0), tom(rng, vel * 0.8, 120 - 10 * q))
                if tt:
                    off.append(tt)
            beats.append(beat(i, t, on, "other", pos + 1, ["fill"]))
            continue
        if pos in (0, 2):
            on = m.add(t + j, kick(rng, vel, attack_ms=float(rng.uniform(0.6, 1.6)), f0=float(rng.uniform(120, 150)),
                                   f1=float(rng.uniform(55, 62)), decay=0.11, click=float(rng.uniform(0.15, 0.4))))
            inst = "kick"
        else:
            on = m.add(t + j, snare(rng, vel, attack_ms=float(rng.uniform(0.3, 0.8))))
            inst = "snare"
        # hi-hat 8ths with their own jitter; ghost kick before beat 3 sometimes
        m.add(t + rng.normal(0, jitter_ms / 1000.0), hat(rng, 0.7))
        tt = m.add(t + ibi / 2 + rng.normal(0, jitter_ms / 1000.0), hat(rng, 0.5))
        if pos == 1 and rng.random() < 0.5:
            tk = m.add(t + ibi / 2 + rng.normal(0, jitter_ms / 1000.0), kick(rng, 0.8 * vel, attack_ms=1.0, f0=130, f1=58, decay=0.1, click=0.2))
            if tk:
                off.append(tk)
        if pos == 0:
            m.add(t + rng.normal(0, 0.006), bass_note(ibi * 1.8, 55.0, 0.4, attack=0.008))
        beats.append(beat(i, t, on, inst, pos + 1))
    m.pad(chord=(196.0, 246.94, 293.66), level=0.10)
    m.noise_floor(0.006)
    sec.append({"t0": 0, "t1": m.dur, "kind": "drift", "note": f"tempo wanders +-{drift * 100:.1f} %; hits jitter {jitter_ms} ms RMS around the pulse"})
    if fermata:
        sec.append({"t0": 60.0, "t1": float(bt[k]), "kind": "rubato", "note": "ritardando (to -35 %) then a hold of 1.37 beats"})
    write(o, td, tid, m, beats, sec, notes, off)


def s04_live_rock(o, td):
    _live(o, td, "s04_live_rock", 4, 118.0, 4.0, 0.025,
          "Live-drummer model: kick 1/3, snare 2/4, 8th hats, ghost kicks on the 'and' of 2. Tempo wanders +-2.5 %; "
          "each hit is N(0, 4 ms) around the pulse. `pulse` != `onset`: a smooth grid cannot beat ~4 ms RMS vs onsets; "
          "it should reach < 1 ms vs pulse only by averaging many hits.")


def s05_live_tight(o, td):
    _live(o, td, "s05_live_tight", 5, 96.0, 1.5, 0.008,
          "Tight session drummer to a loose click: +-0.8 % wander, 1.5 ms jitter, tom fills every 8 bars (16ths).", fills=True)


def s06_rubato(o, td):
    _live(o, td, "s06_rubato", 6, 104.0, 5.0, 0.04,
          "Loose band: +-4 % wander, 5 ms jitter, a ritardando at 60-64 s into a 1.37-beat hold, then a tempo. "
          "The beat count across the hold is not an integer: a grid must restart there.", fermata=True)


def s07_swing_synco(o, td):
    """100 BPM, swung 16th hats (62 %), syncopated kick: kick on 1, the 'a' of 1, the 'and' of 2
    and 3-and; snare/clap on 2 and 4. Beats 2 and 4 have no kick; beat 3 has no kick in odd bars."""
    m = Mix(100, 7)
    bpm = 100.0
    p = 60 / bpm
    bt = beats_const(bpm, 0.4411, m.dur)
    beats, off = [], []
    sw = 0.62
    for i, t in enumerate(bt):
        pos, bar = i % 4, i // 4
        on, inst, fl = None, "none", []
        if pos == 0:
            on, inst = m.add(t, kick(m.rng, 1.0, attack_ms=0.5, decay=0.2)), "kick"
            off.append(m.add(t + (0.5 + 0.5 * sw) * p, kick(m.rng, 0.9, attack_ms=0.5, decay=0.2)))
        elif pos in (1, 3):
            on, inst, fl = m.add(t, clap(m.rng, 0.9)), "clap", ["flam"]
            if pos == 1:
                off.append(m.add(t + 0.5 * p, kick(m.rng, 1.0, attack_ms=0.5, decay=0.2)))
        elif pos == 2:
            if bar % 2 == 0:
                on, inst = m.add(t, kick(m.rng, 0.8, attack_ms=0.5, decay=0.2)), "kick"
            off.append(m.add(t + 0.5 * p, kick(m.rng, 1.0, attack_ms=0.5, decay=0.2)))
        for q, frac in enumerate((0.0, 0.5 * sw, 0.5, 0.5 + 0.5 * sw)):
            m.add(t + frac * p, hat(m.rng, 0.8 if q % 2 == 0 else 0.5))
        beats.append(beat(i, t, on, inst, pos + 1, fl))
    m.pad(level=0.08)
    m.noise_floor()
    write(o, td, "s07_swing_synco", m, beats, [{"t0": 0, "t1": m.dur, "kind": "steady", "note": "swing 62 %, syncopated kicks"}],
          "Constant 100 BPM. More kick energy off the beat than on it (traps: phase off by half a beat, or locking to the swung 16th). "
          "Claps are 3 bursts 9 ms apart: the truth is the first burst.", [x for x in off if x])


def s08_halftime_step(o, td):
    """140 BPM; bars 9-16 half-time (kick on 1, snare on 3); then an abrupt change to 105 BPM
    (a 4:3 metric modulation), then back to 140."""
    m = Mix(110, 8)
    bt = [0.3]
    seg = [(64, 140.0), (48, 105.0), (400, 140.0)]
    marks = []
    for n, bpm in seg:
        marks.append(bt[-1])
        for _ in range(n):
            if bt[-1] + 60 / bpm > m.dur - 0.6:
                break
            bt.append(bt[-1] + 60 / bpm)
    bt = np.array(bt)
    beats = []
    for i, t in enumerate(bt):
        pos, bar = i % 4, i // 4
        half = 8 <= bar < 16
        on, inst = None, "none"
        if half:
            if pos == 0:
                on, inst = m.add(t, kick(m.rng, 1.0)), "kick"
            elif pos == 2:
                on, inst = m.add(t, snare(m.rng, 1.0)), "snare"
        else:
            on, inst = m.add(t, kick(m.rng, 1.0)), "kick"
            if pos in (1, 3):
                m.add(t, snare(m.rng, 0.6))
        if i + 1 < len(bt):
            m.add(0.5 * (t + bt[i + 1]), hat(m.rng))
        beats.append(beat(i, t, on, inst, pos + 1))
    m.pad(level=0.1)
    m.noise_floor()
    sec = [{"t0": 0, "t1": float(bt[32]), "kind": "steady", "note": "140"},
           {"t0": float(bt[32]), "t1": float(bt[64]), "kind": "halftime", "note": "kick on 1, snare on 3; beats 2 and 4 silent"},
           {"t0": float(bt[64]), "t1": float(bt[112]), "kind": "tempo_change", "note": "abrupt 140 -> 105 BPM, exactly on a downbeat"},
           {"t0": float(bt[112]), "t1": m.dur, "kind": "tempo_change", "note": "abrupt 105 -> 140 BPM"}]
    write(o, td, "s08_halftime_step", m, beats, sec,
          "140 BPM with a half-time section (the grid must NOT halve), then abrupt 140 -> 105 -> 140 BPM steps on downbeats.")


def s09_soft_sidechain(o, td):
    """122 BPM. Bars 1-8: only a sidechain-pumped pad (no audible kick: the pump IS the beat; onset =
    start of the duck). Then a soft 808-style kick with a 6 ms attack and no click, under a loud
    offbeat bass with a 1 ms attack (sharper than the kick)."""
    m = Mix(100, 9)
    bpm = 122.0
    p = 60 / bpm
    bt = beats_const(bpm, 0.2718, m.dur)
    beats, off = [], []
    for i, t in enumerate(bt):
        if i < 32:
            beats.append({**beat(i, t, None, "none", i % 4 + 1), "flags": ["interp", "sidechain_only"]})
            continue
        on = m.add(t, kick(m.rng, 0.9, attack_ms=6.0, f0=90, f1=45, sweep=0.05, decay=0.3, click=0.0))
        off.append(m.add(t + 0.5 * p, bass_note(0.18, 87.3, 0.6, attack=0.001)))
        off.append(m.add(t + 0.5 * p, hat(m.rng, 1.0)))
        beats.append(beat(i, t, on, "kick", i % 4 + 1, ["soft_attack"]))
    m.pad(level=0.3, duck=duck_curve(m.n, bt, depth=0.95, release=0.12))
    m.noise_floor()
    sec = [{"t0": 0, "t1": float(bt[32]), "kind": "no_drums", "note": "sidechain pump only: beat = start of each duck"},
           {"t0": float(bt[32]), "t1": m.dur, "kind": "steady", "note": "6 ms-attack kick, sharp offbeat bass + hat"}]
    write(o, td, "s09_soft_sidechain", m, beats, sec,
          "Constant 122 BPM. No transient on the beat is sharper than the offbeat ones: an attack-seeking refiner snaps "
          "half a beat off, and a peak-seeking one lands 6+ ms late on the soft kick. The onset start of the soft kick is "
          "its analytic start (raised-cosine attack, 6 ms).", [x for x in off if x])


def s10_sparse_intro(o, td):
    """174 BPM drum & bass two-step (kick on 1 and the 'and' of 3... here: kick 1, snare 2, kick
    'and' of 3, snare 4), after a 16-beat ambient intro with random plucks (no beat)."""
    m = Mix(90, 10)
    bpm = 174.0
    p = 60 / bpm
    bt = beats_const(bpm, 0.1, m.dur)
    beats, off = [], []
    for k in range(14):
        m.add(float(m.rng.uniform(0.2, bt[16] - 0.3)), bass_note(0.25, float(m.rng.choice([220, 330, 440, 660])), 0.25, attack=0.002))
    for i, t in enumerate(bt):
        pos = i % 4
        on, inst = None, "none"
        if i >= 16:
            if pos == 0:
                on, inst = m.add(t, kick(m.rng, 1.0, attack_ms=0.3, decay=0.09)), "kick"
            elif pos in (1, 3):
                on, inst = m.add(t, snare(m.rng, 1.0)), "snare"
            else:
                off.append(m.add(t + 0.5 * p, kick(m.rng, 1.0, attack_ms=0.3, decay=0.09)))
            th = m.add(t, hat(m.rng, 0.5))
            if inst == "none":
                on, inst = th, "hat"  # beat 3: only a quiet hat marks it
            m.add(t + 0.5 * p, hat(m.rng, 0.7))
        beats.append(beat(i, t, on, inst, pos + 1))
    m.pad(level=0.1)
    m.noise_floor()
    sec = [{"t0": 0, "t1": float(bt[16]), "kind": "no_drums", "note": "ambient intro, random plucks, no beat"},
           {"t0": float(bt[16]), "t1": m.dur, "kind": "steady", "note": "two-step: beat 3 has no hit"}]
    write(o, td, "s10_sparse_intro", m, beats, sec,
          "Constant 174 BPM two-step. Octave trap (87), beat 3 is silent, intro has transients that are not beats.", [x for x in off if x])


ALL = [s01_const_edm, s02_breakdown, s03_ramp, s04_live_rock, s05_live_tight, s06_rubato, s07_swing_synco,
       s08_halftime_step, s09_soft_sidechain, s10_sparse_intro]

if __name__ == "__main__":
    out = sys.argv[1]
    td = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "truth")
    only = set(sys.argv[3:])
    for fn in ALL:
        if not only or fn.__name__ in only:
            fn(out, td)
