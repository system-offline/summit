"""Bar-phase evaluation of the Rust SBT (`summit_analysis::sbt`, fused downbeats) with Lab C's metric.

    sbt_parity DIR --raw            -> DIR/<id>.rsraw.json   (fused bar phase, the default)
    python dbfuse_eval.py put DIR sbt_rs            # -> pred/sbt_rs/<id>.json for the harness
    sbt_parity DIR --raw --no-fuse  -> the prototype's neural-only bar phase
    python dbfuse_eval.py put DIR sbt_rs_nofuse
    python dbfuse_eval.py cmp sbt_rs_nofuse sbt_rs  # per track: downbeat F / bar-position accuracy

`cmp` uses the harness's own functions (eval/metrics.py `fast_f`, ±70 ms; eval/blcommon.py truth). It
also prints, per track, how much of the truth's bar positions is known, in how many runs of constant
phase they come (rekordbox's bar line on a constant grid slips through a live track: many runs = the
labels are not one bar phase), and the best F any single phase on these beats could get (`ceil`).
Run with eval/.venv/bin/python. Reads only; writes pred/<name>/.
"""
import glob, json, os, sys
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "eval"))


def put(d, name):
    out = os.path.join(HERE, "pred", name)
    os.makedirs(out, exist_ok=True)
    n = 0
    for f in sorted(glob.glob(os.path.join(d, "*.rsraw.json"))):
        r = json.load(open(f))
        id_ = os.path.basename(f)[: -len(".rsraw.json")]
        p = {k: r.get(k) for k in ("beats", "beat_in_bar", "downbeats", "klass", "beats_per_bar", "bar_phase") if r.get(k) is not None}
        json.dump(p, open(os.path.join(out, id_ + ".json"), "w"))
        n += 1
    print(f"{n} predictions -> {out}")


def cmp(a, b):
    import blcommon as C, metrics as M
    Ts = C.load_truths()
    tot = {}
    print(f"{'id':21s} {'known':>5s} {'runs':>4s} {'ceil':>5s} | F {a:>13s} {b:>8s} | acc {a:>13s} {b:>8s} | note")
    for id_, T in sorted(Ts.items(), key=lambda kv: (kv[1].kind != "real", kv[0])):
        pa, pb = (os.path.join(HERE, "pred", n, id_ + ".json") for n in (a, b))
        if not (os.path.exists(pa) and os.path.exists(pb)):
            continue
        known = T.bar_pos > 0
        if not (known.any() and (T.bar_pos == 1).any()):
            print(f"{id_:21s} {known.mean():5.2f}  (no bar positions in the truth: not scored)")
            continue
        td = T.pulse[T.bar_pos == 1]
        k = np.where(known)[0]
        runs = 1 + int((np.diff((T.bar_pos[k] - 1 - k) % T.bpb) != 0).sum())
        row = []
        for path in (pa, pb):
            P = C.load_pred(path)
            j = M.nearest(P.beats, T.pulse)
            ok = (np.abs(P.beats[j] - T.pulse) <= 0.07) & known
            row.append((M.fast_f(td, P.downbeats), float((P.in_bar[j][ok] == T.bar_pos[ok]).mean()) if ok.any() else float("nan"), P))
        P = row[1][2]
        bpb = int(P.meta.get("beats_per_bar") or 4)
        ceil = max(M.fast_f(td, P.beats[(np.arange(len(P.beats)) - q) % bpb == 0]) for q in range(bpb))
        (fa, aa, _), (fb, ab, _) = row
        note = "worse" if fb < fa - 0.02 else "better" if fb > fa + 0.02 else ""
        bp = P.meta.get("bar_phase")
        if bp:
            note += f" [{bp['by']} {bp['votes']}; own phase: {sum(s['accepted'] for s in bp['stretches'])}/{len(bp['stretches'])} stretches]"
        g = "real" if T.kind == "real" else "synthetic"
        tot.setdefault(g, []).append((fa, fb, ceil))
        print(f"{id_:21s} {known.mean():5.2f} {runs:4d} {ceil:5.2f} | {fa:15.2f} {fb:8.2f} | {aa:17.2f} {ab:8.2f} | {note}")
    for g, v in tot.items():
        v = np.array(v)
        print(f"{g}: {len(v)} tracks, mean downbeat F {a} {v[:, 0].mean():.3f} -> {b} {v[:, 1].mean():.3f} (single-phase ceiling {v[:, 2].mean():.3f})")


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "put":
        put(sys.argv[2], sys.argv[3])
    elif len(sys.argv) == 4 and sys.argv[1] == "cmp":
        cmp(sys.argv[2], sys.argv[3])
    else:
        sys.exit(__doc__)
