"""Sound audit: measures what a DJ hears from the engine, offline (never opens an audio device).

Run from perform/ (build the renderer first:
    cargo build --profile fasttest -p perform_engine --example fidelity):

    uv run --no-project --with numpy --with scipy --with soundfile python -I \
        engine/fidelity/sound_audit.py WORKDIR SECTION [MUSIC_FILE BPM | MUSIC_LIST.txt]
    ... sound_audit.py compare BEFORE.json AFTER.json      (a table of what moved)

The one command for all of it, with the table against the last saved run: engine/fidelity/sound_audit.sh

SECTION: clean | keylock | varispeed | eq | filter | fx | colour | rate441 | styles | boost | smash | extras | all
MUSIC_FILE is only read (a 40 s excerpt is copied, resampled, into WORKDIR). MUSIC_LIST.txt: one track per line,
"style | file | start seconds | BPM" (all only read): the first is the music of the older sections, all of them
are the styles of `styles`, `boost` and `smash`.
Prints one line per measurement and writes WORKDIR/results-SECTION.json.
"""
import json, os, subprocess, sys, math
from concurrent.futures import ThreadPoolExecutor
import numpy as np
import soundfile as sf
from scipy import signal as sg

SR = 48000
HERE = os.path.dirname(os.path.abspath(__file__))
BIN = os.environ.get("FIDELITY_BIN", os.path.join(HERE, "../../target/fasttest/examples/fidelity"))
COMPARE = len(sys.argv) > 1 and sys.argv[1] == "compare"
WORK = sys.argv[1]
SECTION = sys.argv[2] if len(sys.argv) > 2 else "all"
MUSIC = sys.argv[3] if len(sys.argv) > 3 else None
BPM = float(sys.argv[4]) if len(sys.argv) > 4 else 128.0
STYLES = []  # (style, file, start seconds, bpm)
if MUSIC and MUSIC.endswith(".txt") and not COMPARE:
    for line in open(MUSIC):
        f = [x.strip() for x in line.split("|")]
        if len(f) == 4 and not line.startswith("#"):
            STYLES.append((f[0], f[1], float(f[2]), float(f[3])))
    MUSIC, BPM = STYLES[0][1], STYLES[0][3]
if not COMPARE:
    os.makedirs(WORK, exist_ok=True)
RES = {}


def out(key, **kv):
    kv = {k: (float(v) if isinstance(v, (np.floating, float)) else v) for k, v in kv.items()}
    RES[key] = kv
    print(key.ljust(44), "  ".join(f"{k}={v:.2f}" if isinstance(v, float) else f"{k}={v}" for k, v in kv.items()), flush=True)


def db(x):
    return 20 * math.log10(max(float(x), 1e-12))


def rms(x):
    return float(np.sqrt(np.mean(np.square(x, dtype=np.float64)) + 1e-30))


def ev(t, **c):
    return {"t": round(t, 5), "cmd": c}


def wav(name, x, sr=SR):
    p = os.path.join(WORK, name + ".wav")
    x = np.asarray(x, dtype=np.float32)
    if x.ndim == 1:
        x = np.stack([x, x], axis=1)
    sf.write(p, x, sr, subtype="FLOAT")
    return p


def render(name, decks, events, dur, sr=SR, unity=True, limiter=False):
    """decks: list of wav paths or (path, bpm). Returns (master, deck_a, deck_b) as (N,2) float arrays."""
    d = os.path.join(WORK, "r", name)
    os.makedirs(d, exist_ok=True)
    dk = []
    for f in decks:
        f, bpm = f if isinstance(f, tuple) else (f, None)
        dk.append({"file": f, "bpm": bpm} if bpm else {"file": f})
    s = {"sample_rate": sr, "duration": dur, "decks": dk, "unity_mixer": unity, "output_limiter": limiter,
         "events": sorted(events, key=lambda e: e["t"])}
    sp = os.path.join(d, "script.json")
    json.dump(s, open(sp, "w"))
    r = subprocess.run(["nice", "-n", "15", BIN, "render", sp, d], capture_output=True, text=True)
    if r.returncode != 0:
        raise RuntimeError(name + ": " + r.stderr[-400:])
    return tuple(sf.read(os.path.join(d, n + ".wav"), dtype="float32")[0] for n in ("master", "deck_a", "deck_b"))


def pmap(fn, items):
    with ThreadPoolExecutor(3) as ex:
        return list(ex.map(fn, items))


PLAY = [ev(0.0, type="seek", deck=0, seconds=0.0), ev(0.02, type="play", deck=0)]


def t_axis(n):
    return np.arange(n) / SR


def tone(f, secs, amp=0.5):
    return amp * np.sin(2 * np.pi * f * t_axis(int(secs * SR)))


def noise(secs, amp=0.25, seed=1):
    return amp * np.random.default_rng(seed).uniform(-1, 1, int(secs * SR))


def pink(secs, amp=0.1, seed=2):
    w = np.random.default_rng(seed).standard_normal(int(secs * SR))
    b, a = [0.049922035, -0.095993537, 0.050612699, -0.004408786], [1, -2.494956002, 2.017265875, -0.522189400]
    y = sg.lfilter(b, a, w)
    return amp * y / np.std(y)


def kicks(secs, bpm=128.0, amp=0.8):
    n = int(secs * SR)
    y = np.zeros(n)
    k = int(0.4 * SR)
    t = np.arange(k) / SR
    f = 48 + 150 * np.exp(-t / 0.03)
    one = np.sin(2 * np.pi * np.cumsum(f) / SR) * np.exp(-t / 0.12)
    one[: int(0.002 * SR)] += 0.5 * np.sin(2 * np.pi * 4000 * t[: int(0.002 * SR)]) * np.exp(-t[: int(0.002 * SR)] / 0.0005)
    b = 0.25
    while int(b * SR) + k < n:
        y[int(b * SR): int(b * SR) + k] += one
        b += 60 / bpm
    return amp * y / np.max(np.abs(y))


def true_peak_db(x):
    return db(np.max(np.abs(sg.resample_poly(x, 8, 1, axis=0))))


def kw(x):
    """K-weighted mean square loudness (BS.1770 filters, ungated), dB."""
    b1, a1 = [1.53512485958697, -2.69169618940638, 1.19839281085285], [1, -1.69065929318241, 0.73248077421585]
    b2, a2 = [1.0, -2.0, 1.0], [1, -1.99004745483398, 0.99007225036621]
    y = sg.lfilter(b2, a2, sg.lfilter(b1, a1, x, axis=0), axis=0)
    return -0.691 + 10 * math.log10(float(np.sum(np.mean(y.astype(np.float64) ** 2, axis=0))) + 1e-30)


def band_db(x, lo, hi):
    f, p = sg.welch(x, SR, nperseg=8192, axis=0)
    p = p.reshape(len(f), -1).sum(axis=1)
    m = (f >= lo) & (f < hi)
    return 10 * math.log10(float(p[m].sum()) + 1e-30)


def thd(x, f0, sr=SR):
    """(THD dB, everything-else dB [noise + aliasing + inharmonic], both re the fundamental)."""
    n = len(x)
    w = sg.windows.blackmanharris(n)
    X = np.abs(np.fft.rfft(x * w)) ** 2
    fr = np.fft.rfftfreq(n, 1 / sr)
    bw = max(8 * sr / n, f0 * 0.004)
    fund = X[np.abs(fr - f0) < bw].sum()
    harm = 0.0
    used = np.abs(fr - f0) < bw
    k = 2
    while k * f0 < sr / 2 - bw:
        m = np.abs(fr - k * f0) < bw
        harm += X[m].sum()
        used |= m
        k += 1
    used |= fr < 15
    rest = X[~used].sum()
    return 10 * math.log10(harm / fund + 1e-30), 10 * math.log10(rest / fund + 1e-30)


def transfer(dry, wet, nper=16384):
    f, pxx = sg.welch(dry, SR, nperseg=nper)
    _, pxy = sg.csd(dry, wet, SR, nperseg=nper)
    return f, pxy / (pxx + 1e-30)


def at(f, h, hz):
    return db(abs(h[np.argmin(np.abs(f - hz))]))


def lag_of(a, b, maxlag=8192):
    """Samples by which b lags a."""
    n = min(len(a), len(b), SR * 2)
    c = sg.correlate(b[:n], a[:n], mode="full", method="fft")
    mid = n - 1
    seg = c[mid - maxlag: mid + maxlag]
    return int(np.argmax(np.abs(seg))) - maxlag


def hf_click(x, t_events, f_hp=1500.0, win=0.02):
    """Peak of the high-passed signal near each event, dBFS, and the steady level away from them."""
    sos = sg.butter(4, f_hp, "hp", fs=SR, output="sos")
    y = np.abs(sg.sosfilt(sos, x, axis=0)).reshape(len(x), -1).max(axis=1)
    peaks = []
    mask = np.ones(len(y), bool)
    for t in t_events:
        a, b = int((t - 0.002) * SR), int((t + win) * SR)
        peaks.append(db(y[a:b].max()))
        mask[max(0, a - 2400): b + 2400] = False
    mask[: int(0.5 * SR)] = False
    return peaks, db(np.percentile(y[mask], 99.9)) if mask.any() else -240.0


# ---------------------------------------------------------------------------------------------
def clean():
    # 1. bit-exactness at unity
    src = np.stack([noise(6, 0.25, 1), noise(6, 0.25, 2)], axis=1).astype(np.float32)
    p = wav("noise_st", src)
    m, a, _ = render("unity", [p], PLAY, 5.0)
    for nm, y in (("master", m), ("deck", a)):
        lag = lag_of(src[:, 0], y[:, 0])
        n = SR * 3
        s0 = int(0.5 * SR)
        d = y[s0 + lag: s0 + lag + n] - src[s0 - int(0.02 * SR): s0 - int(0.02 * SR) + n] if False else None
        # the play starts 0.02 s in: search the exact offset
        best = None
        for off in range(lag - 4, lag + 5):
            dd = y[s0 + off: s0 + off + n] - src[s0: s0 + n]
            e = float(np.max(np.abs(dd)))
            if best is None or e < best[0]:
                best = (e, off)
        out(f"clean.unity.{nm}", max_abs_diff=best[0], diff_db=db(best[0]), delay_ms=1000 * (best[1] / SR - 0.02), bit_exact=bool(best[0] == 0.0))
    # idle noise floor (nothing loaded playing; then paused)
    m, _, _ = render("idle", [p], [], 2.0)
    out("clean.idle_floor", max_abs=float(np.max(np.abs(m))))
    # low-level linearity: -80 dBFS tone
    q = wav("tone_m80", tone(1000, 6, 1e-4))
    m, _, _ = render("tone_m80", [q], PLAY, 5.0)
    h, r = thd(m[SR:SR * 4, 0], 1000)
    out("clean.tone_-80dBFS", thd_db=h, rest_db=r, level_db=db(rms(m[SR:SR * 4, 0]) * math.sqrt(2)))

    # 2. resampling 44.1 -> 48 (the loader, rubato FFT)
    def w441(name, x):
        pp = os.path.join(WORK, name + ".wav")
        sf.write(pp, np.stack([x, x], axis=1).astype(np.float32), 44100, subtype="FLOAT")
        return pp
    t = np.arange(44100 * 8) / 44100
    for f0 in (997.0, 9997.0, 19997.0, 21500.0):
        pp = w441(f"t441_{int(f0)}", 0.5 * np.sin(2 * np.pi * f0 * t))
        m, _, _ = render(f"rs_{int(f0)}", [pp], PLAY, 6.0)
        x = m[SR:SR * 5, 0].astype(np.float64)
        h, r = thd(x, f0)
        out(f"clean.resample.tone_{int(f0)}", level_db=db(rms(x) * math.sqrt(2) / 0.5), thd_db=h, rest_db=r)
    # two-tone 19k + 20k: intermod / images
    pp = w441("t441_imd", 0.25 * np.sin(2 * np.pi * 19000 * t) + 0.25 * np.sin(2 * np.pi * 20000 * t))
    m, _, _ = render("rs_imd", [pp], PLAY, 6.0)
    x = m[SR:SR * 5, 0].astype(np.float64)
    X = np.abs(np.fft.rfft(x * sg.windows.blackmanharris(len(x)))) ** 2
    fr = np.fft.rfftfreq(len(x), 1 / SR)
    sig = X[(np.abs(fr - 19000) < 30) | (np.abs(fr - 20000) < 30)].sum()
    rest = X[~((np.abs(fr - 19000) < 30) | (np.abs(fr - 20000) < 30)) & (fr > 15)].sum()
    out("clean.resample.imd_19k+20k", rest_db=10 * math.log10(rest / sig + 1e-30), im_1k_db=10 * math.log10(X[np.abs(fr - 1000) < 30].sum() / sig + 1e-30))
    # response from white noise
    rng = np.random.default_rng(5)
    nz = 0.2 * rng.uniform(-1, 1, 44100 * 12)
    pp = w441("n441", nz)
    m, _, _ = render("rs_noise", [pp], PLAY, 11.0)
    f, pw = sg.welch(m[SR:SR * 10, 0], SR, nperseg=8192)
    f2, pw2 = sg.welch(nz, 44100, nperseg=8192)
    ref = 10 * np.log10(np.mean(pw[(f > 500) & (f < 5000)]))
    g = lambda hz: 10 * math.log10(float(pw[np.argmin(np.abs(f - hz))]) + 1e-30) - ref
    pb = 10 * np.log10(pw[(f > 30) & (f < 20000)]) - ref
    out("clean.resample.response", at_18k=g(18000), at_20k=g(20000), at_21k=g(21000), at_21_5k=g(21500), at_22k=g(22000), at_22_5k=g(22500), at_23k=g(23000),
        ripple_30_20k_db=float(pb.max() - pb.min()))
    # impulse: pre-ringing length
    imp = np.zeros(44100 * 3)
    imp[44100] = 0.9
    pp = w441("imp441", imp)
    m, _, _ = render("rs_imp", [pp], PLAY, 2.5)
    x = np.abs(m[:, 0])
    pk = int(np.argmax(x))
    pre = np.nonzero(x[:pk] > x[pk] * 10 ** (-60 / 20))[0]
    post = np.nonzero(x[pk:] > x[pk] * 10 ** (-60 / 20))[0]
    out("clean.resample.impulse", pre_ring_ms_to_m60dB=1000 * (pk - pre[0]) / SR if len(pre) else 0.0, post_ring_ms=1000 * post[-1] / SR if len(post) else 0.0, peak=float(x[pk]))

    # 3. limiter
    # a) bass: 50 Hz sine driven 3, 6, 12 dB over full scale
    for over in (3.0, 6.0, 12.0):
        p50 = wav(f"t50_{int(over)}", tone(50, 12, 10 ** (over / 20)))
        m, _, _ = render(f"lim50_{int(over)}", [p50], PLAY, 10.0, limiter=True)
        x = m[SR * 6:SR * 9, 0].astype(np.float64)
        h, r = thd(x, 50)
        out(f"clean.limiter.50Hz_+{int(over)}dB", thd_db=h, thd_pct=100 * 10 ** (h / 20), rest_db=r, out_peak_db=db(np.max(np.abs(x))), true_peak_db=true_peak_db(m[SR * 6:SR * 9]))
    # b) pumping: loud kicks (+6 dB over) over a quiet 3 kHz tone: how deep and how long the tone ducks
    kk = kicks(14, 128, 0.9)
    pk = wav("kicks_tone", kk + 0.02 * np.sin(2 * np.pi * 3000 * t_axis(len(kk))))
    for over in (3.0, 6.0):
        m, _, _ = render(f"limpump_{int(over)}", [pk], PLAY + [ev(0.0, type="trim", deck=0, db=over + 0.9)], 12.0, limiter=True)
        sos = sg.butter(6, [2700, 3300], "bp", fs=SR, output="sos")
        env = np.abs(sg.hilbert(sg.sosfiltfilt(sos, m[:, 0].astype(np.float64))))
        e = 20 * np.log10(env[SR * 6:SR * 11] / (0.02 * 10 ** ((over + 0.9) / 20)) + 1e-9)
        beat = int(60 / 128 * SR)
        # time from the deepest point of a beat to within 1 dB of that beat's highest
        seg = e[: beat * 8].reshape(8, beat)
        rec = []
        for s in seg:
            i0 = int(np.argmin(s))
            top = np.max(s[i0:]) if i0 < beat - 1 else s[i0]
            j = np.nonzero(s[i0:] > top - 1.0)[0]
            rec.append(1000 * j[0] / SR if len(j) else 0)
        out(f"clean.limiter.pump_kicks_+{int(over)}dB", tone_duck_max_db=float(e.min()), tone_duck_median_db=float(np.median(e)), tone_swing_db=float(np.percentile(e, 98) - np.percentile(e, 2)),
            recover_ms=float(np.median(rec)), true_peak_db=true_peak_db(m[SR * 6:SR * 11]))
    # c) white noise 12 dB over
    pn = wav("noise_mono", noise(12, 0.9, 7))
    m, _, _ = render("limnoise", [pn], PLAY + [ev(0.0, type="trim", deck=0, db=12.0)], 8.0, limiter=True)
    out("clean.limiter.white_+11dB", true_peak_db=true_peak_db(m[SR * 3:SR * 7]), sample_peak_db=db(np.max(np.abs(m[SR * 3:]))))
    # d) limiter off: what the soft clip does to the same bass
    m, _, _ = render("limoff50", [wav("t50_6", tone(50, 12, 2.0))], PLAY + [ev(0.0, type="limiter", on=False)], 8.0, limiter=True)
    h, r = thd(m[SR * 4:SR * 7, 0].astype(np.float64), 50)
    out("clean.limiter_off.50Hz_+6dB", thd_db=h, thd_pct=100 * 10 ** (h / 20), out_peak_db=db(np.max(np.abs(m[SR * 4:]))))
    # e) two loud tracks
    if MUSIC:
        mu = music()
        two = PLAY + [ev(0.0, type="seek", deck=1, seconds=60 / BPM * 16), ev(0.02, type="play", deck=1)]
        m2, a, b = render("two_loud", [(mu, BPM), (mu, BPM)], two, 20.0, limiter=True)
        s = a + b
        lag = lag_of(s[:, 0], m2[:, 0], 2048)
        n = len(s) - abs(lag) - 10
        x, y = s[:n], m2[lag: lag + n] if lag >= 0 else m2[:n]
        win = int(0.01 * SR)
        k = n // win
        ex = np.sqrt(np.mean(x[: k * win].reshape(k, win, 2) ** 2, axis=(1, 2)))
        ey = np.sqrt(np.mean(y[: k * win].reshape(k, win, 2) ** 2, axis=(1, 2)))
        gr = 20 * np.log10((ey + 1e-9) / (ex + 1e-9))[200:]
        # distortion: what is left after taking out the best slowly-varying gain (10 ms steps, interpolated)
        g = np.interp(np.arange(n), (np.arange(k) + 0.5) * win, ey / (ex + 1e-9))
        resid = y - x * g[:, None]
        out("clean.limiter.two_loud_tracks", in_true_peak_db=true_peak_db(x[SR * 2:SR * 12]), out_true_peak_db=true_peak_db(y[SR * 2:SR * 12]), gain_red_median_db=float(np.median(gr)),
            gain_red_max_db=float(gr.min()), gain_swing_p5_p95_db=float(np.percentile(gr, 95) - np.percentile(gr, 5)), in_lufs=kw(x[SR * 2:]), out_lufs=kw(y[SR * 2:]),
            crest_in_db=db(np.max(np.abs(x)) / rms(x)), crest_out_db=db(np.max(np.abs(y)) / rms(y)), resid_re_signal_db=db(rms(resid[SR * 2:]) / rms(y[SR * 2:])), lag=lag)
        sf.write(os.path.join(WORK, "two_loud_limited.wav"), y[SR * 2:SR * 14], SR, subtype="PCM_24")
        sf.write(os.path.join(WORK, "two_loud_ideal.wav"), np.clip(x[SR * 2:SR * 14] * 10 ** (float(np.median(gr)) / 20), -1, 1), SR, subtype="PCM_24")


_music = None


def music():
    global _music
    if _music is None:
        p = os.path.join(WORK, "music48.wav")
        if not os.path.exists(p):
            info = sf.info(MUSIC)
            beat = 60 / BPM
            x, sr0 = sf.read(MUSIC, start=int(64 * beat * info.samplerate), frames=int(40 * info.samplerate), dtype="float32", always_2d=True)
            if x.shape[1] == 1:
                x = np.repeat(x, 2, axis=1)
            if sr0 != SR:
                gcd = math.gcd(SR, sr0)
                x = sg.resample_poly(x, SR // gcd, sr0 // gcd, axis=0)
            sf.write(p, x[:, :2].astype(np.float32), SR, subtype="FLOAT")
        _music = p
    return _music


# ---------------------------------------------------------------------------------------------
SEG = [("held", 0, 8), ("kicks", 8, 16), ("wide", 16, 23), ("mono", 23, 29), ("left", 29, 35)]
HELD = (220.0, 660.0, 3000.0)


def kl_source():
    n = lambda s: int(s * SR)
    L = np.zeros(n(36))
    R = np.zeros(n(36))
    h = sum(0.15 * np.sin(2 * np.pi * f * t_axis(n(8))) for f in HELD)
    fade = np.minimum(1, np.minimum(t_axis(n(8)), 8 - t_axis(n(8))) / 0.05)
    L[: n(8)] = R[: n(8)] = h * fade
    k = kicks(8, 128, 0.8)
    L[n(8): n(16)] = R[n(8): n(16)] = k
    f7 = np.minimum(1, np.minimum(t_axis(n(7)), 7 - t_axis(n(7))) / 0.05)
    L[n(16): n(23)] = noise(7, 0.25, 11) * f7
    R[n(16): n(23)] = noise(7, 0.25, 12) * f7
    f6 = np.minimum(1, np.minimum(t_axis(n(6)), 6 - t_axis(n(6))) / 0.05)
    L[n(23): n(29)] = R[n(23): n(29)] = noise(6, 0.25, 13) * f6
    L[n(29): n(35)] = noise(6, 0.25, 14) * f6
    return np.stack([L, R], axis=1)


def kl_measure(tag, y, src, rate, semis, ref=None):
    """y: render at `rate` (output seconds = source seconds / rate, from t = 0.02)."""
    seg = lambda a, b, pad=0.6: y[int((0.02 + (a + pad) / rate) * SR): int((0.02 + (b - pad) / rate) * SR)]
    want = 2 ** (semis / 12)
    r = {}
    # held tones: pitch error (cents), warble (level wobble, frequency wobble)
    x = seg(0, 8)[:, 0].astype(np.float64)
    cents, am, fm = [], [], []
    for f0 in HELD:
        ft = f0 * want
        X = np.abs(np.fft.rfft(x * sg.windows.blackmanharris(len(x))))
        fr = np.fft.rfftfreq(len(x), 1 / SR)
        m = (fr > ft * 0.9) & (fr < ft * 1.1)
        i = int(np.argmax(X * m))
        a, b, c = np.log(X[i - 1] + 1e-20), np.log(X[i] + 1e-20), np.log(X[i + 1] + 1e-20)
        fpk = fr[i] + (fr[1] - fr[0]) * 0.5 * (a - c) / (a - 2 * b + c)
        cents.append(1200 * math.log2(fpk / ft))
        sos = sg.butter(4, [ft * 0.9, ft * 1.1], "bp", fs=SR, output="sos")
        an = sg.hilbert(sg.sosfiltfilt(sos, x))[SR // 4: -SR // 4]
        e = 20 * np.log10(np.abs(an) + 1e-9)
        am.append(float(np.percentile(e, 99) - np.percentile(e, 1)))
        inst = np.diff(np.unwrap(np.angle(an))) * SR / (2 * np.pi)
        fm.append(float(1200 * np.log2(np.percentile(inst, 99) / np.percentile(inst, 1))))
        r[f"level_{int(f0)}"] = float(np.median(e)) - db(0.15)
    r["pitch_err_cents_max"] = float(max(cents, key=abs))
    r["warble_level_db_p2p"] = float(max(am))
    r["warble_pitch_cents_p2p"] = float(max(fm))
    # kicks: peak, crest, smear of the click (time holding 90 % of its > 2 kHz energy)
    k = seg(8, 16, 0.3)[:, 0].astype(np.float64)
    ks = src[int(8.3 * SR): int(15.7 * SR), 0].astype(np.float64)
    sos = sg.butter(4, 2000, "hp", fs=SR, output="sos")

    def kick_stats(z, beat):
        hp = sg.sosfilt(sos, z) ** 2
        nb = len(z) // beat
        sm, pk, pre = [], [], []
        for i in range(1, nb - 1):
            w = hp[i * beat - beat // 4: i * beat + beat // 4 * 3] if False else hp[i * beat: (i + 1) * beat]
            # centre a 100 ms window on the loudest point
            c = int(np.argmax(sg.convolve(w, np.ones(96), "same")))
            a0 = max(0, c - int(0.05 * SR))
            ww = w[a0: a0 + int(0.1 * SR)]
            cs = np.cumsum(ww) / (ww.sum() + 1e-30)
            sm.append(1000 * (np.searchsorted(cs, 0.95) - np.searchsorted(cs, 0.05)) / SR)
            pk.append(np.max(np.abs(z[i * beat: (i + 1) * beat])))
        return float(np.median(sm)), float(np.median(pk)), float(np.sqrt(np.max(sg.convolve(hp, np.ones(48) / 48, "same"))))
    beat_s = int(60 / 128 * SR)
    s_sm, s_pk, s_hf = kick_stats(ks, beat_s)
    o_sm, o_pk, o_hf = kick_stats(k, int(round(beat_s / rate)))
    r["kick_click_spread_ms"] = o_sm
    r["kick_click_spread_src_ms"] = s_sm
    r["kick_peak_db"] = db(o_pk / s_pk)
    r["kick_click_peak_db"] = db(o_hf / s_hf)
    r["kick_crest_db"] = db(np.max(np.abs(k)) / rms(k)) - db(np.max(np.abs(ks)) / rms(ks))
    # highs: noise spectrum against the source's
    w = seg(16, 23)
    ws = src[int(16.6 * SR): int(22.4 * SR)]
    for lo, hi in ((200, 2000), (8000, 12000), (12000, 16000), (16000, 20000)):
        r[f"noise_{lo // 1000}k_{hi // 1000}k_db"] = band_db(w, lo, hi) - band_db(ws, lo, hi) - (10 * math.log10(1.0) if True else 0)
    # stereo
    c = float(np.corrcoef(w[:, 0], w[:, 1])[0, 1])
    r["wide_corr"] = c
    mo = seg(23, 29)
    r["mono_side_db"] = db(rms(mo[:, 0] - mo[:, 1]) / rms(mo[:, 0] + mo[:, 1]))
    le = seg(29, 35)
    r["left_only_leak_db"] = db(rms(le[:, 1]) / rms(le[:, 0]))
    out(tag, **r)
    return r


def keylock():
    src = kl_source()
    p = wav("kl_src", src)
    cases = []
    for pct in (0, 1, 3, 6, 10, 16):
        for sign in ((1,) if pct == 0 else (1, -1)):
            cases.append((f"keylock.tempo_{'+' if sign > 0 else '-'}{pct}%", sign * pct, 0.0, True))
    for s in (1, -1, 3, -3, 7, -7):
        cases.append((f"keylock.keyshift_{s:+d}", 0, float(s), True))
    cases.append(("varispeed.tempo_+6%_nokeylock", 6, 0.0, False))

    def run(c):
        tag, pct, semis, kl = c
        rate = 1 + pct / 100
        e = [ev(0.0, type="seek", deck=0, seconds=0.0), ev(0.0, type="pitch_range", deck=0, percent=16.0), ev(0.0, type="keylock", deck=0, on=kl),
             ev(0.0, type="pitch", deck=0, value=pct / 16.0), ev(0.02, type="play", deck=0)]
        if semis:
            e.append(ev(0.0, type="key_shift", deck=0, semitones=semis))
        m, a, _ = render(tag.replace("%", "pc"), [p], e, 36 / rate + 0.5)
        return c, a
    res = pmap(run, cases)
    ref = None
    for (tag, pct, semis, kl), a in res:
        rate = 1 + pct / 100
        if kl:
            kl_measure(tag, a, src, rate, semis)
    # latency: onset of the first kick, key lock on against off, at +3 %
    def first_kick(a, rate):
        z = np.abs(a[int((0.02 + 8.0 / rate) * SR): int((0.02 + 9.0 / rate) * SR), 0])
        return int(np.nonzero(z > 0.25 * z.max())[0][0])
    (c3, a3) = [x for x in res if x[0][0] == "keylock.tempo_+3%"][0]
    (_, ad) = run(("varispeed.tempo_+3%_ref", 3, 0.0, False))
    out("keylock.latency_vs_varispeed_+3%", ms=1000 * (first_kick(a3, 1.03) - first_kick(ad, 1.03)) / SR)
    (c0, a0) = [x for x in res if x[0][0] == "keylock.tempo_+0%"][0]
    d = a0[int(0.02 * SR): int(0.02 * SR) + SR * 30] - src[: SR * 30]
    out("keylock.at_0%_vs_source", max_abs_diff=float(np.max(np.abs(d))), bit_exact=bool(np.max(np.abs(d)) == 0))


def varispeed():
    # fixed speeds: a 15 kHz tone and a 1 kHz saw; everything that is not the tone (or the saw's harmonics) is an error
    t15 = wav("t15k", tone(15000, 12, 0.5))
    t = t_axis(SR * 12)
    saw = sum(np.sin(2 * np.pi * 1000 * h * t) / h for h in range(1, 23)) * 0.25
    ps = wav("saw1k", saw)
    for pct, rng in ((8, 8), (-8, 8), (16, 16), (-16, 16), (50, 50), (-50, 50), (100, 100)):
        rate = 1 + pct / 100
        e = [ev(0.0, type="seek", deck=0, seconds=0.0), ev(0.0, type="pitch_range", deck=0, percent=float(rng)), ev(0.0, type="pitch", deck=0, value=pct / rng), ev(0.02, type="play", deck=0)]
        _, a, _ = render(f"vs15_{pct}", [t15], e, 5.0)
        x = a[SR:SR * 4, 0].astype(np.float64)
        f = 15000 * rate
        if f < SR / 2:
            h, r = thd(x, f)
            out(f"varispeed.15k_tone_{pct:+d}%", out_hz=f, level_db=db(rms(x) * math.sqrt(2) / 0.5), alias_db=max(h, r))
        else:
            out(f"varispeed.15k_tone_{pct:+d}%", out_hz=f, residue_dbfs=db(rms(x) * math.sqrt(2)), note="tone is above Nyquist: all output is aliasing")
        _, a, _ = render(f"vssaw_{pct}", [ps], e, 5.0)
        x = a[SR:SR * 4, 0].astype(np.float64)
        h, r = thd(x, 1000 * rate)
        out(f"varispeed.saw1k_{pct:+d}%", inharmonic_db=r)
    # scratching and a backspin on a 5 kHz tone: energy above the fastest legitimate frequency
    t5 = wav("t5k", tone(5000, 30, 0.5))
    for nm, g in (("baby_scratch", {"kind": "scratch", "deck": 0, "revs": -0.45, "period": 0.25, "cycles": 6}), ("backspin", {"kind": "backspin", "deck": 0, "revs": -6, "secs": 1.0})):
        d = os.path.join(WORK, "r", "scr_" + nm)
        _, a, _ = render("scr_" + nm, [t5], [ev(0.0, type="seek", deck=0, seconds=10.0), ev(0.05, type="play", deck=0), {"t": 0.8, "gesture": g}], 3.5)
        sp = np.loadtxt(os.path.join(d, "speed.csv"), delimiter=",", skiprows=1)
        # per 1024-frame slice: energy more than 12 % away from |speed| x 5 kHz (folded) against the whole
        bad, tot = 0.0, 0.0
        worst = -200.0
        for i in range(int(0.8 * SR), len(a) - 1024, 512):
            s = np.abs(np.interp((i + 512) / SR, sp[:, 0], sp[:, 1]))
            ds = np.abs(np.interp((i + 1024) / SR, sp[:, 0], sp[:, 1]) - np.interp(i / SR, sp[:, 0], sp[:, 1]))
            if ds > 0.15 or s < 0.3:
                continue
            X = np.abs(np.fft.rfft(a[i:i + 1024, 0] * np.hanning(1024))) ** 2
            fr = np.fft.rfftfreq(1024, 1 / SR)
            f = 5000 * s
            ok = np.abs(fr - f) < max(500, f * 0.2)
            if f > SR / 2:
                ok[:] = False
            b, tt = X[~ok].sum(), X.sum()
            bad += b
            tot += tt
            if X[ok].sum() > 1e-6:
                worst = max(worst, 10 * math.log10(b / (X[ok].sum()) + 1e-30))
        out(f"varispeed.{nm}_5k_tone", off_pitch_energy_db=10 * math.log10(bad / (tot + 1e-30) + 1e-30), worst_slice_db=worst)


# ---------------------------------------------------------------------------------------------
def eq():
    pn = wav("noise_mono", noise(12, 0.25, 7))
    dry, _, _ = render("eq_dry", [pn], PLAY, 10.0)
    x = dry[SR:SR * 9, 0].astype(np.float64)

    def run(c):
        iso, vals = c
        e = PLAY + [ev(0.0, type="eq_isolator", on=iso)] + [ev(0.0, type="eq", deck=0, band=b, value=v) for b, v in zip(("low", "mid", "high"), vals)]
        m, _, _ = render(f"eq_{int(iso)}_{'_'.join(str(v) for v in vals)}", [pn], e, 10.0)
        return c, m
    cases = []
    for iso in (False, True):
        cases.append((iso, (0.5, 0.5, 0.5)))
        for i in range(3):
            for v in (0.0, 0.25, 0.75, 1.0):
                vals = [0.5, 0.5, 0.5]
                vals[i] = v
                cases.append((iso, tuple(vals)))
        cases += [(iso, (0.0, 0.0, 0.0)), (iso, (1.0, 1.0, 1.0)), (iso, (0.0, 0.5, 0.0)), (iso, (0.0, 1.0, 0.0))]
    for (iso, vals), m in pmap(run, cases):
        y = m[SR:SR * 9, 0].astype(np.float64)
        nm = f"eq.{'isolator' if iso else 'eq'}.low{vals[0]}_mid{vals[1]}_high{vals[2]}"
        if vals == (0.5, 0.5, 0.5):
            out(nm, max_abs_diff=float(np.max(np.abs(y - x))), bit_exact=bool(np.array_equal(y, x)))
            continue
        f, h = transfer(x, y)
        g = {f"g{hz}": at(f, h, hz) for hz in (30, 60, 120, 250, 500, 1000, 2000, 4000, 8000, 16000)}
        ph = np.unwrap(np.angle(h))
        gd = -np.diff(ph) / (2 * np.pi * (f[1] - f[0])) * 1000
        m_ = (f[1:] > 40) & (f[1:] < 16000) & (np.abs(h[1:]) > 0.03)
        out(nm, total_db=db(rms(y) / rms(x)), peak_db=float(20 * np.log10(np.max(np.abs(h[(f > 20) & (f < 20000)])))), max_group_delay_ms=float(np.max(np.abs(gd[m_]))) if m_.any() else 0.0, **g)
    # zipper: a 60 Hz + 1 kHz tone while the low knob is thrown in MIDI-sized steps (127 steps over 0.15 s) and in one jump
    pz = wav("zip", tone(60, 10, 0.4) + tone(1000, 10, 0.1))
    for iso in (False, True):
        for nm, evs in (("throw_150ms", [ev(3.0 + 0.15 * i / 64, type="eq", deck=0, band="low", value=0.5 - 0.5 * i / 64) for i in range(65)] + [ev(5.0 + 0.15 * i / 64, type="eq", deck=0, band="low", value=i / 64) for i in range(65)]),
                        ("jump", [ev(3.0, type="eq", deck=0, band="low", value=0.0), ev(5.0, type="eq", deck=0, band="low", value=1.0)]),
                        ("slow_2s", [ev(3.0 + 2.0 * i / 127, type="eq", deck=0, band="low", value=0.5 - 0.5 * i / 127) for i in range(128)])):
            m, _, _ = render(f"zip_{int(iso)}_{nm}", [pz], PLAY + [ev(0.0, type="eq_isolator", on=iso)] + evs, 7.0)
            sos = sg.butter(6, 3000, "hp", fs=SR, output="sos")
            hp = np.abs(sg.sosfilt(sos, m[:, 0].astype(np.float64)))
            out(f"eq.zipper.{'isolator' if iso else 'eq'}.{nm}", hf_peak_dbfs=db(hp[int(2.9 * SR): int(6.5 * SR)].max()), hf_steady_dbfs=db(hp[SR: int(2.5 * SR)].max()))


def filt():
    pn = wav("noise_mono", noise(12, 0.25, 7))
    pp = wav("pink", pink(12, 0.1, 3))
    dry, _, _ = render("eq_dry", [pn], PLAY, 10.0)
    x = dry[SR:SR * 9, 0].astype(np.float64)
    dryp, _, _ = render("pink_dry", [pp], PLAY, 10.0)
    knobs = (0.0, 0.05, 0.1, 0.2, 0.3, 0.4, 0.45, 0.48, 0.52, 0.55, 0.6, 0.7, 0.8, 0.9, 0.95, 1.0)
    shapes = {"default": None, "res0.85": (0.85, 1.0, 0.15), "driven0.8": (0.5, 1.0, 0.8)}

    def run(c):
        sh, v = c
        e = PLAY + [ev(0.0, type="filter", deck=0, value=v)] + ([ev(0.0, type="filter_shape", resonance=shapes[sh][0], width=shapes[sh][1], drive=shapes[sh][2])] if shapes[sh] else [])
        m, _, _ = render(f"filt_{sh}_{v}", [pn], e, 10.0)
        mp, _, _ = render(f"filtp_{sh}_{v}", [pp], e, 10.0)
        return c, m, mp
    for (sh, v), m, mp in pmap(run, [(s, v) for s in shapes for v in (knobs if s == "default" else (0.1, 0.25, 0.75, 0.9))]):
        y = m[SR:SR * 9, 0].astype(np.float64)
        f, h = transfer(x, y)
        mag = 20 * np.log10(np.abs(h) + 1e-9)
        band = (f > 20) & (f < 20000)
        pk = int(np.argmax(mag * band - 1000 * (~band)))
        # -3 dB point re the passband (1 kHz side that is open)
        lp = v < 0.5
        ref = np.median(mag[(f > 30) & (f < 60)]) if lp else np.median(mag[(f > 12000) & (f < 18000)])
        idx = np.nonzero((mag < ref - 3) & band)[0]
        fc = (f[idx[0]] if lp else f[idx[-1]]) if len(idx) else float("nan")
        # slope an octave past the cutoff
        sl = float("nan")
        if fc == fc:
            f1, f2 = (fc * 2, fc * 4) if lp else (fc / 4, fc / 2)
            if 25 < f1 < 20000 and 25 < f2 < 20000:
                sl = abs(at(f, h, f2) - at(f, h, f1))
        out(f"filter.{sh}.knob_{v}", cutoff_hz=float(fc), slope_db_oct=sl, res_peak_db=float(mag[pk] - ref), res_peak_hz=float(f[pk]), passband_db=float(ref),
            white_level_db=db(rms(y) / rms(x)), pink_loudness_db=kw(mp[SR:SR * 9]) - kw(dryp[SR:SR * 9]), pink_peak_db=db(np.max(np.abs(mp[SR:])) / np.max(np.abs(dryp[SR:]))))
    # distortion: a loud 80 Hz tone through the low-pass half open, default and driven; and a 5 kHz tone for aliasing
    for f0, amp in ((80.0, 0.7), (5000.0, 0.7)):
        pt = wav(f"t{int(f0)}_loud", tone(f0, 8, amp))
        for sh in shapes:
            for v in ((0.3,) if f0 < 1000 else (0.7, 0.45)):
                e = PLAY + [ev(0.0, type="filter", deck=0, value=v)] + ([ev(0.0, type="filter_shape", resonance=shapes[sh][0], width=shapes[sh][1], drive=shapes[sh][2])] if shapes[sh] else [])
                m, _, _ = render(f"filtthd_{sh}_{int(f0)}_{v}", [pt], e, 6.0)
                h, r = thd(m[SR * 2:SR * 5, 0].astype(np.float64), f0)
                out(f"filter.{sh}.thd_{int(f0)}Hz_knob{v}", thd_db=h, thd_pct=100 * 10 ** (h / 20), inharmonic_db=r, level_db=db(rms(m[SR * 2:SR * 5, 0]) * math.sqrt(2) / amp))
    # zipper / clicks: knob thrown across in 100 ms and jumped, on a 60 Hz tone
    pz = wav("zip", tone(60, 10, 0.4) + tone(1000, 10, 0.1))
    for nm, evs in (("throw_centre_to_hp_150ms", [ev(3.0 + 0.15 * i / 64, type="filter", deck=0, value=0.5 + 0.5 * i / 64) for i in range(65)]),
                    ("jump_to_lp_0.2", [ev(3.0, type="filter", deck=0, value=0.2)]), ("jump_back_to_centre", [ev(0.0, type="filter", deck=0, value=0.2), ev(3.0, type="filter", deck=0, value=0.5)])):
        m, _, _ = render(f"filtzip_{nm}", [pz], PLAY + evs, 5.0)
        sos = sg.butter(6, 3000, "hp", fs=SR, output="sos")
        hp = np.abs(sg.sosfilt(sos, m[:, 0].astype(np.float64)))
        out(f"filter.zipper.{nm}", hf_peak_dbfs=db(hp[int(2.9 * SR): int(4.5 * SR)].max()), hf_steady_dbfs=db(hp[SR: int(2.5 * SR)].max()))
    # centre = untouched
    m, _, _ = render("filt_centre", [pn], PLAY + [ev(0.0, type="filter", deck=0, value=0.5)], 10.0)
    out("filter.centre", bit_exact=bool(np.array_equal(m, dry)))


# ---------------------------------------------------------------------------------------------
FX = ["echo", "ping_pong", "delay", "reverb", "spiral", "flanger", "phaser", "filter", "roll", "trans", "pitch", "vinyl_brake", "helix", "noise", "triplet_filter", "triplet_roll", "mobius"]
COL = ["filter", "space", "dub_echo", "sweep", "noise", "crush", "pitch", "smash"]


_dry = None


def fx_dry():
    """Dry music and the shared test files, made once (before the worker threads start)."""
    global _dry
    if _dry is None:
        wav("t100", tone(100, 20, 0.5))
        wav("kicks", kicks(12, BPM, 0.7))
        wav("t5k_fx", tone(5000, 12, 0.5))
        _dry = render("fx_dry_music", [(music(), BPM)], PLAY, 14.0)[0]
    return _dry


def fx_common(tag, setup, on_ev, off_ev, change_ev, levels, level_ev, has_tail=True):
    """One effect: music at each level (loudness, balance, mono), a 100 Hz tone (clicks), a tone then silence (tail, residue), 5 kHz (aliasing)."""
    mu = music()
    T_ON, T_OFF = 4.0, 12.0
    dry = fx_dry()
    a, b = int(6 * SR), int(11.5 * SR)
    d = dry[a:b]
    lowpass = sg.butter(4, 120, "lp", fs=SR, output="sos")
    dl = sg.sosfilt(lowpass, d, axis=0)
    for lv in levels:
        m, _, _ = render(f"{tag}_music_{lv}", [(mu, BPM)], PLAY + setup + [level_ev(0.0, lv)] + on_ev(T_ON) + off_ev(T_OFF), 14.0)
        w = m[a:b]
        wl = sg.sosfilt(lowpass, w, axis=0)
        mono_loss = db(rms(w.sum(axis=1) / 2) / rms(w)) - db(rms(d.sum(axis=1) / 2) / rms(d))
        out(f"{tag}.music.level_{lv}", loud_db=kw(w) - kw(d), peak_db=db(np.max(np.abs(w)) / np.max(np.abs(d))), true_peak=true_peak_db(w),
            low_db=band_db(w, 20, 150) - band_db(d, 20, 150), mid_db=band_db(w, 150, 2500) - band_db(d, 150, 2500), high_db=band_db(w, 2500, 20000) - band_db(d, 2500, 20000),
            air_db=band_db(w, 10000, 20000) - band_db(d, 10000, 20000), kick_peak_db=db(np.max(np.abs(wl)) / np.max(np.abs(dl))), kick_crest_db=db(np.max(np.abs(wl)) / rms(wl)) - db(np.max(np.abs(dl)) / rms(dl)),
            mono_loss_db=mono_loss, corr=float(np.corrcoef(w[:, 0], w[:, 1])[0, 1]), off_resid_db=db(rms(m[int(13.5 * SR):] - dry[int(13.5 * SR):]) + 1e-12))
    # clicks on a 100 Hz tone: on (off the beat), a change, off
    pt = os.path.join(WORK, "t100.wav")
    full = levels[-1]
    evs = PLAY + setup + [level_ev(0.0, full)] + on_ev(2.013) + change_ev(4.017) + off_ev(6.011)
    m, _, _ = render(f"{tag}_click", [(pt, BPM)], evs, 9.0)
    pk, steady = hf_click(m, [2.013, 4.017, 6.011])
    out(f"{tag}.clicks_100Hz", on_dbfs=pk[0], change_dbfs=pk[1], off_dbfs=pk[2], steady_dbfs=steady)
    # tail and what is left: kicks, effect on, then input cut and effect off together
    pk_ = os.path.join(WORK, "kicks.wav")
    cut = 6.0
    m, _, _ = render(f"{tag}_tail", [(pk_, BPM)], PLAY + setup + [level_ev(0.0, full)] + on_ev(2.0) + off_ev(cut) + [ev(cut, type="volume", deck=0, value=0.0)], 40.0)
    env = np.sqrt(sg.convolve(np.sum(m.astype(np.float64) ** 2, axis=1), np.ones(2400) / 2400, "same"))
    refl = np.max(env[int(4 * SR): int(cut * SR)])
    post = env[int(cut * SR):]
    below = np.nonzero(post > refl * 1e-3)[0]
    out(f"{tag}.tail", t60_s=float(below[-1] / SR) if len(below) else 0.0, at_end_dbfs=db(rms(m[-SR:])), dc=float(abs(np.mean(m[-SR:]))), peak_tail_db=db(np.max(np.abs(m[int((cut + 0.05) * SR):])) + 1e-12))
    # aliasing: 5 kHz sine at full
    p5 = os.path.join(WORK, "t5k_fx.wav")
    m, _, _ = render(f"{tag}_alias", [(p5, BPM)], PLAY + setup + [level_ev(0.0, full)] + on_ev(1.0), 8.0)
    x = m[SR * 3:SR * 7, 0].astype(np.float64)
    X = np.abs(np.fft.rfft(x * sg.windows.blackmanharris(len(x)))) ** 2
    fr = np.fft.rfftfreq(len(x), 1 / SR)
    f0 = fr[int(np.argmax(X))]
    near = np.zeros(len(fr), bool)
    k = 1
    while f0 > 50 and k * f0 < SR / 2 + f0:
        near |= np.abs(fr - k * f0) < max(0.04 * k * f0, 150)
        k += 1
    out(f"{tag}.alias_5k", strongest_hz=float(f0), away_from_harmonics_db=10 * math.log10(X[~near & (fr > 20)].sum() / (X.sum() + 1e-30) + 1e-30), level_db=db(rms(x) * math.sqrt(2) / 0.5))


def fx():
    def one(k):
        setup = [ev(0.0, type="fx_select", unit=0, kind=k), ev(0.0, type="fx_channel", unit=0, channel=0)]
        fx_common(f"fx.{k}", setup, lambda t: [ev(t, type="fx_on", unit=0, on=True)], lambda t: [ev(t, type="fx_on", unit=0, on=False)],
                  lambda t: [ev(t, type="fx_beat_step", unit=0, dir=1)], (0.25, 0.5, 1.0), lambda t, v: ev(t, type="fx_depth", unit=0, value=v))
    fx_dry()
    pmap(one, FX)


def colour():
    def one(k):
        for side, levels in (("left", (0.25, 0.0)), ("right", (0.75, 1.0))):
            setup = [ev(0.0, type="colour_select", kind=k)]
            lv = {"v": levels[-1]}

            def level_ev(t, v):
                lv["v"] = v
                return ev(t, type="colour_param", kind=k, value=0.5)
            mid = levels[0]
            fx_common(f"colour.{k}.{side}", setup, lambda t: [ev(t, type="colour", deck=0, value=lv["v"])], lambda t: [ev(t, type="colour", deck=0, value=0.5)],
                      lambda t: [ev(t, type="colour", deck=0, value=mid)], levels, level_ev)
    fx_dry()
    pmap(one, COL)


# ---------------------------------------------------------------------------------------------
def rate441():
    """The engine at 44.1 kHz (what it runs at when a 44.1 kHz device such as the DDJ-FLX10 is there at start)."""
    sr = 44100
    rng = np.random.default_rng(21)
    x = np.stack([0.25 * rng.uniform(-1, 1, sr * 6), 0.25 * rng.uniform(-1, 1, sr * 6)], axis=1).astype(np.float32)
    p = os.path.join(WORK, "noise441.wav")
    sf.write(p, x, sr, subtype="FLOAT")
    d = os.path.join(WORK, "r", "rate441_unity")
    os.makedirs(d, exist_ok=True)
    sp = os.path.join(d, "script.json")
    json.dump({"sample_rate": sr, "duration": 5.0, "decks": [{"file": p}], "events": PLAY}, open(sp, "w"))
    subprocess.run(["nice", "-n", "15", BIN, "render", sp, d], check=True, capture_output=True)
    m = sf.read(os.path.join(d, "master.wav"), dtype="float32")[0]
    off = int(round(0.02 * sr))
    best = min(float(np.max(np.abs(m[sr + o: sr * 4 + o] - x[sr - off: sr * 4 - off]))) for o in range(-3, 4))
    out("rate441.file_44k1_engine_44k1", max_abs_diff=best, bit_exact=bool(best == 0.0), conversions=0)
    # a 48 kHz file into the 44.1 kHz engine: converted once, at load
    for f0 in (997.0, 15000.0, 19000.0, 20500.0):
        pt = wav(f"t48_{int(f0)}", tone(f0, 8, 0.5))
        d = os.path.join(WORK, "r", f"rate441_{int(f0)}")
        os.makedirs(d, exist_ok=True)
        sp = os.path.join(d, "script.json")
        json.dump({"sample_rate": sr, "duration": 6.0, "decks": [{"file": pt}], "events": PLAY}, open(sp, "w"))
        subprocess.run(["nice", "-n", "15", BIN, "render", sp, d], check=True, capture_output=True)
        y = sf.read(os.path.join(d, "master.wav"), dtype="float32")[0][sr: sr * 5, 0].astype(np.float64)
        h, r = thd(y, f0, sr)
        out(f"rate441.file_48k_engine_44k1.tone_{int(f0)}", level_db=db(rms(y) * math.sqrt(2) / 0.5), rest_db=max(h, r), conversions=1)
    # effects and filters at 44.1 kHz: the same curves? (EQ low kill, filter cutoff, echo time in beats)
    nz = os.path.join(WORK, "noise441.wav")

    def r44(name, evs, dur=8.0):
        d = os.path.join(WORK, "r", name)
        os.makedirs(d, exist_ok=True)
        sp = os.path.join(d, "script.json")
        json.dump({"sample_rate": sr, "duration": dur, "decks": [{"file": nz}], "events": sorted(PLAY + evs, key=lambda e: e["t"])}, open(sp, "w"))
        subprocess.run(["nice", "-n", "15", BIN, "render", sp, d], check=True, capture_output=True)
        return sf.read(os.path.join(d, "master.wav"), dtype="float32")[0]
    dry = r44("rate441_dry", [], 6.0)[sr: sr * 5, 0].astype(np.float64)
    for nm, evs in (("isolator_low_kill", [ev(0.0, type="eq_isolator", on=True), ev(0.0, type="eq", deck=0, band="low", value=0.0)]),
                    ("eq_low_kill", [ev(0.0, type="eq_isolator", on=False), ev(0.0, type="eq", deck=0, band="low", value=0.0)]),
                    ("filter_lp_0.2", [ev(0.0, type="filter", deck=0, value=0.2)]), ("filter_hp_0.8", [ev(0.0, type="filter", deck=0, value=0.8)])):
        y = r44("rate441_" + nm, evs, 6.0)[sr: sr * 5, 0].astype(np.float64)
        f, pxx = sg.welch(dry, sr, nperseg=16384)
        _, pxy = sg.csd(dry, y, sr, nperseg=16384)
        hh = pxy / (pxx + 1e-30)
        out(f"rate441.{nm}", **{f"g{hz}": at(f, hh, hz) for hz in (60, 120, 250, 1000, 4000, 12000)})


def style_files():
    """A 40 s excerpt of every style, at the engine's rate, made by the engine itself (any format it reads)."""
    os.makedirs(os.path.join(WORK, "set"), exist_ok=True)

    def one(i):
        name, path, start, bpm = STYLES[i]
        p = os.path.join(WORK, "set", f"{i:02d}.wav")
        if not os.path.exists(p):
            _, a, _ = render(f"set_{i}", [path], [ev(0.0, type="seek", deck=0, seconds=start), ev(0.0, type="play", deck=0)], 40.0)
            sf.write(p, a, SR, subtype="FLOAT")
        return p
    return pmap(one, range(len(STYLES)))


def changed(ref, w):
    """What differs from `ref` after the best single gain, dB under `w` (left channel)."""
    a, b = ref[:, 0].astype(np.float64), w[:, 0].astype(np.float64)
    g = np.dot(a, b) / (np.dot(a, a) + 1e-30)
    return db(rms(b - g * a) / (rms(b) + 1e-30))


def level_range(x):
    w = int(0.05 * SR)
    k = len(x) // w
    e = 10 * np.log10(np.mean(x[: k * w].reshape(k, w, 2) ** 2, axis=(1, 2)) + 1e-12)
    return float(np.percentile(e, 95) - np.percentile(e, 10))


def styles():
    """The headline numbers again, on every style of the list."""
    ps = style_files()

    def one(i):
        name, _, _, bpm = STYLES[i]
        src = (ps[i], bpm)
        x = sf.read(ps[i], dtype="float32")[0]
        lufs, tp = kw(x), true_peak_db(x)
        a, b = SR * 6, SR * 18
        key = "styles." + name.replace(" ", "_")
        dry, deck, _ = render(f"st_{i}_dry", [src], PLAY, 20.0)
        # (The deck's own output: offline there is no limiter, and the master's soft clip bends what is over 0.9.)
        r = {"lufs": lufs, "true_peak_db": tp, "peak_to_loudness": tp - lufs, "deck_out_bit_exact": bool(np.array_equal(deck[SR: SR * 19], x[SR - 960: SR * 19 - 960]))}
        # key lock at +6 %: how far the peaks grow, and what the limiter then takes (with the gain a -11 LUFS target gives)
        gain = float(np.clip(-11 - lufs, -12, 0))
        pk = {}
        for kl in (False, True):
            e = [ev(0.0, type="seek", deck=0, seconds=0.0), ev(0.0, type="trim", deck=0, db=gain), ev(0.0, type="keylock", deck=0, on=kl), ev(0.0, type="pitch", deck=0, value=0.75), ev(0.02, type="play", deck=0)]
            m, d, _ = render(f"st_{i}_kl{int(kl)}", [src], e, 20.0, limiter=True)
            pk[kl] = (db(np.max(np.abs(d[SR:]))), kw(m[SR * 3:]))
        r["keylock_peak_growth_db"] = pk[True][0] - pk[False][0]
        r["keylock_loudness_lost_db"] = pk[False][1] - pk[True][1]
        # effects at their defaults
        for k in ("reverb", "echo"):
            m = render(f"st_{i}_{k}", [src], PLAY + [ev(0.0, type="fx_select", unit=0, kind=k), ev(0.0, type="fx_channel", unit=0, channel=0), ev(4.0, type="fx_on", unit=0, on=True)], 20.0)[0]
            r[f"{k}_default_loudness_db"] = kw(m[a:b]) - kw(dry[a:b])
            m = render(f"st_{i}_{k}_full", [src], PLAY + [ev(0.0, type="fx_select", unit=0, kind=k), ev(0.0, type="fx_channel", unit=0, channel=0), ev(0.0, type="fx_depth", unit=0, value=1.0), ev(4.0, type="fx_on", unit=0, on=True)], 20.0)[0]
            r[f"{k}_full_loudness_db"] = kw(m[a:b]) - kw(dry[a:b])
        # filter: the high-pass half way up
        m = render(f"st_{i}_hp", [src], PLAY + [ev(0.0, type="filter", deck=0, value=0.9)], 20.0)[0]
        r["filter_hp_0.9_loudness_db"] = kw(m[a:b]) - kw(dry[a:b])
        r["filter_hp_0.9_peak_db"] = db(np.max(np.abs(m[a:b])) / np.max(np.abs(dry[a:b])))
        # isolator low kill: what is left under 150 Hz
        m = render(f"st_{i}_iso", [src], PLAY + [ev(0.0, type="eq_isolator", on=True), ev(0.0, type="eq", deck=0, band="low", value=0.0)], 20.0)[0]
        r["isolator_low_kill_60_150Hz_db"] = band_db(m[a:b], 60, 150) - band_db(dry[a:b], 60, 150)
        r["isolator_low_kill_300_600Hz_db"] = band_db(m[a:b], 300, 600) - band_db(dry[a:b], 300, 600)
        return key, r
    for key, r in pmap(one, range(len(STYLES))):
        out(key, **r)


def smash():
    """Smash at every quarter of the knob, on every style: how much changes (against the knob just off the centre)."""
    ps = style_files()
    knobs = (0.0, 0.125, 0.25, 0.375, 0.625, 0.75, 0.875, 1.0)

    def one(i):
        src = (ps[i], STYLES[i][3])
        rr = {}
        ref = {}
        for v in (0.47, 0.53) + knobs:
            m = render(f"sm_{i}_{v}", [src], PLAY + [ev(0.0, type="colour_select", kind="smash"), ev(0.0, type="colour", deck=0, value=v)], 20.0)[0][SR * 8: SR * 19]
            if v in (0.47, 0.53):
                ref[v < 0.5] = m
                continue
            d = ref[v < 0.5]
            rr[v] = dict(changed_db=changed(d, m), loudness_db=kw(m) - kw(d), peak_db=db(np.max(np.abs(m)) / np.max(np.abs(d))), level_range_db=level_range(m), level_range_dry_db=level_range(d),
                         high_db=band_db(m, 2500, 8000) - band_db(d, 2500, 8000), air_db=band_db(m, 8000, 20000) - band_db(d, 8000, 20000))
        return i, rr
    res = pmap(one, range(len(STYLES)))
    for i, rr in res:
        for v, r in rr.items():
            out(f"smash.{STYLES[i][0].replace(' ', '_')}.knob_{v}", **r)
    for v in knobs:
        c = [rr[v]["changed_db"] for _, rr in res]
        l = [rr[v]["loudness_db"] for _, rr in res]
        out(f"smash.all_styles.knob_{v}", changed_db_median=float(np.median(c)), changed_db_least=float(min(c)), changed_db_most=float(max(c)), loudness_db_worst=float(max(l, key=abs)))


def boost():
    """Automatic gain leaning on the limiter: every style pushed 4 dB past the ceiling (what the most dynamic tracks get)."""
    ps = style_files()

    def one(i):
        x = sf.read(ps[i], dtype="float32")[0]
        lufs, tp = kw(x), true_peak_db(x)
        want = float(np.clip(-11 - lufs, -12, 6))
        room = max(0.0, -1.0 - tp)
        over = float(np.clip(want - min(want, room), 0, 4))  # limiter::auto_gain_over_db
        rows = {}
        base = None
        for X in (0.0, 4.0):
            g = (-1.0 - tp) + X
            m, a, _ = render(f"boost_{i}_{X}", [ps[i]], PLAY + [ev(0.0, type="trim", deck=0, db=max(-24, min(12, g)))], 40.0, limiter=True)
            lag, n = 91, len(a) - 200
            xx, y = a[:n], m[lag: lag + n]
            win = int(0.01 * SR)
            k = n // win
            ex = np.sqrt(np.mean(xx[: k * win].reshape(k, win, 2) ** 2, axis=(1, 2)))
            ey = np.sqrt(np.mean(y[: k * win].reshape(k, win, 2) ** 2, axis=(1, 2)))
            ok = ex > 10 ** (-50 / 20)
            gr = 20 * np.log10((ey[ok] + 1e-9) / (ex[ok] + 1e-9))[100:]
            gi = np.interp(np.arange(n), (np.arange(k) + 0.5) * win, ey / (ex + 1e-9))
            res = y - xx * gi[:, None]
            ly = kw(y[SR * 2:])
            base = ly if base is None else base
            rows[X] = (ly - base, float(np.median(gr)), float(np.percentile(gr, 95) - np.percentile(gr, 5)), db(rms(res[SR * 2:]) / rms(y[SR * 2:])))
        return i, lufs, tp, over, rows
    for i, lufs, tp, over, rows in pmap(one, range(len(STYLES))):
        net, med, sw, add = rows[4.0]
        out(f"boost.{STYLES[i][0].replace(' ', '_')}", lufs=lufs, peak_to_loudness=tp - lufs, extra_boost_it_gets_db=over, at_4dB_over_loudness_gained_db=net, limiter_rests_at_db=med, limiter_moves_db=sw, added_sound_db=add)


def extras():
    """Cue path, six decks, the recorder's files, twice-converted audio: engine/examples/audit_extras.rs."""
    exe = os.path.join(os.path.dirname(BIN), "audit_extras")
    r = subprocess.run([exe, os.path.join(WORK, "extras")], capture_output=True, text=True)
    for line in r.stdout.splitlines():
        if not line.startswith("AUDIT "):
            continue
        f = line.split("#")[0].split()
        kv = {}
        for t in f[2:]:
            k, v = t.split("=", 1)
            kv[k] = (v == "true") if v in ("true", "false") else float(v)
        out(f[1], **kv)
    if r.returncode != 0:
        print("audit_extras failed:", r.stderr[-300:])


def compare(before, after):
    """A table of every number that moved between two runs."""
    A, B = json.load(open(before)), json.load(open(after))
    rows, same, new, gone = [], 0, 0, 0
    for key in sorted(set(A) | set(B)):
        if key not in A:
            new += len(B[key])
            for k, v in B[key].items():
                rows.append((key, k, "-", v))
            continue
        if key not in B:
            gone += 1
            continue
        for k, v in B[key].items():
            u = A[key].get(k)
            if isinstance(v, bool) or isinstance(u, bool) or isinstance(v, str):
                if u != v:
                    rows.append((key, k, u, v))
                else:
                    same += 1
            elif u is None or (abs(v - u) > 0.3 and not (u < -100 and v < -100)):
                rows.append((key, k, "-" if u is None else u, v))
            else:
                same += 1
    fm = lambda x: f"{x:.2f}" if isinstance(x, float) else str(x)
    print(f"{'what':58s} {'measure':34s} {'before':>10s} {'after':>10s} {'moved':>8s}")
    for key, k, u, v in rows:
        d = f"{v - u:+.2f}" if isinstance(u, float) and isinstance(v, float) else ""
        print(f"{key[:58]:58s} {k[:34]:34s} {fm(u):>10s} {fm(v):>10s} {d:>8s}")
    print(f"\n{len(rows)} numbers moved by more than 0.3 (or are new: {new}); {same} did not; {gone} measurements are no longer made.")


SECTIONS = {"rate441": rate441, "styles": styles, "boost": boost, "smash": smash, "extras": extras, "clean": clean, "keylock": keylock, "varispeed": varispeed, "eq": eq, "filter": filt, "fx": fx, "colour": colour}
if __name__ == "__main__" and COMPARE:
    compare(sys.argv[2], sys.argv[3])
elif __name__ == "__main__":
    for s in (SECTIONS if SECTION == "all" else SECTION.split(",")):
        SECTIONS[s]()
    json.dump(RES, open(os.path.join(WORK, f"results-{SECTION.replace(',', '_')}.json"), "w"), indent=1)
