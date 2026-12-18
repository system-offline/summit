"""Phase of each stage's beats against the truth pulse along a track (dev diagnosis).

  .venv/bin/python phasediag.py core2730 [window_s]

Per window: beats-per-truth-beat (1 = right level, 2 = double) and the median offset of the stage's
nearest beat from the truth pulse in beats (0.5 = half a beat off), for the raw coarse beats, the
conditioned ones, the fine stage's input and the final grid; `on` = trusted truth onsets there."""
import sys, os, json, numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "eval"))
import sbt, blcommon, coarse_fix


def row(pulse, b, a, z):
    m = (pulse >= a) & (pulse < z)
    if m.sum() < 2 or len(b) < 2:
        return "   -     -  "
    pp = pulse[m]
    per = np.gradient(pulse)[m]
    j = np.clip(np.searchsorted(b, pp), 1, len(b) - 1)
    near = np.where(np.abs(b[j - 1] - pp) < np.abs(b[j] - pp), b[j - 1], b[j])
    off = (near - pp) / per
    n = ((b >= a) & (b < z)).sum() / max(m.sum(), 1)
    # circular median of the offset
    ang = np.angle(np.mean(np.exp(2j * np.pi * off))) / (2 * np.pi)
    spread = 1 - abs(np.mean(np.exp(2j * np.pi * off)))
    return f"{n:4.2f} {ang:+5.2f}{'~' if spread > 0.3 else ' '}"


if __name__ == "__main__":
    tid = sys.argv[1]; W = float(sys.argv[2]) if len(sys.argv) > 2 else 10.0
    t = blcommon.load_truths([tid])[tid]
    x, sr = sbt.load_audio(t.audio)
    cb0, cdb0 = sbt.coarse_beats(x, sr, tid)
    cb1, cdb1, info = coarse_fix.condition(x, sr, cb0, cdb0)
    cb2 = cb1
    m0 = sbt.octave_choice(60.0 / sbt.robust_period(cb1))
    if m0 == 2:
        cb2 = np.sort(np.concatenate([cb1, 0.5 * (cb1[:-1] + cb1[1:])]))
    elif m0 == 0.5:
        cb2 = sbt.halve_beats(x, sr, cb1, cdb1)
    r = sbt.analyze(t.audio, key=tid)
    fin = np.array(r["beats"])
    print(t.title, "| truth bpm %.2f | sbt bpm %.2f %s | octave %s | cond %s" % (t.bpm, r["bpm"], r["klass"], m0, info))
    print(t.note[:600])
    print("   t0    on |  raw coarse |  conditioned |  fine input |  final")
    for a in np.arange(0, t.pulse[-1], W):
        on = (~np.isnan(t.onset) & (t.pulse >= a) & (t.pulse < a + W)).sum()
        print(f"{a:6.0f} {on:4d} | " + " | ".join(row(t.pulse, b, a, a + W) for b in (cb0, cb1, cb2, fin)))
