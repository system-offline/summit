"""Run the published beat trackers on the summit_codec-decoded PCM (cache/pcm/<id>.wav), so every
algorithm is on the engine's timeline and no decoder delay enters the comparison.

  python baselines.py [--algos a,b] [--only substr] [--force] [--jobs N]

Writes cache/pred/<algo>/<id>.json  {beats:[s], downbeats:[s]?, beat_in_bar:[..]?, seconds}.
Cached: a prediction is only recomputed with --force.
"""
import argparse, glob, json, os, sys, time, warnings
warnings.filterwarnings("ignore")
import numpy as np
from blcommon import PCM, PRED

_cache = {}


def _load(wav, sr=None):
    import soundfile as sf
    y, r = sf.read(wav, dtype="float32")
    if sr and r != sr:
        import soxr
        y = soxr.resample(y, r, sr, quality="VHQ")  # linear-phase: no group delay
        r = sr
    return y, r


def madmom_dbn(wav):
    from madmom.features.beats import RNNBeatProcessor, DBNBeatTrackingProcessor
    if "mb" not in _cache:
        _cache["mb"] = (RNNBeatProcessor(), DBNBeatTrackingProcessor(fps=100))
    rnn, dbn = _cache["mb"]
    y, r = _load(wav, 44100)
    from madmom.audio.signal import Signal
    return {"beats": dbn(rnn(Signal(y, 44100))).tolist()}


def madmom_downbeat(wav):
    from madmom.features.downbeats import RNNDownBeatProcessor, DBNDownBeatTrackingProcessor
    if "md" not in _cache:
        _cache["md"] = (RNNDownBeatProcessor(), DBNDownBeatTrackingProcessor(beats_per_bar=[3, 4], fps=100))
    rnn, dbn = _cache["md"]
    y, r = _load(wav, 44100)
    from madmom.audio.signal import Signal
    o = dbn(rnn(Signal(y, 44100)))
    return {"beats": o[:, 0].tolist(), "beat_in_bar": o[:, 1].astype(int).tolist()}


def beat_this(wav):
    import torch
    from beat_this.inference import Audio2Beats
    if "bt" not in _cache:
        _cache["bt"] = Audio2Beats(checkpoint_path="final0", device="cpu", dbn=False)
    y, r = _load(wav)
    b, d = _cache["bt"](y, r)
    return {"beats": np.asarray(b).tolist(), "downbeats": np.asarray(d).tolist()}


def essentia_multifeature(wav):
    import essentia.standard as es
    y, r = _load(wav, 44100)
    bpm, beats, conf, _, _ = es.RhythmExtractor2013(method="multifeature")(y)
    return {"beats": np.asarray(beats).tolist(), "bpm": float(bpm), "confidence": float(conf)}


def essentia_degara(wav):
    import essentia.standard as es
    y, r = _load(wav, 44100)
    return {"beats": np.asarray(es.BeatTrackerDegara()(y)).tolist()}


def librosa_dp(wav):
    import librosa
    y, r = _load(wav)
    tempo, beats = librosa.beat.beat_track(y=y, sr=r, hop_length=256, units="time")
    return {"beats": np.asarray(beats).tolist()}


def beatnet(wav):
    import types
    sys.modules.setdefault("pyaudio", types.ModuleType("pyaudio"))  # only the live-microphone mode uses it
    import torch
    torch.backends.mkldnn.enabled = False  # BeatNet's LSTM fails with "could not create a primitive" otherwise
    from BeatNet.BeatNet import BeatNet
    if "bn" not in _cache:
        _cache["bn"] = BeatNet(1, mode="offline", inference_model="DBN", plot=[], thread=False)
    o = np.asarray(_cache["bn"].process(wav))
    return {"beats": o[:, 0].tolist(), "beat_in_bar": o[:, 1].astype(int).tolist()}


ALGOS = {"madmom_dbn": madmom_dbn, "madmom_downbeat": madmom_downbeat, "beat_this": beat_this,
         "essentia_multifeature": essentia_multifeature, "essentia_degara": essentia_degara,
         "librosa_dp": librosa_dp, "beatnet": beatnet}


def work(job):
    algo, tid, wav, out = job
    try:
        import torch
        torch.set_num_threads(1)
    except Exception:
        pass
    t0 = time.time()
    try:
        d = ALGOS[algo](wav)
    except Exception as e:
        return algo, tid, f"FAILED {type(e).__name__}: {str(e)[:300]}"
    d.update(algo=algo, id=tid, seconds=time.time() - t0)
    tmp = out + ".tmp"
    json.dump(d, open(tmp, "w"))
    os.replace(tmp, out)
    return algo, tid, f"{len(d['beats'])} beats {d['seconds']:.1f}s"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--algos", default=",".join(ALGOS))
    ap.add_argument("--only", default="")
    ap.add_argument("--ids", default="", help="file with one track id per line (default: every cached PCM)")
    ap.add_argument("--force", action="store_true")
    ap.add_argument("--jobs", type=int, default=min(4, max(1, (os.cpu_count() or 4) - 2)), help="worker processes (AGENT_RULES Resources: at most 4)")
    a = ap.parse_args()
    ids = [l.strip() for l in open(a.ids)] if a.ids else [os.path.basename(p)[:-4] for p in sorted(glob.glob(os.path.join(PCM, "*.wav")))]
    jobs = []
    for algo in a.algos.split(","):
        os.makedirs(os.path.join(PRED, algo), exist_ok=True)
        for tid in ids:
            if a.only and a.only not in tid:
                continue
            out = os.path.join(PRED, algo, tid + ".json")
            if a.force or not os.path.exists(out):
                jobs.append((algo, tid, os.path.join(PCM, tid + ".wav"), out))
    if not jobs:
        print("[baselines] all cached"); return
    print(f"[baselines] {len(jobs)} jobs on {a.jobs} processes")
    import multiprocessing as mp
    fails = 0
    with mp.get_context("spawn").Pool(a.jobs) as pool:
        for algo, tid, msg in pool.imap_unordered(work, jobs, chunksize=1):
            if "FAILED" in msg:
                fails += 1
                print(f"[baselines] {algo} {tid}: {msg}", flush=True)
    print(f"[baselines] done, {fails} failed")


if __name__ == "__main__":
    main()
