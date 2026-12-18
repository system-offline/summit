"""Export Beat This! (small0 / final0) to ONNX: input log-mel spectrogram chunk [1, T, 128] (50 fps),
outputs beat and downbeat logits [1, T]. The mel front end and the chunking/peak-picking stay outside
(ported to Rust). Also times ONNX Runtime on CPU for a 4-minute track.

  .venv/bin/python export_onnx.py small0 cache/beat_this_small0.onnx
"""
import sys, time, numpy as np, torch
from beat_this.inference import load_model
name, out = sys.argv[1], sys.argv[2]
model = load_model(name, "cpu").eval()
class Wrap(torch.nn.Module):
    def __init__(s, m): super().__init__(); s.m = m
    def forward(s, spect):
        o = s.m(spect)
        return o["beat"], o["downbeat"]
T = 1500
x = torch.randn(1, T, 128)
with torch.no_grad():
    ref = Wrap(model)(x)
torch.onnx.export(Wrap(model), (x,), out, input_names=["spect"], output_names=["beat", "downbeat"], opset_version=17, dynamo=False)
import onnxruntime as ort, os
print("onnx bytes", os.path.getsize(out))
for threads in (1, 4):
    so = ort.SessionOptions(); so.intra_op_num_threads = threads
    sess = ort.InferenceSession(out, so, providers=["CPUExecutionProvider"])
    y = sess.run(None, {"spect": x.numpy()})
    print("max abs diff vs torch", float(np.abs(y[0] - ref[0].numpy()).max()))
    t = time.time(); n = 8  # 8 chunks of 30 s = 4 minutes
    for _ in range(n): sess.run(None, {"spect": x.numpy()})
    print(f"{name} ORT CPU {threads} thr: {(time.time()-t):.2f} s for 4 min of audio")
