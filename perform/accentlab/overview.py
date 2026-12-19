"""Accent Lab: whole-track overview (coarse spectrogram rows) with the non-stab accents labelled.
usage: overview.py mono.f32 accents.json out.png [row_seconds=60] [kinds,comma]"""
import sys, json, numpy as np
import matplotlib; matplotlib.use("Agg")
import matplotlib.pyplot as plt
from scipy.signal import stft
from spec import KCOL
x = np.fromfile(sys.argv[1], dtype="<f4"); sr = 22050
d = json.load(open(sys.argv[2])); row = float(sys.argv[4]) if len(sys.argv) > 4 else 60.0
kinds = sys.argv[5].split(",") if len(sys.argv) > 5 else None
f, t, Z = stft(x, sr, nperseg=2048, noverlap=1024, window="hann")
P = 20 * np.log10(np.abs(Z) + 1e-6)
# 48 log bands
edges = np.geomspace(30, 11000, 49); B = np.zeros((48, P.shape[1]))
for i in range(48):
    m = (f >= edges[i]) & (f < edges[i + 1])
    B[i] = P[m].max(0) if m.any() else B[i - 1]
nr = int(np.ceil(t[-1] / row))
fig, ax = plt.subplots(nr, 1, figsize=(20, 2.6 * nr))
ax = np.atleast_1d(ax)
for r in range(nr):
    a = ax[r]; m = (t >= r * row) & (t < (r + 1) * row)
    a.pcolormesh(t[m], np.arange(48), B[:, m], vmin=B.max() - 70, vmax=B.max(), cmap="magma", shading="auto")
    a.set_xlim(r * row, (r + 1) * row); a.set_yticks([])
    a.set_xticks(np.arange(r * row, (r + 1) * row + 1, 5))
    k = 0
    for q in d["accents"]:
        tt = q["t_ms"] / 1000
        if not (r * row <= tt < (r + 1) * row): continue
        if kinds and q["kind"] not in kinds: continue
        if not kinds and q["kind"] in ("synth_stab", "chord_hit", "vocal_chop"): continue
        c = KCOL.get(q["kind"], "#0f0")
        a.axvline(tt, color=c, lw=1.2)
        if q["dur_ms"] > 0: a.plot([tt, tt + q["dur_ms"] / 1000], [46 - k % 4 * 2] * 2, color=c, lw=3)
        if q.get("lead_ms"): a.plot([tt - q["lead_ms"] / 1000, tt], [44 - k % 4 * 2] * 2, color=c, lw=2, ls=":")
        a.text(tt, 40 - (k % 5) * 6, f"{q['kind']} {q['confidence']:.1f}", color=c, fontsize=7, rotation=0, va="top", bbox=dict(fc="k", ec="none", alpha=0.5, pad=0.5))
        k += 1
plt.tight_layout(); plt.savefig(sys.argv[3], dpi=62)
