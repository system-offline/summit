#!/usr/bin/env python
"""Independent spot check of Lab A's ground truth (and of Lab C's own synthetic truth).

Lab A finds a hit's onset as a 10 % constant-fraction crossing of the >1 kHz envelope, refined by
template cross-correlation. This check uses neither that band, that rule, nor a template:

  foot   broadband (first-difference pre-emphasis) energy in a centred 0.5 ms window; walking back
         from the steepest rise, the first sample where the energy is ≥ 6 dB over the level 12..3 ms
         before the hit. An estimate of the same physical thing (the start of the transient).
  slope  the instant of the steepest rise of the log energy (always a little after the foot).
  line   on tracks/sections marked steady: each onset's residual from a straight line through the
         32 onsets around it (a sequenced kick cannot wander, so residual = annotation noise).

Per track: median and spread of (mine − A's onset). A constant median is a convention offset and is
fine; a wide spread, or single beats far from the track's median, are disagreements to resolve.

  python truthcheck.py [--only substr]   → TRUTHCHECK.md
"""
import argparse, os
import numpy as np, soundfile as sf
import blcommon as C

W = 0.030


def estimate(x, sr, t):
    """(foot, slope) onset estimates in seconds near t, or (nan, nan)."""
    c = int(round(t * sr)); h = int(W * sr)
    if c - h < 1 or c + h >= len(x):
        return np.nan, np.nan
    seg = np.diff(x[c - h - 1: c + h + 1])
    k = max(1, int(0.00025 * sr))
    en = np.convolve(seg**2, np.ones(2 * k + 1) / (2 * k + 1), mode="same")
    L = 10 * np.log10(en + 1e-9)
    sl = np.full(len(L), -np.inf)
    sl[k:-k] = L[2 * k:] - L[:-2 * k]
    lo, hi = h - int(0.008 * sr), h + int(0.008 * sr)
    p = lo + int(np.argmax(sl[lo:hi]))
    if sl[p] < 3:  # no clear transient here
        return np.nan, np.nan
    d = 0.0
    if 0 < p < len(sl) - 1 and np.isfinite(sl[p - 1]) and np.isfinite(sl[p + 1]):
        den = sl[p - 1] - 2 * sl[p] + sl[p + 1]
        d = 0.5 * (sl[p - 1] - sl[p + 1]) / den if den < 0 else 0.0
    base = np.median(L[max(0, p - int(0.012 * sr)): p - int(0.003 * sr)])
    q = p
    while q > lo - int(0.004 * sr) and L[q] >= base + 6:
        q -= 1
    # linear interpolation of the +6 dB crossing between q and q+1
    f = (base + 6 - L[q]) / (L[q + 1] - L[q]) if L[q + 1] > L[q] else 0.0
    foot = (c - h + q + np.clip(f, 0, 1)) / sr
    return foot, (c - h + p + d) / sr


def main():
    ap = argparse.ArgumentParser(); ap.add_argument("--only", default="")
    a = ap.parse_args()
    truths = C.load_truths([a.only] if a.only else None)
    rows, worst, out = [], [], []
    for T in sorted(truths.values(), key=lambda t: (t.group, t.id)):
        wav = os.path.join(C.PCM, T.id + ".wav")
        if not os.path.exists(wav):
            continue
        x, sr = sf.read(wav, dtype="float64")
        idx = np.where(~np.isnan(T.onset))[0]
        est = np.array([estimate(x, sr, T.onset[i]) for i in idx]) if len(idx) else np.zeros((0, 2))
        df = (est[:, 0] - T.onset[idx]) * 1000
        ds = (est[:, 1] - T.onset[idx]) * 1000
        ok = ~np.isnan(df)
        if ok.sum() < 8:
            rows.append([T.id, T.group, str(len(idx)), str(int(ok.sum()))] + ["–"] * 8); continue
        mf, ms_ = np.median(df[ok]), np.median(ds[ok])
        rf = np.abs(ds[ok] - ms_)  # the slope estimate is the robust one: spread and outliers use it
        rfoot = np.abs(df[ok] - mf)
        # straightness on steady material
        steady = T.kind == "synthetic" and False
        res_line = np.nan
        on = T.onset[idx]
        if len(on) > 40:
            r = []
            for i in range(16, len(on) - 16, 8):
                w = on[i - 16:i + 16]; k = idx[i - 16:i + 16]
                if np.ptp(np.diff(w) / np.diff(k)) < 0.0004:  # only where the tempo really is constant (sequenced)
                    r.append(w - np.polyval(np.polyfit(k, w, 1), k))
            if r:
                res_line = float(np.sqrt(np.mean(np.concatenate(r) ** 2)) * 1000)
        nout = int((rf > 1.0).sum())
        rows.append([T.id, T.group, str(len(idx)), str(int(ok.sum())), f"{ms_:+.3f}", f"{np.median(rf):.3f}", f"{np.percentile(rf, 95):.3f}", f"{rf.max():.2f}",
                     str(nout), f"{mf:+.3f}", f"{np.percentile(rfoot, 95):.2f}", "–" if np.isnan(res_line) else f"{res_line:.3f}"])
        ii = idx[ok]
        for j in np.argsort(-rf)[:5]:
            if rf[j] > 1.0:
                worst.append((T.id, int(ii[j]), float(T.onset[ii[j]]), float(ds[ok][j] - ms_), float(T.conf[ii[j]]), float(T.sigma[ii[j]])))
        # low-confidence beats A did not trust: how many does the independent method place within 1 ms of A anyway
    out.append("# Ground-truth spot check (Lab C, independent method)\n\n" + __doc__.split("Per track:")[0].split("\n\n", 1)[1] + "\n")
    out.append("`slope − A`: median signed difference (ms), then the spread around that median (the slope estimate is the robust one; the foot estimate reads about −0.25 ms on a clean hit, half its window, and is thrown by anything else sounding at the same instant). `outliers`: trusted beats more than 1 ms from the track's own median difference. "
               "`line rms`: residual of A's onsets from a straight line where the tempo is constant (ms).\n\n")
    hdr = ["track", "group", "trusted onsets", "checked", "slope − A median", "spread med", "spread p95", "spread max", "outliers > 1 ms", "foot − A median", "foot spread p95", "line rms"]
    out.append("| " + " | ".join(hdr) + " |\n|---|---|" + "--:|" * (len(hdr) - 2) + "\n" + "".join("| " + " | ".join(r) + " |\n" for r in rows))
    out.append("\n## Largest single-beat disagreements (after removing the track's median difference)\n\n| track | beat i | A onset (s) | mine − A (ms) | A conf | A sigma_ms |\n|---|--:|--:|--:|--:|--:|\n")
    for w in sorted(worst, key=lambda w: -abs(w[3]))[:60]:
        out.append(f"| {w[0]} | {w[1]} | {w[2]:.4f} | {w[3]:+.2f} | {w[4]:.2f} | {w[5]:.2f} |\n")
    open(os.path.join(C.HERE, "TRUTHCHECK.md"), "w").write("".join(out))
    print("".join(out[2:3]))


if __name__ == "__main__":
    main()
