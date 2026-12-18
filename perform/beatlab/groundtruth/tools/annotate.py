#!/usr/bin/env python3
"""Beat Lab A: semi-automatic, sample-precise beat annotation.

    python annotate.py WAV SEED.json OUT.json [--plots DIR] [--meta META.json] [--fix FIX.json]

WAV   decoded through summit_codec (tools/bl_decode), so times are the engine's timeline.
SEED  {"tempos": [[t, bpm, beat_in_bar], ...]} (rekordbox-style markers) or {"beats": [t, ...]}:
      a coarse grid that is right to within ~1/4 beat. It only says which events are beats; every
      time in the output is measured from the audio.
FIX   hand corrections after looking at the plots (see FIXES below).

Method (convention onset_start/1, see ../FORMAT.md):
  1. coarse: a free-running PLL over the seed picks, per beat, the drum onset nearest the predicted
     pulse (1 ms multi-band log-flux), and labels it kick / snare / other / none;
  2. fine A (CFD): 10 % constant-fraction crossing of the >1 kHz Hilbert envelope before the attack
     peak, linearly interpolated: an absolute, per-hit onset start;
  3. fine B (template): the hit is cross-correlated (broadband, parabolic sub-sample peak) with the
     median of all hits of its instrument; the template's own onset start comes from rule 2 on the
     template, where the background has averaged out;
  4. the two are compared: agree (< 1 ms) -> template time, small sigma; disagree -> flagged, and
     the better-supported one is used; nothing found -> onset = null, pulse only;
  5. pulse = robust local-linear smoothing of onset time against beat index (+-8 beats).
All filters are zero-phase. Nothing is written anywhere but OUT and --plots.
"""
import argparse
import json
import os
import sys
import wave

import numpy as np
from scipy import signal

# FIXES (json): {"shift_seed": seconds, "force_none": [beat i...], "force_onset": {"i": seconds},
#                "window_ms": 45, "sections": [...], "notes": "...", "drop_before": t, "drop_after": t,
#                "pulse_breaks": [beat i, ...]  (the pulse is fitted separately on each side)}


def read_wav(path):
    with open(path, "rb") as f:
        b = f.read()
    # minimal RIFF parser (float32 from bl_decode, or 16/24-bit PCM)
    assert b[:4] == b"RIFF" and b[8:12] == b"WAVE"
    p, fmt, data = 12, None, None
    while p + 8 <= len(b):
        cid, sz = b[p:p + 4], int.from_bytes(b[p + 4:p + 8], "little")
        if cid == b"fmt ":
            fmt = b[p + 8:p + 8 + sz]
        elif cid == b"data":
            data = b[p + 8:p + 8 + sz]
            break
        p += 8 + sz + (sz & 1)
    tag = int.from_bytes(fmt[0:2], "little")
    ch = int.from_bytes(fmt[2:4], "little")
    sr = int.from_bytes(fmt[4:8], "little")
    bits = int.from_bytes(fmt[14:16], "little")
    if tag == 3 and bits == 32:
        x = np.frombuffer(data, "<f4").astype(np.float64)
    elif bits == 16:
        x = np.frombuffer(data, "<i2").astype(np.float64) / 32768
    elif bits == 24:
        a = np.frombuffer(data, np.uint8).reshape(-1, 3).astype(np.int32)
        v = a[:, 0] | (a[:, 1] << 8) | (a[:, 2] << 16)
        v = np.where(v >= 1 << 23, v - (1 << 24), v)
        x = v.astype(np.float64) / (1 << 23)
    else:
        raise SystemExit(f"unsupported wav: tag {tag} bits {bits}")
    x = x.reshape(-1, ch)
    return x.mean(axis=1), sr


def seed_beats(seed, dur):
    if "beats" in seed:
        b = np.array(seed["beats"], float)
        return b, np.zeros(len(b), int)
    out, pos = [], []
    ts = seed["tempos"]
    for k, (t, bpm, bib) in enumerate(ts):
        p = 60.0 / bpm
        end = ts[k + 1][0] - 0.25 * p if k + 1 < len(ts) else dur
        n = 0
        if k == 0:  # extend back to the start
            back = int(t / p)
            for j in range(back, 0, -1):
                out.append(t - j * p)
                pos.append((bib - 1 - j) % 4 + 1)
        while t + n * p < end:
            out.append(t + n * p)
            pos.append((bib - 1 + n) % 4 + 1)
            n += 1
    return np.array(out), np.array(pos)


def sos_zero(x, sos):
    return signal.sosfiltfilt(sos, x)


def smooth(x, n):
    if n <= 1:
        return x
    w = np.hanning(n | 1)
    return np.convolve(x, w / w.sum(), "same")


def interp_cross(env, i0, i1, thr):
    """Last upward crossing of thr in env[i0:i1] (fractional index), or None."""
    seg = env[i0:i1]
    above = seg >= thr
    idx = np.nonzero(~above[:-1] & above[1:])[0]
    if len(idx) == 0:
        return None
    k = idx[-1]
    a, b = seg[k], seg[k + 1]
    return i0 + k + (thr - a) / (b - a + 1e-30)


class Track:
    def __init__(self, wav):
        self.x, self.sr = read_wav(wav)
        sr = self.sr
        self.dur = len(self.x) / sr
        nyq = sr / 2
        self.bb = sos_zero(self.x, signal.butter(2, 30 / nyq, "high", output="sos"))
        self.hi = sos_zero(self.x, signal.butter(4, 1000 / nyq, "high", output="sos"))
        self.lo = sos_zero(self.x, signal.butter(4, [30 / nyq, 200 / nyq], "band", output="sos"))
        self.mid = sos_zero(self.x, signal.butter(4, [200 / nyq, 1000 / nyq], "band", output="sos"))
        # Hilbert envelopes in blocks (a whole-track FFT is fine too, but this keeps memory flat)
        self.ehi = smooth(self._henv(self.hi), int(0.00025 * sr))
        self.ebb = smooth(self._henv(self.bb), int(0.001 * sr))
        # coarse 1 ms band energies -> log flux
        h = self.h = int(sr / 1000)
        n = len(self.x) // h

        def band_flux(v, sm):
            e = np.sqrt((v[: n * h] ** 2).reshape(n, h).mean(1))
            e = np.log(1e-5 + smooth(e, sm))
            d = np.maximum(0, e[2:] - e[:-2])
            return np.concatenate([[0], d, [0]]), e

        self.f_lo, self.l_lo = band_flux(self.lo, 5)
        self.f_mid, self.l_mid = band_flux(self.mid, 3)
        self.f_hi, self.l_hi = band_flux(self.hi, 3)
        self.flux = self.f_lo / (np.percentile(self.f_lo, 99) + 1e-9) + 0.5 * self.f_mid / (np.percentile(self.f_mid, 99) + 1e-9) \
            + self.f_hi / (np.percentile(self.f_hi, 99) + 1e-9)

    def _henv(self, v):
        n = len(v)
        N = 1 << 18
        out = np.empty(n)
        ov = 4096
        p = 0
        while p < n:
            a, b = max(0, p - ov), min(n, p + N + ov)
            e = np.abs(signal.hilbert(v[a:b]))
            q = min(n, p + N)
            out[p:q] = e[p - a:q - a]
            p = q
        return out

    # ---- fine A: constant-fraction discriminator
    def cfd(self, t_coarse, env=None, pre_ms=12.0, post_ms=8.0, frac=0.10):
        """Onset start near t_coarse (s). Returns (t, snr, slope_sigma_ms) or None.

        The attack peak is the first local maximum of the envelope after the steepest rise in the
        window that reaches >= 50 % of the window maximum (so a later, larger resonance is not
        taken for the attack). Baseline: median of the envelope 8..2 ms before the steepest rise."""
        sr = self.sr
        env = self.ehi if env is None else env
        c = int(round(t_coarse * sr))
        i0, i1 = max(0, c - int(pre_ms * sr / 1000)), min(len(env) - 2, c + int(post_ms * sr / 1000))
        if i1 - i0 < 32:
            return None
        seg = env[i0:i1]
        d = np.diff(seg)
        k = int(np.argmax(smooth(d, 5)))  # steepest rise
        b0, b1 = max(0, i0 + k - int(0.008 * sr)), max(1, i0 + k - int(0.002 * sr))
        base = np.median(env[b0:b1]) if b1 > b0 else 0.0
        noise = np.std(env[b0:b1]) + 1e-12 if b1 > b0 else 1e-12
        # attack peak: max within 4 ms after the steepest rise
        j1 = min(len(seg), k + int(0.004 * sr))
        pk_i = k + int(np.argmax(seg[k:j1]))
        peak = seg[pk_i]
        if peak - base <= 0:
            return None
        thr = base + frac * (peak - base)
        x = interp_cross(env, max(0, i0 + pk_i - int(0.006 * sr)), i0 + pk_i + 1, thr)
        if x is None:
            return None
        xi = int(x)
        slope = (env[min(xi + 2, len(env) - 1)] - env[max(xi - 1, 0)]) / 3.0  # per sample
        sig = (noise / max(slope, 1e-12)) / sr * 1000.0
        return x / sr, float((peak - base) / noise), float(sig), float(pk_i + i0) / sr

    def seg(self, t, a_ms, b_ms, v=None):
        v = self.bb if v is None else v
        c = int(round(t * self.sr))
        a, b = c + int(a_ms * self.sr / 1000), c + int(b_ms * self.sr / 1000)
        if a < 0 or b > len(v):
            return None
        return v[a:b], c / self.sr


def xcorr_lag(seg, tmpl, max_lag):
    """Lag (samples, fractional) of seg relative to tmpl maximising normalised correlation."""
    n = len(tmpl)
    best = []
    tn = tmpl - tmpl.mean()
    tnorm = np.sqrt((tn ** 2).sum()) + 1e-20
    lags = np.arange(-max_lag, max_lag + 1)
    r = np.empty(len(lags))
    for q, L in enumerate(lags):
        s = seg[max_lag + L: max_lag + L + n]
        s = s - s.mean()
        r[q] = (s * tn).sum() / (tnorm * (np.sqrt((s ** 2).sum()) + 1e-20))
    k = int(np.argmax(r))
    if 0 < k < len(r) - 1:
        a, b, c = r[k - 1], r[k], r[k + 1]
        off = 0.5 * (a - c) / (a - 2 * b + c + 1e-20)
    else:
        off = 0.0
    return lags[k] + off, float(r[k])


def robust_pulse(idx, t, all_idx, half=8, breaks=()):
    """Local-linear (tricube, bisquare IRLS) fit of t against beat index, evaluated at all_idx."""
    idx = np.asarray(idx, float)
    t = np.asarray(t, float)
    out = np.full(len(all_idx), np.nan)
    breaks = sorted(breaks)

    def side(i):
        return sum(1 for b in breaks if i >= b)

    sides = np.array([side(i) for i in idx])
    for q, i in enumerate(all_idx):
        m = sides == side(i)
        ii, tt = idx[m], t[m]
        if len(ii) < 3:
            continue
        d = np.abs(ii - i)
        # widen the window until it holds >= 8 points
        h = half
        while (d <= h).sum() < min(8, len(ii)) and h < 4096:
            h *= 2
        sel = d <= h
        x, y = ii[sel] - i, tt[sel]
        w = (1 - (np.abs(x) / (h + 1e-9)) ** 3).clip(0, 1) ** 3 + 1e-6
        rw = np.ones(len(x))
        for _ in range(4):
            W = w * rw
            A = np.stack([np.ones(len(x)), x], 1)
            try:
                coef = np.linalg.lstsq(A * W[:, None] ** 0.5, y * W ** 0.5, rcond=None)[0]
            except np.linalg.LinAlgError:
                break
            res = y - A @ coef
            s = 1.4826 * np.median(np.abs(res)) + 1e-5
            rw = (1 - (res / (6 * s)) ** 2).clip(0, 1) ** 2
        out[q] = coef[0]
    return out


def annotate(wav, seed, fix, plots=None, meta=None, verbose=True):
    T = Track(wav)
    sr = T.sr
    sb, spos = seed_beats(seed, T.dur)
    sb = sb + fix.get("shift_seed", 0.0)
    keep = (sb > max(0.03, fix.get("drop_before", 0.0))) & (sb < min(T.dur - 0.3, fix.get("drop_after", 1e9)))
    sb, spos = sb[keep], spos[keep]
    n = len(sb)
    win_ms = fix.get("window_ms", 45.0)
    force_none = set(fix.get("force_none", []))
    force_on = {int(k): v for k, v in fix.get("force_onset", {}).items()}

    # ---- 1. coarse pick per beat with a running offset from the seed (PLL on the residual)
    off = 0.0
    coarse = np.full(n, np.nan)
    sal = np.zeros(n)
    inst = ["none"] * n
    flux_thr = np.percentile(T.flux, 90)
    ibi_seed = np.diff(sb, append=sb[-1] + (sb[-1] - sb[-2]))
    for i in range(n):
        w = min(win_ms / 1000.0, 0.22 * ibi_seed[i])
        pred = sb[i] + off
        fr = sr / T.h  # coarse frames per second (not exactly 1000)
        a, b = int((pred - w) * fr), int((pred + w) * fr) + 1
        a, b = max(a, 1), min(b, len(T.flux) - 1)
        if b - a < 3:
            continue
        tt = (np.arange(a, b) + 0.5) / fr
        g = np.exp(-0.5 * ((tt - pred) / (0.6 * w)) ** 2)
        sc = T.flux[a:b] * g
        k = int(np.argmax(sc))
        sal[i] = T.flux[a + k]
        if T.flux[a + k] < flux_thr or i in force_none:
            continue
        coarse[i] = tt[k]
        lo, mid, hi = T.f_lo[a + k - 1:a + k + 2].max(), T.f_mid[a + k - 1:a + k + 2].max(), T.f_hi[a + k - 1:a + k + 2].max()
        lo_n, hi_n = lo / (np.percentile(T.f_lo, 99) + 1e-9), hi / (np.percentile(T.f_hi, 99) + 1e-9)
        mid_n = mid / (np.percentile(T.f_mid, 99) + 1e-9)
        inst[i] = "kick" if lo_n > 0.35 and lo_n >= 0.6 * mid_n else ("snare" if (mid_n > 0.3 and hi_n > 0.2) else "other")
        off += 0.25 * (tt[k] - pred)  # follow drift slowly
        off = float(np.clip(off, -0.5 * ibi_seed[i], 0.5 * ibi_seed[i]))

    # ---- 2. fine A (CFD)
    cfd_t = np.full(n, np.nan)
    cfd_snr = np.zeros(n)
    cfd_sig = np.full(n, np.nan)
    soft = np.zeros(n, bool)
    for i in range(n):
        if i in force_on:
            continue
        if np.isnan(coarse[i]):
            continue
        r = T.cfd(coarse[i])
        if r is None or r[1] < 8.0:
            r2 = T.cfd(coarse[i], env=T.ebb, pre_ms=15, post_ms=12)  # no click: broadband envelope
            if r2 is not None and r2[1] >= 4.0:
                r, soft[i] = r2, True
            else:
                r = None
        if r is not None:
            cfd_t[i], cfd_snr[i], cfd_sig[i] = r[0], r[1], r[2]

    # ---- 3. fine B (template per instrument)
    A_MS, B_MS, LAG_MS = -3.0, 22.0, 2.5
    max_lag = int(LAG_MS * sr / 1000)
    x_t = np.full(n, np.nan)
    rho = np.zeros(n)
    tmpl_info = {}
    for name in ("kick", "snare", "other"):
        ids = [i for i in range(n) if inst[i] == name and not np.isnan(cfd_t[i]) and not soft[i]]
        if len(ids) < 6:
            continue
        cur = {i: cfd_t[i] for i in ids}
        tmpl = None
        for it in range(3):
            segs = []
            for i in ids:
                s = T.seg(cur[i], A_MS, B_MS)
                if s is not None:
                    # fractional alignment is handled by the lag estimate; integer here
                    segs.append(s[0] / (np.sqrt((s[0] ** 2).mean()) + 1e-12))
            if len(segs) < 6:
                break
            tmpl = np.median(np.stack(segs), 0)
            for i in ids:
                c = int(round(cur[i] * sr))
                a = c + int(A_MS * sr / 1000) - max_lag
                b = c + int(B_MS * sr / 1000) + max_lag
                if a < 0 or b > len(T.bb):
                    continue
                L, r = xcorr_lag(T.bb[a:b], tmpl, max_lag)
                rho[i] = r
                x_t[i] = c / sr + L / sr  # time at which the template's reference (its index -A) sits
                if r > 0.5:
                    cur[i] = x_t[i]
        if tmpl is None:
            continue
        # template onset start: rule 2 on the template itself (its hi band), reference = index of t=0
        ref = -int(A_MS * sr / 1000)
        pad = np.concatenate([np.zeros(2048), tmpl * signal.windows.tukey(len(tmpl), 0.1), np.zeros(2048)])
        thi = signal.sosfiltfilt(signal.butter(4, 1000 / (sr / 2), "high", output="sos"), pad)
        tenv = smooth(np.abs(signal.hilbert(thi)), int(0.00025 * sr))
        k = int(np.argmax(smooth(np.diff(tenv[2048:2048 + ref + int(0.006 * sr)]), 5))) + 2048
        pk = k + int(np.argmax(tenv[k:k + int(0.004 * sr)]))
        base = np.median(tenv[max(2048, k - int(0.008 * sr)):max(2049, k - int(0.002 * sr) + 1)])
        thr = base + 0.10 * (tenv[pk] - base)
        xo = interp_cross(tenv, pk - int(0.006 * sr), pk + 1, thr)
        t_off = ((xo - 2048) - ref) / sr if xo is not None else 0.0
        tmpl_info[name] = {"n": len(ids), "template_onset_offset_ms": round(1000 * t_off, 4),
                           "median_rho": round(float(np.median([rho[i] for i in ids])), 3)}
        for i in ids:
            if not np.isnan(x_t[i]):
                x_t[i] += t_off

    # ---- 4. combine
    onset = np.full(n, np.nan)
    sigma = np.full(n, np.nan)
    conf = np.zeros(n)
    flags = [[] for _ in range(n)]
    for i in range(n):
        if i in force_on:
            onset[i], sigma[i], conf[i] = force_on[i], 0.1, 0.9
            flags[i].append("manual")
            if inst[i] == "none":
                inst[i] = "other"
            continue
        if np.isnan(cfd_t[i]):
            inst[i] = "none"
            continue
        have_x = not np.isnan(x_t[i]) and rho[i] >= 0.6
        if have_x:
            d = (x_t[i] - cfd_t[i]) * 1000
            if abs(d) <= 1.0:
                onset[i] = x_t[i]
                sigma[i] = float(np.clip(0.02 + 0.6 * (1 - rho[i]), 0.02, 0.5))
                conf[i] = float(np.clip(0.6 + 0.4 * rho[i], 0, 1))
            else:
                flags[i].append("disagree")
                # the template wins when the correlation is strong (the hit is the same sample)
                if rho[i] >= 0.85:
                    onset[i], sigma[i], conf[i] = x_t[i], 0.1, 0.8
                else:
                    onset[i], sigma[i], conf[i] = cfd_t[i], max(abs(d) / 2, 0.3), 0.5
        else:
            onset[i] = cfd_t[i]
            sigma[i] = float(np.clip(max(cfd_sig[i], 0.08), 0.08, 3.0))
            conf[i] = float(np.clip(0.35 + 0.04 * min(cfd_snr[i], 10), 0, 0.75))
            if cfd_snr[i] < 12:
                flags[i].append("weak")
        if soft[i]:
            flags[i].append("soft_attack")
            sigma[i] = max(sigma[i], 1.0)
            conf[i] = min(conf[i], 0.6)

    # ---- 5. pulse, outliers
    has = ~np.isnan(onset)
    idx = np.arange(n)
    wgt_ok = has & (conf >= 0.5)
    if wgt_ok.sum() < 8:
        wgt_ok = has
    pulse = robust_pulse(idx[wgt_ok], onset[wgt_ok], idx, breaks=fix.get("pulse_breaks", []))
    nanp = np.isnan(pulse)
    if nanp.any():
        pulse[nanp] = sb[nanp] + np.nanmedian(pulse - sb)
    res = (onset - pulse) * 1000
    s = 1.4826 * np.nanmedian(np.abs(res[has] - np.nanmedian(res[has]))) if has.any() else 0
    for i in range(n):
        if has[i] and abs(res[i]) > max(8.0, 5 * s):
            flags[i].append("outlier")
            conf[i] = min(conf[i], 0.4)

    beats = []
    for i in range(n):
        beats.append({"i": i, "bar_pos": int(spos[i]), "pulse": round(float(pulse[i]), 6),
                      "onset": round(float(onset[i]), 6) if has[i] else None, "inst": inst[i] if has[i] else "none",
                      "conf": round(float(conf[i]), 3) if has[i] else 0.0,
                      "sigma_ms": round(float(sigma[i]), 3) if has[i] else None,
                      "flags": flags[i] + ([] if has[i] else ["interp"]),
                      "dbg": {"cfd": None if np.isnan(cfd_t[i]) else round(float(cfd_t[i]), 6),
                              "tmpl": None if np.isnan(x_t[i]) else round(float(x_t[i]), 6),
                              "rho": round(float(rho[i]), 3), "snr": round(float(cfd_snr[i]), 1),
                              "seed": round(float(sb[i]), 6)}})
    ibi = np.diff(pulse)
    out = {"schema": "beatlab.truth/1", "kind": "real", "convention": "onset_start/1",
           "audio": {"sample_rate": sr, "frames": len(T.x)},
           "bpm_median": round(float(60 / np.median(ibi)), 4), "beats_per_bar": 4, "beats": beats,
           "sections": fix.get("sections", []), "notes": fix.get("notes", ""),
           "stats": {"n_beats": n, "n_onsets": int(has.sum()), "n_conf80": int((conf >= 0.8).sum()),
                     "n_flag_disagree": sum("disagree" in f for f in flags), "n_flag_outlier": sum("outlier" in f for f in flags),
                     "n_flag_weak": sum("weak" in f for f in flags),
                     "onset_minus_pulse_ms": {"mad": round(float(s), 3), "rms": round(float(np.sqrt(np.nanmean(res[has] ** 2))), 3) if has.any() else None},
                     "onset_minus_seed_ms_median": round(float(np.nanmedian((onset - sb)[has]) * 1000), 3) if has.any() else None,
                     "tempo_bpm_p05_p95": [round(float(60 / np.percentile(ibi, 95)), 3), round(float(60 / np.percentile(ibi, 5)), 3)],
                     "templates": tmpl_info}}
    if meta:
        out = {**out, **meta, "audio": {**meta.get("audio", {}), **out["audio"]}}
    if plots:
        make_plots(T, out, plots, sb)
    return out, T


def make_plots(T, out, d, sb):
    import matplotlib
    matplotlib.use("Agg")
    import matplotlib.pyplot as plt
    os.makedirs(d, exist_ok=True)
    B = out["beats"]
    sr = T.sr
    tid = out.get("id", "track")
    p = np.array([b["pulse"] for b in B])
    o = np.array([np.nan if b["onset"] is None else b["onset"] for b in B])
    col = {"kick": "#1f77b4", "snare": "#d62728", "other": "#7f7f7f", "none": "#cccccc", "clap": "#d62728"}
    fig, ax = plt.subplots(4, 1, figsize=(15, 10), sharex=True)
    ax[0].plot(p[1:], 60 / np.diff(p), lw=0.8)
    ax[0].set_ylabel("pulse BPM")
    ax[0].set_title(f"{tid}  {out.get('artist', '')} - {out.get('title', '')}   {out['stats']}", fontsize=7)
    for b in B:
        if b["onset"] is not None:
            ax[1].plot(b["pulse"], (b["onset"] - b["pulse"]) * 1000, ".", color=col.get(b["inst"], "k"), ms=4 if not b["flags"] else 7)
    ax[1].set_ylabel("onset - pulse (ms)")
    ax[1].set_ylim(-25, 25)
    ax[1].axhline(0, color="k", lw=0.3)
    ax[2].plot(p, (o - sb) * 1000, ".", ms=3)
    ax[2].set_ylabel("onset - seed (ms)")
    ax[3].plot(p, [b["dbg"]["rho"] for b in B], ".", ms=3, label="template rho")
    ax[3].plot(p, [b["conf"] for b in B], ".", ms=3, label="conf")
    ax[3].legend(fontsize=7)
    ax[3].set_xlabel("s")
    fig.tight_layout()
    fig.savefig(os.path.join(d, f"{tid}_overview.png"), dpi=70)
    plt.close(fig)

    def sheet(ids, name, half_ms=12.0):
        if not ids:
            return
        ids = ids[:48]
        cols = 8
        rows = (len(ids) + cols - 1) // cols
        fig, axs = plt.subplots(rows, cols, figsize=(cols * 2.4, rows * 1.7), squeeze=False)
        for a in axs.flat:
            a.axis("off")
        for a, i in zip(axs.flat, ids):
            b = B[i]
            c = b["onset"] if b["onset"] is not None else b["pulse"]
            i0, i1 = int((c - half_ms / 1000) * sr), int((c + half_ms / 1000) * sr)
            if i0 < 0 or i1 > len(T.x):
                continue
            tt = (np.arange(i0, i1) / sr - c) * 1000
            a.axis("on")
            a.plot(tt, T.x[i0:i1], lw=0.5, color="#888")
            a.plot(tt, T.hi[i0:i1], lw=0.5, color="#d95f02")
            e = T.ehi[i0:i1]
            a.plot(tt, e, lw=0.6, color="k")
            m = max(np.abs(T.x[i0:i1]).max(), 1e-6)
            a.set_ylim(-m, m)
            a.axvline(0, color="g", lw=0.8)
            a.axvline((b["pulse"] - c) * 1000, color="b", lw=0.5, ls=":")
            if b["dbg"]["cfd"] is not None:
                a.axvline((b["dbg"]["cfd"] - c) * 1000, color="m", lw=0.5, ls="--")
            if b["dbg"]["tmpl"] is not None:
                a.axvline((b["dbg"]["tmpl"] - c) * 1000, color="c", lw=0.5, ls="--")
            a.set_title(f"#{i} {c:.3f}s {b['inst']} r{b['dbg']['rho']:.2f} {','.join(f[:4] for f in b['flags'])}", fontsize=5.5)
            a.tick_params(labelsize=4, length=1)
            a.set_yticks([])
        fig.tight_layout()
        fig.savefig(os.path.join(d, f"{tid}_{name}.png"), dpi=80)
        plt.close(fig)

    flagged = [b["i"] for b in B if b["onset"] is not None and any(f in b["flags"] for f in ("disagree", "outlier"))]
    sheet(flagged, "flagged")
    good = [b["i"] for b in B if b["onset"] is not None and not b["flags"]]
    step = max(1, len(good) // 48)
    sheet(good[::step], "sample")
    sheet(good[::step], "sample_zoom", half_ms=3.0)
    none = [b["i"] for b in B if b["onset"] is None]
    step = max(1, len(none) // 24)
    sheet(none[::step][:24], "none", half_ms=60.0)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("wav")
    ap.add_argument("seed")
    ap.add_argument("out")
    ap.add_argument("--plots")
    ap.add_argument("--meta")
    ap.add_argument("--fix")
    a = ap.parse_args()
    seed = json.load(open(a.seed))
    fix = json.load(open(a.fix)) if a.fix and os.path.exists(a.fix) else {}
    meta = json.load(open(a.meta)) if a.meta else None
    out, _ = annotate(a.wav, seed, fix, a.plots, meta)
    json.dump(out, open(a.out, "w"), indent=1)
    print(json.dumps({"id": out.get("id"), **out["stats"]}))
