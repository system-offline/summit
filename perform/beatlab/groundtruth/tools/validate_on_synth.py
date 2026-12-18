#!/usr/bin/env python3
"""How precise is the annotator itself? Run it on the synthetic tracks (seeded with a deliberately
wrong grid: every beat 12 ms late plus a slow +-8 ms wobble) and compare with the analytic truth.

    python validate_on_synth.py SYNTH_WAV_DIR [PLOTDIR]
"""
import json, os, sys
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from annotate import annotate, Track

d = sys.argv[1]
plots = sys.argv[2] if len(sys.argv) > 2 else None
td = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "truth")
rows = []
for f in sorted(os.listdir(td)):
    if not f.startswith("s") or not f.endswith(".json"):
        continue
    tr = json.load(open(os.path.join(td, f)))
    if tr["kind"] != "synthetic" or "variant_of" in tr:
        continue
    pulse = np.array([b["pulse"] for b in tr["beats"]])
    seed = {"beats": list(pulse + 0.012 + 0.008 * np.sin(pulse / 7.0))}
    stem = os.path.join(os.environ.get("BL_STEMS", ""), tr["id"] + ".drums.wav")
    out, _ = annotate(Track(os.path.join(d, tr["id"] + ".wav"), stem if os.path.exists(stem) else None), seed, {}, plots, {"id": tr["id"] + "_val"})
    tb = {round(b["pulse"], 3): b for b in tr["beats"]}
    err, miss, extra, flagged_err, perr = [], 0, 0, [], []
    # match by index of nearest truth pulse
    for b in out["beats"]:
        j = int(np.argmin(np.abs(pulse - (b["dbg"]["seed"] - 0.012))))
        t = tr["beats"][j]
        perr.append((b["pulse"] - t["pulse"]) * 1000)
        if t["onset"] is None and b["onset"] is not None:
            extra += 1
        elif t["onset"] is not None and b["onset"] is None:
            miss += 1
        elif t["onset"] is not None:
            e = (b["onset"] - t["onset"]) * 1000
            (err if b["conf"] >= 0.8 and b["sigma_ms"] <= 0.3 else flagged_err).append(e)
    err, fe, perr = np.array(err), np.array(flagged_err), np.array(perr)
    q = lambda a: "-" if len(a) == 0 else f"med {np.median(a):+.3f} mad {1.4826*np.median(np.abs(a-np.median(a))):.3f} p95|e| {np.percentile(np.abs(a),95):.3f} max {np.abs(a).max():.3f}"
    print(f"{tr['id']:20s} trusted n={len(err):3d} {q(err)} | low-conf n={len(fe):3d} {q(fe)} | miss {miss} extra {extra} | pulse err {q(perr)}")
