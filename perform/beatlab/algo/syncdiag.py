"""Per-pair two-deck sync flam (Lab C's metric) for one algorithm: which tracks wreck which pairs."""
import sys, os, json, hashlib, numpy as np
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "eval"))
import blcommon, metrics as M
import beateval as BE
algo = sys.argv[1] if len(sys.argv) > 1 else "sbt"
T = {k: v for k, v in blcommon.load_truths().items() if v.kind == "real"}
truths = T
ids = sorted(T)
def beats(tid):
    p = os.path.join(blcommon.pred_dirs()[algo], tid + ".json")
    return blcommon.load_pred(p).beats if os.path.exists(p) else None
B = {t: beats(t) for t in ids}
pairs = []
for x in ids:
    cand = [y for y in ids if y != x and 0.88 <= T[y].bpm / T[x].bpm <= 1.12]
    cand.sort(key=lambda y: hashlib.md5((x + "|" + y).encode()).hexdigest())
    pairs += [(x, y) for y in cand[:4]]
allf = []
per = {}
for x, y in pairs:
    if B[x] is None or B[y] is None: continue
    try:
        f = M.sync_flam(T[x], B[x], T[y], B[y], 120.0, "lock")
    except Exception as e:
        print("ERR", x, y, e); continue
    if len(f):
        a = np.abs(f); allf.append(a)
        print(f"{x:9s} <- {y:9s} n {len(f):4d} med {np.median(a):7.2f} p95 {np.percentile(a,95):7.2f}")
        for t in (x, y): per.setdefault(t, []).append(np.median(a))
cat = np.concatenate(allf)
print("ALL med %.2f p95 %.2f <=1ms %.0f%% <=5ms %.0f%% pairs %d wreck %.0f%%" % (np.median(cat), np.percentile(cat, 95), 100*(cat<=1).mean(), 100*(cat<=5).mean(), len(allf), 100*np.mean([np.median(a) > 20 for a in allf])))
print({t: round(float(np.median(v)), 1) for t, v in sorted(per.items())})
