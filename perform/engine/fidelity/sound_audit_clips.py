"""Before-you-fix clips for the sound audit (see sound_audit.py; same way to run):

    uv run --no-project --with numpy --with scipy --with soundfile python -I \
        engine/fidelity/sound_audit_clips.py WORKDIR OUTDIR MUSIC_FILE BPM

MUSIC_FILE is only read. Clips are 24-bit WAV at 48 kHz. Offline only.
"""
import os, sys
OUT = sys.argv[2]
sys.argv = [sys.argv[0], sys.argv[1], "none", sys.argv[3], sys.argv[4]]
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sound_audit import *  # noqa

os.makedirs(OUT, exist_ok=True)
mu = music()
beat = 60 / BPM
bar = 4 * beat


def save(name, x, gain_db=0.0):
    x = np.asarray(x, dtype=np.float64) * 10 ** (gain_db / 20)
    n = int(0.01 * SR)
    x[:n] *= np.linspace(0, 1, n)[:, None]
    x[-n:] *= np.linspace(1, 0, n)[:, None]
    pk = np.max(np.abs(x))
    if pk > 0.99:
        print(f"  ({name}: peak {db(pk):+.1f} dBFS, turned down to fit)")
        x *= 0.99 / pk
    sf.write(os.path.join(OUT, name + ".wav"), x, SR, subtype="PCM_24")
    print(name, f"{len(x) / SR:.1f} s")


def ramp(mk, a, b, t0, t1):
    n = max(2, int((t1 - t0) * 100))
    return [mk(t0 + (t1 - t0) * i / n, a + (b - a) * i / n) for i in range(n + 1)]


src, _ = sf.read(mu, dtype="float32")
# 1. automatic gain: a loud master (-6 LUFS, brought to -11) then a dynamic one (-16 LUFS with full-scale peaks: no boost)
l0 = kw(src[: SR * 20])
a = src[: int(4 * bar * SR)] * 10 ** ((-11 - l0) / 20)
b = src[int(4 * bar * SR): int(8 * bar * SR)] * 10 ** ((-16 - l0) / 20)
save("01 automatic gain - a loud master, then a dynamic one that gets no boost, 5 dB down (simulated levels)", np.concatenate([a, b]))

# 2. key lock on a loud master: the peaks grow back, the limiter turns the deck down
for kl in (False, True):
    e = [ev(0.0, type="seek", deck=0, seconds=0.0), ev(0.0, type="keylock", deck=0, on=kl), ev(0.0, type="pitch", deck=0, value=0.75), ev(0.02, type="play", deck=0)]
    m, d, _ = render(f"clip_kl_{int(kl)}", [(mu, BPM)], e, 14.0, limiter=True)
    print(f"  key lock {kl}: deck peak {db(np.max(np.abs(d))):+.1f} dBFS, deck true peak {true_peak_db(d[SR:SR * 8]):+.1f}, master loudness {kw(m[SR * 2:]):.1f} LUFS, master peak {db(np.max(np.abs(m))):+.1f}")
    save(f"02{'b' if kl else 'a'} tempo +6 percent, key lock {'ON - peaks grow 5 dB, the limiter turns it down' if kl else 'OFF'} (no automatic gain)", m[SR:SR * 13])

# 3. reverb: dry, default depth, full depth
e = PLAY + [ev(0.0, type="fx_select", unit=0, kind="reverb"), ev(0.0, type="fx_channel", unit=0, channel=0), ev(0.0, type="fx_depth", unit=0, value=0.5), ev(2 * bar, type="fx_on", unit=0, on=True), ev(5 * bar, type="fx_depth", unit=0, value=1.0)]
m, _, _ = render("clip_reverb", [(mu, BPM)], e, 8 * bar)
save("03 reverb - 2 bars dry, 3 bars at the default depth, 3 bars at full (never takes over)", m, -1.5)

# 4. echo at full, then the music cut and the echo switched off: what rings on
e = PLAY + [ev(0.0, type="fx_select", unit=0, kind="echo"), ev(0.0, type="fx_channel", unit=0, channel=0), ev(0.0, type="fx_depth", unit=0, value=1.0), ev(2 * bar, type="fx_on", unit=0, on=True),
            ev(4 * bar, type="fx_on", unit=0, on=False), ev(4 * bar, type="volume", deck=0, value=0.0)]
m, _, _ = render("clip_echo", [(mu, BPM)], e, 4 * bar + 12)
save("04 echo at full - 2 bars dry, 2 bars echo, then music cut and echo OFF (dark, mid-only repeats ring on)", m, -1.5)

# 5. smash: off, full squeeze
e = PLAY + [ev(0.0, type="colour_select", kind="smash"), ev(3 * bar, type="colour", deck=0, value=1.0)]
m, _, _ = render("clip_smash", [(mu, BPM)], e, 6 * bar)
save("05 smash - 3 bars off, 3 bars at full squeeze (hardly a change on a loud track)", m, -1.5)

# 6. driven filter: the high-pass sweep gets louder
fl = lambda t, v: ev(t, type="filter", deck=0, value=round(v, 4))
e = PLAY + [ev(0.0, type="filter_shape", resonance=0.5, width=1.0, drive=0.8)] + ramp(fl, 0.5, 0.92, 2 * bar, 5 * bar) + ramp(fl, 0.92, 0.5, 5 * bar, 7 * bar)
m, _, _ = render("clip_filter_driven", [(mu, BPM)], e, 8 * bar)
save("06 filter with drive at 0.8 - high-pass sweep up and back (gets up to 8 dB louder, not level-matched on purpose)", m, -8.0)
e = PLAY + ramp(fl, 0.5, 0.92, 2 * bar, 5 * bar) + ramp(fl, 0.92, 0.5, 5 * bar, 7 * bar)
m, _, _ = render("clip_filter_default", [(mu, BPM)], e, 8 * bar)
save("06b filter as shipped (no drive) - the same sweep (up to 4 dB louder)", m, -8.0)

# 7. driven filter on a pure 5 kHz tone: the extra whistles are aliasing
p5 = wav("t5k_clip", tone(5000, 12, 0.7))
e = PLAY + [ev(0.0, type="filter_shape", resonance=0.5, width=1.0, drive=0.8)] + ramp(fl, 0.5, 0.7, 2.0, 2.2) + ramp(fl, 0.7, 0.8, 4.0, 7.0)
m, _, _ = render("clip_filter_alias", [p5], e, 8.0)
save("07 filter with drive on a pure 5 kHz tone - 2 s clean, then driven (the lower whistles are aliasing)", m, -16.0)

# 8. EQ low kill (isolator)
e = PLAY + [ev(0.0, type="eq_isolator", on=True), ev(3 * bar, type="eq", deck=0, band="low", value=0.0)]
m, _, _ = render("clip_eq_low", [(mu, BPM)], e, 6 * bar)
save("08 isolator low kill - 3 bars full, 3 bars low killed (the 120-250 Hz thump stays)", m, -1.5)

# 9. key shift down 7: bass notes land sharp. The right note, ours, then both (the slow beating is the error)
p = wav("t220", tone(220, 10, 0.4))
e = [ev(0.0, type="seek", deck=0, seconds=0.0), ev(0.0, type="keylock", deck=0, on=True), ev(0.0, type="key_shift", deck=0, semitones=-7.0), ev(0.02, type="play", deck=0)]
_, d, _ = render("clip_keyshift", [p], e, 9.0)
ours = d[SR * 2: SR * 6].astype(np.float64)
right = np.stack([tone(220 * 2 ** (-7 / 12), 4, 0.4)] * 2, axis=1)
X = np.abs(np.fft.rfft(ours[:, 0] * np.hanning(len(ours))))
print(f"  key shift -7 of 220 Hz: ours {np.fft.rfftfreq(len(ours), 1 / SR)[int(np.argmax(X))]:.2f} Hz, right {220 * 2 ** (-7 / 12):.2f} Hz")
save("09 key shift down 7 on a bass note - the right note, then ours, then both together (the beating is our pitch error)", np.concatenate([right[: SR * 3], ours[: SR * 3], 0.5 * (right + ours)]))
