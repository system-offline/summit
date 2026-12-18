#!/usr/bin/env python3
"""Beat Lab A: coarse candidate beats for the annotator, from three independent methods, and where
they disagree.

  rb      rekordbox's grid from ~/Documents/rekordbox.xml (read-only export; constant tempo in
          this library, so it slides off a live drummer)
  summit  the current summit_analysis grid in dynamic mode (Ellis DP + piecewise markers)
  dp      this file: a tempo-following DP tracker on the annotator's multi-band flux, with the
          rekordbox BPM as the metrical-level prior and a local period from windowed autocorrelation

Only coarse (+-20 ms is plenty): annotate.py measures every time from the audio.
"""
import numpy as np


def grid_beats(tempos, dur):
    out = []
    for k, (t, bpm, _b) in enumerate(tempos):
        p = 60.0 / bpm
        end = tempos[k + 1][0] - 0.25 * p if k + 1 < len(tempos) else dur
        if k == 0:
            j = int(t / p)
            out += [t - i * p for i in range(j, 0, -1)]
        n = 0
        while t + n * p < end:
            out.append(t + n * p)
            n += 1
    return np.array(out)


def dp_beats(T, bpm_prior, tight=80.0, drift=0.10, win_s=8.0):
    """T: annotate.Track. Returns beat times (s)."""
    fr0 = T.sr / T.h
    dec = 4
    f = T.flux[: len(T.flux) // dec * dec].reshape(-1, dec).max(1)
    fr = fr0 / dec
    f = f - np.convolve(f, np.ones(int(fr)) / int(fr), "same")
    f = np.maximum(f, 0)
    f /= f.std() + 1e-9
    P0 = 60.0 / bpm_prior * fr
    # local period by windowed autocorrelation (+ the double lag), then a median over 5 windows
    W, H = int(win_s * fr), int(2.0 * fr)
    lags = np.arange(int(P0 / (1 + drift)), int(P0 * (1 + drift)) + 2)
    centers, per = [], []
    for a in range(0, max(1, len(f) - W), H):
        x = f[a:a + W]
        sc = []
        for L in lags:
            s = (x[:-L] * x[L:]).mean() + 0.5 * (x[:-2 * L] * x[2 * L:]).mean() if 2 * L < len(x) else 0
            sc.append(s * np.exp(-0.5 * (np.log(L / P0) / 0.06) ** 2))
        sc = np.array(sc)
        k = int(np.argmax(sc))
        if 0 < k < len(sc) - 1:
            d = 0.5 * (sc[k - 1] - sc[k + 1]) / (sc[k - 1] - 2 * sc[k] + sc[k + 1] - 1e-12)
        else:
            d = 0
        centers.append(a + W / 2)
        per.append(lags[k] + d if sc[k] > 0 else P0)
    per = np.array(per)
    if len(per) >= 5:
        per = np.array([np.median(per[max(0, i - 2):i + 3]) for i in range(len(per))])
    P = np.interp(np.arange(len(f)), centers, per) if len(per) > 1 else np.full(len(f), P0)
    # Ellis DP with a local period
    n = len(f)
    score = f.copy()
    back = np.full(n, -1)
    for t in range(n):
        p = P[t]
        a, b = int(t - 2 * p), int(t - p / 2)
        if b <= 0:
            continue
        a = max(a, 0)
        prev = np.arange(a, b)
        pen = -tight * np.log((t - prev) / p) ** 2
        v = score[prev] + pen
        k = int(np.argmax(v))
        if v[k] > 0 or True:
            score[t] = f[t] + v[k]
            back[t] = prev[k]
    # start from the best score in the last period
    t = int(np.argmax(score[int(n - 1.5 * P[-1]):]) + int(n - 1.5 * P[-1]))
    out = []
    while t >= 0:
        out.append(t)
        t = back[t]
    return (np.array(out[::-1]) + 0.5) / fr, (np.array(centers) / fr, 60.0 * fr / per)


def agreement(a, b, tol=0.06):
    """Share of beats in a with a beat of b within tol, and the mask."""
    if len(b) == 0:
        return 0.0, np.zeros(len(a), bool)
    j = np.clip(np.searchsorted(b, a), 1, len(b) - 1)
    d = np.minimum(np.abs(a - b[j - 1]), np.abs(a - b[j]))
    m = d <= tol
    return float(m.mean()), m
