"""Per-track diagnostic plots (plots/<id>.png) and the pooled error CDFs (plots/_cdf_<group>.png)."""
import os
import numpy as np
import matplotlib
matplotlib.use("Agg")
import matplotlib.pyplot as plt
import blcommon as C

OUT = os.path.join(C.HERE, "plots")
INK, INK2, GRID, BLUE = "#191919", "#666666", "#e6e6e6", "#257de0"
SERIES = ["#257de0", "#f47230", "#00b894", "#f2a600", "#ee7fac", "#008a17", "#6a4ce2"]  # fixed order, validated palette
YMAX = 15.0
plt.rcParams.update({"font.size": 9, "axes.edgecolor": GRID, "axes.labelcolor": INK2, "xtick.color": INK2, "ytick.color": INK2,
                     "axes.spines.top": False, "axes.spines.right": False, "font.family": "sans-serif"})


def track_plot(T, res, ser, algos):
    algos = [a for a in algos if T.id in res.get(a, {}) and ser[a].get(T.id)]
    if not algos:
        return
    n = len(algos)
    fig, axes = plt.subplots(n + 1, 1, figsize=(13, 1.5 + 1.05 * (n + 1)), sharex=True, gridspec_kw={"height_ratios": [1.5] + [1] * n, "hspace": 0.25})
    ax = axes[0]
    s0 = ser[algos[0]][T.id]
    ax.plot(s0["t_pulse"], s0["tempo_truth"], color=INK, lw=1.6)
    ax.set_ylabel("truth BPM")
    ax.grid(axis="y", color=GRID, lw=0.6)
    ax.set_title(f"{T.id}   {T.title if T.kind == 'real' else ''}   {T.bpm:.2f} BPM, {len(T.pulse)} beats, {int((~np.isnan(T.onset)).sum())} trusted onsets\n{T.note[:170]}",
                 loc="left", fontsize=9.5, color=INK)
    for a, ax in zip(algos, axes[1:]):
        s, r = ser[a][T.id], res[a][T.id]
        for sec in T.sections:
            if sec.get("kind") in ("no_drums", "rubato", "fill", "tempo_change", "halftime"):
                ax.axvspan(sec["t0"], sec["t1"], color="#f3f3f3", lw=0)
        ax.axhspan(-1, 1, color="#e9f1fb", lw=0)
        ax.axhline(0, color=GRID, lw=0.8)
        t, e, hit = s["t_ref"], s["e_ref"], s["hit_ref"]
        if len(e):
            inr = np.abs(e) <= YMAX
            ax.scatter(t[inr], e[inr], s=4, color=BLUE, lw=0)
            ax.scatter(t[~inr], np.sign(e[~inr]) * YMAX, s=9, color=INK2, marker="x", lw=0.7)  # off scale / missed
        ax.set_ylim(-YMAX * 1.08, YMAX * 1.08)
        ax.set_yticks([-10, 0, 10])
        lvl = r.get("level", "?")
        txt = f"{a}   level {lvl}" + (f"   hit {100 * r['hit']:.0f}%   bias {r['bias']:+.2f}   med {r['med']:.2f}   p95 {r['p95']:.2f}   max {r['max']:.1f} ms   ≤1 ms {100 * r['le1']:.0f}%   ≤5 ms {100 * r['le5']:.0f}%" if "med" in r else "")
        ax.text(0.003, 0.97, txt, transform=ax.transAxes, va="top", ha="left", fontsize=8.5, color=INK if lvl == "ok" else "#b3261e",
                bbox=dict(facecolor="white", edgecolor="none", alpha=0.8, pad=1.2))
    axes[-1].set_xlabel("track time (s)      y: grid line − truth beat, ms (blue band = ±1 ms; × = off scale or missed; grey spans = no drums / rubato / fill)")
    fig.savefig(os.path.join(OUT, T.id + ".png"), dpi=110, bbox_inches="tight", facecolor="white")
    plt.close(fig)


def cdf_plot(group, truths, ser, algos):
    ids = [i for i, t in truths.items() if t.group[:5] == group[:5]]
    if not ids:
        return
    fig, ax = plt.subplots(figsize=(9, 5))
    x = np.logspace(-2, 2.5, 300)
    ends = []
    for k, a in enumerate(algos[:7]):
        e = [np.abs(ser[a][i]["e_ref"]) for i in ids if i in ser.get(a, {}) and ser[a][i] and len(ser[a][i]["e_ref"])]
        if not e:
            continue
        e = np.concatenate(e)
        y = np.array([(e <= v).mean() for v in x]) * 100
        ax.plot(x, y, color=SERIES[k], lw=2, label=a)
        ends.append((y[-1], a, SERIES[k]))
    for v in (1, 5):
        ax.axvline(v, color=GRID, lw=1)
    ax.set_xscale("log")
    ax.set_xlim(0.01, 320)
    ax.set_ylim(0, 100)
    ax.set_xlabel("|grid line − truth beat| (ms)")
    ax.set_ylabel("% of truth beats within")
    ax.grid(axis="y", color=GRID, lw=0.6)
    ax.set_title(f"How close the grid is to the kick: {group} tracks, all beats pooled ({len(ids)} tracks)", loc="left", color=INK, fontsize=10.5)
    ax.legend(frameon=False, loc="upper left", labelcolor=INK)
    fig.savefig(os.path.join(OUT, f"_cdf_{group}.png"), dpi=110, bbox_inches="tight", facecolor="white")
    plt.close(fig)


def render(truths, res, ser, sync, summary):
    os.makedirs(OUT, exist_ok=True)
    pref = ["oracle_const", "summit_auto", "summit_dynamic", "rekordbox", "madmom_dbn", "beat_this", "essentia_multifeature"]
    known = set(pref) | {"oracle_onset", "oracle_pulse", "summit_constant", "rekordbox_raw", "madmom_downbeat", "essentia_degara", "librosa_dp", "beatnet"}
    cand = [a for a in sorted(res) if a not in known]  # Lab B's candidates come first
    order = cand + [a for a in ["summit_auto", "summit_constant", "summit_dynamic", "rekordbox", "rekordbox_raw", "madmom_dbn", "madmom_downbeat", "beat_this", "beatnet", "essentia_multifeature", "essentia_degara", "librosa_dp", "oracle_pulse", "oracle_const"] if a in res]
    for T in truths.values():
        track_plot(T, res, ser, order)
    for g in ("real", "synth"):
        cdf_plot(g, truths, ser, (cand + [a for a in pref if a in res])[:7])
    print(f"[plots] {len(truths)} track plots in {OUT}", flush=True)
