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


def fit_constant(tau, sig, p0, span=0.012, sub=4):
    """Lattice fit: tau_i ~ a + n_i * (p/sub). Returns dict or None."""
    if len(tau) < 8:
        return None
    wcap = 1.0 / np.maximum(sig, 0.1) ** 2  # capped weights for the period search
    p, score = rayleigh_period(tau, wcap, p0, span)
    q = p / sub
    ws = wcap / wcap.sum()
    z = (ws * np.exp(2j * np.pi * tau / q)).sum()
    a = (np.angle(z) / (2 * np.pi)) * q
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
        w = w0 * tukey(r, c) * ok
        if (w > 0).sum() < 6:
            return None
        a, q, cov = wline(n, tau, w)
        tol = max(min(tol * 0.6, 8.0), max(6 * s, 1.0))
    n = np.round((tau - a) / q)
    r = (tau - a - n * q) * 1000.0
    return dict(a=a, q=q, p=q * sub, n=n.astype(np.int64), r=r, s=s, w=w, cov=cov, score=score)


def trend_stats(t, r, w, span_s=8.0, min_hits=6):
    """Weighted running median of residuals (ms) over time windows: max |trend| and its rms."""
    o = np.argsort(t)
    t, r, w = t[o], r[o], w[o]
    keep = w > 0
    t, r = t[keep], r[keep]
    if len(t) < min_hits:
        return np.inf, np.inf, np.array([]), np.array([])
    centers = np.arange(t[0], t[-1] + 1e-9, span_s / 2)
    tr, tc = [], []
    for c in centers:
        a = np.searchsorted(t, c - span_s / 2)
        z = np.searchsorted(t, c + span_s / 2)
        if z - a >= min_hits:
            tr.append(np.median(r[a:z])); tc.append(c)
    if not tr:
        return np.inf, np.inf, np.array([]), np.array([])
    tr = np.array(tr)
    return float(np.max(np.abs(tr))), float(np.sqrt(np.mean(tr ** 2))), np.array(tc), tr


def is_tight(fit, tau, sig):
    if fit is None:
        return False, {}
    r, w = fit["r"], fit["w"]
    wc = 1.0 / np.maximum(sig, 0.1) ** 2
    tol = max(1.0, 4 * fit["s"])
    inl = float((wc * (np.abs(r) < tol)).sum() / wc.sum())
    tmax, trms, tc, tr = trend_stats(tau, r, w)
    st = dict(inlier=inl, sigma=float(fit["s"]), trend_max=tmax, trend_rms=trms)
    ok = inl >= P["tight_inlier"] and fit["s"] <= P["tight_sigma_ms"] and tmax <= P["tight_trend_ms"]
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
    lams = lams or [1e-2, 1e-1, 1, 10, 100, 1e3, 1e4]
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
    if len(cb) < 8:
        res.update(klass="unsure", reason="too few coarse beats", beats=[], beat_in_bar=[], downbeats=[], markers=[])
        return res

    # --- signals
    sos_w = sg.butter(2, P["hp_w"], "hp", fs=sr, output="sos")
    sos_h = sg.butter(4, P["hp_hi"], "hp", fs=sr, output="sos")
    xw = sg.sosfiltfilt(sos_w, x).astype(np.float32)
    hi = sg.sosfiltfilt(sos_h, x).astype(np.float32)
    nsm = int(round(P["env_smooth_ms"] * ms)) | 1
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
        d = np.diff(boxcar(env.astype(np.float32), int(0.5 * ms) | 1).astype(np.float64))
        lo_, hi_ = pre - int(4 * ms), pre + int(6 * ms)
        ig = lo_ + int(np.argmax(d[lo_:hi_]))
        on, qual = cfd_onset(env, sr, ig)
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
    res["templates"] = [dict(domain="w", n=t["n"], rho=round(t["rho_med"], 3), onset_q=round(off_w[i][1], 1)) for i, t in enumerate(tw)] + \
                       [dict(domain="e", n=t["n"], rho=round(t["rho_med"], 3), onset_q=round(off_e[i][1], 1)) for i, t in enumerate(te)]
    res["n_candidates"] = int(N); res["n_hits"] = int(hit.sum()); res["n_hits_w"] = int((dom == 1).sum())

    p0 = float(np.median(np.diff(cb)))
    ht, hs = tau[hit], sig[hit]
    hpos = pos[hit]

    # ---------------- model 1: one constant tempo
    out = None
    fit = fit_constant(ht, hs, p0) if hit.sum() >= 16 else None
    tight, st = is_tight(fit, ht, hs)
    span_ok = fit is not None and (ht[fit["w"] > 0].max() - ht[fit["w"] > 0].min()) > 0.4 * (cb[-1] - cb[0])
    res["constant_fit"] = st
    if verbose:
        print("  const fit:", None if fit is None else dict(bpm=60 / fit["p"], **st), "span_ok", span_ok)
    segs = None
    if tight and span_ok:
        segs = [dict(fit=fit, t0=-np.inf, t1=np.inf)]
        klass = "machine_tight"
    else:
        # ---------------- model 2: piecewise constant (greedy growth of tight segments)
        segs = grow_segments(ht, hs, cb)
        cov = sum(min(s["t1"], ht.max()) - max(s["t0"], ht.min()) for s in segs) / max(ht.max() - ht.min(), 1e-9) if segs else 0
        res["piecewise"] = dict(n=len(segs), coverage=round(float(cov), 3))
        if verbose:
            print("  piecewise:", len(segs), "cov", cov, [(round(s["t0"], 2), round(s["t1"], 2), round(60 / s["fit"]["p"], 3)) for s in segs])
        if segs and cov >= 0.85 and len(segs) <= 8:
            klass = "machine_tight"
        else:
            segs = None
            klass = "live_drifting"
    T["fit_const"] = time.time() - t0; t0 = time.time()

    if segs is not None:
        beats, sd, bpm_of = beats_from_segments(segs, cb, dur, ht, hs)
        res["segments"] = [dict(t0=float(max(s["t0"], 0)), bpm=60.0 / s["fit"]["p"], sigma_ms=float(s["fit"]["s"])) for s in segs]
        onset_obs = None
    else:
        beats, sd, onset_obs, dyn = beats_dynamic(cb, ht, hs, hpos, dur)
        res["dynamic"] = dyn
        hits_share = dyn["hit_share"]
        if hits_share < 0.35:
            klass = "unsure"
    T["fit_dyn"] = time.time() - t0; t0 = time.time()

    # ---------------- bar position from coarse downbeats; tempo octave
    beats = np.asarray(beats)
    bpb, phase = bar_phase(beats, cb, cdb)
    in_bar = ((np.arange(len(beats)) - phase) % bpb) + 1
    bpm_med = 60.0 / float(np.median(np.diff(beats)))
    res.update(
        klass=klass, bpm=bpm_med, beats_per_bar=int(bpb),
        beats=[float(b) for b in beats], beat_in_bar=[int(v) for v in in_bar],
        downbeats=[float(b) for b, v in zip(beats, in_bar) if v == 1],
        beat_sd_ms=[float(v) for v in sd],
        err_ms_p99=float(np.percentile(sd, 99) * 2.58) if len(sd) else None,
        timings={k: round(v, 3) for k, v in T.items()},
    )
    if onset_obs is not None:
        res["beat_onsets"] = [None if not np.isfinite(v) else float(v) for v in onset_obs]
    res["markers"] = markers_from(res, segs)
    return res


def grow_segments(ht, hs, cb, min_hits=24):
    """Greedy: from the first hit, grow the longest run that one constant tempo explains tightly."""
    o = np.argsort(ht)
    t, s = ht[o], hs[o]
    n = len(t)
    segs = []
    i = 0
    local_p = lambda a, z: float(np.median(np.diff(cb[(cb >= t[a] - 2) & (cb <= t[min(z, n - 1)] + 2)]))) if ((cb >= t[a] - 2) & (cb <= t[min(z, n - 1)] + 2)).sum() > 3 else float(np.median(np.diff(cb)))

    def tight_run(a, z):
        if z - a < min_hits:
            return None
        f = fit_constant(t[a:z], s[a:z], local_p(a, z), span=0.03)
        ok, st = is_tight(f, t[a:z], s[a:z])
        return f if ok else None

    guard = 0
    while i < n - min_hits and guard < 64:
        guard += 1
        step = min_hits
        good = None
        z = i + step
        # doubling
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
            i += min_hits // 2
            continue
        lo, hi = good[0], min(z, n)
        while hi - lo > 4:
            mid = (lo + hi) // 2
            f = tight_run(i, mid)
            if f is not None:
                lo, good = mid, (mid, f)
            else:
                hi = mid
        z, f = good
        segs.append(dict(fit=f, t0=float(t[i]), t1=float(t[z - 1]), i0=i, i1=z))
        i = z
    # segment boundaries: midway between neighbours; first/last extend to the ends
    for j, sgm in enumerate(segs):
        if j == 0:
            sgm["t0"] = -np.inf
        if j == len(segs) - 1:
            sgm["t1b"] = np.inf
        else:
            sgm["t1b"] = segs[j + 1]["t0"] if j + 1 < len(segs) else np.inf
    return segs


def beats_from_segments(segs, cb, dur, ht, hs):
    """Beats on each segment's lattice; the beat sub-position (which quarter of the lattice is the
    beat) from the coarse beats."""
    beats, sds = [], []
    for j, sgm in enumerate(segs):
        f = sgm["fit"]
        p, a = f["p"], f["a"]
        t_lo = -np.inf if j == 0 else sgm["t0"]
        t_hi = np.inf if j == len(segs) - 1 else segs[j + 1]["t0"]
        c = cb[(cb >= max(t_lo, 0) - 0.01) & (cb < min(t_hi, dur))]
        if len(c) == 0:
            c = cb
        # circular median offset of coarse beats to the beat lattice a + n p, in quarters
        d = ((c - a) / p) % 1.0
        ang = np.angle(np.mean(np.exp(2j * np.pi * d))) / (2 * np.pi)
        sub = int(np.round(ang * 4)) % 4
        a_b = a + sub * p / 4
        # final refinement on on-beat hits only (swing-proof), if there are enough
        n4 = np.round((ht - a_b) / (p / 4)).astype(np.int64)
        r = (ht - a_b - n4 * p / 4) * 1000
        inseg = (ht >= t_lo) & (ht < t_hi)
        onb = inseg & (n4 % 4 == 0) & (np.abs(r) < max(1.0, 5 * f["s"]))
        cov = f["cov"]; qsub = 4.0
        aa, pp = a_b, p
        s_res = f["s"]
        if onb.sum() >= 24:
            w = 1.0 / np.maximum(hs[onb], P["sigma_floor"]) ** 2
            nb = (n4[onb] // 4).astype(float)
            rr = r[onb]
            w = w * tukey(rr - np.median(rr), max(4.685 * (1.4826 * np.median(np.abs(rr - np.median(rr))) + 1e-3), 0.15))
            if (w > 0).sum() >= 12:
                a2, p2, cov2 = wline(nb, ht[onb], w)
                r2 = (ht[onb] - a2 - nb * p2) * 1000
                s2 = 1.4826 * np.median(np.abs(r2[w > 0] - np.median(r2[w > 0]))) + 1e-3
                aa, pp, cov, qsub, s_res = a2, p2, cov2, 1.0, s2
                wfin = w
        sgm["a_beat"], sgm["p_beat"] = aa, pp
        k0 = int(np.ceil((max(t_lo, 0.0) - aa) / pp - 1e-9)) if np.isfinite(t_lo) else int(np.ceil((0.0 - aa) / pp - 1e-9))
        k1 = int(np.floor((min(t_hi, dur) - aa) / pp - 1e-9))
        ks = np.arange(k0, k1 + 1)
        bt = aa + ks * pp
        # 1-sigma of the line at each beat (ms): unit-weight cov scaled by the residual variance
        # (weights are 1/sigma_i^2 in ms^-2 -> cov in s^2*ms^-2... computed in consistent units below)
        nn = ks * qsub
        var = cov[0, 0] + 2 * nn * cov[0, 1] + nn * nn * cov[1, 1]   # in ms^2 (weights are ms^-2)
        chi = max(1.0, s_res / 0.1)   # inflate if scatter exceeds the nominal per-hit sigma
        sd = np.sqrt(np.maximum(var, 0)) * chi
        beats.extend(bt.tolist()); sds.extend(sd.tolist())
    return beats, np.array(sds), None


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
    votes = np.bincount(idx[good] % bpb, minlength=bpb)
    return bpb, int(np.argmax(votes))


def markers_from(res, segs):
    """Summit tempo markers [{time, bpm, beat_in_bar}]: one per constant segment, or one per beat."""
    beats = np.array(res["beats"]); inb = res["beat_in_bar"]
    if len(beats) < 2:
        return []
    if segs is not None:
        out = []
        for sgm in segs:
            aa, pp = sgm["a_beat"], sgm["p_beat"]
            t_lo = sgm["t0"] if np.isfinite(sgm["t0"]) else -np.inf
            j = int(np.searchsorted(beats, max(t_lo, 0.0) - 1e-6))
            j = min(j, len(beats) - 1)
            out.append(dict(time=float(beats[j]), bpm=60.0 / pp, beat_in_bar=int(inb[j])))
        return out
    return [dict(time=float(beats[i]), bpm=float(60.0 / (beats[i + 1] - beats[i])) if i + 1 < len(beats) else float(60.0 / (beats[i] - beats[i - 1])), beat_in_bar=int(inb[i])) for i in range(len(beats))]


if __name__ == "__main__":
    r = analyze(sys.argv[1], verbose=True)
    slim = {k: v for k, v in r.items() if k not in ("beats", "beat_in_bar", "downbeats", "beat_sd_ms", "beat_onsets", "markers")}
    slim["n_beats"] = len(r["beats"]); slim["n_markers"] = len(r["markers"]); slim["first_markers"] = r["markers"][:3]
    print(json.dumps(slim, indent=1, default=float))
    if len(sys.argv) > 2:
        json.dump(r, open(sys.argv[2], "w"))
