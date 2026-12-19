"""Accent Lab: log-frequency spectrogram of a window with the beat grid and (optionally) accent ticks.
usage: spec.py mono.f32 out.png t0 t1 bpm first_beat_s [accents.json] [truth.json]"""
import sys, json, numpy as np
import matplotlib; matplotlib.use("Agg")
import matplotlib.pyplot as plt
from scipy.signal import stft

KCOL = {"synth_stab":"#00e5ff","bass_stab":"#ff9100","impact":"#ff1744","silence_gap":"#ffffff","riser_peak":"#ffea00",
        "reverse_swell":"#b388ff","snare_roll_end":"#76ff03","sub_drop":"#ff6d00","crash":"#f8bbd0","stutter":"#1de9b6",
        "bass_dropout":"#8d6e63","vocal_chop":"#ff80ab","filter_open":"#64b5f6","hook_sample":"#eeff41","laser_zap":"#e040fb"}

def main():
    f, out, t0, t1, bpm, fb = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4]), float(sys.argv[5]), float(sys.argv[6])
    sr = 22050
    x = np.fromfile(f, dtype="<f4")
    a, b = int(max(0, t0 - 0.2) * sr), int((t1 + 0.2) * sr)
    seg = x[a:b]
    fr, tt, Z = stft(seg, sr, nperseg=1024, noverlap=1024 - 128, window="hann")
    P = 20 * np.log10(np.abs(Z) + 1e-6)
    tt = tt + a / sr
    fig, ax = plt.subplots(2, 1, figsize=(18, 8), gridspec_kw={"height_ratios": [4, 1]}, sharex=True)
    ax[0].pcolormesh(tt, fr[1:], P[1:], vmin=P.max() - 80, vmax=P.max(), cmap="magma", shading="auto")
    ax[0].set_yscale("log"); ax[0].set_ylim(30, 11000)
    per = 60 / bpm
    k0 = int(np.ceil((t0 - fb) / per))
    k = k0
    while fb + k * per <= t1:
        t = fb + k * per
        ax[0].axvline(t, color="w", lw=1.0 if k % 4 == 0 else 0.4, alpha=0.9 if k % 4 == 0 else 0.5)
        ax[0].text(t, 10500, f"{k//4+1}.{k%4+1}", color="w", fontsize=7, va="top")
        k += 1
    env = np.abs(seg); n = 256
    e = env[: len(env) // n * n].reshape(-1, n).max(1)
    ax[1].plot(a / sr + np.arange(len(e)) * n / sr, e, lw=0.6, color="k")
    for i, p in enumerate(sys.argv[7:9]):
        d = json.load(open(p))
        acc = d["accents"] if isinstance(d, dict) else d
        for q in acc:
            t = q["t_ms"] / 1000
            if t0 <= t <= t1:
                c = KCOL.get(q["kind"], "#00ff00")
                if i == 0:
                    ax[0].plot([t], [40 + 0], marker="^", color=c, ms=8, mec="k")
                    ax[0].text(t, 60, (q.get("group") or "") + " " + q["kind"][:6] + f" {q.get('confidence',0):.1f}", color=c, fontsize=6, rotation=90, va="bottom")
                    ax[1].axvline(t, color=c, lw=1.2)
                else:
                    ax[0].plot([t], [9000], marker="v", color=c, ms=8, mec="w")
    ax[0].set_xlim(t0, t1)
    plt.tight_layout(); plt.savefig(out, dpi=70)

if __name__ == "__main__":
    main()
