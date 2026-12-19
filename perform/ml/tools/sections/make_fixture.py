"""Writes perform/ml/tests/fixtures/allin1_reference.json: what the *published* pipeline (madmom's spectrogram,
the original All-In-One code with NATTEN's C++ attention, the 8-fold ensemble) gives for two inputs any
language can rebuild from a formula, so `cargo test -p summit_ml --test allin1` can check the Rust port
against it without audio or Python. Same research venv as reference.py:

    python make_fixture.py ALL_IN_ONE_SRC OUT.json
"""
import json
import sys
import types
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(sys.argv[1]) / "src"))
from madmom.audio.signal import FramedSignalProcessor, Signal  # noqa: E402
from madmom.audio.spectrogram import FilteredSpectrogramProcessor, LogarithmicSpectrogramProcessor  # noqa: E402
from madmom.audio.stft import ShortTimeFourierTransformProcessor  # noqa: E402
from madmom.processors import SequentialProcessor  # noqa: E402

sys.modules.setdefault("demucs", types.ModuleType("demucs"))
sys.modules.setdefault("demucs.separate", types.ModuleType("demucs.separate"))
from allin1.models.loaders import load_pretrained_model  # noqa: E402

# 1. the front end: 3 s of a rising tone plus a steady one, as 16-bit samples
n = np.arange(3 * 44100, dtype=np.float64)
t = n / 44100.0
x = np.round(8000.0 * np.sin(2 * np.pi * (110.0 + 40.0 * t) * t) + 4000.0 * np.sin(2 * np.pi * 1760.0 * t)).astype(np.int16)
proc = SequentialProcessor([
    FramedSignalProcessor(frame_size=2048, fps=100),
    ShortTimeFourierTransformProcessor(),
    FilteredSpectrogramProcessor(num_bands=12, fmin=30, fmax=17000, norm_filters=True),
    LogarithmicSpectrogramProcessor(mul=1, add=1),
])
spec = np.asarray(proc(Signal(x, sample_rate=44100, num_channels=1)))
spec_frames = [0, 1, 50, 150, 299]

# 2. the model: a made-up input of 1200 frames
T = 1200
s, f, b = np.meshgrid(np.arange(4), np.arange(T), np.arange(81), indexing="ij")
inp = (1.2 + 0.8 * np.sin(0.013 * f * (s + 1) + 0.37 * b) + 0.4 * np.sin(0.0021 * f * b)).astype(np.float32)
model = load_pretrained_model("harmonix-all", device="cpu")
with torch.no_grad():
    out = model(torch.from_numpy(inp).unsqueeze(0))
act = np.concatenate([
    torch.sigmoid(out.logits_beat[0])[:, None].numpy(),
    torch.sigmoid(out.logits_downbeat[0])[:, None].numpy(),
    torch.sigmoid(out.logits_section[0])[:, None].numpy(),
    torch.softmax(out.logits_function[0], dim=0).T.numpy(),
], axis=1)
act_frames = list(range(0, T, 37))
json.dump({
    "source": "mir-aidj/all-in-one 1.1.0 (harmonix-all), natten 0.14.6, madmom 0.17.dev0, torch 2.1.2",
    "spec_shape": list(spec.shape), "spec_frames": spec_frames, "spec": [[round(float(v), 6) for v in spec[i]] for i in spec_frames],
    "act_frames": act_frames, "act": [[round(float(v), 7) for v in act[i]] for i in act_frames],
}, open(sys.argv[2], "w"))
print(spec.shape, act.shape)
