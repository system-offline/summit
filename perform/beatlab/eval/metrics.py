"""Beat-grid metrics. All times in seconds on the summit_codec decode timeline; errors in ms.
Signed error e = predicted - truth (positive: the grid line is late)."""
import numpy as np

MS = 1000.0
THRESH = (0.5, 1.0, 2.0, 5.0)


def nearest(ref, x):
    """Index into sorted `ref` of the element nearest each x."""
    if len(ref) == 0:
        return np.zeros(len(x), int)
    i = np.clip(np.searchsorted(ref, x), 1, max(1, len(ref) - 1))
    if len(ref) == 1:
        return np.zeros(len(x), int)
    return np.where(np.abs(x - ref[i - 1]) <= np.abs(ref[i] - x), i - 1, i)


def periods(t):
    return np.gradient(t) if len(t) > 2 else np.full(len(t), 0.5)


def fast_f(ref, est, tol=0.07):
    """F-measure with one-to-one matching inside ±tol (greedy in time order: exact for beat-like
    sequences whose spacing exceeds 2·tol)."""
    if len(ref) == 0 or len(est) == 0:
        return 0.0
    j = nearest(est, ref)
    ok = np.abs(est[j] - ref) <= tol
    hits = len(np.unique(j[ok]))
    p, r = hits / len(est), hits / len(ref)
    return 0.0 if hits == 0 else 2 * p * r / (p + r)


def variants(t):
    mid = (t[:-1] + t[1:]) / 2
    thirds = np.sort(np.concatenate([t, t[:-1] + np.diff(t) / 3, t[:-1] + 2 * np.diff(t) / 3]))
    return {
        "ok": t, "double": np.sort(np.concatenate([t, mid])), "half": t[::2], "half_odd": t[1::2], "offbeat": mid,
        "triple": thirds, "third": t[::3], "third_b": t[1::3], "third_c": t[2::3],
    }


LEVEL_FACTOR = {"ok": 1.0, "double": 2.0, "half": 0.5, "half_odd": 0.5, "offbeat": 1.0, "triple": 3.0, "third": 1 / 3, "third_b": 1 / 3, "third_c": 1 / 3}


def metrical(truth_beats, est):
    """Which metrical reading the estimate follows: ok | double | half | half_odd | offbeat | triple | third* | lost."""
    fs = {k: fast_f(v, est) for k, v in variants(truth_beats).items()}
    best = max(fs, key=fs.get)
    if fs["ok"] >= 0.9 * fs[best]:
        best = "ok"
    if fs[best] < 0.5:
        return "lost", fs
    return best, fs


def pct(a, q):
    return float(np.percentile(a, q)) if len(a) else float("nan")


def phase_stats(ref, est, per, prefix):
    """Per-beat signed error of the nearest grid line to each reference beat. A beat is 'hit' when a
    grid line is within ¼ beat. Fractions ≤ X ms are over ALL reference beats (misses count against)."""
    out = {}
    m = ~np.isnan(ref)
    ref, per = ref[m], per[m]
    n = len(ref)
    out[prefix + "n"] = int(n)
    if n == 0 or len(est) == 0:
        return out, np.array([]), np.array([]), m
    e = (est[nearest(est, ref)] - ref) * MS
    hit = np.abs(e) < 0.25 * per * MS
    eh = e[hit]
    out[prefix + "hit"] = float(hit.mean())
    if len(eh) == 0:
        return out, e, hit, m
    bias = float(np.median(eh))
    a = np.abs(eh)
    d = np.abs(eh - bias)
    out.update({
        prefix + "bias": bias, prefix + "med": pct(a, 50), prefix + "p95": pct(a, 95), prefix + "p99": pct(a, 99), prefix + "max": float(a.max()),
        prefix + "jit_med": pct(d, 50), prefix + "jit_p95": pct(d, 95), prefix + "rms": float(np.sqrt(np.mean(eh**2))),
    })
    for th in THRESH:
        out[f"{prefix}le{th:g}"] = float((np.abs(e) <= th).sum() / n)
        out[f"{prefix}jle{th:g}"] = float(((np.abs(e - bias) <= th) & hit).sum() / n)  # after removing the track's own bias
    return out, e, hit, m


def drift_stats(t, e, hit):
    """Slope of the error over the track (ms/min) and how far its 16-beat rolling median strays from
    the track bias (p95, ms): a grid that is right on average but slides in and out."""
    if hit.sum() < 32:
        return {}
    tt, ee = t[hit], e[hit]
    slope = float(np.polyfit(tt - tt.mean(), ee, 1)[0] * 60.0)
    k = 16
    roll = np.array([np.median(ee[max(0, i - k // 2): i + k // 2 + 1]) for i in range(len(ee))])
    return {"drift_slope": slope, "drift_wander": pct(np.abs(roll - np.median(ee)), 95), "drift_span": float(roll.max() - roll.min())}


def tempo_curve(t, k=4):
    """Local tempo (BPM) at each beat from the span of ±k/2 beats."""
    if len(t) <= k:
        return np.full(len(t), np.nan)
    out = np.full(len(t), np.nan)
    h = k // 2
    out[h:-h] = 60.0 * k / (t[k:] - t[:-k])
    out[:h] = out[h]
    out[-h:] = out[-h - 1]
    return out


def score(T, P):
    """All single-track metrics for truth T (blcommon.Truth) and prediction P (blcommon.Pred)."""
    est = P.beats
    r = {"n_truth": int(len(T.pulse)), "n_est": int(len(est))}
    if len(est) < 2:
        r["level"] = "none"
        return r, {}
    per = periods(T.pulse)
    level, fs = metrical(T.pulse, est)
    # a grid that merely slides through the beats (wrong tempo, or a constant grid on a moving tempo) can
    # score best against a doubled truth: only call it double/half/… when its tempo really is that multiple
    ratio = (60.0 / np.median(np.diff(est))) / T.bpm if T.bpm else 1.0
    if level not in ("ok", "lost") and abs(ratio / LEVEL_FACTOR[level] - 1) > 0.06:
        level = "lost"
    r["level"] = level
    r["f_fast"] = fs["ok"]
    # literature metrics (mir_eval, first 5 s trimmed as usual)
    try:
        import mir_eval
        rb, eb = mir_eval.beat.trim_beats(T.pulse), mir_eval.beat.trim_beats(est)
        r["F"] = float(mir_eval.beat.f_measure(rb, eb))
        c = mir_eval.beat.continuity(rb, eb)
        r["CMLc"], r["CMLt"], r["AMLc"], r["AMLt"] = map(float, c)
    except Exception as ex:  # noqa
        r["F"] = fs["ok"]
    so, e_on, hit_on, m_on = phase_stats(T.onset, est, per, "on_")
    sp, e_pu, hit_pu, m_pu = phase_stats(T.pulse, est, per, "pu_")
    sr_, e_ref, hit_ref, _ = phase_stats(T.ref, est, per, "")
    r.update(so); r.update(sp); r.update(sr_)
    if len(e_ref):
        r.update(drift_stats(T.refv, e_ref, hit_ref))
    # tempo curve, at the estimate's own metrical level
    fac = LEVEL_FACTOR.get(level, 1.0)
    tc_t = tempo_curve(T.pulse)
    tc_e = np.interp(T.pulse, est, tempo_curve(est)) / fac
    inside = (T.pulse >= est[0]) & (T.pulse <= est[-1]) & ~np.isnan(tc_t)
    if inside.sum() > 4:
        rel = np.abs(tc_e[inside] / tc_t[inside] - 1) * 100
        r["tempo_med_pct"], r["tempo_p95_pct"] = pct(rel, 50), pct(rel, 95)
    r["bpm_truth"] = float(T.bpm)
    r["bpm_est"] = float(60.0 / np.median(np.diff(est)))
    r["bpm_err"] = abs(r["bpm_est"] / fac - r["bpm_truth"])
    # downbeats
    known = T.bar_pos > 0
    if P.downbeats is not None and known.any() and (T.bar_pos == 1).any():
        td = T.pulse[T.bar_pos == 1]
        r["db_f"] = fast_f(td, P.downbeats)
        if P.in_bar is not None and len(e_pu):
            j = nearest(est, T.pulse)
            ok = hit_pu & known
            if ok.any():
                r["db_acc"] = float((P.in_bar[j][ok] == T.bar_pos[ok]).mean())
    series = {"t_ref": T.refv, "e_ref": e_ref, "hit_ref": hit_ref, "tempo_truth": tc_t, "tempo_est": tc_e * fac, "t_pulse": T.pulse}
    return r, series


# ---------------------------------------------------------------- two-deck sync simulation

def _start_index(grid, truth, frac, need):
    lo, hi = truth[0], truth[-1]
    s = min(lo + frac * (hi - lo), hi - need)
    s = max(s, lo, grid[0])
    return int(np.clip(np.searchsorted(grid, s), 0, len(grid) - 2))


def sync_flam(TX, gX, TY, gY, overlap=120.0, mode="lock"):
    """Deck X is the master, deck Y is synced to it using the two grids; returns the signed kick flam
    (ms) at every true X beat in the overlap: (true Y kick as heard) - (true X kick).

    lock:    beat sync as a DJ engine does it: Y is continuously warped so grid beat j0+k of Y plays on
             grid beat i0+k of X.
    oneshot: tempo sync + one phase alignment: Y's rate is set once from the two grids' tempo at the
             mix-in point and the beats are aligned once; nothing corrects it afterwards.
    """
    if len(gX) < 8 or len(gY) < 8:
        return np.array([])
    rx, ry = TX.refv, TY.refv
    if len(rx) < 8 or len(ry) < 8:
        return np.array([])
    i0 = _start_index(gX, rx, 0.30, overlap)
    j0 = _start_index(gY, ry, 0.20, overlap * TY.bpm / max(TX.bpm, 1e-6) if TX.bpm else overlap)
    x0 = gX[i0]
    if mode == "lock":
        u = np.interp(ry, gY, np.arange(len(gY)), left=np.nan, right=np.nan) - j0 + i0
        xm = np.interp(u, np.arange(len(gX)), gX, left=np.nan, right=np.nan)
    else:
        pX = np.median(np.diff(gX[i0:i0 + 17]))
        pY = np.median(np.diff(gY[j0:j0 + 17]))
        xm = x0 + (ry - gY[j0]) * pX / pY
    xm = xm[~np.isnan(xm)]
    if len(xm) < 4:
        return np.array([])
    tx = rx[(rx >= x0 - 1e-6) & (rx <= x0 + overlap) & (rx >= xm[0]) & (rx <= xm[-1])]
    if len(tx) < 4:
        return np.array([])
    f = (xm[nearest(xm, tx)] - tx) * MS
    # only where both decks really have a kick (real tracks: trusted onsets are sparse, so an X kick with no
    # Y kick within half a beat is a gap in the truth, not a flam)
    return f[np.abs(f) < 0.5 * np.median(np.diff(gX)) * MS] if TX.ref_is != "onset+pulse" or TY.ref_is != "onset+pulse" else f
