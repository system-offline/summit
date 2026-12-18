"""XDJ-AZ fidelity analysis (perform/FIDELITY.md).

Run with:  uv run --no-project --with numpy --with scipy --with matplotlib --with soundfile \
               python -I perform/engine/fidelity/analyze.py <command> ...

Commands
  spectrogram A.wav [B.wav ...] --out fig.png [--speed speed.csv] [--titles a,b]
      Side-by-side spectrograms (dB), optional platter-speed trace under them.
  alias TONE_HZ RENDER_DIR [RENDER_DIR ...]
      For a pure-tone render: energy away from where the tone should be (|speed|·f, or nowhere
      when that is above Nyquist), in dB relative to the tone. Uses RENDER_DIR/speed.csv.
  ramp CAPTURE.wav --tone 1000 [--out fig.png]
      Platter speed over time from a tone recording (instantaneous frequency / tone): brake and
      start times (1×→5 %, 5 %→95 %) and whether the ramp is linear (constant deceleration) or
      exponential. Use on AZ captures to fill AZ_VINYL_TIME_S in perform/engine/src/deck.rs.
  compare REF.wav TEST.wav [--out fig.png]
      Align (cross-correlation), gain-match, then: null-test residual (dB), short-term RMS
      envelopes, average spectra, and the spectrogram of the residual.
  transfer DRY.wav WET.wav [--out fig.png]
      Magnitude transfer function WET/DRY (Welch, 1/6-octave smoothed): EQ curves, filter
      sweeps, Sound Color FX at fixed knob positions.
  seams RENDER.wav
      Largest sample-to-sample jumps (clicks) relative to the signal's own slope.
"""

import argparse
import csv
import sys

import numpy as np
import soundfile as sf
from scipy import signal


def load(path, mono=True):
    x, sr = sf.read(path, dtype="float64", always_2d=True)
    if mono:
        x = x.mean(axis=1)
    return x, sr


def read_speed(path):
    t, a = [], []
    with open(path) as f:
        for row in csv.DictReader(f):
            t.append(float(row["t"]))
            a.append(float(row["speed_a"]))
    return np.array(t), np.array(a)


def stft_db(x, sr, n=2048, hop=256):
    f, t, z = signal.stft(x, sr, window="blackmanharris", nperseg=n, noverlap=n - hop, boundary=None)
    return f, t, 20 * np.log10(np.abs(z) + 1e-12)


def cmd_spectrogram(a):
    import matplotlib

    matplotlib.use("Agg")
    import matplotlib.pyplot as plt

    files = a.files
    titles = a.titles.split(",") if a.titles else files
    rows = 2 if a.speed else 1
    fig, axes = plt.subplots(rows, len(files), figsize=(6.5 * len(files), 4.2 * rows), squeeze=False,
                             gridspec_kw={"height_ratios": [3, 1][:rows]})
    for i, p in enumerate(files):
        x, sr = load(p)
        f, t, d = stft_db(x, sr)
        ref = d.max()
        ax = axes[0][i]
        ax.pcolormesh(t, f / 1000, d - ref, vmin=-120, vmax=0, cmap="magma", shading="auto")
        ax.set_title(titles[i])
        ax.set_ylabel("kHz")
        ax.set_xlabel("s")
        if a.speed:
            ts, sp = read_speed(a.speed)
            axes[1][i].plot(ts, sp, lw=1)
            axes[1][i].axhline(0, color="k", lw=0.5)
            axes[1][i].set_ylabel("platter speed (×)")
            axes[1][i].set_xlim(t[0], t[-1])
    fig.tight_layout()
    fig.savefig(a.out, dpi=110)
    print(a.out)


def cmd_alias(a):
    f0 = a.tone
    for d in a.dirs:
        x, sr = load(f"{d}/master.wav")
        ts, sp = read_speed(f"{d}/speed.csv")
        n, hop = 1024, 256
        f, t, z = signal.stft(x, sr, window="blackmanharris", nperseg=n, noverlap=n - hop, boundary=None)
        p = np.abs(z) ** 2
        nyq = sr / 2
        sig_e = 0.0
        spur_e = 0.0
        spur_above = 0.0  # spurious energy while the tone belongs above Nyquist
        half_win = n / 2 / sr
        for k, tc in enumerate(t):
            m = (ts >= tc - half_win) & (ts <= tc + half_win)
            if not m.any():
                continue
            ef = np.abs(sp[m]) * f0
            lo, hi = ef.min() - 250, ef.max() + 250
            band = (f >= lo) & (f <= min(hi, nyq))
            col = p[:, k]
            if ef.min() == 0 and ef.max() == 0:
                continue  # stopped: nothing expected, nothing interesting
            sig_e += col[band].sum()
            s = col[~band].sum()
            spur_e += s
            if ef.min() > nyq:
                spur_above += s
        tot = sig_e + 1e-30
        print(f"{d}: spurious/aliased energy {10 * np.log10(spur_e / tot + 1e-30):7.1f} dB re tone; "
              f"while tone is above Nyquist {10 * np.log10(spur_above / tot + 1e-30):7.1f} dB")


def inst_speed(x, sr, f0, smooth_ms=10.0):
    b, a_ = signal.butter(4, [max(f0 * 0.02, 5) / (sr / 2), min(f0 * 3, sr * 0.45) / (sr / 2)], "band")
    y = signal.filtfilt(b, a_, x)
    an = signal.hilbert(y)
    ph = np.unwrap(np.angle(an))
    fi = np.diff(ph) * sr / (2 * np.pi)
    env = np.abs(an)[1:]
    w = max(1, int(smooth_ms * 1e-3 * sr))
    k = np.ones(w) / w
    sp = np.convolve(fi, k, "same") / f0
    env = np.convolve(env, k, "same")
    sp[env < env.max() * 0.01] = 0.0  # silent = stopped
    return np.arange(len(sp)) / sr, sp


def cmd_ramp(a):
    x, sr = load(a.capture)
    t, sp = inst_speed(x, sr, a.tone)
    playing = sp > 0.95
    # Brakes: falling through 0.95 then reaching 0.05. Starts: rising through 0.05 then 0.95.
    events = []
    i = 0
    while i < len(sp) - 1:
        if sp[i] >= 0.95 > sp[i + 1]:
            j = i + 1
            while j < len(sp) and sp[j] > 0.05:
                j += 1
            seg = sp[i:j]
            events.append(("brake", t[i], t[j - 1] - t[i], seg))
            i = j
        elif sp[i] <= 0.05 < sp[i + 1]:
            j = i + 1
            while j < len(sp) and sp[j] < 0.95:
                j += 1
            seg = sp[i:j]
            events.append(("start", t[i], t[j - 1] - t[i], seg))
            i = j
        i += 1
    for kind, t0, dur, seg in events:
        if len(seg) < 10:
            print(f"{kind} at {t0:.3f}s: instant (<{dur * 1000:.1f} ms)")
            continue
        u = np.linspace(0, 1, len(seg))
        lin = np.polyfit(u, seg, 1)
        r_lin = 1 - np.var(seg - np.polyval(lin, u)) / np.var(seg)
        # Exponential approach: fit log of distance to target.
        tgt = 0.0 if kind == "brake" else 1.0
        dist = np.clip(np.abs(seg - tgt), 1e-3, None)
        ex = np.polyfit(u, np.log(dist), 1)
        r_exp = 1 - np.var(np.log(dist) - np.polyval(ex, u)) / np.var(np.log(dist))
        # Time for a full 1× ↔ 0 at the fitted constant acceleration.
        full = dur / 0.9
        print(f"{kind} at {t0:.3f}s: 95%→5% / 5%→95% in {dur * 1000:.0f} ms → 1×↔0 ≈ {full:.3f} s "
              f"(linear R² {r_lin:.3f}, exponential R² {r_exp:.3f})")
    if a.out:
        import matplotlib

        matplotlib.use("Agg")
        import matplotlib.pyplot as plt

        fig, ax = plt.subplots(figsize=(10, 3.5))
        ax.plot(t, sp, lw=1)
        ax.set_ylabel("speed (×)")
        ax.set_xlabel("s")
        ax.set_ylim(-0.1, 1.3)
        fig.tight_layout()
        fig.savefig(a.out, dpi=110)
        print(a.out)


def align(ref, test, sr, max_lag_s=2.0):
    n = min(len(ref), len(test))
    c = signal.correlate(test[:n], ref[:n], mode="full", method="fft")
    lags = signal.correlation_lags(n, n, mode="full")
    m = np.abs(lags) <= int(max_lag_s * sr)
    lag = lags[m][np.argmax(np.abs(c[m]))]
    if lag > 0:
        test = test[lag:]
    else:
        ref = ref[-lag:]
    n = min(len(ref), len(test))
    return ref[:n], test[:n], lag


def cmd_compare(a):
    r, sr = load(a.ref)
    x, sr2 = load(a.test)
    if sr2 != sr:
        x = signal.resample_poly(x, sr, sr2)
    r, x, lag = align(r, x, sr)
    g = np.dot(r, x) / max(np.dot(x, x), 1e-30)
    x = x * g
    res = r - x
    null = 10 * np.log10(np.sum(res ** 2) / max(np.sum(r ** 2), 1e-30))
    print(f"lag {lag} samples ({lag / sr * 1000:.2f} ms), gain {20 * np.log10(abs(g) + 1e-30):+.2f} dB, "
          f"null residual {null:.1f} dB re reference")
    w = int(0.01 * sr)
    env = lambda v: 10 * np.log10(np.convolve(v ** 2, np.ones(w) / w, "valid") + 1e-12)
    er, ex = env(r), env(x)
    print(f"envelope difference: median {np.median(np.abs(er - ex)):.2f} dB, 95th pct {np.percentile(np.abs(er - ex), 95):.2f} dB")
    if a.out:
        import matplotlib

        matplotlib.use("Agg")
        import matplotlib.pyplot as plt

        fig, ax = plt.subplots(3, 1, figsize=(10, 9))
        tt = np.arange(len(er)) / sr
        ax[0].plot(tt, er, lw=0.8, label="reference")
        ax[0].plot(tt, ex, lw=0.8, label="test")
        ax[0].set_ylabel("RMS 10 ms (dB)")
        ax[0].legend()
        fr, pr = signal.welch(r, sr, nperseg=8192)
        fx, px = signal.welch(x, sr, nperseg=8192)
        ax[1].semilogx(fr, 10 * np.log10(pr + 1e-20), lw=0.8, label="reference")
        ax[1].semilogx(fx, 10 * np.log10(px + 1e-20), lw=0.8, label="test")
        ax[1].set_xlim(20, sr / 2)
        ax[1].legend()
        f, t, d = stft_db(res, sr)
        ax[2].pcolormesh(t, f / 1000, d, vmin=d.max() - 100, vmax=d.max(), cmap="magma", shading="auto")
        ax[2].set_title(f"residual (null {null:.1f} dB)")
        fig.tight_layout()
        fig.savefig(a.out, dpi=110)
        print(a.out)


def cmd_transfer(a):
    d, sr = load(a.dry)
    w, _ = load(a.wet)
    d, w, _ = align(d, w, sr)
    f, pdw = signal.csd(d, w, sr, nperseg=16384)
    _, pdd = signal.welch(d, sr, nperseg=16384)
    h = np.abs(pdw) / np.maximum(pdd, 1e-30)
    hd = 20 * np.log10(h + 1e-12)
    # 1/6-octave smoothing.
    sm = np.copy(hd)
    for i, fc in enumerate(f):
        if fc <= 0:
            continue
        m = (f >= fc * 2 ** (-1 / 12)) & (f <= fc * 2 ** (1 / 12))
        sm[i] = hd[m].mean()
    for fc in [30, 60, 100, 200, 400, 1000, 2000, 4000, 8000, 12000, 16000]:
        i = np.argmin(np.abs(f - fc))
        print(f"{fc:6d} Hz  {sm[i]:+7.2f} dB")
    if a.out:
        import matplotlib

        matplotlib.use("Agg")
        import matplotlib.pyplot as plt

        fig, ax = plt.subplots(figsize=(10, 4))
        ax.semilogx(f[1:], sm[1:])
        ax.set_xlim(20, sr / 2)
        ax.set_ylim(-60, 15)
        ax.grid(True, which="both", lw=0.3)
        ax.set_ylabel("dB")
        fig.tight_layout()
        fig.savefig(a.out, dpi=110)
        print(a.out)


def cmd_seams(a):
    x, sr = load(a.file)
    dx = np.abs(np.diff(x))
    typical = np.percentile(dx, 99)
    top = np.argsort(dx)[-5:][::-1]
    print(f"99th-percentile step {typical:.4f}; largest steps:")
    for i in top:
        print(f"  {i / sr:8.4f}s  {dx[i]:.4f}  ({dx[i] / typical:.1f}× typical)")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sp = p.add_subparsers(dest="cmd", required=True)
    s = sp.add_parser("spectrogram")
    s.add_argument("files", nargs="+")
    s.add_argument("--out", required=True)
    s.add_argument("--speed")
    s.add_argument("--titles")
    s = sp.add_parser("alias")
    s.add_argument("tone", type=float)
    s.add_argument("dirs", nargs="+")
    s = sp.add_parser("ramp")
    s.add_argument("capture")
    s.add_argument("--tone", type=float, default=1000.0)
    s.add_argument("--out")
    s = sp.add_parser("compare")
    s.add_argument("ref")
    s.add_argument("test")
    s.add_argument("--out")
    s = sp.add_parser("transfer")
    s.add_argument("dry")
    s.add_argument("wet")
    s.add_argument("--out")
    s = sp.add_parser("seams")
    s.add_argument("file")
    a = p.parse_args()
    {"spectrogram": cmd_spectrogram, "alias": cmd_alias, "ramp": cmd_ramp, "compare": cmd_compare,
     "transfer": cmd_transfer, "seams": cmd_seams}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main())
