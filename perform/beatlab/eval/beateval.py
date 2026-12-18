#!/usr/bin/env python
"""Beat-lab evaluation: one command → leaderboard (RESULTS.md) + per-track plots (plots/).

  ./run.sh                      everything (cached: only what changed is recomputed)
  ./run.sh --algos summit_auto,myalgo --only s04    a subset (fast inner loop for Lab B)
  ./run.sh --no-baselines --no-plots                skip the slow Python trackers / the plots

Stages: truth → blprep (summit_codec PCM + Summit's grids) → rekordbox.xml grids → published
trackers (baselines.py) → registered candidates (algos.json) → scoring → two-deck sync → report.
"""
import argparse, glob, hashlib, json, os, pickle, subprocess, sys, time, urllib.parse
import numpy as np
import blcommon as C
import metrics as M

HERE = C.HERE
BLPREP = os.path.join(HERE, "rs", "target", "release", "blprep")
RB_XML = os.path.expanduser("~/Documents/rekordbox.xml")  # read-only
SCORES = os.path.join(C.CACHE, "scores")
ORACLES = ("oracle_onset", "oracle_pulse", "oracle_const")


def log(*a):
    print(*a, flush=True)


# ------------------------------------------------------------------ stages

def stage_prep(truths, force=False):
    if not os.path.exists(BLPREP) or any(os.path.getmtime(p) > os.path.getmtime(BLPREP) for p in glob.glob(os.path.join(HERE, "rs", "src", "*.rs"))):
        log("[prep] building blprep")
        env = dict(os.environ, PATH=os.path.expanduser("~/.cargo/bin") + ":" + os.environ["PATH"])
        heavy = os.path.expanduser("~/summit-wt/.bin/heavy")  # the machine-wide limiter for builds (AGENT_RULES › Resources)
        subprocess.run(([heavy] if os.path.exists(heavy) else []) + ["cargo", "build", "--release", "-q"], cwd=os.path.join(HERE, "rs"), check=True, env=env)
    os.makedirs(C.CACHE, exist_ok=True)
    lst = os.path.join(C.CACHE, "list.tsv")
    missing = []
    with open(lst, "w") as f:
        for t in truths.values():
            if t.audio and os.path.exists(t.audio):
                f.write(f"{t.id}\t{t.audio}\n")
            else:
                missing.append(t.id)
    if missing:
        log(f"[prep] no audio for: {', '.join(missing)}")
    r = subprocess.run([BLPREP, "prep", lst, C.CACHE, "--threads", "4"] + (["--force"] if force else []))
    if r.returncode:
        log("[prep] some tracks failed to decode")
    for tid in list(truths):
        if not os.path.exists(os.path.join(C.PCM, tid + ".wav")):
            truths.pop(tid)


def rekordbox_index():
    """path -> {tempos:[(start,bpm,beat_in_bar,metro)], dur}. rekordbox.xml is only read."""
    idx = os.path.join(C.CACHE, "rekordbox_index.json")
    if os.path.exists(idx) and os.path.getmtime(idx) > os.path.getmtime(RB_XML):
        return json.load(open(idx))
    import xml.etree.ElementTree as ET
    out = {}
    for t in ET.parse(RB_XML).getroot().iter("TRACK"):
        loc = t.get("Location")
        tempos = [(float(x.get("Inizio")), float(x.get("Bpm")), int(x.get("Battito") or 1), x.get("Metro") or "4/4") for x in t.findall("TEMPO")]
        if loc and tempos:
            out[urllib.parse.unquote(loc.replace("file://localhost", ""))] = {"tempos": tempos, "dur": float(t.get("TotalTime") or 0), "kind": t.get("Kind"), "bpm": float(t.get("AverageBpm") or 0)}
    json.dump(out, open(idx, "w"))
    return out


def rb_beats(tempos, dur):
    beats, inbar = [], []
    for k, (start, bpm, bib, metro) in enumerate(tempos):
        end = tempos[k + 1][0] if k + 1 < len(tempos) else dur
        bpb = int(metro.split("/")[0]) if "/" in metro else 4
        p = 60.0 / bpm
        i0 = -int(start / p) if k == 0 else 0  # extend the first marker back to 0
        n = int(np.floor((end - start) / p - 1e-6)) + 1
        for i in range(i0, max(n, 1)):
            if i > 0 and start + i * p > end - 0.25 * p:  # the next marker is this beat
                break
            beats.append(start + i * p)
            inbar.append((bib - 1 + i) % bpb + 1)
    return beats, inbar


def mp3_lame_trim(path):
    """Samples a gapless decoder (symphonia, CoreAudio) trims from the start of this MP3: 529 + the
    LAME/Lavc encoder delay when the first frame carries a Xing/Info tag with that extension, else 0.
    The file is only read."""
    with open(path, "rb") as f:
        data = f.read(400000)
    pos = 0
    if data[:3] == b"ID3":
        z = data[6:10]
        pos = 10 + ((z[0] << 21) | (z[1] << 14) | (z[2] << 7) | z[3]) + (10 if data[5] & 0x10 else 0)
    while pos < len(data) - 4 and not (data[pos] == 0xFF and (data[pos + 1] & 0xE0) == 0xE0):
        pos += 1
    fr = data[pos:pos + 2000]
    if not any(0 <= fr.find(t) < 60 for t in (b"Xing", b"Info")):
        return 0
    i = max(fr.find(b"LAME"), fr.find(b"Lavc"))
    if i <= 0:
        return 0
    d = fr[i + 21:i + 24]
    return 529 + ((d[0] << 4) | (d[1] >> 4))


def stage_rekordbox(truths):
    """rekordbox_raw: the XML grid as is (rekordbox's own timeline). rekordbox: the same moved onto
    the summit_codec timeline. For MP3, Pioneer's timeline is the untrimmed decode, often plus one
    MPEG frame (perform/export/EXPORT.md): rekordbox time = ours + (trim + k·1152)/sr, with trim read
    from the file's LAME tag and k ∈ {0, 1, 2} not predictable from headers, so k is the value that
    best explains the grid's median error against truth. Only rekordbox's error within a frame is
    therefore scored on MP3s. Other formats: no correction."""
    if not os.path.exists(RB_XML):
        return
    idx = rekordbox_index()
    for name in ("rekordbox_raw", "rekordbox"):
        os.makedirs(os.path.join(C.PRED, name), exist_ok=True)
    n = 0
    for t in truths.values():
        if t.kind != "real" or t.audio not in idx:
            continue
        e = idx[t.audio]
        info = json.load(open(os.path.join(C.PCM, t.id + ".json")))
        beats, inbar = rb_beats(e["tempos"], info["frames"] / info["sample_rate"])
        beats = np.array(beats)
        base = dict(id=t.id, sample_rate=info["sample_rate"], beat_in_bar=inbar, markers=len(e["tempos"]), dynamic=len(e["tempos"]) > 1, bpm=e["bpm"])
        json.dump(dict(base, algo="rekordbox_raw", beats=beats.tolist()), open(os.path.join(C.PRED, "rekordbox_raw", t.id + ".json"), "w"))
        off, extra = 0.0, {}
        if info["codec"] == "mp3":
            trim = mp3_lame_trim(t.audio)
            err = np.median(beats[M.nearest(beats, t.refv)] - t.refv) * info["sample_rate"]
            k = min((0, 1, 2), key=lambda k: abs(err - (trim + 1152 * k)))
            off = (trim + 1152 * k) / info["sample_rate"]
            extra = dict(mp3_trim=trim, mp3_extra_frames=k)
        json.dump(dict(base, algo="rekordbox", beats=(beats - off).tolist(), offset_removed_ms=off * 1000, **extra), open(os.path.join(C.PRED, "rekordbox", t.id + ".json"), "w"))
        n += 1
    log(f"[rekordbox] {n} tracks found in rekordbox.xml")


def stage_candidates(truths, only_algos):
    """Candidates registered in algos.json: {"name": {"cmd": ["bin", "{audio}", "{out}"], "watch": ["bin"]}}.
    Placeholders: {audio} original file (decode it with summit_codec), {wav} the mono 16-bit engine-timeline
    PCM, {out} where to write the prediction JSON, {id}. Re-run when a watched file is newer than the output."""
    reg = os.path.join(HERE, "algos.json")
    if not os.path.exists(reg):
        return
    from concurrent.futures import ThreadPoolExecutor
    for name, spec in json.load(open(reg)).items():
        if name.startswith("_") or (only_algos and name not in only_algos):
            continue
        outdir = os.path.join(C.PRED, name)
        os.makedirs(outdir, exist_ok=True)
        watch = [os.path.join(C.LAB, w) if not os.path.isabs(w) else w for w in spec.get("watch", [])]
        stamp = max([os.path.getmtime(w) for w in watch if os.path.exists(w)] or [0])
        jobs = []
        for t in truths.values():
            out = os.path.join(outdir, t.id + ".json")
            if not os.path.exists(out) or os.path.getmtime(out) < stamp:
                sub = {"audio": t.audio, "wav": os.path.join(C.PCM, t.id + ".wav"), "out": out, "id": t.id}
                jobs.append([c.format(**sub) for c in spec["cmd"]])
        if not jobs:
            continue
        t0 = time.time()

        def run(cmd):
            r = subprocess.run(cmd, cwd=C.LAB, capture_output=True, text=True)
            if r.returncode:
                log(f"[{name}] FAILED {' '.join(cmd[-2:])}: {r.stderr.strip()[-300:]}")
        with ThreadPoolExecutor(min(4, spec.get("jobs", 4))) as ex:
            list(ex.map(run, jobs))
        log(f"[{name}] {len(jobs)} tracks in {time.time() - t0:.1f}s")


# ------------------------------------------------------------------ scoring

def oracle_pred(name, T):
    if name == "oracle_onset":
        b = T.full
    elif name == "oracle_pulse":
        b = T.pulse
    else:  # the best possible single-tempo grid (least squares on every truth beat)
        k = np.arange(len(T.pulse))
        ok = ~np.isnan(T.ref)
        a, c = np.polyfit(k[ok], T.ref[ok], 1)
        b = c + a * k
    return C.Pred({"beats": b.tolist(), "beat_in_bar": T.bar_pos.tolist() if (T.bar_pos > 0).all() else None})


def _score_one(job):
    algo, tid, ppath, tsrc, key = job
    out = os.path.join(SCORES, algo, tid + ".pkl")
    if os.path.exists(out):
        try:
            d = pickle.load(open(out, "rb"))
            if d["key"] == key:
                return algo, tid, d["r"], d["s"]
        except Exception:
            pass
    T = C.Truth(json.load(open(tsrc)), tsrc)
    P = oracle_pred(algo, T) if algo in ORACLES else C.load_pred(ppath)
    r, s = M.score(T, P)
    r.update({k: v for k, v in P.meta.items() if k in ("seconds", "dynamic", "markers", "offset_removed_ms")})
    os.makedirs(os.path.dirname(out), exist_ok=True)
    pickle.dump({"key": key, "r": r, "s": s, "beats": P.beats}, open(out, "wb"))
    return algo, tid, r, s


def stage_score(truths, dirs, jobs_n):
    mstamp = max(os.path.getmtime(os.path.join(HERE, f)) for f in ("metrics.py", "blcommon.py"))
    jobs = []
    for algo in list(dirs) + list(ORACLES):
        for tid, T in truths.items():
            p = None if algo in ORACLES else os.path.join(dirs[algo], tid + ".json")
            if p and not os.path.exists(p):
                continue
            key = (os.path.getmtime(p) if p else 0, os.path.getmtime(T.src), mstamp)
            jobs.append((algo, tid, p, T.src, key))
    res, ser = {}, {}
    import multiprocessing as mp
    with mp.get_context("fork").Pool(jobs_n) as pool:
        for algo, tid, r, s in pool.imap_unordered(_score_one, jobs, chunksize=4):
            res.setdefault(algo, {})[tid] = r
            ser.setdefault(algo, {})[tid] = s
    return res, ser


def load_beats(algo, tid):
    return pickle.load(open(os.path.join(SCORES, algo, tid + ".pkl"), "rb"))["beats"]


def stage_sync(truths, res, partners_k=4, overlap=120.0):
    """Every track as the master deck against up to `partners_k` partners within ±12 % tempo (seeded)."""
    ids = sorted(truths)
    pairs = []
    for x in ids:
        cand = [y for y in ids if y != x and truths[y].group[:5] == truths[x].group[:5] and 0.88 <= truths[y].bpm / truths[x].bpm <= 1.12]
        cand.sort(key=lambda y: hashlib.md5((x + "|" + y).encode()).hexdigest())
        pairs += [(x, y) for y in cand[:partners_k]]
    out = {}
    for algo, per in res.items():
        beats = {tid: load_beats(algo, tid) for tid in per}
        for mode in ("lock", "oneshot"):
            for x, y in pairs:
                if x in beats and y in beats:
                    f = M.sync_flam(truths[x], beats[x], truths[y], beats[y], overlap, mode)
                    if len(f):
                        out.setdefault(algo, {}).setdefault(mode, {})[(x, y)] = f
    return out, pairs


# ------------------------------------------------------------------ report

def fmt(v, d=2, pc=False):
    if v is None or (isinstance(v, float) and np.isnan(v)):
        return "–"
    if pc:
        return f"{100 * v:.0f}"
    return f"{v:.{d}f}"


def agg(rows, key, f=np.mean):
    v = [r[key] for r in rows if key in r and r[key] is not None and not (isinstance(r[key], float) and np.isnan(r[key]))]
    return float(f(v)) if v else float("nan")


def sync_summary(sync, algo, mode, group, truths):
    fl = [np.abs(f) for (x, y), f in sync.get(algo, {}).get(mode, {}).items() if truths[x].group[:5] == group[:5]]
    if not fl:
        return None
    allf = np.concatenate(fl)
    return {"pairs": len(fl), "med": float(np.median(allf)), "p95": float(np.percentile(allf, 95)), "max": float(allf.max()),
            "le1": float((allf <= 1).mean()), "le2": float((allf <= 2).mean()), "le5": float((allf <= 5).mean()), "le10": float((allf <= 10).mean()),
            "clean": float(np.mean([np.percentile(f, 95) <= 5 for f in fl])), "wreck": float(np.mean([np.median(f) > 20 for f in fl]))}


def table(headers, rows):
    s = "| " + " | ".join(headers) + " |\n|" + "|".join("---" if i == 0 else "--:" for i in range(len(headers))) + "|\n"
    return s + "".join("| " + " | ".join(r) + " |\n" for r in rows)


def report(truths, res, sync, pairs, elapsed):
    L = []
    L.append("# Beat lab leaderboard\n")
    L.append(f"Generated {time.strftime('%Y-%m-%d %H:%M')} by `beatlab/eval/run.sh` ({elapsed:.0f} s). "
             f"{len(truths)} tracks: {sum(t.group == 'real' for t in truths.values())} real, {sum(t.kind == 'synthetic' for t in truths.values())} synthetic "
             f"(Lab A `s*`, Lab C `syn_*`). All times are on the `summit_codec` decode timeline (what the engine plays); "
             "every algorithm was fed that PCM, so no decoder priming or encoder delay is in these numbers.\n")
    L.append("How to read it:\n\n"
             "- **Error** = grid line − truth beat, in ms, at each truth beat (the onset start of the drum hit where Lab A trusts it, else the smooth pulse). "
             "`hit` = share of truth beats with a grid line within ¼ beat. `bias` = median signed error (a convention offset if it is the same on every track; "
             "`±` is its spread across tracks, which is what turns into flam). `med / p95 / p99 / max` = absolute error over hit beats, median of the per-track values (max: worst track). "
             "`≤x ms` = share of **all** truth beats within x ms (misses count against).\n"
             "- **wander** = p95 of how far the 16-beat rolling median error strays from the track's bias (drift in and out), ms.\n"
             "- **level** = tracks where the grid is at the right metrical level and phase / all; the rest are listed under failure cases (double, half, offbeat, lost…).\n"
             "- **two-deck sync** = each track as master against up to 4 partners within ±12 % tempo, both grids from the same algorithm, 2-minute overlap; "
             "the flam is the distance between the two tracks' true kicks as heard. `lock`: continuous beat sync on the grids. `one-shot`: tempo matched and beats aligned once at the mix-in, then left alone. "
             "`clean` = share of pairs whose p95 flam ≤ 5 ms; `wreck` = share whose median flam > 20 ms.\n"
             "- `oracle_onset` = the truth itself; `oracle_pulse` = the smooth truth pulse (a perfect smooth grid: its error is the drummer's microtiming); "
             "`oracle_const` = the best possible single-tempo grid (the ceiling for any static grid).\n"
             "- F, CMLt, AMLt: the literature's metrics (mir_eval, ±70 ms / ±17.5 %), for comparison; they saturate long before a grid is DJ-usable.\n")
    algos = sorted(res)
    summary = {}
    for group, title in (("real", "Real tracks"), ("synth", "Synthetic tracks (exact truth)")):
        ids = [i for i, t in truths.items() if t.group[:5] == group[:5]]
        if not ids:
            continue
        rows = []
        for a in algos:
            rr = [res[a][i] for i in ids if i in res[a]]
            if not rr:
                continue
            lv = sum(r.get("level") == "ok" for r in rr)
            bias = [r[""+"bias"] for r in rr if "bias" in r]
            sl, so = sync_summary(sync, a, "lock", group, truths), sync_summary(sync, a, "oneshot", group, truths)
            row = dict(algo=a, n=len(rr), lv=lv, F=agg(rr, "F"), CMLt=agg(rr, "CMLt"), AMLt=agg(rr, "AMLt"), hit=agg(rr, "hit"),
                       bias=float(np.median(bias)) if bias else float("nan"), bias_sd=float(np.std(bias)) if bias else float("nan"),
                       med=agg(rr, "med", np.median), p95=agg(rr, "p95", np.median), p99=agg(rr, "p99", np.median), mx=agg(rr, "max", np.max),
                       le05=agg(rr, "le0.5"), le1=agg(rr, "le1"), le2=agg(rr, "le2"), le5=agg(rr, "le5"), jle1=agg(rr, "jle1"),
                       pu_med=agg(rr, "pu_med", np.median), wander=agg(rr, "drift_wander", np.median), db=agg(rr, "db_f"),
                       tempo=agg(rr, "tempo_med_pct", np.median), tempo95=agg(rr, "tempo_p95_pct", np.median), secs=agg(rr, "seconds", np.median), sl=sl, so=so)
            rows.append(row)
        rows.sort(key=lambda r: (-(r["le1"] if not np.isnan(r["le1"]) else -1), r["med"] if not np.isnan(r["med"]) else 1e9))
        summary[group] = rows
        L.append(f"\n## {title}: {len(ids)} tracks\n")
        L.append("### Per-beat phase error (ms)\n")
        L.append(table(["algorithm", "n", "level ok", "hit %", "bias ± sd", "med", "p95", "p99", "max", "≤0.5 ms %", "≤1 ms %", "≤2 ms %", "≤5 ms %", "≤1 ms % (bias removed)", "wander"],
                       [[r["algo"], str(r["n"]), f"{r['lv']}/{r['n']}", fmt(r["hit"], pc=True), f"{fmt(r['bias'])} ± {fmt(r['bias_sd'])}", fmt(r["med"]), fmt(r["p95"]), fmt(r["p99"]), fmt(r["mx"], 1),
                         fmt(r["le05"], pc=True), fmt(r["le1"], pc=True), fmt(r["le2"], pc=True), fmt(r["le5"], pc=True), fmt(r["jle1"], pc=True), fmt(r["wander"])] for r in rows]))
        L.append("\n### Two-deck sync: kick flam over a 2-minute overlap (ms)\n")
        L.append(table(["algorithm", "pairs", "lock med", "lock p95", "lock max", "≤1 ms %", "≤2 ms %", "≤5 ms %", "≤10 ms %", "clean pairs %", "wreck pairs %", "one-shot med", "one-shot p95"],
                       [[r["algo"], str(r["sl"]["pairs"]), fmt(r["sl"]["med"]), fmt(r["sl"]["p95"]), fmt(r["sl"]["max"], 1), fmt(r["sl"]["le1"], pc=True), fmt(r["sl"]["le2"], pc=True),
                         fmt(r["sl"]["le5"], pc=True), fmt(r["sl"]["le10"], pc=True), fmt(r["sl"]["clean"], pc=True), fmt(r["sl"]["wreck"], pc=True),
                         fmt(r["so"]["med"]) if r["so"] else "–", fmt(r["so"]["p95"]) if r["so"] else "–"]
                        for r in sorted([r for r in rows if r["sl"]], key=lambda r: r["sl"]["p95"])]))
        L.append("\n### Literature metrics, downbeats, tempo\n")
        L.append(table(["algorithm", "F", "CMLt", "AMLt", "downbeat F", "tempo curve err % (med)", "(p95)", "med err vs pulse (ms)", "s / track"],
                       [[r["algo"], fmt(r["F"], 3), fmt(r["CMLt"], 3), fmt(r["AMLt"], 3), fmt(r["db"], 2), fmt(r["tempo"], 3), fmt(r["tempo95"], 2), fmt(r["pu_med"]), fmt(r["secs"], 1)] for r in rows]))
    # per-track matrix
    show = [a for a in algos if a not in ("oracle_onset",)]
    L.append("\n## Per track: median |error| ms / share of beats ≤ 1 ms (metrical level if not ok)\n")
    hdr = ["track", "bpm"] + show
    rows = []
    for tid in sorted(truths, key=lambda i: (truths[i].group, i)):
        row = [tid, f"{truths[tid].bpm:.1f}"]
        for a in show:
            r = res[a].get(tid)
            if not r:
                row.append("")
            elif r.get("level") not in ("ok",):
                row.append(f"**{r.get('level')}**")
            else:
                row.append(f"{fmt(r.get('med'))} / {fmt(r.get('le1'), pc=True)}")
        rows.append(row)
    L.append(table(hdr, rows))
    # failure cases
    L.append("\n## Failure cases\n")
    for a in algos:
        if a in ORACLES:
            continue
        bad = []
        for tid, r in sorted(res[a].items()):
            if tid not in truths:
                continue
            why = []
            if r.get("level") != "ok":
                why.append(f"level **{r.get('level')}**")
            else:
                if r.get("hit", 1) < 0.9:
                    why.append(f"hit {100 * r['hit']:.0f} %")
                if r.get("p95", 0) > 10:
                    why.append(f"p95 {r['p95']:.1f} ms")
                if abs(r.get("bias", 0)) > 5:
                    why.append(f"bias {r['bias']:+.1f} ms")
                if r.get("drift_span", 0) > 10:
                    why.append(f"drifts over {r['drift_span']:.1f} ms")
            if why:
                bad.append(f"`{tid}` ({', '.join(why)})")
        L.append(f"- **{a}**: " + ("; ".join(bad) if bad else "none") + "\n")
    L.append("\n## Tracks\n")
    L.append(table(["id", "group", "bpm", "beats", "trusted onsets", "what"], [[t.id, t.group, f"{t.bpm:.2f}", str(len(t.pulse)), f"{int((~np.isnan(t.onset)).sum())} ({t.ref_is})", (t.title if t.kind == "real" else "") + " " + t.note.replace("\n", " ").replace("|", "/")[:160]] for t in sorted(truths.values(), key=lambda t: (t.group, t.id))]))
    open(os.path.join(HERE, "RESULTS.md"), "w").write("".join(L))
    json.dump({"summary": summary, "tracks": {a: res[a] for a in algos}}, open(os.path.join(C.CACHE, "results.json"), "w"), default=lambda o: None)
    return summary


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--algos", default="", help="only these (comma separated); oracles always included")
    ap.add_argument("--only", default="", help="only tracks whose id contains one of these (comma separated)")
    ap.add_argument("--no-baselines", action="store_true")
    ap.add_argument("--no-plots", action="store_true")
    ap.add_argument("--force-prep", action="store_true")
    ap.add_argument("--jobs", type=int, default=min(4, max(1, (os.cpu_count() or 4) - 2)), help="worker processes (AGENT_RULES Resources: at most 4)")
    a = ap.parse_args()
    t0 = time.time()
    only_algos = [x for x in a.algos.split(",") if x]
    truths = C.load_truths([x for x in a.only.split(",") if x] or None)
    log(f"[truth] {len(truths)} tracks")
    stage_prep(truths, a.force_prep)
    stage_rekordbox(truths)
    if not a.no_baselines:
        ids = os.path.join(C.CACHE, "ids.txt")
        open(ids, "w").write("\n".join(truths))
        cmd = [sys.executable, os.path.join(HERE, "baselines.py"), "--ids", ids, "--jobs", str(a.jobs)]
        if only_algos:
            import baselines
            sel = [x for x in only_algos if x in baselines.ALGOS]
            cmd += ["--algos", ",".join(sel)] if sel else []
            if not sel:
                cmd = None
        if cmd:
            subprocess.run(cmd, cwd=HERE)
    stage_candidates(truths, only_algos)
    dirs = C.pred_dirs()
    if only_algos:
        dirs = {k: v for k, v in dirs.items() if k in only_algos}
    t1 = time.time()
    res, ser = stage_score(truths, dirs, a.jobs)
    sync, pairs = stage_sync(truths, res)
    summary = report(truths, res, sync, pairs, time.time() - t0)
    log(f"[score] {sum(len(v) for v in res.values())} (algo, track) scores + {len(pairs)} sync pairs in {time.time() - t1:.1f}s")
    if not a.no_plots:
        import plots
        plots.render(truths, res, ser, sync, summary)
    for g, rows in summary.items():
        log(f"\n{g}: algorithm, level ok, med |e| ms, p95, ≤1 ms %, sync-lock p95 ms")
        for r in rows:
            log(f"  {r['algo']:24s} {r['lv']:2d}/{r['n']:<2d} {fmt(r['med']):>7s} {fmt(r['p95']):>7s} {fmt(r['le1'], pc=True):>4s} {fmt(r['sl']['p95']) if r['sl'] else '–':>8s}")
    log(f"\nRESULTS.md written ({time.time() - t0:.1f}s total)")


if __name__ == "__main__":
    main()
