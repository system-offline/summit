"""Quick dev scoring against Lab C/A truths (not the official harness): signed error to truth ref."""
import json, sys, os, glob, time
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "eval"))
import sbt, blcommon
OLD_CACHE='/Users/wlauer/summit/perform/beatlab/eval/cache'
if not os.path.isdir(os.path.join(blcommon.CACHE,'synth')) and os.path.isdir(OLD_CACHE): blcommon.CACHE=OLD_CACHE

def score(t, beats):
    beats = np.asarray(beats)
    ref = t.ref
    j = np.clip(np.searchsorted(beats, ref), 1, len(beats) - 1)
    near = np.where(np.abs(beats[j - 1] - ref) < np.abs(beats[j] - ref), beats[j - 1], beats[j])
    e = (near - ref) * 1000
    ibi = np.median(np.diff(t.pulse)) * 1000
    ok = np.abs(e) < ibi / 4
    eo = e[ok]
    if len(eo) == 0: return dict(hit=0)
    med = np.median(eo)
    return dict(hit=round(ok.mean(), 3), bias=round(med, 3), mad=round(1.4826 * np.median(np.abs(eo - med)), 3),
                p99=round(np.percentile(np.abs(eo), 99), 3), mx=round(np.abs(eo).max(), 3), n=len(ref), nb=len(beats))

if __name__ == "__main__":
    only = sys.argv[1:] or None
    T = blcommon.load_truths(only)
    for id_, t in T.items():
        if not t.audio or not os.path.exists(t.audio):
            print(id_, "no audio", t.audio); continue
        t0 = time.time()
        try:
            r = sbt.analyze(t.audio, key=id_)
        except Exception as ex:
            import traceback; traceback.print_exc(); print(id_, "ERR", ex); continue
        dt = time.time() - t0
        os.makedirs(os.path.join(sbt.HERE, "pred", "sbt"), exist_ok=True)
        json.dump(r, open(os.path.join(sbt.HERE, "pred", "sbt", id_ + ".json"), "w"))
        s = score(t, r["beats"])
        db = ""
        if t.bar_pos.any() and len(r["downbeats"]):
            tdb = t.pulse[t.bar_pos == 1]
            d = np.array([np.min(np.abs(np.array(r["downbeats"]) - x)) for x in tdb])
            db = " db_ok %.2f" % (d < 0.07).mean()
        print(f"{id_:26s} {r['klass']:14s} bpm {r['bpm']:8.3f} (truth {t.bpm:8.3f}) mk {len(r['markers']):4d} {s}{db}  est_p99 {r.get('err_ms_p99')}  {dt:.1f}s  tm {r['templates']}")
