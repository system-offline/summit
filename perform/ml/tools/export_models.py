"""One-time, build-time export of Summit's ML models into ~/summit/models/ (gitignored).

Run once on a dev machine (Python is used here only, never at run time):

    cd ~/summit && uv run --project perform/ml/tools python perform/ml/tools/export_models.py [clap] [effnet] [beat_this]

No names = all of them. The output directory is `$SUMMIT_MODELS` when set (as in the app), else ~/summit/models.

Writes:
  models/clap/clap_audio.onnx   CLAP (laion/larger_clap_music_and_speech) audio tower + projection: (B,1,1001,64) log-mel -> (B,512)
  models/clap/clap_text.onnx    CLAP text tower + projection: input_ids, attention_mask (B,L) int64 -> (B,512)
  models/clap/tokenizer.json    the RoBERTa BPE tokenizer (HF `tokenizers` format)
  models/discogs-effnet-bsdynamic-1.onnx (+ .json)   downloaded as-is from essentia.upf.edu if missing
  models/beat_this_small0.onnx  Beat This! small0 (CPJKU, MIT), the beat-grid analyzer's neural coarse tracker:
                                log-mel (1,1500,128) -> beat, downbeat logits (1,1500). Made if missing, by
                                perform/beatlab/algo/export_onnx.py: in this Python when it has the `beat_this`
                                package, else in perform/beatlab/algo/.venv (which has it). Without the file the
                                app analyses beat grids with the basic tracker and says so in Settings.
Outputs are NOT normalised; the app L2-normalises them (as the Python pipeline did).
"""

import importlib.util
import os
import subprocess
import sys
import urllib.request
from pathlib import Path

import torch

MODELS = Path(os.environ["SUMMIT_MODELS"]) if os.environ.get("SUMMIT_MODELS") else Path.home() / "summit" / "models"
ALGO = Path(__file__).resolve().parents[2] / "beatlab" / "algo"
BEAT_THIS = "beat_this_small0.onnx"
CLAP = "laion/larger_clap_music_and_speech"
EFFNET_URL = "https://essentia.upf.edu/models/feature-extractors/discogs-effnet/discogs-effnet-bsdynamic-1"


class Audio(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, input_features):
        b = input_features.shape[0]
        is_longer = torch.zeros((b, 1), dtype=torch.bool)
        return self.m.get_audio_features(input_features=input_features, is_longer=is_longer)


class Text(torch.nn.Module):
    def __init__(self, m):
        super().__init__()
        self.m = m

    def forward(self, input_ids, attention_mask):
        return self.m.get_text_features(input_ids=input_ids, attention_mask=attention_mask)


def export_clap() -> None:
    from transformers import ClapModel, ClapProcessor

    out = MODELS / "clap"
    out.mkdir(parents=True, exist_ok=True)
    model = ClapModel.from_pretrained(CLAP).eval()
    proc = ClapProcessor.from_pretrained(CLAP)
    with torch.no_grad():
        x = torch.randn(2, 1, 1001, 64)
        torch.onnx.export(Audio(model), (x,), out / "clap_audio.onnx", input_names=["input_features"], output_names=["embeds"],
                          dynamic_axes={"input_features": {0: "b"}, "embeds": {0: "b"}}, opset_version=17, dynamo=False)
        t = proc.tokenizer(["a test", "deep rolling techno at night"], return_tensors="pt", padding=True)
        torch.onnx.export(Text(model), (t["input_ids"], t["attention_mask"]), out / "clap_text.onnx",
                          input_names=["input_ids", "attention_mask"], output_names=["embeds"],
                          dynamic_axes={"input_ids": {0: "b", 1: "l"}, "attention_mask": {0: "b", 1: "l"}, "embeds": {0: "b"}},
                          opset_version=17, dynamo=False)
    proc.tokenizer.backend_tokenizer.save(str(out / "tokenizer.json"))


def export_effnet() -> None:
    MODELS.mkdir(parents=True, exist_ok=True)
    for ext in (".onnx", ".json"):
        p = MODELS / f"discogs-effnet-bsdynamic-1{ext}"
        if not p.exists():
            urllib.request.urlretrieve(EFFNET_URL + ext, p)


def export_beat_this() -> bool:
    """Beat This! small0 -> models/beat_this_small0.onnx, if missing. False = could not (says how)."""
    out = MODELS / BEAT_THIS
    if out.exists():
        return True
    MODELS.mkdir(parents=True, exist_ok=True)
    script = ALGO / "export_onnx.py"
    venv = ALGO / ".venv" / "bin" / "python"
    if importlib.util.find_spec("beat_this") and importlib.util.find_spec("onnxruntime"):
        python = sys.executable
    elif venv.exists():
        python = str(venv)
    else:
        print(f"{BEAT_THIS}: NOT made. It needs the `beat_this` package (github.com/CPJKU/beat_this), torch, onnx and "
              f"onnxruntime: install them in this Python or in {ALGO}/.venv, then run this script again with `beat_this`. "
              "Until then the app analyses beat grids with the basic tracker (Settings shows which).", file=sys.stderr)
        return False
    tmp = out.with_suffix(".onnx.part")   # never leave a half-written model where the app looks
    try:
        subprocess.run([python, str(script), "small0", str(tmp)], check=True, cwd=ALGO)
        tmp.replace(out)
    finally:
        tmp.unlink(missing_ok=True)
    return True


STEPS = {"clap": export_clap, "effnet": export_effnet, "beat_this": export_beat_this}


def main() -> int:
    names = sys.argv[1:] or list(STEPS)
    unknown = [n for n in names if n not in STEPS]
    if unknown:
        print(f"unknown model(s) {unknown}; one of: {', '.join(STEPS)}", file=sys.stderr)
        return 2
    ok = True
    for n in names:
        ok = STEPS[n]() is not False and ok
    for p in sorted(MODELS.rglob("*")):
        if p.is_file() and "stems" not in p.parts and "cache" not in p.parts:
            print(f"{p.relative_to(MODELS)}  {p.stat().st_size / 1e6:.1f} MB")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
