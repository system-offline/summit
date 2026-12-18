"""Summit Beat Tracker prototype (Beat Lab B): coarse neural beats + sample-precise fine stage.

Pipeline (see DESIGN.md next to this file):
  1. coarse   Beat This! (beats + downbeats, ~20 ms precision)  [cached]
  2. onsets   high-resolution transient candidates from the >1 kHz envelope
  3. templates  the track's own hit templates (waveform domain, then envelope domain), learned by
              iterative alignment; each template's onset point by the `onset_start/1` rule
              (10 % constant-fraction crossing of the high-passed envelope)
  4. match    normalised cross-correlation of every candidate against the templates, sub-sample lag
  5. fit      constant (lattice + robust line) -> piecewise constant -> dynamic (robust Whittaker
              smoother with a 3rd-difference penalty); classification and error budget
  6. output   beats, bar positions, Summit tempo markers, per-track error estimate

All times are seconds from sample 0 of the decoded audio (summit_codec timeline).
"""
import hashlib, json, os, subprocess, sys, time
import numpy as np
import scipy.signal as sg
import scipy.linalg as sl

HERE = os.path.dirname(os.path.abspath(__file__))
CACHE = os.path.join(HERE, "cache")
BL_DECODE = [
    "/private/tmp/claude-501/s/597899920548/scratchpad/beatlabB/target/release/bl_decode",
    "/private/tmp/claude-501/s/597899920548/scratchpad/beatlab-a/target/release/bl_decode",
]

# ----------------------------------------------------------------------------- tunables
P = dict(
    hp_w=150.0,          # waveform-domain high-pass (Hz)
    hp_hi=1000.0,        # onset_start/1 attack band
    env_smooth_ms=0.25,  # onset_start/1 envelope smoothing
    cfd=0.10,            # constant fraction
    w_pre_ms=3.0, w_post_ms=25.0,   # waveform template window around the candidate
    e_pre_ms=4.0, e_post_ms=12.0,   # envelope template window
    lag_ms=4.0,          # lag search
    rho_w=0.60, rho_e=0.60,         # accept thresholds
    sigma0_w=0.10, sigma0_e=0.50,   # ms: sigma = sigma0 * sqrt(1-rho^2)/rho
    sigma_floor=0.02,    # ms
    sigma_coarse=20.0,   # ms: a coarse (neural) beat as an observation
    tight_trend_ms=0.6,  # constant model accepted when the residual trend stays inside this
    tight_sigma_ms=0.6,  # ...and the inlier scatter (robust) is below this
    tight_inlier=0.70,
    bpm_min=70.0, bpm_max=180.0,
    onset_q_min=20.0,    # below this attack-to-baseline ratio the >1 kHz onset is not trusted
    sigma0_l=0.5, rho_l=0.75,
    lam=1000.0,          # smoother stiffness (3rd-difference penalty) of the dynamic pulse
    causal=1,            # causal attack-band filters (no pre-ringing before the hit)
)


# ----------------------------------------------------------------------------- audio
def load_audio(path):
    """Mono float32 + sample rate. WAV/AIFF directly; anything else through summit_codec (bl_decode)."""
    import soundfile as sf
    ext = os.path.splitext(path)[1].lower()
    if ext not in (".wav",):
        os.makedirs(os.path.join(CACHE, "pcm"), exist_ok=True)
        key = hashlib.sha1(os.path.abspath(path).encode()).hexdigest()[:16]
        wav = os.path.join(CACHE, "pcm", key + ".wav")
        if not os.path.exists(wav):
            exe = next((b for b in BL_DECODE if os.path.exists(b)), None)
            if exe is None:
                raise RuntimeError("bl_decode not built")
            subprocess.run([exe, path, wav], check=True, stdout=subprocess.DEVNULL)
        path = wav
    x, sr = sf.read(path, dtype="float32", always_2d=True)
    return x.mean(axis=1), sr


_BT = {}


def coarse_beats(x, sr, key=None, model="small0"):
    """Beat This! beats and downbeats (cached by key)."""
    f = os.path.join(CACHE, "coarse", f"{key}.{model}.npz") if key else None
    if f and os.path.exists(f):
        z = np.load(f)
        return z["beats"], z["downbeats"]
    import torch
    from beat_this.inference import Audio2Beats
    if model not in _BT:
        dev = "mps" if torch.backends.mps.is_available() else "cpu"
        _BT[model] = Audio2Beats(checkpoint_path=model, device=dev, dbn=False)
    b, d = _BT[model](x, sr)
    b, d = np.asarray(b, float), np.asarray(d, float)
    if f:
        os.makedirs(os.path.dirname(f), exist_ok=True)
        np.savez(f, beats=b, downbeats=d)
    return b, d


# ----------------------------------------------------------------------------- helpers
def boxcar(x, n):
    """Zero-phase moving average over n samples (n odd)."""
    n = max(1, int(n) | 1)
    if n == 1:
        return x
    c = np.cumsum(np.concatenate([[0.0], x.astype(np.float64)]))
    h = n // 2
    idx = np.arange(len(x))
    a = np.clip(idx - h, 0, len(x))
    z = np.clip(idx + h + 1, 0, len(x))
    return ((c[z] - c[a]) / (z - a)).astype(np.float32)


def parabolic(y0, y1, y2):
    d = y0 - 2 * y1 + y2
    return np.where(np.abs(d) > 1e-20, 0.5 * (y0 - y2) / np.where(d == 0, 1, d), 0.0)


def cfd_onset(env, sr, i_guess, frac=None):
    """onset_start/1 rule 2 on an envelope: baseline = median over 8..2 ms before the hit, peak =
    max in the first 4 ms of the rise, onset = last upward crossing of b + frac (p - b) before the
    peak (linear interpolation). Returns (fractional sample index, quality = (p-b)/(b+eps))."""
    frac = P["cfd"] if frac is None else frac
    ms = sr / 1000.0
    n = len(env)
    on = float(i_guess)
    q = 0.0
    for _ in range(3):
        i0 = int(round(on))
        a, z = int(i0 - 8 * ms), int(i0 - 2 * ms)
        a, z = max(a, 0), max(z, 1)
        b = float(np.median(env[a:z])) if z > a else 0.0
        pa, pz = max(i0 - int(1 * ms), 0), min(i0 + int(4 * ms) + 1, n)
        if pz <= pa + 1:
            return on, 0.0
        ip = pa + int(np.argmax(env[pa:pz]))
        p = float(env[ip])
        if p <= b:
            return on, 0.0
        thr = b + frac * (p - b)
        j = ip
        lo = max(pa - int(3 * ms), 1)
        while j > lo and env[j - 1] >= thr:
            j -= 1
        # env[j-1] < thr <= env[j]
        if env[j - 1] < thr:
            new = (j - 1) + (thr - env[j - 1]) / max(env[j] - env[j - 1], 1e-20)
        else:
            new = float(j)
        q = (p - b) / (b + 1e-9)
        if abs(new - on) < 0.01:
            on = new
            break
        on = new
    return on, q


def foot_onset(w, sr, i_from):
    """Start of a soft attack in an averaged (clean) waveform: the first sample after `i_from` where
    |w| leaves the pre-hit noise (4 sigma, at least 3 % of the early peak), walked back along the
    rising edge to its extrapolated zero."""
    ms = sr / 1000.0
    a = np.abs(w)
    pre = a[max(0, i_from - int(6 * ms)):i_from]
    noise = float(np.sqrt(np.mean(pre ** 2))) if len(pre) else 0.0
    z = min(len(a), i_from + int(14 * ms))
    if z <= i_from + 2:
        return None
    p = float(a[i_from:z].max())
    thr = max(4 * noise, 0.03 * p)
    if p <= thr:
        return None
    k = i_from + int(np.argmax(a[i_from:z] > thr))
    if k <= 0:
        return None
    t1 = (k - 1) + (thr - a[k - 1]) / max(a[k] - a[k - 1], 1e-20) if a[k - 1] < thr else float(k)
    # second crossing at 3x the threshold -> extrapolate the edge back to zero (linear)
    thr3 = min(3 * thr, 0.5 * p)
    k3 = k + int(np.argmax(a[k:z] > thr3))
    if k3 > k:
        t3 = (k3 - 1) + (thr3 - a[k3 - 1]) / max(a[k3] - a[k3 - 1], 1e-20)
        t0 = t1 - (t3 - t1) * thr / max(thr3 - thr, 1e-20)
        return float(max(t0, t1 - 2 * ms))
    return float(t1)


# ----------------------------------------------------------------------------- onset candidates
def find_candidates(envh, sr):
    """Transient candidates: log ratio of the mean envelope just after t to the mean shortly before.
    Returns sample indices (ints) and strengths."""
    ms = sr / 1000.0
    c = np.cumsum(np.concatenate([[0.0], envh.astype(np.float64)]))
    n = len(envh)
    step = max(1, int(round(0.25 * ms)))
    t = np.arange(0, n, step)
    a1 = np.clip(t, 0, n); z1 = np.clip(t + int(3 * ms), 0, n)
    a0 = np.clip(t - int(12 * ms), 0, n); z0 = np.clip(t - int(1 * ms), 0, n)
    after = (c[z1] - c[a1]) / np.maximum(z1 - a1, 1)
    before = (c[z0] - c[a0]) / np.maximum(z0 - a0, 1)
    eps = 1e-3 * float(np.sqrt(np.mean(envh.astype(np.float64) ** 2)) + 1e-9)
    nov = np.log((after + eps) / (before + eps))
    # loudness-weighted so tiny clicks in silence do not outrank real hits
    pk, pr = sg.find_peaks(nov, height=np.log(1.8), distance=int(30 * ms / step))
    strength = pr["peak_heights"] * np.sqrt(after[pk] / (np.percentile(after, 99) + 1e-12)).clip(0, 1)
    return (pk * step).astype(np.int64), strength.astype(np.float64), after[pk]


# ----------------------------------------------------------------------------- NCC machinery
class Segs:
    """Windows of a signal around candidates with a lag margin, with cached FFTs for fast NCC."""

    def __init__(self, sig, cands, pre, post, lag, pearson=False):
        self.pre, self.post, self.lag = pre, post, lag
        self.lt = pre + post
        ls = self.lt + 2 * lag
        self.nfft = 1 << int(np.ceil(np.log2(ls)))
        start = cands - pre - lag
        idx = start[:, None] + np.arange(ls)[None, :]
        ok = (idx >= 0) & (idx < len(sig))
        self.seg = np.where(ok, sig[np.clip(idx, 0, len(sig) - 1)], 0).astype(np.float32)
        self.start = start
        self.F = np.fft.rfft(self.seg, self.nfft, axis=1).astype(np.complex64)
        s64 = self.seg.astype(np.float64)
        c2 = np.cumsum(np.concatenate([np.zeros((len(cands), 1)), s64 ** 2], axis=1), axis=1)
        self.E = c2[:, self.lt:self.lt + 2 * lag + 1] - c2[:, :2 * lag + 1]
        self.pearson = pearson
        if pearson:
            c1 = np.cumsum(np.concatenate([np.zeros((len(cands), 1)), s64], axis=1), axis=1)
            m = c1[:, self.lt:self.lt + 2 * lag + 1] - c1[:, :2 * lag + 1]
            self.E = self.E - m * m / self.lt

    def window(self, i, lag):
        """Window of segment i at integer lag (0..2*lag)."""
        return self.seg[i, lag:lag + self.lt]

    def ncc(self, tmpl, rows=None):
        """Best NCC and fractional lag (samples, 0..2*lag) of each segment against `tmpl`."""
        t = tmpl.astype(np.float64)
        if self.pearson:
            t = t - t.mean()
        tn = np.sqrt(np.sum(t * t)) + 1e-20
        Ft = np.conj(np.fft.rfft(t, self.nfft)).astype(np.complex64)
        F = self.F if rows is None else self.F[rows]
        E = self.E if rows is None else self.E[rows]
        cc = np.fft.irfft(F * Ft[None, :], self.nfft, axis=1)[:, :2 * self.lag + 1]
        rho = cc / (np.sqrt(np.maximum(E, 1e-20)) * tn)
        rho = np.where(E > 1e-12, rho, 0.0)
        k = np.argmax(rho, axis=1)
        r = np.arange(len(k))
        best = rho[r, k]
        km = np.clip(k - 1, 0, rho.shape[1] - 1); kp = np.clip(k + 1, 0, rho.shape[1] - 1)
        d = parabolic(rho[r, km], best, rho[r, kp])
        d = np.where((k > 0) & (k < rho.shape[1] - 1), np.clip(d, -0.5, 0.5), 0.0)
        return best, k + d, k


def learn_templates(S, pool, strength, max_classes, rho_min, min_members, tag):
    """Greedy template discovery on segments `S` over candidate rows `pool` (indices into S).
    Returns list of dict(tmpl, members(rows), lags)."""
    out = []
    remaining = np.array(pool, dtype=np.int64)
    for _ in range(max_classes):
        if len(remaining) < min_members:
            break
        # seed: among the strongest remaining, the one most similar to the others
        top = remaining[np.argsort(-strength[remaining])[:48]]
        scored = []
        for s_ in top[:24]:
            rho, _, _ = S.ncc(S.window(s_, S.lag), rows=top)
            scored.append((float(np.percentile(rho, 75)), s_))
        scored.sort(key=lambda v: -v[0])
        got = None
        for sc_, seed in scored[:3]:
            got = _grow_template(S, seed, remaining, rho_min, min_members)
            if got is not None:
                break
        if got is None:
            break
        tmpl = got
        rho, lagf, lagi = S.ncc(tmpl, rows=remaining)
        mem = rho >= rho_min
        if mem.sum() < min_members:
            break
        out.append(dict(tmpl=tmpl, n=int(mem.sum()), rho_med=float(np.median(rho[mem])), tag=tag))
        remaining = remaining[~mem]
    return out


def _grow_template(S, best_seed, remaining, rho_min, min_members):
    if True:
        tmpl = S.window(best_seed, S.lag).astype(np.float64)
        members = None
        for it in range(4):
            rho, lagf, lagi = S.ncc(tmpl, rows=remaining)
            thr = max(rho_min, 0.0)
            sel = np.where(rho >= thr)[0]
            if len(sel) < min_members:
                members = None
                break
            sel = sel[np.argsort(-rho[sel])[:400]]
            acc = np.zeros(S.lt)
            for j in sel:
                w = S.window(remaining[j], int(lagi[j])).astype(np.float64)
                acc += w / (np.sqrt(np.sum(w * w)) + 1e-12)
            # re-centre: keep the template's own position stable (median lag of members -> margin)
            shift = int(round(np.median(lagi[sel]) - S.lag))
            tmpl = acc / len(sel)
            if shift != 0 and it < 3:
                # rebuild at the centred lag so the search margin stays symmetric
                acc = np.zeros(S.lt)
                for j in sel:
                    l = int(np.clip(lagi[j] - shift, 0, 2 * S.lag))
                    w = S.window(remaining[j], l).astype(np.float64)
                    acc += w / (np.sqrt(np.sum(w * w)) + 1e-12)
                tmpl = acc / len(sel)
            members = remaining[np.where(rho >= thr)[0]]
        return tmpl if members is not None else None


# ----------------------------------------------------------------------------- fitting
def tukey(r, c):
    u = np.clip(np.abs(r) / c, 0, 1)
    return (1 - u * u) ** 2


def wline(n, t, w):
    """Weighted least squares t = a + q n. Returns a, q, cov (2x2, unit weight variance)."""
    sw = w.sum()
    mn = (w * n).sum() / sw
    mt = (w * t).sum() / sw
    snn = (w * (n - mn) ** 2).sum()
    q = (w * (n - mn) * (t - mt)).sum() / max(snn, 1e-30)
    a = mt - q * mn
    var_q = 1.0 / max(snn, 1e-30)
    var_a = 1.0 / sw + mn * mn * var_q
    cov_aq = -mn * var_q
    return a, q, np.array([[var_a, cov_aq], [cov_aq, var_q]])


def rayleigh_period(tau, w, p0, span=0.012, harmonics=(1, 2, 4)):
    """Period near p0 that puts the hits on a lattice (sum of periodogram magnitudes at harmonics)."""
    T = max(tau.max() - tau.min(), 4 * p0)
    if len(tau) > 500:
        sel = np.argsort(np.argsort(tau))  # rank in time
        keep = np.argsort(tau)[np.linspace(0, len(tau) - 1, 500).astype(int)]
        tau, w = tau[keep], w[keep]
    step = 0.08 * p0 / (T / p0) / max(harmonics)  # fraction of a fringe
    k = int(np.ceil(span * p0 / step))
    k = min(k, 6000)
    ps = p0 * (1 + np.linspace(-span, span, 2 * k + 1))
    ws = w / w.sum()
    best = None
    score = np.zeros(len(ps))
    CH = 256
    for i in range(0, len(ps), CH):
        pp = ps[i:i + CH]
        ph = 2 * np.pi * tau[None, :] / pp[:, None]
        s = 0
        for m in harmonics:
            s = s + np.abs((ws[None, :] * np.exp(1j * m * ph)).sum(axis=1))
        score[i:i + CH] = s / len(harmonics)
    j = int(np.argmax(score))
    return ps[j], float(score[j])


def fit_constant(tau, sig, p0, span=0.025, sub=4):
    """Lattice fit: tau_i ~ a + n_i * (p/sub). Returns dict or None."""
    if len(tau) < 8:
        return None
    wcap = 1.0 / np.maximum(sig, 0.1) ** 2  # capped weights for the period search
    p, score = rayleigh_period(tau, wcap, p0, span)
    q = p / sub
    ws = wcap / wcap.sum()
    z = (ws * np.exp(2j * np.pi * tau / q)).sum()
    a = (np.angle(z) / (2 * np.pi)) * q
    # the phase is the densest residual cluster (swung/syncopated hits form a second one)
    r = ((tau - a) / q - np.round((tau - a) / q)) * q * 1000.0
    edges = np.arange(-q * 500.0 - 0.5, q * 500.0 + 1.0, 1.0)
    hist, _ = np.histogram(r, bins=edges, weights=wcap)
    hist = np.convolve(hist, [0.5, 1, 0.5], mode="same")
    mode = edges[int(np.argmax(hist))] + 0.5
    near = np.abs(r - mode) < 1.5
    if near.sum() >= 3:
        mode = float(np.median(r[near]))
    a = a + mode / 1000.0
    w0 = 1.0 / np.maximum(sig, P["sigma_floor"]) ** 2
    tol = min(8.0, 0.35 * q * 1000)  # ms
    s = 1.0
    for it in range(12):
        n = np.round((tau - a) / q)
        r = (tau - a - n * q) * 1000.0
        ok = np.abs(r) < tol
        if ok.sum() < 6:
            return None
        s = 1.4826 * np.median(np.abs(r[ok] - np.median(r[ok]))) + 1e-3
        c = max(4.685 * s, 0.15)
        w = w0 * tukey(r - np.median(r[ok]), c) * ok
        if (w > 0).sum() < 6:
            return None
        a, q, cov = wline(n, tau, w)
        tol = max(min(tol * 0.6, 8.0), max(6 * s, 1.0))
    n = np.round((tau - a) / q)
    r = (tau - a - n * q) * 1000.0
    return dict(a=a, q=q, p=q * sub, n=n.astype(np.int64), r=r, s=s, w=w, cov=cov, score=score)


def trend_stats(t, r, w, span_s=8.0, min_hits=6, tol=2.0):
    """Weighted running median of residuals (ms) over time windows: max |trend| and its rms."""
    o = np.argsort(t)
    t, r, w = t[o], r[o], w[o]
    if len(t) < min_hits:
        return np.inf, np.inf, np.array([]), np.array([]), 0.0
    share = []
    centers = np.arange(t[0], t[-1] + 1e-9, span_s / 2)
    tr, tc = [], []
    for c in centers:
        a = np.searchsorted(t, c - span_s / 2)
        z = np.searchsorted(t, c + span_s / 2)
        if z - a >= min_hits:
            rr = r[a:z]
            # the window's own cluster: median of the hits near the lattice, and how many are there
            nearl = np.abs(rr) < tol
            share.append(nearl.mean())
            tr.append(np.median(rr[nearl]) if nearl.sum() >= 3 else np.median(rr)); tc.append(c)
    if not tr:
        return np.inf, np.inf, np.array([]), np.array([]), 0.0
    tr = np.array(tr)
    return float(np.max(np.abs(tr))), float(np.sqrt(np.mean(tr ** 2))), np.array(tc), tr, float(np.min(share))


def is_tight(fit, tau, sig):
    if fit is None:
        return False, {}
    r, w = fit["r"], fit["w"]
    wc = 1.0 / np.maximum(sig, 0.1) ** 2
    tol = max(1.0, 4 * fit["s"])
    inl = float((wc * (np.abs(r) < tol)).sum() / wc.sum())
    inl_n = float((np.abs(r) < tol).mean())   # by count: a small precise cluster must not pass for the track
    tmax, trms, tc, tr, wmin = trend_stats(tau, r, w, tol=max(2.0, 5 * fit["s"]))
    st = dict(inlier=inl, sigma=float(fit["s"]), trend_max=tmax, trend_rms=trms, win_inlier_min=wmin, inlier_n=inl_n)
    ok = inl >= P["tight_inlier"] and fit["s"] <= P["tight_sigma_ms"] and tmax <= P["tight_trend_ms"] and wmin >= 0.5 and inl_n >= 0.5
    return ok, st


def whittaker(y, w, lam, d=3):
    """Penalised smoother on a regular index: minimise sum w (y-z)^2 + lam |D^d z|^2. Dense solve
    (N <= a few thousand). Returns z and the hat-matrix diagonal."""
    n = len(y)
    D = np.diff(np.eye(n), d, axis=0)
    A = np.diag(w) + lam * (D.T @ D)
    c = sl.cho_factor(A, lower=True, check_finite=False)
    z = sl.cho_solve(c, w * y, check_finite=False)
    Ainv_diag = np.einsum("ij,ji->i", sl.cho_solve(c, np.eye(n), check_finite=False), np.eye(n))
    return z, Ainv_diag * w, Ainv_diag


def smooth_dynamic(y, sig, lams=None):
    """Robust (Huber) Whittaker smoother with GCV choice of lambda. y in seconds, sig in ms.
    Returns z (s), posterior sd (ms), chosen lambda, robust weights."""
    n = len(y)
    k = np.arange(n)
    w0 = 1.0 / np.maximum(sig, 0.05) ** 2  # ms^-2
    yms = (y - y[0]) * 1000.0
    # remove the line (numerical conditioning)
    a, q, _ = wline(k.astype(float), yms, w0)
    res = yms - (a + q * k)
    lams = lams or ([P["lam"]] if P.get("lam") else [1e-2, 1e-1, 1, 10, 100, 1e3, 1e4])
    best = None
    for lam in lams:
        w = w0.copy()
        for it in range(4):
            z, h, ainv = whittaker(res, w, lam)
            r = (res - z)
            good = sig < 5.0
            s = 1.4826 * np.median(np.abs(r[good])) + 0.02 if good.sum() > 8 else 1.0
            c = 2.5 * max(s, 0.05)
            hub = np.where(np.abs(r) <= c, 1.0, c / np.maximum(np.abs(r), 1e-9))
            w = w0 * hub
        tr = h.sum()
        rss = (w * (res - z) ** 2).sum()
        neff = (w > 0).sum()
        gcv = neff * rss / max(neff - 1.5 * tr, 1.0) ** 2  # 1.5: mild over-smoothing guard
        if best is None or gcv < best[0]:
            best = (gcv, lam, z, ainv, w, s)
    gcv, lam, z, ainv, w, s = best
    post_sd = np.sqrt(np.maximum(ainv, 0)) * max(1.0, 1.0)
    return y[0] + (a + q * k + z) / 1000.0, post_sd, lam, w, s


# ----------------------------------------------------------------------------- main analysis
def analyze(path, key=None, verbose=False, coarse=None):
    T = {}
    t0 = time.time()
    x, sr = load_audio(path)
    dur = len(x) / sr
    ms = sr / 1000.0
    T["decode"] = time.time() - t0; t0 = time.time()
    key = key or hashlib.sha1(os.path.abspath(path).encode()).hexdigest()[:16]
    cb, cdb = coarse if coarse is not None else coarse_beats(x, sr, key)
    T["coarse"] = time.time() - t0; t0 = time.time()
    res = dict(path=path, sr=sr, duration=dur, coarse_beats=len(cb))
    if len(cb) >= 8:
        m0 = octave_choice(60.0 / robust_period(cb))
        res["coarse_octave"] = m0
        if m0 == 2:
            nb_ = np.empty(2 * len(cb) - 1); nb_[0::2] = cb; nb_[1::2] = 0.5 * (cb[:-1] + cb[1:]); cb = nb_
        elif m0 == 0.5:
            # keep the beats that carry the coarse downbeats
            if len(cdb):
                j0 = int(np.argmin(np.abs(cb - cdb[len(cdb) // 2]))) % 2
            else:
                j0 = 0
            cb = cb[j0::2]
    if len(cb) < 8:
        res.update(klass="unsure", reason="too few coarse beats", beats=[], beat_in_bar=[], downbeats=[], markers=[])
        return res

    # --- signals
    sos_w = sg.butter(2, P["hp_w"], "hp", fs=sr, output="sos")
    sos_h = sg.butter(4, P["hp_hi"], "hp", fs=sr, output="sos")
    xw = sg.sosfiltfilt(sos_w, x).astype(np.float32)
    xb = sg.sosfilt(sg.butter(2, 30.0, "hp", fs=sr, output="sos"), x).astype(np.float32)
    nsm = int(round(P["env_smooth_ms"] * ms)) | 1
    if P.get("causal"):
        # causal attack band: nothing before the hit leaks back in time (no pre-ringing), so the
        # envelope leaves its baseline exactly at the physical start of the transient
        hi = sg.sosfilt(sos_h, x).astype(np.float32)
        envh = boxcar(np.abs(hi), nsm)
        envh = np.concatenate([np.zeros(nsm // 2, np.float32), envh[:len(envh) - nsm // 2]])
    else:
        hi = sg.sosfiltfilt(sos_h, x).astype(np.float32)
        envh = boxcar(np.abs(hi), nsm)
    T["filters"] = time.time() - t0; t0 = time.time()

    cands, strength, loud = find_candidates(envh, sr)
    if len(cands) < 8:
        res.update(klass="unsure", reason="no transients")
    # coarse beat position of each candidate
    kk = np.arange(len(cb), dtype=float)
    pos = np.interp(cands / sr, cb, kk)
    # linear extrapolation outside
    ibi0, ibi1 = cb[1] - cb[0], cb[-1] - cb[-2]
    tsec = cands / sr
    pos = np.where(tsec < cb[0], (tsec - cb[0]) / ibi0, pos)
    pos = np.where(tsec > cb[-1], kk[-1] + (tsec - cb[-1]) / ibi1, pos)
    frac = np.abs(pos - np.round(pos))
    onbeat = np.where(frac < 0.12)[0]
    T["candidates"] = time.time() - t0; t0 = time.time()

    # --- templates: waveform domain, then envelope domain for what it does not explain
    lag = int(round(P["lag_ms"] * ms))
    SW = Segs(xw, cands, int(P["w_pre_ms"] * ms), int(P["w_post_ms"] * ms), lag)
    min_mem = max(8, int(0.04 * len(onbeat)))
    tw = learn_templates(SW, onbeat, strength, 3, P["rho_w"], min_mem, "w")
    N = len(cands)
    best_rho = np.zeros(N); best_lag = np.zeros(N); best_cls = -np.ones(N, dtype=int)
    for ci, tp in enumerate(tw):
        rho, lagf, _ = SW.ncc(tp["tmpl"])
        up = rho > best_rho
        best_rho[up], best_lag[up], best_cls[up] = rho[up], lagf[up], ci
    w_ok = best_rho >= P["rho_w"]
    T["templates_w"] = time.time() - t0; t0 = time.time()

    SE = Segs(np.sqrt(envh), cands, int(P["e_pre_ms"] * ms), int(P["e_post_ms"] * ms), lag, pearson=True)
    pool_e = np.array([i for i in onbeat if not w_ok[i]], dtype=np.int64)
    te = learn_templates(SE, pool_e, strength, 2, P["rho_e"], max(8, int(0.04 * len(onbeat))), "e") if len(pool_e) >= 8 else []
    e_rho = np.zeros(N); e_lag = np.zeros(N); e_cls = -np.ones(N, dtype=int)
    for ci, tp in enumerate(te):
        rho, lagf, _ = SE.ncc(tp["tmpl"])
        up = rho > e_rho
        e_rho[up], e_lag[up], e_cls[up] = rho[up], lagf[up], ci
    T["templates_e"] = time.time() - t0; t0 = time.time()

    # --- onset point of each template (onset_start/1 on the template)
    def template_onset_w(ci):
        """Average the high-passed waveform of the members at their lags; CFD on its envelope."""
        mem = np.where((best_cls == ci) & w_ok)[0]
        mem = mem[np.argsort(-best_rho[mem])[:300]]
        pre, post = int(12 * ms), int(10 * ms)
        acc = np.zeros(pre + post)
        cnt = 0
        for i in mem:
            st = SW.start[i] + int(round(best_lag[i])) + SW.pre  # sample of the template's nominal centre
            a = st - pre
            if a < 0 or a + pre + post > len(hi):
                continue
            wv = hi[a:a + pre + post].astype(np.float64)
            acc += wv / (np.sqrt(np.sum(xw[st - SW.pre: st + SW.post].astype(np.float64) ** 2)) + 1e-12)
            cnt += 1
        if cnt == 0:
            return 0.0, 0.0
        env = boxcar(np.abs(acc / cnt).astype(np.float32), nsm).astype(np.float64)
        if P.get("causal"):
            env = np.concatenate([np.zeros(nsm // 2), env[:len(env) - nsm // 2]])
        d = np.diff(boxcar(env.astype(np.float32), int(0.5 * ms) | 1).astype(np.float64))
        lo_, hi_ = pre - int(4 * ms), pre + int(6 * ms)
        ig = lo_ + int(np.argmax(d[lo_:hi_]))
        on, qual = cfd_onset(env, sr, ig)
        if qual < P["onset_q_min"]:
            # no usable click above 1 kHz (soft kick, bass note): the foot of the averaged
            # broadband waveform itself
            accx = np.zeros(pre + post); c2 = 0
            for i in mem:
                st = SW.start[i] + int(round(best_lag[i])) + SW.pre
                a = st - pre
                if a < 0 or a + pre + post > len(x):
                    continue
                accx += xb[a:a + pre + post].astype(np.float64) / (np.sqrt(np.sum(xw[st - SW.pre: st + SW.post].astype(np.float64) ** 2)) + 1e-12)
                c2 += 1
            fo = foot_onset(accx / max(c2, 1), sr, pre - int(4 * ms))
            if fo is not None:
                return fo - pre, -1.0
        return on - pre, qual  # offset (samples) from the template's nominal centre

    def template_onset_e(ci):
        mem = np.where((e_cls == ci) & (e_rho >= P["rho_e"]) & ~w_ok)[0]
        mem = mem[np.argsort(-e_rho[mem])[:300]]
        pre, post = int(12 * ms), int(10 * ms)
        acc = np.zeros(pre + post); cnt = 0
        for i in mem:
            st = SE.start[i] + int(round(e_lag[i])) + SE.pre
            a = st - pre
            if a < 0 or a + pre + post > len(envh):
                continue
            wv = envh[a:a + pre + post].astype(np.float64)
            acc += wv / (wv.max() + 1e-12); cnt += 1
        if cnt == 0:
            return 0.0, 0.0
        env = acc / cnt
        d = np.diff(boxcar(env.astype(np.float32), int(0.5 * ms) | 1).astype(np.float64))
        lo_, hi_ = pre - int(4 * ms), pre + int(6 * ms)
        ig = lo_ + int(np.argmax(d[lo_:hi_]))
        on, qual = cfd_onset(env, sr, ig)
        return on - pre, qual

    off_w = [template_onset_w(i) for i in range(len(tw))]
    off_e = [template_onset_e(i) for i in range(len(te))]

    # --- hits: (tau, sigma, domain)
    tau = np.full(N, np.nan); sig = np.full(N, np.inf); dom = np.zeros(N, dtype=int)  # 1 = w, 2 = e
    for i in range(N):
        if w_ok[i]:
            o, qual = off_w[best_cls[i]]
            tau[i] = (SW.start[i] + best_lag[i] + SW.pre + o) / sr
            r = min(best_rho[i], 0.9999)
            sig[i] = max(P["sigma0_w"] * np.sqrt(1 - r * r) / r, P["sigma_floor"]); dom[i] = 1
        elif e_cls[i] >= 0 and e_rho[i] >= P["rho_e"]:
            o, qual = off_e[e_cls[i]]
            tau[i] = (SE.start[i] + e_lag[i] + SE.pre + o) / sr
            r = min(e_rho[i], 0.9999)
            sig[i] = max(P["sigma0_e"] * np.sqrt(1 - r * r) / r, 0.1); dom[i] = 2
    hit = np.isfinite(tau)
    T["match"] = time.time() - t0; t0 = time.time()

    # --- low-band domain: beats that no click/envelope template explains (soft kicks, 808s)
    tl_info = []
    kb = np.round(pos[hit]).astype(int)
    onb_hit = np.abs(pos[hit] - kb) < 0.12
    covered_beats = np.zeros(len(cb), dtype=bool)
    covered_beats[kb[onb_hit & (kb >= 0) & (kb < len(cb))]] = True
    lt_tau, lt_sig, lt_pos = np.array([]), np.array([]), np.array([])
    if (~covered_beats).mean() > 0.25:
        sos_l = sg.butter(2, [30.0, 300.0], "bp", fs=sr, output="sos")
        dec = max(1, int(sr // 11000))
        xl = sg.sosfiltfilt(sos_l, x)[::dec].astype(np.float32)
        srl = sr / dec; msl = srl / 1000.0
        envl = boxcar(np.abs(xl), int(8 * msl) | 1)
        # the steepest rise of the low-band envelope near each uncovered beat
        d = np.diff(envl, prepend=envl[:1])
        d = boxcar(d, int(4 * msl) | 1)
        lc = []
        for k in np.flatnonzero(~covered_beats):
            c0 = int(cb[k] * srl)
            a_, z_ = max(0, c0 - int(60 * msl)), min(len(d), c0 + int(60 * msl))
            if z_ - a_ < 8:
                continue
            j = a_ + int(np.argmax(d[a_:z_]))
            if d[j] > 0:
                lc.append((j, d[j], k))
        if len(lc) >= 12:
            lc_i = np.array([v[0] for v in lc]); lc_s = np.array([v[1] for v in lc]); lc_k = np.array([v[2] for v in lc])
            # the rise is steepest a few ms into the attack: centre the window a little earlier
            lc_i = lc_i - int(6 * msl)
            SL = Segs(xl, lc_i, int(8 * msl), int(60 * msl), int(15 * msl))
            tl = learn_templates(SL, np.arange(len(lc_i)), lc_s, 2, P["rho_l"], max(8, int(0.15 * len(lc_i))), "l")
            l_rho = np.zeros(len(lc_i)); l_lag = np.zeros(len(lc_i)); l_cls = -np.ones(len(lc_i), dtype=int)
            for ci, tp in enumerate(tl):
                rho, lagf, _ = SL.ncc(tp["tmpl"])
                up = rho > l_rho
                l_rho[up], l_lag[up], l_cls[up] = rho[up], lagf[up], ci
            offs = []
            for ci, tp in enumerate(tl):
                mem = np.where((l_cls == ci) & (l_rho >= P["rho_l"]))[0]
                mem = mem[np.argsort(-l_rho[mem])[:300]]
                pre, post = int(25 * ms), int(30 * ms)
                acc = np.zeros(pre + post); cnt = 0
                for i in mem:
                    st = int(round((SL.start[i] + l_lag[i] + SL.pre) * dec))
                    a_ = st - pre
                    if a_ < 0 or a_ + pre + post > len(xb):
                        continue
                    wv = xb[a_:a_ + pre + post].astype(np.float64)
                    acc += wv / (np.sqrt(np.sum(wv * wv)) + 1e-12); cnt += 1
                fo = foot_onset(acc / max(cnt, 1), sr, pre - int(18 * ms)) if cnt else None
                # search window: the template centre sits ~8 ms after the window start
                offs.append(None if fo is None else (fo - pre) / dec)
                tl_info.append(dict(domain="l", n=int(len(mem)), rho=round(tp["rho_med"], 3), onset_q=-1.0 if fo is not None else 0.0))
            tt, ss, pp_ = [], [], []
            for i in range(len(lc_i)):
                if l_cls[i] >= 0 and l_rho[i] >= P["rho_l"] and offs[l_cls[i]] is not None:
                    tt.append((SL.start[i] + l_lag[i] + SL.pre + offs[l_cls[i]]) / srl)
                    r = min(l_rho[i], 0.9999)
                    ss.append(max(P["sigma0_l"] * np.sqrt(1 - r * r) / r, 0.1)); pp_.append(float(lc_k[i]))
            lt_tau, lt_sig, lt_pos = np.array(tt), np.array(ss), np.array(pp_)
    T["lowband"] = time.time() - t0; t0 = time.time()
    res["templates"] = [dict(domain="w", n=t["n"], rho=round(t["rho_med"], 3), onset_q=round(off_w[i][1], 1)) for i, t in enumerate(tw)] + \
                       [dict(domain="e", n=t["n"], rho=round(t["rho_med"], 3), onset_q=round(off_e[i][1], 1)) for i, t in enumerate(te)]
    res["n_candidates"] = int(N); res["n_hits"] = int(hit.sum()); res["n_hits_w"] = int((dom == 1).sum())

    p0 = robust_period(cb)
    ht, hs = np.concatenate([tau[hit], lt_tau]), np.concatenate([sig[hit], lt_sig])
    hpos = np.concatenate([pos[hit], lt_pos])
    res["templates"] += tl_info
    res["n_hits_l"] = int(len(lt_tau))
    o = np.argsort(ht)
    ht, hs, hpos = ht[o], hs[o], hpos[o]

    # ---------------- model 1: one constant tempo; model 2: tight constant segments
    fit = fit_constant(ht, hs, p0) if len(ht) >= 16 else None
    tight, st = is_tight(fit, ht, hs)
    res["constant_fit"] = st
    if verbose:
        print("  const fit:", None if fit is None else dict(bpm=60 / fit["p"], **st))
    if tight:
        segs = [dict(fit=fit, i0=0, i1=len(ht))]
    else:
        segs = refine_boundaries(merge_segments(grow_segments(ht, hs, cb), ht, hs), ht) if len(ht) >= 24 else []
    T["fit_const"] = time.time() - t0; t0 = time.time()
    n_h = len(ht)
    ct = np.sort(cands / sr)
    for s_ in segs:
        pb = s_["fit"]["p"]
        s_["h0"], s_["h1"] = float(ht[s_["i0"]]), float(ht[s_["i1"] - 1])
        s_["r0"] = -np.inf if s_["i0"] == 0 else s_["h0"] - 0.25 * pb
        s_["r1"] = np.inf if s_["i1"] >= n_h else s_["h1"] + 0.25 * pb
        segment_lattice(s_, cb, ht, hs)
    bridge_gaps(segs, ct)
    inside = np.zeros(n_h, dtype=bool)
    for s_ in segs:
        inside |= (ht >= s_["r0"]) & (ht < s_["r1"])
    covered = float(inside.mean()) if n_h else 0.0
    whole = len(segs) > 0 and covered >= 0.97 and len(segs) <= 12
    if whole:
        segs[0]["r0"], segs[-1]["r1"] = -np.inf, np.inf
        for j in range(len(segs) - 1):
            if segs[j]["r1"] < segs[j + 1]["r0"]:
                segs[j]["r1"] = segs[j + 1]["r0"]
    snap_junctions(segs)
    dyn = None
    if not whole:
        zb, zsd, zon, dyn = beats_dynamic(cb, ht, hs, hpos, dur)
        res["dynamic"] = dyn
    beats, sd, src, onset_obs = [], [], [], []
    for j, s_ in enumerate(segs):
        bt, bsd = segment_beats(s_, dur)
        beats += bt; sd += bsd; src += [j] * len(bt); onset_obs += [np.nan] * len(bt)
    if dyn is not None:
        for t_, s2, on_ in zip(zb, zsd, zon):
            if not any(s_["r0"] <= t_ < s_["r1"] for s_ in segs):
                beats.append(float(t_)); sd.append(float(s2)); src.append(-1); onset_obs.append(on_)
    o = np.argsort(beats)
    beats = np.array(beats)[o]; sd = np.array(sd)[o]; src = np.array(src)[o]; onset_obs = np.array(onset_obs)[o]
    # junction clean-up: two beats closer than half a local period -> drop the dynamic / earlier one
    keep = np.ones(len(beats), dtype=bool)
    for i in range(1, len(beats)):
        if not keep[i - 1]:
            continue
        loc = np.median(np.diff(beats[max(0, i - 6):i + 6]))
        if beats[i] - beats[i - 1] < 0.5 * loc:
            drop = i if src[i] == -1 else i - 1
            keep[drop] = False
    beats, sd, src, onset_obs = beats[keep], sd[keep], src[keep], onset_obs[keep]
    if whole:
        klass = "machine_tight"
    else:
        klass = "live_drifting"
        if dyn["hit_share"] < 0.35 and covered < 0.5:
            klass = "unsure"
    res["tight_coverage"] = float(covered)
    T["fit_dyn"] = time.time() - t0; t0 = time.time()

    # ---------------- bar position from coarse downbeats; tempo octave
    bpb, phase = bar_phase(beats, cb, cdb)
    in_bar = ((np.arange(len(beats)) - phase) % bpb) + 1
    in_bar = bar_phase_runs(beats, in_bar, src, cdb, bpb)
    phase = int(np.argmax(in_bar == 1)) if (in_bar == 1).any() else 0
    bpm_med = 60.0 / float(np.median(np.diff(beats)))
    mult = octave_choice(bpm_med)
    if mult == 2:
        mid = 0.5 * (beats[:-1] + beats[1:])
        nb = np.empty(2 * len(beats) - 1); nb[0::2] = beats; nb[1::2] = mid
        nsd = np.empty_like(nb); nsd[0::2] = sd; nsd[1::2] = np.maximum(sd[:-1], sd[1:])
        nsrc = np.empty(len(nb), dtype=int); nsrc[0::2] = src; nsrc[1::2] = np.where(src[:-1] == src[1:], src[:-1], -1)
        non = np.full(len(nb), np.nan); non[0::2] = onset_obs
        beats, sd, src, onset_obs = nb, nsd, nsrc, non
        in_bar = ((np.arange(len(beats)) - 2 * phase) % bpb) + 1
        for s_ in segs:
            s_["p_beat"] /= 2
    elif mult == 0.5:
        sel = (np.arange(len(beats)) - phase) % 2 == 0
        first = int(np.argmax(sel))
        beats, sd, src, onset_obs = beats[sel], sd[sel], src[sel], onset_obs[sel]
        in_bar = ((np.arange(len(beats)) - ((phase - first) // 2)) % bpb) + 1
        for s_ in segs:
            s_["p_beat"] *= 2
    res["octave_mult"] = mult
    res["segments"] = [dict(t0=float(max(s_["r0"], 0)), t1=float(min(s_["r1"], dur)), bpm=60.0 / s_["p_beat"], sigma_ms=float(s_["fit"]["s"])) for s_ in segs]
    bpm_med = 60.0 / float(np.median(np.diff(beats)))
    res.update(
        klass=klass, bpm=bpm_med if not (whole and len(segs) == 1) else 60.0 / segs[0]["p_beat"], beats_per_bar=int(bpb),
        beats=[float(b) for b in beats], beat_in_bar=[int(v) for v in in_bar],
        downbeats=[float(b) for b, v in zip(beats, in_bar) if v == 1],
        beat_sd_ms=[float(v) for v in sd],
        err_ms_p99=float(np.percentile(sd, 99) * 2.58) if len(sd) else None,
    )
    res["beat_onsets"] = [None if not np.isfinite(v) else float(v) for v in onset_obs]
    res["markers"] = markers_from(beats, in_bar, src, segs)
    T["assemble"] = time.time() - t0
    res["timings"] = {k: round(v, 3) for k, v in T.items()}
    return res


def robust_period(cb):
    """Beat period of the coarse beats (their 20 ms frame quantisation averaged out)."""
    n = len(cb)
    k = min(16, max(1, n // 4))
    return float(np.median((cb[k:] - cb[:-k]) / k))


def octave_choice(bpm, centre=118.0):
    """x2 / x0.5 when that is inside the BPM range and closer (log) to the library's centre."""
    best, bm = 1, None
    for m in (1, 2, 0.5):
        b = bpm * m
        if not (P["bpm_min"] <= b <= P["bpm_max"]):
            continue
        d = abs(np.log2(b / centre))
        if bm is None or d < bm - (0.15 if m != 1 else 0):
            best, bm = m, d
    return best


def grow_segments(t, s, cb, min_hits=24):
    """Greedy: from the first hit, grow the longest run that one constant tempo explains tightly.
    `t` sorted. Returns segments with hit index ranges [i0, i1)."""
    n = len(t)
    segs = []
    i = 0

    def local_p(a, z):
        m = (cb >= t[a] - 2) & (cb <= t[min(z, n) - 1] + 2)
        return robust_period(cb[m]) if m.sum() > 6 else robust_period(cb)

    def tight_run(a, z):
        if z - a < min_hits:
            return None
        f = fit_constant(t[a:z], s[a:z], local_p(a, z), span=0.04)
        ok, st = is_tight(f, t[a:z], s[a:z])
        return f if ok else None

    guard = 0
    while i < n - min_hits and guard < 400:
        guard += 1
        step = min_hits
        good = None
        z = i + step
        while True:
            f = tight_run(i, min(z, n))
            if f is None:
                break
            good = (min(z, n), f)
            if z >= n:
                break
            step *= 2
            z = i + step
        if good is None:
            i += min_hits // 3
            continue
        lo, hi = good[0], min(z, n)
        while hi - lo > 2:
            mid = (lo + hi) // 2
            f = tight_run(i, mid)
            if f is not None:
                lo, good = mid, (mid, f)
            else:
                hi = mid
        z, f = good
        segs.append(dict(fit=f, i0=i, i1=z))
        i = z
    return segs


def bridge_gaps(segs, ct, tol_ms=3.0):
    """Between two tight segments the hits may be too few or too odd for a segment of their own (a
    fill, a break with only hats). Raw transient candidates still say which lattice runs there: put
    the boundary where they switch from A's 16th lattice to B's; extend only where they agree."""
    def on(sgm, t):
        q = sgm["p_beat"] / 4
        r = ((t - sgm["a_beat"]) / q - np.round((t - sgm["a_beat"]) / q)) * q * 1000.0
        return (np.abs(r) < tol_ms).astype(float)

    for j in range(len(segs) - 1):
        A, B = segs[j], segs[j + 1]
        g = ct[(ct > A["r1"]) & (ct < B["r0"])]
        if len(g) < 4:
            A["r1"] = B["r0"]
            continue
        oa, ob = on(A, g), on(B, g)
        sc = np.concatenate([[0], np.cumsum(oa - ob)])
        k = int(np.argmax(sc))
        ra = oa[:k].mean() if k > 0 else 1.0
        rb = ob[k:].mean() if k < len(g) else 1.0
        split = B["r0"] if k >= len(g) else (A["r1"] if k == 0 else 0.5 * (g[k - 1] + g[k]))
        if ra >= 0.3 and rb >= 0.3:
            A["r1"] = B["r0"] = split
        else:
            if ra >= 0.3 and k > 0:
                A["r1"] = g[k - 1] + 0.25 * A["p_beat"]
            if rb >= 0.3 and k < len(g):
                B["r0"] = g[k] - 0.25 * B["p_beat"]
    # the ends of the track
    if segs:
        A = segs[0]
        g = ct[ct < A["r0"]]
        if len(g) < 4 or on(A, g).mean() >= 0.3:
            A["r0"] = -np.inf
        B = segs[-1]
        g = ct[ct > B["r1"]]
        if len(g) < 4 or on(B, g).mean() >= 0.3:
            B["r1"] = np.inf


def snap_junctions(segs, tol=0.7e-3, reach=8):
    """A tempo-mapped production changes tempo ON a beat: where two adjacent segments' lattices
    share a beat near their boundary, the boundary goes exactly there."""
    for j in range(len(segs) - 1):
        A, B = segs[j], segs[j + 1]
        if A["r1"] != B["r0"] or not np.isfinite(A["r1"]):
            continue
        tb = A["r1"]
        k0 = int(np.round((tb - A["a_beat"]) / A["p_beat"]))
        ks = np.arange(k0 - reach, k0 + reach + 1)
        ta = A["a_beat"] + ks * A["p_beat"]
        d = (ta - B["a_beat"]) / B["p_beat"]
        d = np.abs(d - np.round(d)) * B["p_beat"]
        i = int(np.argmin(d + 1e-6 * np.abs(ta - tb)))
        if d[i] < tol:
            A["r1"] = B["r0"] = float(ta[i]) - 0.25 * min(A["p_beat"], B["p_beat"])
            A["junction_ms"] = float(d[i] * 1000)


def lattice_ok(f, t):
    q = f["q"]
    r = ((t - f["a"]) / q - np.round((t - f["a"]) / q)) * q * 1000.0
    return np.abs(r) < max(1.0, 5 * f["s"])


def refine_boundaries(segs, t):
    """Greedy growth lets a segment swallow a few hits of the next one: put each boundary where the
    hits switch lattice, and trim hits at the ends that are not on the segment's lattice."""
    for j in range(len(segs) - 1):
        A, B = segs[j], segs[j + 1]
        if B["i0"] - A["i1"] > 4:
            continue
        lo, hi = max(A["i0"] + 8, A["i1"] - 64), min(B["i1"] - 8, B["i0"] + 24)
        if hi <= lo:
            continue
        okA = lattice_ok(A["fit"], t[lo:hi]).astype(float)
        okB = lattice_ok(B["fit"], t[lo:hi]).astype(float)
        # split k: hits [lo, k) to A, [k, hi) to B
        sc = np.concatenate([[0], np.cumsum(okA - okB)])
        best = np.flatnonzero(sc == sc.max())
        k = lo + int(best[0])
        A["i1"] = B["i0"] = k
    for sgm in segs:
        ok = lattice_ok(sgm["fit"], t[sgm["i0"]:sgm["i1"]])
        nz = np.flatnonzero(ok)
        if len(nz):
            sgm["i0"], sgm["i1"] = sgm["i0"] + int(nz[0]), sgm["i0"] + int(nz[-1]) + 1
    return [sgm for sgm in segs if sgm["i1"] - sgm["i0"] >= 8]


def merge_segments(segs, t, s):
    """Join neighbours that one lattice explains (a breakdown between them, or a split by a fill)."""
    out = []
    for sgm in segs:
        if out:
            a = out[-1]
            pa = a["fit"]["p"]
            if abs(sgm["fit"]["p"] / pa - 1) < 2e-3:
                i0, i1 = a["i0"], sgm["i1"]
                f = fit_constant(t[i0:i1], s[i0:i1], pa, span=0.004)
                ok, st = is_tight(f, t[i0:i1], s[i0:i1])
                if ok:
                    out[-1] = dict(fit=f, i0=i0, i1=i1)
                    continue
        out.append(sgm)
    return out


def segment_lattice(sgm, cb, ht, hs):
    """The beat lattice of a tight segment: the beat sub-position (which quarter of the lattice is
    the beat) from the coarse beats; final line fit on on-beat hits only; whole/half/0.01 BPM snap
    when the data cannot tell the difference."""
    f = sgm["fit"]
    p, a = f["p"], f["a"]
    t_lo, t_hi = sgm["h0"] - 0.5 * p, sgm["h1"] + 0.5 * p
    c = cb[(cb >= t_lo) & (cb < t_hi)]
    if len(c) < 4:
        c = cb
    d = ((c - a) / p) % 1.0
    ang = np.angle(np.mean(np.exp(2j * np.pi * d))) / (2 * np.pi)
    sub = int(np.round(ang * 4)) % 4
    a_b = a + sub * p / 4
    n4 = np.round((ht - a_b) / (p / 4)).astype(np.int64)
    r = (ht - a_b - n4 * p / 4) * 1000
    inseg = np.zeros(len(ht), dtype=bool); inseg[sgm["i0"]:sgm["i1"]] = True
    onb = inseg & (n4 % 4 == 0) & (np.abs(r) < max(1.0, 5 * f["s"]))
    cov, qsub, aa, pp, s_res = f["cov"], 4.0, a_b, p, f["s"]
    n_off = sub  # lattice index offset of the beat phase
    if onb.sum() >= 24:
        w = 1.0 / np.maximum(hs[onb], P["sigma_floor"]) ** 2
        nb = (n4[onb] // 4).astype(float)
        rr = r[onb]
        w = w * tukey(rr - np.median(rr), max(4.685 * (1.4826 * np.median(np.abs(rr - np.median(rr))) + 1e-3), 0.15))
        if (w > 0).sum() >= 12:
            a2, p2, cov2 = wline(nb, ht[onb], w)
            r2 = (ht[onb] - a2 - nb * p2) * 1000
            s2 = 1.4826 * np.median(np.abs(r2[w > 0] - np.median(r2[w > 0]))) + 1e-3
            aa, pp, cov, qsub, s_res, n_off = a2, p2, cov2, 1.0, s2, 0
    # snap the tempo when the snapped lattice stays within the fit's own uncertainty over the segment
    nbeats = max((sgm["h1"] - sgm["h0"]) / pp, 1.0)
    se_p = np.sqrt(max(cov[1, 1], 0)) * max(1.0, s_res / 0.1) * qsub / 1000.0  # s per beat
    centre = 0.5 * (sgm["h0"] + sgm["h1"])
    kc = (centre - aa) / pp
    for step in (1.0, 0.5, 0.1, 0.01):
        bs = round(60.0 / pp / step) * step
        if bs <= 0:
            continue
        ps = 60.0 / bs
        slip = abs(ps - pp) * nbeats / 2.0
        if slip < max(0.15e-3, 3 * se_p * nbeats / 2.0) and slip < 0.4e-3:
            aa = aa + kc * (pp - ps)   # pivot at the segment centre
            pp = ps
            sgm["snapped"] = step
            break
    sgm["a_beat"], sgm["p_beat"] = aa, pp
    sgm["cov"], sgm["qsub"], sgm["n_off"], sgm["s_res"] = cov, qsub, n_off, s_res


def segment_beats(sgm, dur):
    """Beats of a tight segment inside its range, with the 1-sigma of the fitted line at each."""
    aa, pp = sgm["a_beat"], sgm["p_beat"]
    cov, qsub, n_off, s_res = sgm["cov"], sgm["qsub"], sgm["n_off"], sgm["s_res"]
    t_lo, t_hi = sgm["r0"], sgm["r1"]
    lo = max(t_lo, 0.0)
    k0 = int(np.ceil((lo - aa) / pp - 1e-9))
    k1 = int(np.ceil((min(t_hi, dur) - aa) / pp - 1e-9)) - 1
    ks = np.arange(k0, k1 + 1)
    bt = aa + ks * pp
    # 1-sigma of the fitted line at each beat. Weights are in ms^-2 and the abscissa in lattice
    # steps, so cov is [ms^2, ms^2/step, ms^2/step^2].
    nn = ks * qsub + n_off
    var = cov[0, 0] + 2 * nn * cov[0, 1] + nn * nn * cov[1, 1]
    chi = max(1.0, s_res / 0.1)   # inflate when the scatter exceeds the nominal per-hit sigma
    sdv = np.sqrt(np.maximum(var, 0)) * chi
    return bt.tolist(), sdv.tolist()


def beats_dynamic(cb, ht, hs, hpos, dur):
    """One observation per coarse beat (best hit near it, else the coarse beat itself with a large
    sigma), robust smoother -> pulse per beat."""
    n = len(cb)
    k_near = np.round(hpos).astype(int)
    ok = (np.abs(hpos - k_near) < 0.15) & (k_near >= 0) & (k_near < n)
    y = cb.copy(); sg_ = np.full(n, P["sigma_coarse"])
    have = np.zeros(n, dtype=bool)
    # coarse bias: median (hit - coarse beat)
    if ok.sum() >= 8:
        bias = float(np.median(ht[ok] - cb[k_near[ok]]))
    else:
        bias = 0.0
    y = y + bias
    order = np.argsort(hs)  # best (smallest sigma) first
    for i in order:
        if not ok[i]:
            continue
        k = k_near[i]
        if have[k]:
            continue
        if abs(ht[i] - (cb[k] + bias)) > 0.060:
            continue
        y[k], sg_[k], have[k] = ht[i], hs[i], True
    z, post_sd, lam, w, s = smooth_dynamic(y, sg_)
    # keep beats monotonic
    z = np.maximum.accumulate(z)
    onset = np.where(have, y, np.nan)
    resid = (y - z)[have] * 1000
    # extend to the ends of the file with the edge tempo
    beats = list(z)
    sd = list(post_sd)
    p_a, p_z = np.median(np.diff(z[:8])), np.median(np.diff(z[-8:]))
    on = list(onset)
    while beats[0] - p_a >= 0:
        beats.insert(0, beats[0] - p_a); sd.insert(0, sd[0] * 1.5 + 1); on.insert(0, np.nan)
    while beats[-1] + p_z < dur:
        beats.append(beats[-1] + p_z); sd.append(sd[-1] * 1.5 + 1); on.append(np.nan)
    dyn = dict(lam=lam, hit_share=float(have.mean()), microtiming_rms_ms=float(np.sqrt(np.mean(resid ** 2))) if len(resid) else None,
               microtiming_mad_ms=float(1.4826 * np.median(np.abs(resid - np.median(resid)))) if len(resid) else None, coarse_bias_ms=bias * 1000)
    return np.array(beats), np.array(sd), np.array(on), dyn


def bar_phase(beats, cb, cdb):
    """Beats per bar (3 or 4) and which beat index is a downbeat, by voting the coarse downbeats."""
    if len(cdb) < 2:
        return 4, 0
    ib = np.array([int(np.argmin(np.abs(cb - d))) for d in cdb])
    gaps = np.diff(ib)
    gaps = gaps[(gaps >= 2) & (gaps <= 8)]
    bpb = 4
    if len(gaps):
        vals, cnt = np.unique(gaps, return_counts=True)
        bpb = int(vals[np.argmax(cnt)])
        if bpb not in (3, 4, 5, 6, 7):
            bpb = 4
    idx = np.array([int(np.argmin(np.abs(beats - d))) for d in cdb])
    good = np.abs(beats[idx] - cdb) < 0.1
    if good.sum() == 0:
        return bpb, 0
    votes = np.bincount(idx[good] % bpb, minlength=bpb).astype(float)
    # ties (a tracker that marks every half bar): the earliest regular coarse downbeat decides
    votes[idx[good][0] % bpb] *= 1.25
    return bpb, int(np.argmax(votes))


def bar_phase_runs(beats, in_bar, src, cdb, bpb):
    """A tempo step or a phase jump can move the bar line: each tight segment with enough coarse
    downbeats (and a clear majority) gets its own bar phase; other runs keep counting."""
    out = np.array(in_bar).copy()
    n = len(beats)
    if len(cdb) < 4 or n < 8:
        return out
    idx = np.array([int(np.argmin(np.abs(beats - d))) for d in cdb])
    good = np.abs(beats[idx] - cdb) < 0.1
    idx = idx[good]
    i = 0
    shift = 0
    while i < n:
        j = i
        while j < n and src[j] == src[i]:
            j += 1
        if src[i] >= 0:
            v = idx[(idx >= i) & (idx < j)]
            if len(v) >= 4:
                votes = np.bincount((v - i) % bpb, minlength=bpb)
                if votes.max() >= 0.6 * votes.sum():
                    ph = int(np.argmax(votes))
                    out[i:j] = ((np.arange(j - i) - ph) % bpb) + 1
                    shift = (out[j - 1] - in_bar[j - 1]) % bpb
                    i = j
                    continue
        out[i:j] = ((in_bar[i:j] - 1 + shift) % bpb) + 1
        i = j
    return out


def markers_from(beats, in_bar, src, segs):
    """Summit tempo markers [{time, bpm, beat_in_bar}]: one at the first beat of each run on a
    tight segment's lattice, one per beat elsewhere (dynamic)."""
    out = []
    n = len(beats)
    for i in range(n):
        if src[i] >= 0:
            if i > 0 and src[i - 1] == src[i]:
                continue
            out.append(dict(time=float(beats[i]), bpm=float(60.0 / segs[src[i]]["p_beat"]), beat_in_bar=int(in_bar[i]), tight=True))
        else:
            d = beats[i + 1] - beats[i] if i + 1 < n else beats[i] - beats[i - 1]
            out.append(dict(time=float(beats[i]), bpm=float(60.0 / d), beat_in_bar=int(in_bar[i]), tight=False))
    return out


if __name__ == "__main__":
    r = analyze(sys.argv[1], verbose=True)
    slim = {k: v for k, v in r.items() if k not in ("beats", "beat_in_bar", "downbeats", "beat_sd_ms", "beat_onsets", "markers")}
    slim["n_beats"] = len(r["beats"]); slim["n_markers"] = len(r["markers"]); slim["first_markers"] = r["markers"][:3]
    print(json.dumps(slim, indent=1, default=float))
    if len(sys.argv) > 2:
        json.dump(r, open(sys.argv[2], "w"))
