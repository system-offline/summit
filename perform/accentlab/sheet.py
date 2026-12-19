"""Accent Lab: contact sheet — a small spectrogram crop around every accent of one kind (for checking by eye).
usage: sheet.py <track_id> <kind[,kind]> <out.png> [half_window_s=1.5] [max=24] [offset=0]
Reads <scratch>/out/<id>.json (run.py) and decodes the mono audio through accents_lab (cached in <scratch>/mono)."""
import sys, os, json, sqlite3, subprocess, numpy as np
import matplotlib; matplotlib.use("Agg")
import matplotlib.pyplot as plt
from scipy.signal import stft
from spec import KCOL
S = os.environ.get("ACC_SCRATCH", "/private/tmp/claude-501/s/597899920548/scratchpad/accents")
tid, kinds, out = sys.argv[1], sys.argv[2].split(","), sys.argv[3]
half = float(sys.argv[4]) if len(sys.argv) > 4 else 1.5
mx = int(sys.argv[5]) if len(sys.argv) > 5 else 24
off = int(sys.argv[6]) if len(sys.argv) > 6 else 0
os.makedirs(f"{S}/mono", exist_ok=True)
mono = f"{S}/mono/{tid}.f32"
if not os.path.exists(mono):
    db = sqlite3.connect(f"file:{os.path.expanduser('~/summit/data/summit-core.db')}?mode=ro", uri=True)
    path = db.execute("select f.path from tracks t join files f on f.id=t.file_id where t.id=?", (tid,)).fetchone()[0]
    subprocess.run([os.path.join(os.path.dirname(__file__), "../target/release/examples/accents_lab"), "mono", path, mono], check=True, capture_output=True)
x = np.fromfile(mono, dtype="<f4"); sr = 22050
d = json.load(open(f"{S}/out/{tid}.json"))
g = d["grid"]; per = 60 / g["bpm"]; fb = g["first_beat_ms"] / 1000
ev = [a for a in d["accents"] if a["kind"] in kinds and (not os.environ.get("GROUP") or a.get("group") == os.environ["GROUP"])][off:off + mx]
if os.environ.get("TIMES"):  # arbitrary times (e.g. slots where something was expected but not found)
    ev = [dict(t_ms=float(t) * 1000, dur_ms=0, kind="?", beat_phase=0, confidence=0) for t in os.environ["TIMES"].split(",")]
n = len(ev); cols = 6; rows = max(1, int(np.ceil(n / cols)))
fig, ax = plt.subplots(rows, cols, figsize=(20, 2.5 * rows)); ax = np.atleast_2d(ax)
for i in range(rows * cols):
    a = ax[i // cols][i % cols]; a.set_yticks([])
    if i >= n: a.axis("off"); continue
    q = ev[i]; t = q["t_ms"] / 1000; lead = (q.get("lead_ms") or 0) / 1000
    w0 = max(0, t - half - min(lead, 6)); w1 = t + half + min(q["dur_ms"] / 1000, 3)
    seg = x[int(w0 * sr):int(w1 * sr)]
    f, tt, Z = stft(seg, sr, nperseg=1024, noverlap=1024 - 128)
    P = 20 * np.log10(np.abs(Z) + 1e-6)
    a.pcolormesh(tt + w0, f[1:], P[1:], vmin=P.max() - 75, vmax=P.max(), cmap="magma", shading="auto")
    a.set_yscale("log"); a.set_ylim(30, 11000)
    k = int(np.ceil((w0 - fb) / per))
    while fb + k * per < w1:
        a.axvline(fb + k * per, color="w", lw=0.9 if k % 4 == 0 else 0.3, alpha=0.6); k += 1
    c = KCOL.get(q["kind"], "#0f0")
    a.axvline(t, color=c, lw=1.6, ls="--")
    if q["dur_ms"] > 0: a.plot([t, t + q["dur_ms"] / 1000], [36, 36], color=c, lw=4)
    if lead: a.plot([t - lead, t], [45, 45], color=c, lw=3, ls=":")
    a.set_title(f"#{off+i} {q['kind']} {t:.2f}s ph{q['beat_phase']:.2f} c{q['confidence']:.2f} {q.get('group') or ''}", fontsize=8)
    a.tick_params(labelsize=6)
plt.tight_layout(); plt.savefig(out, dpi=int(os.environ.get("DPI", 60)))
print(n, "events")
