"""Acceptance check of the Rust coarse conditioning and of the whole Rust pipeline from raw
coarse beats, after `sbt_parity DIR --raw`:

  <id>.rscoarse_fixed.json  vs  <id>.coarse.json + <id>.cfinfo.json   (coarse_fix.condition)
  <id>.rsraw.json           vs  <id>.py.json                          (sbt.analyze)

    python sbt_parity_check.py DIR        (exit status 1 when a track fails)
"""
import glob, json, os, sys

D = sys.argv[1]
bad = 0


def maxdiff(a, b):
    return max((abs(x - y) for x, y in zip(a, b)), default=0.0) if len(a) == len(b) else float("inf")


print(f"{'id':22s} {'beats rs/py':>11s} {'downb rs/py':>11s} {'max|d| s':>9s} info | {'klass rs/py':29s} {'n rs/py':>11s} {'markers':>9s} {'max|d| ms':>9s}")
for f in sorted(glob.glob(os.path.join(D, "*.rscoarse_fixed.json"))):
    id_ = os.path.basename(f)[: -len(".rscoarse_fixed.json")]
    ld = lambda ext: json.load(open(os.path.join(D, f"{id_}.{ext}.json")))
    rs, py, info = json.load(open(f)), ld("coarse"), ld("cfinfo")
    db, dd = maxdiff(rs["beats"], py["beats"]), maxdiff(rs["downbeats"], py["downbeats"])
    info_ok = rs["info"] == info
    ok1 = db < 1e-6 and dd < 1e-6 and info_ok
    a, b = ld("rsraw"), ld("py")
    d2 = maxdiff(a["beats"], b["beats"]) * 1000
    ok2 = a["klass"] == b["klass"] and len(a["markers"]) == len(b["markers"]) and len(a['beats']) == len(b['beats']) and d2 < 0.1
    bad += not (ok1 and ok2)
    print(f"{id_:22s} {len(rs['beats']):5d}/{len(py['beats']):5d} {len(rs['downbeats']):5d}/{len(py['downbeats']):5d} {max(db, dd):9.2e} {'same' if info_ok else 'DIFF'} | "
          f"{a['klass']:14s}/{b['klass']:14s} {len(a['beats']):5d}/{len(b['beats']):5d} {len(a['markers']):4d}/{len(b['markers']):4d} {d2:9.2e}  {'ok' if ok1 and ok2 else 'FAIL'}")
    if not info_ok:
        print("   rs", rs["info"], "\n   py", info)
print("failed:", bad)
sys.exit(1 if bad else 0)
