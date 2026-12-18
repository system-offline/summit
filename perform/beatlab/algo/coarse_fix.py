"""Coarse-beat conditioning: make the neural tracker's beats self-consistent before the fine stage.

The coarse tracker (Beat This!) is right about *where the pulse is* almost everywhere, but on hard
tracks it contradicts itself along the track:
  * it changes metrical level (half / double tempo) for a section,
  * it loses lock in intros and breakdowns (irregular beats),
  * it hops by half a beat between sections.
Each of those wrecks two-deck sync. This stage finds the regular chains of coarse beats, brings
all chains to one metrical level and one beat phase, and replaces the unlocked stretches between
two chains that agree in tempo by beats carried across from those chains. Real tempo changes
(a chain at an unrelated tempo) and free-time tracks (few chains) are left alone.

    cb2, cdb2, info = condition(x, sr, cb, cdb)
"""
import numpy as np
import scipy.signal as sg
from scipy.ndimage import median_filter

C = dict(
    reg_tol=0.12,       # an interval is regular when within this of the local median interval
    step_tol=0.25,      # consecutive intervals further apart than this break a chain
    min_chain=8,        # beats
    oct_tol=0.06,       # chain tempo ratio counts as 1, 2 or 1/2 within this
    keep_foreign=8,    # a chain at an unrelated tempo this long is a real tempo change
    min_cover=0.5,      # chains must cover this share of the coarse beats, else do nothing
    phase_gap=24,       # beats: compare the phase of two chains only across gaps up to this
    shift_gap=0,        # beats: a half-beat hop is only believed across a gap this short
    half_tol=0.2,       # gap remainder within 0.5 +- this (in beats) = half-beat conflict
    fill_tol=0.10,      # bridged interval may differ from the chain period by this
)


def _env_lo(x, sr):
    dec = max(1, int(sr // 4000))
    lo = np.abs(sg.sosfiltfilt(sg.butter(2, [30.0, 180.0], "bp", fs=sr, output="sos"), x)[::dec])
    srl = sr / dec
    n = int(0.02 * srl) | 1
    c = np.cumsum(np.concatenate([[0.0], lo.astype(np.float64)]))
    idx = np.arange(len(lo)); h = n // 2
    a = np.clip(idx - h, 0, len(lo)); z = np.clip(idx + h + 1, 0, len(lo))
    return (c[z] - c[a]) / (z - a), srl


def _rise(env, srl, times):
    """Low-band attack strength at each time: envelope rise from 40 ms before to 60 ms after."""
    out = np.zeros(len(times))
    for k, t in enumerate(times):
        i = int(t * srl); a = max(0, i - int(0.04 * srl)); z = min(len(env) - 1, i + int(0.06 * srl))
        if 0 <= a < i < z:
            out[k] = max(env[i:z].max() - env[a:i + 1].min(), 0.0)
    return out


def _chains(cb):
    ibi = np.diff(cb)
    med = median_filter(ibi, size=9, mode="nearest")
    reg = np.abs(ibi / med - 1.0) < C["reg_tol"]
    out = []
    i = 0
    n = len(ibi)
    while i < n:
        if not reg[i]:
            i += 1; continue
        j = i
        while j + 1 < n and reg[j + 1] and abs(ibi[j + 1] / ibi[j] - 1.0) < C["step_tol"]:
            j += 1
        if j - i + 2 >= C["min_chain"]:
            out.append((i, j + 1))            # beat indices, inclusive
        i = j + 1
    return out


def _ratio_class(r):
    """1, 2 or 0.5 when r is within tolerance of it, else None."""
    for m in (1.0, 2.0, 0.5):
        if abs(r / m - 1.0) < C["oct_tol"]:
            return m
    return None


def _shift_half(b):
    """The same chain half a beat later (midpoints, plus one extrapolated at the end)."""
    mid = 0.5 * (b[:-1] + b[1:])
    return np.concatenate([mid, [b[-1] + 0.5 * (b[-1] - b[-2])]])


def condition(x, sr, cb, cdb):
    cb = np.asarray(cb, float); cdb = np.asarray(cdb, float)
    info = dict(changed=False, chains=0, doubled=0, halved=0, shifted=0, bridged=0, dropped=0, cover=0.0)
    if len(cb) < 2 * C["min_chain"]:
        return cb, cdb, info
    ch = _chains(cb)
    info["chains"] = len(ch)
    cover = sum(b - a + 1 for a, b in ch) / len(cb)
    info["cover"] = round(cover, 3)
    if not ch or cover < C["min_cover"]:
        return cb, cdb, info
    per = np.array([np.median(np.diff(cb[a:b + 1])) for a, b in ch])
    dur = np.array([cb[b] - cb[a] for a, b in ch])
    # reference level: the chain period whose octave family covers the most time; inside the
    # family, the level that itself covers the most time
    fam_w = [sum(dur[j] for j in range(len(ch)) if _ratio_class(per[j] / per[i])) for i in range(len(ch))]
    i0 = int(np.argmax(fam_w))
    fam = [j for j in range(len(ch)) if _ratio_class(per[j] / per[i0])]
    lvl = {}
    for j in fam:
        m = _ratio_class(per[j] / per[i0])
        lvl[m] = lvl.get(m, 0.0) + dur[j]
    m_ref = max(lvl, key=lvl.get)
    p_ref = float(np.median([per[j] for j in fam if _ratio_class(per[j] / per[i0]) == m_ref]))

    env, srl = _env_lo(x, sr)
    dbv = np.zeros(len(cb))
    for d_ in cdb:
        dbv[int(np.argmin(np.abs(cb - d_)))] += 1.0

    # --- every chain to the reference level
    items = []                                # dict(b=beats, fam=bool, a=, z= original index range)
    for j, (a, z) in enumerate(ch):
        b = cb[a:z + 1].copy()
        m = _ratio_class(per[j] / p_ref)
        if m is None:
            if z - a + 1 >= C["keep_foreign"]:
                items.append(dict(b=b, fam=False, a=a, z=z))
            else:
                info["dropped"] += 1
            continue
        if m == 2.0:                          # half tempo: add the midpoints
            nb = np.empty(2 * len(b) - 1); nb[0::2] = b; nb[1::2] = 0.5 * (b[:-1] + b[1:]); b = nb
            info["doubled"] += 1
        elif m == 0.5:                        # double tempo: keep one parity
            par = None
            if items and items[-1]["fam"]:
                pb = items[-1]["b"]
                g = (b[0] - pb[-1]) / p_ref
                if g < C["phase_gap"]:
                    f0 = abs(g - round(g)); f1 = abs((b[1] - pb[-1]) / p_ref - round((b[1] - pb[-1]) / p_ref))
                    if abs(f0 - f1) > 0.2:
                        par = 0 if f0 < f1 else 1
            if par is None:
                e = _rise(env, srl, b)
                e = e / (np.median(e[e > 0]) + 1e-12) if (e > 0).any() else e
                sc = e + 0.5 * dbv[a:z + 1]
                par = int(sc[1::2].sum() > sc[0::2].sum())
            b = b[par::2]
            info["halved"] += 1
        if len(b) >= 4:
            items.append(dict(b=b, fam=True, a=a, z=z))
    if not items:
        return cb, cdb, info

    # --- one beat phase: chains that sit half a beat apart across a short gap contradict each
    # other; the side whose beats carry the low-band attacks wins
    lab = [0] * len(items); grp = [0] * len(items)
    for k in range(1, len(items)):
        A, B = items[k - 1], items[k]
        grp[k] = grp[k - 1]; lab[k] = lab[k - 1]
        if not (A["fam"] and B["fam"]):
            grp[k] = grp[k - 1] + 1; lab[k] = 0; continue
        p = 0.5 * (np.median(np.diff(A["b"][-8:])) + np.median(np.diff(B["b"][:8])))
        g = (B["b"][0] - A["b"][-1]) / p
        if g > C["shift_gap"]:
            grp[k] = grp[k - 1] + 1; lab[k] = 0; continue
        if abs(abs(g - round(g)) - 0.5) < C["half_tol"]:
            lab[k] = 1 - lab[k - 1]
    for g_ in sorted(set(grp)):
        ks = [k for k in range(len(items)) if grp[k] == g_]
        if len({lab[k] for k in ks}) < 2:
            continue
        s = [0.0, 0.0]
        for k in ks:
            b = items[k]["b"]
            s[lab[k]] += float((_rise(env, srl, b) - _rise(env, srl, _shift_half(b))).sum())
        lose = 1 if s[0] >= s[1] else 0
        for k in ks:
            if lab[k] == lose:
                items[k]["b"] = _shift_half(items[k]["b"]); info["shifted"] += 1

    # --- assemble: chains, bridges between chains that agree, the original beats elsewhere
    out = []
    def orig(lo_t, hi_t):
        return cb[(cb > lo_t) & (cb < hi_t)]
    first = items[0]
    if first["fam"]:
        p = float(np.median(np.diff(first["b"][:8])))
        t = first["b"][0] - p
        head = []
        while t > cb[0] - 0.5 * p and t > 0:
            head.append(t); t -= p
        out.append(np.array(head[::-1]))
    else:
        out.append(orig(-1.0, first["b"][0] - 1e-6))
    for k, it in enumerate(items):
        out.append(it["b"])
        if k + 1 == len(items):
            break
        nx = items[k + 1]
        g = nx["b"][0] - it["b"][-1]
        pa = float(np.median(np.diff(it["b"][-8:]))); pb = float(np.median(np.diff(nx["b"][:8])))
        p = 0.5 * (pa + pb)
        n = int(round(g / p))
        if it["fam"] and nx["fam"] and abs(pa / pb - 1.0) < C["oct_tol"] and n >= 1 and abs(g / n / p - 1.0) < C["fill_tol"]:
            if n > 1:
                out.append(it["b"][-1] + g * np.arange(1, n) / n); info["bridged"] += 1
        elif it["fam"] and nx["fam"] and abs(pa / pb - 1.0) < C["oct_tol"]:
            # the gap is not a whole number of beats: carry each side to the middle
            midt = it["b"][-1] + 0.5 * g
            fa = np.arange(it["b"][-1] + pa, midt - 0.25 * pa, pa)
            fb = np.arange(nx["b"][0] - pb, midt + 0.25 * pb, -pb)[::-1]
            out.append(fa); out.append(fb); info["bridged"] += 1
        else:
            out.append(orig(it["b"][-1] + 0.3 * pa, nx["b"][0] - 0.3 * pb))
    last = items[-1]
    if last["fam"]:
        p = float(np.median(np.diff(last["b"][-8:])))
        t = last["b"][-1] + p
        tail = []
        while t < cb[-1] + 0.5 * p:
            tail.append(t); t += p
        out.append(np.array(tail))
    else:
        out.append(orig(last["b"][-1] + 1e-6, 1e12))
    nb = np.sort(np.concatenate([np.asarray(o, float) for o in out if len(o)]))
    # no two beats closer than 0.6 of the local interval
    keep = np.ones(len(nb), bool)
    for i in range(1, len(nb)):
        if nb[i] - nb[i - 1] < 0.6 * p_ref and keep[i - 1]:
            keep[i] = False
    nb = nb[keep]
    # downbeats follow their beat
    nd = []
    for d_ in cdb:
        i = int(np.argmin(np.abs(nb - d_)))
        if abs(nb[i] - d_) < 0.3 * p_ref:
            nd.append(nb[i])
    nd = np.unique(np.array(nd))
    info["changed"] = bool(len(nb) != len(cb) or np.max(np.abs(nb - cb)) > 1e-9)
    info["p_ref"] = round(p_ref, 5)
    return nb, nd, info
