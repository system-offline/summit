"""Harness self-checks (run: .venv/bin/python selftest.py). Known-answer tests of the metrics."""
import numpy as np
import blcommon as C, metrics as M


def T(beats, bpb=4):
    return C.Truth({"id": "t", "sample_rate": 44100, "audio": "", "synthetic": True, "beats": list(beats), "beat_in_bar": [(i % bpb) + 1 for i in range(len(beats))]}, "mem")


def P(beats, **k):
    return C.Pred(dict(beats=list(beats), **k))


a = 0.3 + np.arange(600) * 60 / 128.0
b = 0.1 + np.arange(600) * 60 / 120.0
r, _ = M.score(T(a), P(a + 0.0015))
assert r["level"] == "ok" and abs(r["bias"] - 1.5) < 1e-6 and abs(r["le1"]) < 1e-9 and abs(r["le2"] - 1) < 1e-9 and abs(r["jle1"] - 1) < 1e-9, r
for name, est in (("double", np.sort(np.r_[a, a + 30 / 128.0])), ("half", a[::2]), ("half_odd", a[1::2]), ("offbeat", a + 30 / 128.0)):
    r, _ = M.score(T(a), P(est))
    assert r["level"] == name, (name, r["level"])
# linear drift of 10 ms over the track
r, _ = M.score(T(a), P(a + np.linspace(0, 0.010, len(a))))
assert abs(r["drift_slope"] - 10 / ((a[-1] - a[0]) / 60)) < 0.05 and 9 < r["drift_span"] < 10.1, r
# downbeats one beat late
r, _ = M.score(T(a), P(a, beat_in_bar=[((i + 1) % 4) + 1 for i in range(len(a))]))
assert r["db_acc"] == 0 and r["db_f"] == 0
# sync: perfect grids → 0 flam; Y's grid 3 ms late → Y's kicks play 3 ms early in Y time, scaled by the rate (120→128)
f = M.sync_flam(T(a), a, T(b), b)
assert len(f) > 200 and np.abs(f).max() < 1e-6
f = M.sync_flam(T(a), a, T(b), b + 0.003)
assert np.allclose(f, -3.0 * 120 / 128, atol=1e-6), f[:4]
f = M.sync_flam(T(a), a + 0.002, T(b), b + 0.002 * 128 / 120)  # the same bias in beats on both decks cancels
assert np.abs(f).max() < 1e-6
# one-shot with a 0.05 BPM tempo error on Y: the flam grows by ~ (0.05/120)·128 s of Y ≈ 50 ms over the overlap
by = b[0] + np.arange(600) * 60 / 120.05
f = M.sync_flam(T(a), a, T(b), by, mode="oneshot")
assert 40 < np.ptp(f) < 60, np.ptp(f)
print("selftest ok")
