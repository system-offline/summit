#!/usr/bin/env python3
"""Annotate the selected library tracks.  python run_real.py SELECTION.json PCM_DIR PLOT_DIR [core_id ...]

SELECTION.json: [{core_id, uid, artist, title, path, rb_tempos, summit_dynamic, audio, content_hash}, ...]
PCM_DIR/<core_id>.wav: the summit_codec decode (tools/bl_decode). Fixes: ../fixes/core<ID>.json.
Writes ../truth/core<ID>.json. Library files are never opened here (only the scratch decodes).
"""
import json, os, sys
import numpy as np
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from annotate import annotate, Track
from seed import grid_beats, dp_beats, agreement

here = os.path.dirname(os.path.abspath(__file__))
sel = json.load(open(sys.argv[1]))
pcm, plots = sys.argv[2], sys.argv[3]
stems = os.environ.get("BL_STEMS")  # dir with <core_id>.drums.wav (HTDemucs drums stem of the same decode), optional
only = set(int(x) for x in sys.argv[4:])
for s in sel:
    if only and s["core_id"] not in only:
        continue
    tid = f"core{s['core_id']}"
    # rekordbox never trims encoder delay: bring its grid into Summit's timeline (tools/rb_offset.py)
    _o = s.get("rb_offset_ms", 0.0) / 1000.0
    s["rb_tempos"] = [[x[0] - _o, x[1], x[2]] for x in s["rb_tempos"]]
    fixp = os.path.join(here, "..", "fixes", tid + ".json")
    fix = json.load(open(fixp)) if os.path.exists(fixp) else {}
    stem = os.path.join(stems, f"{s['core_id']}.drums.wav") if stems else None
    T = Track(os.path.join(pcm, f"{s['core_id']}.wav"), stem if stem and os.path.exists(stem) and not fix.get("no_stem") else None)
    rb = grid_beats(s["rb_tempos"], T.dur)
    sm = grid_beats(s["summit_dynamic"], T.dur) if s.get("summit_dynamic") else np.array([])
    prior = fix.get("bpm_prior", s["rb_bpm"])
    dp, (tc, tb) = dp_beats(T, prior, drift=fix.get("drift", 0.10))
    seedname = fix.get("seed", "dp")
    seed = {"dp": dp, "rb": rb, "summit": sm}[seedname]
    a_rb, m_rb = agreement(seed, rb)
    a_sm, m_sm = agreement(seed, sm)
    # bar position from rekordbox where its grid is on the seed; 0 = unknown
    rb_pos = []
    for k, (t, bpm, bib) in enumerate(s["rb_tempos"]):
        pass
    from annotate import seed_beats
    rbb, rbp = seed_beats({"tempos": s["rb_tempos"]}, T.dur)
    pos = []
    for t in seed:
        j = int(np.argmin(np.abs(rbb - t)))
        pos.append(int(rbp[j]) if abs(rbb[j] - t) < 0.06 else 0)
    meta = {"id": tid, "core_id": s["core_id"], "uid": s["uid"], "title": s["title"], "artist": s["artist"], "path": s["path"],
            "audio": {**{k: s["audio"].get(k) for k in ("codec", "trim_start", "bits")}, "content_hash": s.get("content_hash")}}
    out, _ = annotate(T, {"beats": list(map(float, seed))}, fix, plots, meta)
    # Machine tempo? If the trusted onsets sit on one straight line (>= 60 % within 1 ms; a played track has ~10 %), the
    # beats are that line everywhere, including through drumless spans, where a tracker's beats
    # wander: annotate again on the line, with a straight-line pulse.
    steady = False
    tb_ = [b for b in out["beats"] if b["onset"] is not None and b["conf"] >= 0.8]
    if len(tb_) >= 40 and not fix.get("no_line"):
        ot = np.array([b["onset"] for b in tb_])
        P = float(np.median(np.diff([b["pulse"] for b in out["beats"]])))
        for _ in range(3):
            k = np.round((ot - ot[0]) / P)
            w = np.ones(len(k))
            for _ in range(6):
                A = np.stack([np.ones(len(k)), k], 1)
                co = np.linalg.lstsq(A * w[:, None] ** 0.5, ot * w ** 0.5, rcond=None)[0]
                rr = ot - A @ co
                sc = 1.4826 * np.median(np.abs(rr)) + 2e-5
                w = (1 - (rr / (6 * sc)) ** 2).clip(0, 1) ** 2
            P = float(co[1])
        k = np.round((ot - co[0]) / P)
        rr = (ot - (co[0] + k * P)) * 1000
        share = float((np.abs(rr) <= 1.0).mean())
        if share >= 0.6:
            steady = True
            k0 = int(np.ceil((0.03 - co[0]) / P))
            line = co[0] + P * np.arange(k0, int((T.dur - 0.3 - co[0]) / P))
            seed = line
            pos = []
            for t in seed:
                j = int(np.argmin(np.abs(rbb - t)))
                pos.append(int(rbp[j]) if abs(rbb[j] - t) < 0.06 else 0)
            # rekordbox's bar line where its grid is not on the beat: unknown, but consistent
            fix2 = {**fix, "pulse_line": True, "window_ms": fix.get("window_ms", 25.0), "auto_breaks": False}
            out, _ = annotate(T, {"beats": list(map(float, seed))}, fix2, plots, meta)
            out["line_fit"] = {"share_of_trusted_within_1ms": round(share, 3), "period_s": P, "bpm": 60.0 / P}
    a_rb, m_rb = agreement(seed, rb)
    a_sm, m_sm = agreement(seed, sm)
    out["tempo_kind"] = "machine (one straight line)" if steady else "played or edited (local pulse)"
    n80 = out["stats"]["n_conf80"]
    out["evidence"] = "low" if (n80 < 40 or n80 < 0.1 * out["stats"]["n_beats"]) else "ok"
    # carry bar positions (annotate() keeps the seed order after dropping edge beats)
    sbt = np.array([b["dbg"]["seed"] for b in out["beats"]]) - fix.get("shift_seed", 0.0)
    for b, t in zip(out["beats"], sbt):
        j = int(np.argmin(np.abs(seed - t)))
        b["bar_pos"] = pos[j]
    out["candidates"] = {"seed": seedname + (" -> straight line" if steady else ""), "bpm_prior": prior, "rekordbox_bpm": s["rb_bpm"],
                         "agree_seed_vs_rekordbox": round(a_rb, 3), "agree_seed_vs_summit_dynamic": round(a_sm, 3),
                         "summit_auto_bpm": round(s["summit_auto"][0][1], 3) if s.get("summit_auto") else None,
                         "summit_auto_markers": len(s.get("summit_auto", [])), "summit_confidence": s.get("summit_conf"),
                         "dp_local_bpm_p05_p95": [round(float(np.percentile(tb, 5)), 2), round(float(np.percentile(tb, 95)), 2)]}
    # sections where the three candidates disagree (>= 8 consecutive seed beats without a partner)
    dis = []
    for name, m in (("rekordbox", m_rb), ("summit_dynamic", m_sm)):
        run = None
        for i, okk in enumerate(list(m) + [True]):
            if not okk and run is None:
                run = i
            elif okk and run is not None:
                if i - run >= 8:
                    dis.append({"vs": name, "t0": round(float(seed[run]), 2), "t1": round(float(seed[i - 1]), 2), "beats": i - run})
                run = None
    out["candidate_disagreements"] = dis
    json.dump(out, open(os.path.join(here, "..", "truth", tid + ".json"), "w"), indent=1)
    st = out["stats"]
    print(tid, s["title"][:24], "| beats", st["n_beats"], "onsets", st["n_onsets"], "conf80", st["n_conf80"], "| dis", st["n_flag_disagree"], "out", st["n_flag_outlier"],
          "| jitter mad", st["onset_minus_pulse_ms"]["mad"], "| bpm", out["bpm_median"], st["tempo_bpm_p05_p95"], "| agree rb", round(a_rb, 2), "sm", round(a_sm, 2),
          "|", {k: (v["median_rho"], v["mode"][:7]) for k, v in st["templates"].items()}, "brk", st["pulse_breaks"], out["tempo_kind"][:7], out["evidence"], "other_att", sum("other_attack" in b["flags"] for b in out["beats"]), "| stem-mix", st["stem_minus_mix_ms"], flush=True)
