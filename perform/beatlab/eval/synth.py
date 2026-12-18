"""Synthetic tracks with exact truth, generated independently of Lab A's (a check on the harness
itself and on the decoders). Deterministic (fixed seeds). Everything goes under cache/synth/.

Beat time = the instant the kick's click and body start (fractional samples; the waveform is
evaluated analytically at t - t0, so truth is exact to float precision, not rounded to a sample).

  python synth.py            # writes cache/synth/*.wav + cache/synth/truth/*.json
"""
import json, os, subprocess, sys
import numpy as np, soundfile as sf

SR = 44100
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "cache", "synth")


def kick(n_t, t0, amp=0.9):
    """Kick starting exactly at t0 (seconds): 2 ms click + sine sweep 160→48 Hz."""
    i0 = int(np.floor(t0 * SR)); i1 = min(len(n_t), i0 + int(0.35 * SR))
    i0 = max(i0, 0)
    t = np.arange(i0, i1) / SR - t0
    t = np.where(t < 0, np.nan, t)
    f0, f1, k = 160.0, 48.0, 28.0
    ph = 2 * np.pi * (f1 * t + (f0 - f1) / k * (1 - np.exp(-k * t)))
    body = np.sin(ph) * np.exp(-9 * t)
    click = np.sin(2 * np.pi * 3500 * t) * np.exp(-t / 0.0006)
    y = amp * (body + 0.5 * click)
    return i0, np.nan_to_num(y)


def noise_hit(rng, t0, dur, amp, hp=True):
    i0 = int(np.ceil(t0 * SR)); n = int(dur * SR)
    x = rng.standard_normal(n)
    if hp:
        x = np.diff(x, prepend=0)
    return i0, amp * x * np.exp(-np.arange(n) / (dur * SR / 5))


def render(beats, dur, seed, kick_on=None, snare_on=(2, 4), hats=2, bpb=4, first_in_bar=1, pad=True, kick_amp=0.9):
    """beats: beat times (s). kick_on: set of in-bar numbers carrying a kick (default all)."""
    rng = np.random.default_rng(seed)
    n = int(dur * SR)
    y = np.zeros(n)
    in_bar = [((first_in_bar - 1 + i) % bpb) + 1 for i in range(len(beats))]
    for i, (b, k) in enumerate(zip(beats, in_bar)):
        if b >= dur - 0.4:
            break
        if kick_on is None or k in kick_on:
            i0, s = kick(y, b, kick_amp)
            y[i0:i0 + len(s)] += s[: n - i0]
        if k in snare_on:
            i0, s = noise_hit(rng, b, 0.12, 0.25, hp=False)
            y[i0:i0 + len(s)] += s[: max(0, n - i0)]
        nb = beats[i + 1] if i + 1 < len(beats) else b + (b - beats[i - 1])
        for h in range(hats):
            th = b + (nb - b) * (h + (0.5 if hats == 1 else 0)) / hats
            i0, s = noise_hit(rng, th, 0.03, 0.08 if h else 0.05)
            if i0 + len(s) < n:
                y[i0:i0 + len(s)] += s
    if pad:  # a harmonic bed so it isn't only drums
        t = np.arange(n) / SR
        for f in (110.0, 164.81, 220.0, 277.18):
            y += 0.03 * np.sin(2 * np.pi * f * t + rng.uniform(0, 6.28))
    y *= 0.8 / max(1e-9, np.abs(y).max())
    return y, in_bar


def const_beats(bpm, first, dur):
    return first + np.arange(int((dur - first) * bpm / 60) + 1) * 60.0 / bpm


def specs():
    S = {}
    dur = 240.0
    S["syn_const_128"] = dict(beats=const_beats(128.0, 0.25013, dur), note="constant 128.00, four on the floor")
    S["syn_const_12793"] = dict(beats=const_beats(127.93, 0.1337, 420.0), dur=420.0, note="constant 127.93 for 7 min: 0.01 BPM error = 14 ms of drift by the end")
    S["syn_const_174"] = dict(beats=const_beats(174.0, 0.07, dur), kick_on={1, 3}, snare_on={2, 4}, note="174 DnB-ish: kick on 1 and 3 only")
    # live drummer: slow tempo wander (±3 %) + 4 ms rms per-hit jitter; truth = where the kicks really are
    rng = np.random.default_rng(7)
    nb = 520
    lt = np.cumsum(rng.standard_normal(nb) * 0.004)
    lt -= np.linspace(0, lt[-1], nb)
    tempo = 118.0 * (1 + 0.03 * np.sin(np.arange(nb) / 37.0) + lt)
    b = 0.5 + np.concatenate([[0], np.cumsum(60.0 / tempo[:-1])]) + rng.standard_normal(nb) * 0.004
    S["syn_live_wander"] = dict(beats=b, dur=float(b[-1] + 1), note="live drummer: ±3 % tempo wander, 4 ms rms hit jitter")
    # tempo step 120 → 132 at bar 49 (a DJ edit / transition track)
    b1 = const_beats(120.0, 0.3, 96.3)[:192]
    b2 = b1[-1] + 60 / 132.0 * np.arange(1, 260)
    S["syn_step_120_132"] = dict(beats=np.concatenate([b1, b2]), note="tempo step 120 → 132 after 48 bars")
    # linear ramp 100 → 140 over the track (build-style accelerando)
    tt = [0.4]; bpm = 100.0
    while tt[-1] < dur - 1:
        bpm = 100.0 + 40.0 * tt[-1] / dur
        tt.append(tt[-1] + 60.0 / bpm)
    S["syn_ramp_100_140"] = dict(beats=np.array(tt), note="continuous accelerando 100 → 140")
    # off-beat trap: loud snare/open hat on the 'and', quiet kick on the beat
    S["syn_offbeat_trap"] = dict(beats=const_beats(124.0, 0.2, dur), hats=1, kick_amp=0.35, note="quiet kick on the beat, loud hat on the off-beat")
    # half-time: kick on 1, snare on 3 at 140 (reads as 70)
    S["syn_halftime_140"] = dict(beats=const_beats(140.0, 0.15, dur), kick_on={1}, snare_on={3}, note="half-time 140: kick on 1, snare on 3")
    # breakdown: drums drop out for 32 beats twice; the grid must come back in phase
    S["syn_breakdown_126"] = dict(beats=const_beats(126.0, 0.31, dur), gaps=[(128, 160), (288, 336)], note="two drumless breakdowns (32 and 48 beats)")
    # 3/4
    S["syn_waltz_150"] = dict(beats=const_beats(150.0, 0.2, dur), bpb=3, kick_on={1}, snare_on={2, 3}, note="3/4 at 150")
    # pickup: first beat is beat 4 of a bar (downbeat test), late start
    S["syn_pickup_122"] = dict(beats=const_beats(122.0, 3.917, dur), first_in_bar=4, note="starts at 3.9 s on beat 4 (pickup)")
    return S


def main():
    os.makedirs(os.path.join(OUT, "truth"), exist_ok=True)
    for name, s in specs().items():
        beats = np.asarray(s["beats"], float)
        dur = s.get("dur", 240.0)
        beats = beats[beats < dur - 0.5]
        bpb = s.get("bpb", 4)
        y, in_bar = render(beats, dur, seed=abs(hash(name)) % 1000 if False else sum(map(ord, name)), kick_on=s.get("kick_on"),
                           snare_on=s.get("snare_on", (2, 4)), hats=s.get("hats", 2), bpb=bpb,
                           first_in_bar=s.get("first_in_bar", 1), kick_amp=s.get("kick_amp", 0.9))
        for a, b in s.get("gaps", []):  # silence the drums: re-render pad only over the gap
            i0, i1 = int(beats[a] * SR) - 200, int(beats[b] * SR) - 200
            y[i0:i1] *= 0.02
        wav = os.path.join(OUT, name + ".wav")
        sf.write(wav, np.stack([y, y], 1), SR, subtype="PCM_16")
        truth = dict(id=name, audio=wav, sample_rate=SR, synthetic=True, note=s["note"], beats_per_bar=bpb,
                     beats=beats.tolist(), beat_in_bar=in_bar[: len(beats)], confidence=1.0)
        json.dump(truth, open(os.path.join(OUT, "truth", name + ".json"), "w"))
        print(name, len(beats), "beats", s["note"])
    # Codec round trips of one track: the decoder timeline check (priming / encoder delay).
    src = os.path.join(OUT, "syn_const_128.wav")
    base = json.load(open(os.path.join(OUT, "truth", "syn_const_128.json")))
    enc = {
        "mp3lame": (["ffmpeg", "-v", "error", "-y", "-i", src, "-c:a", "libmp3lame", "-b:a", "320k"], ".mp3"),
        "aac_apple": (["afconvert", "-f", "m4af", "-d", "aac", "-b", "256000", src], ".m4a"),
        "alac": (["afconvert", "-f", "m4af", "-d", "alac", src], ".m4a"),
        "aac_ffmpeg": (["ffmpeg", "-v", "error", "-y", "-i", src, "-c:a", "aac", "-b:a", "256k"], ".m4a"),
        "aiff": (["afconvert", "-f", "AIFF", "-d", "BEI16", src], ".aiff"),
    }
    for tag, (cmd, ext) in enc.items():
        name = "syn_codec_" + tag
        dst = os.path.join(OUT, name + ext)
        r = subprocess.run(cmd + [dst], capture_output=True, text=True)
        if r.returncode != 0:
            print("skip", tag, r.stderr.strip()[:200]); continue
        t = dict(base, id=name, audio=dst, note="syn_const_128 through " + tag + " (decoder offset check)")
        json.dump(t, open(os.path.join(OUT, "truth", name + ".json"), "w"))
        print(name)


if __name__ == "__main__":
    main()
