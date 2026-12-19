"""Accent Lab: band-limited onset novelty x beat phase (first look at a track).
usage: explore.py mono.f32 bpm first_beat_s"""
import sys, numpy as np
from scipy.signal import stft
x = np.fromfile(sys.argv[1], dtype="<f4"); sr = 22050
bpm, fb = float(sys.argv[2]), float(sys.argv[3]); per = 60 / bpm
hop = 256
f, t, Z = stft(x, sr, nperseg=1024, noverlap=1024 - hop, window="hann", boundary=None, padded=False)
M = np.abs(Z); L = np.log1p(100 * M)
t = t  # centre times
bands = {"low": (40, 200), "mid": (250, 2500), "high": (2500, 6000), "air": (6000, 11000)}
for name, (a, b) in bands.items():
    sel = (f >= a) & (f < b)
    d = np.maximum(L[sel, 1:] - L[sel, :-1], 0).sum(0)
    d = np.concatenate([[0], d])
    # peaks
    w = 4
    pk = [i for i in range(w, len(d) - w) if d[i] == d[i - w:i + w + 1].max() and d[i] > 1.5 * np.median(d[max(0, i - 86):i + 86]) and d[i] > 0.15 * np.percentile(d, 99)]
    pk = np.array(pk)
    ph = ((t[pk] - fb) / per) % 1.0
    print(name, len(pk))
    for s0 in range(0, int(t[-1]), 30):
        m = (t[pk] >= s0) & (t[pk] < s0 + 30)
        h = np.histogram((ph[m] * 16 + 0.5).astype(int) % 16, bins=np.arange(17), weights=d[pk][m])[0]
        h = h / (h.max() + 1e-9)
        print(f"  {s0:4d}s n={m.sum():3d} " + "".join(" .:-=+*#%@"[int(v * 9)] for v in h))
