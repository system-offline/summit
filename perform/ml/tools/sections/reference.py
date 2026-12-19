"""The reference side of the parity check for summit_ml::allin1 (perform/ml/SECTIONS_MODELS.md, "Parity").

Runs the *published* pipeline on a folder of stems (bass/drums/other/vocals.wav, as `demucs.separate` writes
them; `allin1_tool sep FILE DIR --wav` makes them with Summit's separator): madmom's spectrogram, the original
model code with NATTEN's C++ attention, the 8-fold ensemble, and the original post-processing. Writes
py_spec.f32 (4 × frames × 81), py_act.f32 (frames × 13: beat, downbeat, section, 10 functions) and
py_segments.json into the folder.

Needs a research venv with madmom, natten==0.14.6, torch 2.1 and a checkout of mir-aidj/all-in-one (not the
export tool's venv; see SECTIONS_MODELS.md for the recipe):

    python reference.py ALL_IN_ONE_SRC DIR [DIR ...]
"""
import json
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(sys.argv[1]) / "src"))
from madmom.audio.signal import FramedSignalProcessor, Signal  # noqa: E402
from madmom.audio.spectrogram import FilteredSpectrogramProcessor, LogarithmicSpectrogramProcessor  # noqa: E402
from madmom.audio.stft import ShortTimeFourierTransformProcessor  # noqa: E402
from madmom.processors import SequentialProcessor  # noqa: E402

# `allin1/__init__` imports its visualiser, which imports demucs; the stems are already made, so a stub will do
import types  # noqa: E402

sys.modules.setdefault("demucs", types.ModuleType("demucs"))
sys.modules.setdefault("demucs.separate", types.ModuleType("demucs.separate"))
from allin1.models.loaders import load_pretrained_model  # noqa: E402
from allin1.postprocessing.functional import postprocess_functional_structure  # noqa: E402

proc = SequentialProcessor([
    FramedSignalProcessor(frame_size=2048, fps=int(44100 / 441)),
    ShortTimeFourierTransformProcessor(),
    FilteredSpectrogramProcessor(num_bands=12, fmin=30, fmax=17000, norm_filters=True),
    LogarithmicSpectrogramProcessor(mul=1, add=1),
])
model = load_pretrained_model("harmonix-all", device="cpu")
for d in map(Path, sys.argv[2:]):
    spec = np.stack([proc(Signal(str(d / f"{n}.wav"), num_channels=1)) for n in ("bass", "drums", "other", "vocals")])
    spec.astype("<f4").tofile(d / "py_spec.f32")
    with torch.no_grad():
        out = model(torch.from_numpy(spec).unsqueeze(0))
    act = np.concatenate([
        torch.sigmoid(out.logits_beat[0])[:, None].numpy(),
        torch.sigmoid(out.logits_downbeat[0])[:, None].numpy(),
        torch.sigmoid(out.logits_section[0])[:, None].numpy(),
        torch.softmax(out.logits_function[0], dim=0).T.numpy(),
    ], axis=1)
    act.astype("<f4").tofile(d / "py_act.f32")
    segs = [{"start": float(s.start), "end": float(s.end), "label": s.label} for s in postprocess_functional_structure(out, model.cfg)]
    (d / "py_segments.json").write_text(json.dumps(segs, indent=2))
    print(d, spec.shape, [(round(s["start"], 2), s["label"]) for s in segs])
