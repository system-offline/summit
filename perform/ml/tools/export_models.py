"""One-time, build-time export of Summit's ML models into ~/summit/models/ (gitignored).

Run once on a dev machine (Python is used here only, never at run time):

    cd ~/summit && uv run --project perform/ml/tools python perform/ml/tools/export_models.py

Writes:
  models/clap/clap_audio.onnx   CLAP (laion/larger_clap_music_and_speech) audio tower + projection: (B,1,1001,64) log-mel -> (B,512)
  models/clap/clap_text.onnx    CLAP text tower + projection: input_ids, attention_mask (B,L) int64 -> (B,512)
  models/clap/tokenizer.json    the RoBERTa BPE tokenizer (HF `tokenizers` format)
  models/discogs-effnet-bsdynamic-1.onnx (+ .json)   downloaded as-is from essentia.upf.edu if missing
Outputs are NOT normalised; the app L2-normalises them (as the Python pipeline did).
"""

import shutil
import sys
import urllib.request
from pathlib import Path

import torch

MODELS = Path.home() / "summit" / "models"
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


def main() -> None:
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
    for ext in (".onnx", ".json"):
        p = MODELS / f"discogs-effnet-bsdynamic-1{ext}"
        if not p.exists():
            urllib.request.urlretrieve(EFFNET_URL + ext, p)
    for p in sorted(MODELS.rglob("*")):
        if p.is_file() and "stems" not in p.parts:
            print(f"{p.relative_to(MODELS)}  {p.stat().st_size / 1e6:.1f} MB")


if __name__ == "__main__":
    sys.exit(main())
