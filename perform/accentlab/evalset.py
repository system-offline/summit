"""Accent Lab: the eval set. Detections are judged by eye on spectrogram crops (no listening), the verdicts are
kept in truth/verdicts.json, and `score` turns them into precision / recall per kind.

  evalset.py run                      analyse the eval tracks again (-> <scratch>/out/<id>.json)
  evalset.py sheets <kind> <prefix>   numbered crops of every detection of a kind (24 a page) + <prefix>.json index
  evalset.py judge <kind> <prefix> <fp: 3,7,…> [unsure: 5,…]   record verdicts for the last `sheets` of that kind
  evalset.py miss <kind> <id> <t_s>…  add marks the detector missed (found by eye / by the slot grid)
  evalset.py score                    precision (judged detections) and recall (true marks found again)

For synth_stab only group A (the track's signature sound) is judged: every member on the Nimino track, 8 evenly
spread members on the others.
Music files are only ever read (decoded to mono by accents_lab into the scratch folder)."""
import sys, os, json, sqlite3, subprocess, collections, numpy as np
HERE = os.path.dirname(os.path.abspath(__file__))
S = os.environ.get("ACC_SCRATCH", "/private/tmp/claude-501/s/597899920548/scratchpad/accents")
IDS = [3737, 2706, 2170, 562, 2103, 1433, 1835, 3023, 423, 1098, 74, 516]
VERD = os.path.join(HERE, "truth", "verdicts.json")
HALF = dict(synth_stab=0.6, chord_hit=1.0, impact=1.5, silence_gap=1.5, bass_dropout=2.5, crash=1.5, snare_roll_end=2.0, reverse_swell=2.0, riser_peak=2.5, sub_drop=2.0, stutter=1.5, vocal_chop=0.6)
TOL = 0.07

def load(tid): return json.load(open(f"{S}/out/{tid}.json"))
def verdicts():
    return json.load(open(VERD)) if os.path.exists(VERD) else {"judged": {}, "missed": {}}
def save(v):
    os.makedirs(os.path.dirname(VERD), exist_ok=True); json.dump(v, open(VERD, "w"), indent=0, sort_keys=True)

def picks(kind):
    out = []
    for tid in IDS:
        acc = [a for a in load(tid)["accents"] if a["kind"] == kind]
        if kind == "synth_stab":
            by = collections.defaultdict(list)
            for a in acc:
                if a.get("group"): by[a["group"]].append(a)
            acc = []
            for g in sorted(by)[:1]:
                m = by[g]; cap = len(m) if tid == 3737 else 8; step = max(1, int(np.ceil(len(m) / cap)))
                acc += m[::step][:cap]
        out += [(tid, a) for a in acc]
    return out

def mono(tid):
    os.makedirs(f"{S}/mono", exist_ok=True); p = f"{S}/mono/{tid}.f32"
    if not os.path.exists(p):
        db = sqlite3.connect(f"file:{os.path.expanduser('~/summit/data/summit-core.db')}?mode=ro", uri=True)
        path = db.execute("select f.path from tracks t join files f on f.id=t.file_id where t.id=?", (tid,)).fetchone()[0]
        subprocess.run([os.path.join(HERE, "../target/release/examples/accents_lab"), "mono", path, p], check=True, capture_output=True)
    return np.fromfile(p, dtype="<f4")

def sheets(kind, prefix):
    import matplotlib; matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    from scipy.signal import stft
    from spec import KCOL
    ev = picks(kind); half = HALF.get(kind, 1.5); sr = 22050
    json.dump([(tid, a["t_ms"]) for tid, a in ev], open(prefix + ".json", "w"))
    cache = {}
    for page in range(0, len(ev), 24):
        part = ev[page:page + 24]; rows = int(np.ceil(len(part) / 6))
        fig, ax = plt.subplots(rows, 6, figsize=(20, 2.6 * rows)); ax = np.atleast_2d(ax)
        for i in range(rows * 6):
            a = ax[i // 6][i % 6]; a.set_yticks([])
            if i >= len(part): a.axis("off"); continue
            tid, q = part[i]
            if tid not in cache: cache.clear(); cache[tid] = (mono(tid), load(tid)["grid"])
            x, g = cache[tid]; per = 60 / g["bpm"]; fb = g["first_beat_ms"] / 1000
            t = q["t_ms"] / 1000; lead = (q.get("lead_ms") or 0) / 1000
            w0 = max(0, t - half - min(lead, 8)); w1 = t + half + min(q["dur_ms"] / 1000, 3)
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
            a.set_title(f"#{page+i}  {tid} {t:.2f}s ph{q['beat_phase']:.2f} c{q['confidence']:.2f} {q.get('group') or ''}", fontsize=8)
            a.tick_params(labelsize=6)
        plt.tight_layout(); plt.savefig(f"{prefix}_{page//24}.png", dpi=int(os.environ.get("DPI", 72))); plt.close(fig)
    print(len(ev), "detections,", (len(ev) + 23) // 24, "pages")

def judge(kind, prefix, fp, unsure):
    idx = json.load(open(prefix + ".json")); v = verdicts(); j = v["judged"].setdefault(kind, {})
    for n, (tid, t) in enumerate(idx):
        j[f"{tid}:{t}"] = "fp" if n in fp else "unsure" if n in unsure else "tp"
    save(v); print(kind, collections.Counter(j.values()))

def score():
    v = verdicts(); rows = []
    for kind in sorted(set(v["judged"]) | set(v["missed"])):
        j = v["judged"].get(kind, {}); miss = v["missed"].get(kind, {})
        det = {tid: [a for a in load(tid)["accents"] if a["kind"] == kind] for tid in IDS}
        def found(tid, t): return any(abs(a["t_ms"] - t) <= TOL * 1000 for a in det[tid])
        tp = fp = uns = gone_tp = gone_fp = 0
        for key, verdict in j.items():
            tid, t = key.split(":"); tid = int(tid); t = float(t); here = found(tid, t)
            if verdict == "tp": tp += here; gone_tp += not here
            elif verdict == "fp": fp += here; gone_fp += not here
            else: uns += here
        m_found = sum(found(int(k.split(":")[0]), float(k.split(":")[1])) for k in miss)
        truth = tp + gone_tp + len(miss)
        prec = tp / max(1, tp + fp); rec = (tp + m_found) / max(1, truth)
        rows.append((kind, tp, fp, uns, len(miss) - m_found + gone_tp, prec, rec))
    print(f"{'kind':16} {'TP':>4} {'FP':>4} {'unsure':>6} {'missed':>6} {'precision':>9} {'recall*':>8}")
    for r in rows: print(f"{r[0]:16} {r[1]:4} {r[2]:4} {r[3]:6} {r[4]:6} {r[5]:9.2f} {r[6]:8.2f}")
    print("* recall against the marks known so far (judged-true detections + misses found by eye); a lower bound on what was missed")

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "run":
        subprocess.run([sys.executable, os.path.join(HERE, "run.py"), f"{S}/out"] + [str(i) for i in IDS], env=dict(os.environ, QUIET="1"), stdout=subprocess.DEVNULL)
    elif cmd == "sheets": sheets(sys.argv[2], sys.argv[3])
    elif cmd == "judge":
        ints = lambda s: {int(x) for x in s.split(",") if x.strip() != ""}
        judge(sys.argv[2], sys.argv[3], ints(sys.argv[4]) if len(sys.argv) > 4 else set(), ints(sys.argv[5]) if len(sys.argv) > 5 else set())
    elif cmd == "miss":
        v = verdicts(); m = v["missed"].setdefault(sys.argv[2], {})
        for t in sys.argv[4:]: m[f"{sys.argv[3]}:{float(t) * 1000}"] = "missed"
        save(v)
    elif cmd == "score": score()
