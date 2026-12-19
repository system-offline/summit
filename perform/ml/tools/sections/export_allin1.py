"""Build-time export of the All-In-One music structure model to ONNX (see perform/ml/SECTIONS_MODELS.md).

    cd ~/summit && uv run --project perform/ml/tools/sections python perform/ml/tools/sections/export_allin1.py [--folds 0,1,..] [--out DIR]

Downloads the published checkpoints (`taejunkim/allinone` on Hugging Face, MIT, 1.4 MB per fold) on the first run
and writes one graph per fold, `<models>/allin1/harmonix-fold<N>.onnx` (2.5 MB each). The app runs the folds it
finds side by side and averages their logits (all 8 = `allin1`'s `harmonix-all`).

  input   spec      float32 [1, 4, T, 81]   log-filtered spectrograms of bass, drums, other, vocals at 100 fps
  outputs beat, downbeat, section  float32 [1, T]  logits
          function  float32 [1, T, 10]      logits over start,end,intro,outro,break,bridge,inst,solo,verse,chorus

T is dynamic. Never used at run time: the app runs the ONNX file in-process (summit_ml::sections).
"""

import argparse
import os
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from allin1_pure import AllInOne  # noqa: E402

MODELS = Path(os.environ["SUMMIT_MODELS"]) if os.environ.get("SUMMIT_MODELS") else Path.home() / "summit" / "models"
REPO = "taejunkim/allinone"
FILES = [
    "harmonix-fold0-0vra4ys2.pth",
    "harmonix-fold1-3ozjhtsj.pth",
    "harmonix-fold2-gmgo0nsy.pth",
    "harmonix-fold3-i92b7m8p.pth",
    "harmonix-fold4-1bql5qo0.pth",
    "harmonix-fold5-x4z5zeef.pth",
    "harmonix-fold6-x7t226rq.pth",
    "harmonix-fold7-qwwskhg6.pth",
]


def load_fold(i: int) -> AllInOne:
    from huggingface_hub import hf_hub_download

    path = hf_hub_download(repo_id=REPO, filename=FILES[i])
    # the checkpoints hold a plain config dict next to the state dict; weights_only keeps the load to tensors
    ck = torch.load(path, map_location="cpu", weights_only=True)
    m = AllInOne()
    m.load_state_dict(ck["state_dict"], strict=True)
    return m.eval()


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--folds", default="0,1,2,3,4,5,6,7")
    ap.add_argument("--out", default=str(MODELS / "allin1"), help="directory for harmonix-fold<N>.onnx")
    a = ap.parse_args()
    out_dir = Path(a.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    import onnxruntime as ort

    for i in [int(x) for x in a.folds.split(",")]:
        model = load_fold(i)
        out = out_dir / f"harmonix-fold{i}.onnx"
        x = torch.randn(1, 4, 700, 81).abs()
        torch.onnx.export(
            model,
            (x,),
            str(out),
            input_names=["spec"],
            output_names=["beat", "downbeat", "section", "function"],
            dynamic_axes={"spec": {2: "frames"}, "beat": {1: "frames"}, "downbeat": {1: "frames"}, "section": {1: "frames"}, "function": {1: "frames"}},
            opset_version=17,
            dynamo=False,
        )
        sess = ort.InferenceSession(str(out), providers=["CPUExecutionProvider"])
        worst = 0.0
        for t in (700, 3000, 12345):  # shorter than, and longer than, the padded attention windows
            x = torch.randn(1, 4, t, 81).abs()
            with torch.no_grad():
                ref = model(x)
            got = sess.run(None, {"spec": x.numpy()})
            worst = max(worst, max(float(np.abs(g - r.numpy()).max()) for g, r in zip(got, ref)))
        print(f"wrote {out} ({out.stat().st_size} bytes); max |onnx - torch| over 3 lengths = {worst:.2e}")


if __name__ == "__main__":
    main()
