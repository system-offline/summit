"""Constant-tempo regression fixtures: a DJ tool must never get a plain constant track wrong.

  .venv/bin/python constgen.py gen DIR            # DIR/<id>.wav + DIR/<id>.truth.json (deterministic)
  .venv/bin/python constgen.py check DIR [bt|synth|synth_off|rs]

Fixtures: `bug128` (the hand-made track that came out live_drifting at 130.25: sine-sweep kick with
almost nothing above 1 kHz, sustained A-minor chord, off-beat noise hat), and kick and click tracks
at 120 / 128 / 140 / 174 BPM, each starting on the first beat (`_p0`) and with a pickup (`_pk`:
0.37 s of lead-in, three beats before the first downbeat), plus `kick128_loudhat` and `kick128_hugehat` (the
off-beat hat four and eleven times its usual level; the second is louder than the kick).

`check` runs sbt.analyze with coarse beats from: `bt` Beat This (the Python reference), `synth` the
true beats on the model's 20 ms frame grid with jitter, `synth_off` the same half a beat late (what
Beat This does on kick + off-beat hat), `rs` DIR/<id>.rscoarse.json (the Rust Beat This, written by
perform/ml's beat_this_parity example). Acceptance: machine_tight, BPM within 0.01, one marker,
every beat within 0.2 ms of the truth, static grid identical to the beats."""
import sys, os, json, wave
import numpy as np

SR = 44100
TEMPI = (120, 128, 140, 174)


def _write(path, x):
    pcm = (np.clip(x, -1, 1) * 30000).astype("<i2")
    with wave.open(path, "wb") as w:
        w.setnchannels(2); w.setsampwidth(2); w.setframerate(SR)
        w.writeframes(np.repeat(pcm, 2).tobytes())


def kick_track(bpm, t0, dur, hat=0.08, chord=1.0, tail_bpm=None, seed=1):
    """Kick on every beat from t0 (sine sweep 150 -> 50 Hz), noise hat on the off-beats, chord.
    `tail_bpm`: the original recipe scales the time since the beat by 60/125 whatever the tempo."""
    t = np.arange(int(SR * dur)) / SR
    bt = (t - t0) * bpm / 60
    ph = (bt - np.floor(bt)) * 60 / (tail_bpm or bpm)
    on = bt >= 0
    kick = 0.7 * np.sin(2 * np.pi * (50 + 100 * np.exp(-ph * 30)) * ph) * np.exp(-ph * 15) * on
    hat_ph = ((bt + 0.5) - np.floor(bt + 0.5)) * 60 / (tail_bpm or bpm)
    rng = np.random.default_rng(seed)
    h = hat * rng.uniform(-1, 1, t.size) * (hat_ph < 0.03) * on
    c = chord * (sum(0.06 * np.sin(2 * np.pi * f * t) for f in (220.0, 261.63, 329.63)) + 0.15 * np.sin(2 * np.pi * 55 * t))
    return kick + h + c


def click_track(bpm, t0, dur, first_downbeat=0):
    """A 2 ms decaying 2.5 kHz click on every beat from t0, louder on the downbeats."""
    n = int(SR * dur)
    x = np.zeros(n)
    k = np.arange(int(0.002 * SR))
    click = np.sin(2 * np.pi * 2500 * k / SR) * np.exp(-k / (0.0005 * SR))
    j = 0
    while True:
        s = int(round((t0 + j * 60.0 / bpm) * SR))
        if s + len(click) >= n:
            break
        x[s:s + len(click)] += (0.8 if (j - first_downbeat) % 4 == 0 else 0.5) * click
        j += 1
    return x


def fixtures():
    """(id, bpm, first beat (s), first downbeat index, audio)."""
    out = [("bug128", 128, 0.25, 0, lambda: kick_track(128, 0.25, 170.0, tail_bpm=125))]
    for bpm in TEMPI:
        for tag, t0, fd in (("p0", 0.0, 0), ("pk", 0.37, 3)):
            out.append((f"kick{bpm}_{tag}", bpm, t0, fd, lambda bpm=bpm, t0=t0: kick_track(bpm, t0, 90.0)))
            out.append((f"click{bpm}_{tag}", bpm, t0, fd, lambda bpm=bpm, t0=t0, fd=fd: click_track(bpm, t0, 90.0, fd)))
    out.append(("kick128_loudhat", 128, 0.37, 3, lambda: kick_track(128, 0.37, 90.0, hat=0.3)))
    out.append(("kick128_hugehat", 128, 0.37, 3, lambda: kick_track(128, 0.37, 90.0, hat=0.9)))
    return out


def gen(d):
    os.makedirs(d, exist_ok=True)
    for id_, bpm, t0, fd, mk in fixtures():
        x = mk()
        _write(os.path.join(d, id_ + ".wav"), x)
        dur = len(x) / SR
        beats = [t0 + j * 60.0 / bpm for j in range(int((dur - t0) * bpm / 60) + 1) if t0 + j * 60.0 / bpm < dur]
        json.dump(dict(id=id_, bpm=bpm, first_beat=t0, first_downbeat_index=fd, duration=dur, beats=beats), open(os.path.join(d, id_ + ".truth.json"), "w"))
        print(id_, bpm, t0, len(beats))


def synth_coarse(tr, off=0.0, seed=7):
    """The true beats as a 50 fps tracker would report them: on the 20 ms grid, +-1 frame jitter on a fifth of them."""
    rng = np.random.default_rng(seed)
    b = np.array(tr["beats"]) + off * 60.0 / tr["bpm"]
    b = b[b < tr["duration"] - 0.05]
    j = np.where(rng.uniform(size=len(b)) < 0.2, rng.choice([-0.02, 0.02], size=len(b)), 0.0)
    q = np.round((b + j) / 0.02) * 0.02
    k = np.arange(len(b))
    return q, q[(k - tr["first_downbeat_index"]) % 4 == 0]


def check(d, source):
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import sbt, coarse_fix
    bad = 0
    print(f"{'id':18s} {'coarse':9s} {'klass':14s} {'bpm':>9s} {'mk':>3s} {'beats':>9s} {'max err ms':>10s} {'static':>9s} {'shift':>5s}  result")
    for id_, bpm, t0, fd, _ in fixtures():
        wav = os.path.join(d, id_ + ".wav")
        tr = json.load(open(os.path.join(d, id_ + ".truth.json")))
        x, sr = sbt.load_audio(wav)
        if source == "bt":
            cb, cdb = sbt.coarse_beats(x, sr, None)
            json.dump(dict(beats=cb.tolist(), downbeats=cdb.tolist()), open(os.path.join(d, id_ + ".rawcoarse.json"), "w"))
        elif source == "rs":
            c = json.load(open(os.path.join(d, id_ + ".rscoarse.json"))); cb, cdb = np.array(c["beats"]), np.array(c["downbeats"])
        else:
            cb, cdb = synth_coarse(tr, 0.5 if source == "synth_off" else 0.0)
        cb, cdb, _ = coarse_fix.condition(x, sr, cb, cdb)
        r = sbt.analyze(wav, coarse=(cb, cdb))
        b = np.array(r.get("beats") or [])
        truth = np.array(tr["beats"])
        why = []
        if r["klass"] != "machine_tight": why.append("klass")
        if not b.size or abs(r["bpm"] - bpm) > 0.01: why.append("bpm")
        if len(r.get("markers") or []) != 1: why.append("markers")
        err = float("nan")
        if b.size:
            # every beat on the truth lattice (the grid also covers the lead-in and the last beat)
            k = np.round((b - t0) * bpm / 60.0)
            err = float(np.max(np.abs(b - (t0 + k * 60.0 / bpm))) * 1000)
            near = np.array([np.min(np.abs(b - t_)) for t_ in truth]) * 1000
            if err > 0.2 or near.max() > 0.2: why.append("beats")
        st = np.array((r.get("static") or {}).get("beats") or [])
        sd = float(np.max(np.abs(st - b)) * 1000) if len(st) == len(b) and b.size else float("inf")
        if sd > 1e-6: why.append("static")
        bad += bool(why)
        print(f"{id_:18s} {source:9s} {r['klass']:14s} {r.get('bpm', 0):9.4f} {len(r.get('markers') or []):3d} {len(b):4d}/{len(truth):4d} {err:10.4f} {sd:9.2e} {str(r.get('kick_phase_shift')):>5s}  {'ok' if not why else 'FAIL ' + ','.join(why)}")
    print("failed:", bad)
    return bad


if __name__ == "__main__":
    if sys.argv[1] == "gen":
        gen(sys.argv[2])
    else:
        sys.exit(1 if check(sys.argv[2], sys.argv[3] if len(sys.argv) > 3 else "bt") else 0)
