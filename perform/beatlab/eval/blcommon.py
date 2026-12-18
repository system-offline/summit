"""Shared loaders for the beat-lab evaluation harness (truth, predictions, paths)."""
import glob, json, os
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
LAB = os.path.dirname(HERE)
CACHE = os.path.join(HERE, "cache")
PCM = os.path.join(CACHE, "pcm")
PRED = os.path.join(CACHE, "pred")
GT = os.path.join(LAB, "groundtruth")
A_SYNTH_DIRS = [os.path.join(CACHE, "synth_a"), "/private/tmp/claude-501/s/597899920548/scratchpad/beatlab-a/synth"]
CONF_MIN = 0.8  # Lab A: sub-ms claims only on beats with conf >= 0.8


class Truth:
    """One track's truth. `pulse`: every beat (smooth). `onset`: the drum hit's start (nan if none
    or low confidence). `ref`: onset where trusted, else pulse (what a kick-aligned grid should hit)."""

    def __init__(self, d, src):
        self.src = src
        self.id = d["id"]
        self.note = d.get("notes") or d.get("note") or ""
        self.title = " - ".join(x for x in [d.get("artist"), d.get("title")] if x) or self.id
        self.bpb = int(d.get("beats_per_bar") or 4)
        self.sections = d.get("sections") or []
        if d.get("schema", "").startswith("beatlab.truth"):
            self.kind = d.get("kind", "real")
            self.sr = d["audio"]["sample_rate"]
            self.audio = d.get("path")
            b = d["beats"]
            self.pulse = np.array([x["pulse"] for x in b], float)
            on = np.array([np.nan if x.get("onset") is None else x["onset"] for x in b], float)
            conf = np.array([x.get("conf", 0) or 0 for x in b], float)
            self.sigma = np.array([x.get("sigma_ms") if x.get("sigma_ms") is not None else np.nan for x in b], float)
            self.onset_all = on
            self.conf = conf
            self.onset = np.where(conf >= CONF_MIN, on, np.nan)
            self.bar_pos = np.array([x.get("bar_pos", 0) or 0 for x in b], int)
            if self.kind == "synthetic" and self.audio and not os.path.isabs(self.audio):
                for dd in A_SYNTH_DIRS:
                    if os.path.exists(os.path.join(dd, self.audio)):
                        self.audio = os.path.join(dd, self.audio)
                        break
        else:  # Lab C's own synthetic format
            self.kind = "synthetic" if d.get("synthetic") else "real"
            self.sr = d["sample_rate"]
            self.audio = d["audio"]
            self.pulse = np.array(d["beats"], float)
            self.onset = self.pulse.copy()
            self.onset_all = self.onset
            self.conf = np.ones(len(self.pulse))
            self.sigma = np.zeros(len(self.pulse))
            self.bar_pos = np.array(d.get("beat_in_bar") or [0] * len(self.pulse), int)
        o = np.argsort(self.pulse)
        for k in ("pulse", "onset", "onset_all", "conf", "sigma", "bar_pos"):
            setattr(self, k, getattr(self, k)[o])
        # What a grid is scored against. Synthetic: exact everywhere, so the hit's onset, or the pulse where no
        # drum plays (breakdowns count). Real: only the onsets Lab A trusts; its pulse through drumless or
        # doubtful passages is an interpolation, not a measurement (NaN there). Too few trusted onsets: the pulse.
        self.ref_is = "onset+pulse"
        self.ref = np.where(np.isnan(self.onset), self.pulse, self.onset)
        if self.kind != "synthetic" and (~np.isnan(self.onset)).sum() >= 16:
            self.ref, self.ref_is = self.onset.copy(), "trusted onsets"
        self.refv = self.ref[~np.isnan(self.ref)]
        self.full = np.where(np.isnan(self.onset), self.pulse, self.onset)  # a complete beat list (oracles)
        self.bpm = 60.0 / np.median(np.diff(self.pulse)) if len(self.pulse) > 1 else 0.0
        self.group = ("synth-C" if self.id.startswith("syn_") else "synth-A") if self.kind == "synthetic" else "real"


def load_truths(only=None):
    out = {}
    for p in sorted(glob.glob(os.path.join(CACHE, "synth", "truth", "*.json"))) + sorted(glob.glob(os.path.join(GT, "truth", "*.json"))):
        try:
            t = Truth(json.load(open(p)), p)
        except Exception as e:  # a half-written file from Lab A must not stop the run
            print(f"[truth] skip {p}: {type(e).__name__} {e}")
            continue
        if len(t.pulse) < 8:
            print(f"[truth] skip {t.id}: {len(t.pulse)} beats")
            continue
        if only and not any(s in t.id for s in only):
            continue
        out[t.id] = t
    return out


class Pred:
    def __init__(self, d):
        b = np.array(d.get("beats") or [], float)
        ib = d.get("beat_in_bar")
        o = np.argsort(b)
        self.beats = b[o]
        self.in_bar = np.array(ib, int)[o] if ib is not None and len(ib) == len(b) else None
        if d.get("downbeats") is not None:
            self.downbeats = np.sort(np.array(d["downbeats"], float))
        elif self.in_bar is not None:
            self.downbeats = self.beats[self.in_bar == 1]
        else:
            self.downbeats = None
        self.meta = {k: v for k, v in d.items() if k not in ("beats", "beat_in_bar", "downbeats")}


def pred_dirs():
    """algo name -> directory of <id>.json. Baselines live in cache/pred; Lab B drops candidates in
    beatlab/algo/pred/<name>/ (or anything it registers in eval/algos.json, run by run_algos.py)."""
    out = {}
    for base in (PRED, os.path.join(LAB, "algo", "pred")):
        for d in sorted(glob.glob(os.path.join(base, "*"))):
            if os.path.isdir(d) and glob.glob(os.path.join(d, "*.json")):
                out[os.path.basename(d)] = d
    return out


def load_pred(path):
    return Pred(json.load(open(path)))
