"""Accent Lab: an independent scan for dead stops (recall check for silence_gap): plain broadband RMS, no grid.
A stop = the level falls ≥ 25 dB under the 75th percentile of the 4 s before it for 0.15–4.5 s and comes back
within 12 dB. Prints the stops the analyzer did not report (to be looked at on a sheet: TIMES=… sheet.py)."""
import sys, os, json, numpy as np
import evalset as E
sr = 22050; hop = 220; win = 1102
tot = found = 0; missed = {}
for tid in E.IDS:
    x = E.mono(tid); n = (len(x) - win) // hop
    cs = np.concatenate([[0], np.cumsum(x.astype(np.float64) ** 2)])
    idx = np.arange(n) * hop
    db = 10 * np.log10((cs[idx + win] - cs[idx]) / win + 1e-12)
    det = [(a["t_ms"] / 1000, (a["t_ms"] + a["dur_ms"]) / 1000) for a in E.load(tid)["accents"] if a["kind"] == "silence_gap"]
    i = 500; out = []
    while i < n - 500:
        ref = np.percentile(db[i - 400:i], 75)
        if db[i] < ref - 25 and ref > db.max() - 30:
            j = i
            while j < n and db[j] < ref - 25: j += 1
            L = (j - i) * hop / sr
            if 0.15 <= L <= 4.5 and j + 50 < n and db[j:j + 50].max() > ref - 12:
                t0, t1 = i * hop / sr, j * hop / sr; out.append((t0, t1))
            i = j + 1
        else: i += 1
    m = [g for g in out if not any(a < g[1] + 0.1 and b > g[0] - 0.1 for a, b in det)]
    tot += len(out); found += len(out) - len(m); missed[tid] = [round(g[0], 2) for g in m]
    print(tid, "stops", len(out), "reported", len(out) - len(m), "not reported", [f"{a:.2f}+{b-a:.2f}" for a, b in m])
print("total", tot, "reported", found)
json.dump(missed, open(os.path.join(E.S, "gapscan.json"), "w"))
